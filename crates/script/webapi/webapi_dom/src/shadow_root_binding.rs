//! ShadowRoot (idl/shadow_root.idl, shadow_root_init.idl) and
//! Element.attachShadow / shadowRoot (element.idl) over the DOM owner's
//! shadow roots (`PersistentDocument::AttachShadowRootWithSlotAssignment`,
//! `ShadowRoot`, `ShadowHost`, `ShadowRootMode`): Blink core/dom
//! shadow_root.cc and element.cc:7652-7850,7959-7962 at 6c1d401fcca5.
//! A ShadowRoot receiver is a node, so the binding is `NodeBinding`.

use dom::persistent_document::{DOMNamespace, DOMShadowRootMode, DOMSlotAssignmentMode};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, FromHostResult, IDLException, IDLResult};

use crate::idl::*;
use crate::node_binding::NodeBinding;
use crate::operations::DOMOperation;

// element.cc IsValidShadowHostName (the attach-a-shadow-root list).
fn IsValidShadowHostName(local_name: &str) -> bool {
    matches!(
        local_name,
        "article" | "aside" | "blockquote" | "body" | "div" | "footer" | "h1" | "h2" | "h3"
            | "h4" | "h5" | "h6" | "header" | "main" | "nav" | "p" | "section" | "span"
    )
}

impl NodeBinding<'_> {
    fn ShadowHostIndex(&self) -> IDLResult<usize> {
        self.document
            .ShadowHost(self.index)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    /// The legacy ShadowRoot helpers of `element` answer a DOMOperation.
    fn TakeOperation(&mut self, operation: DOMOperation) -> IDLResult<HostValue> {
        match operation {
            DOMOperation::Done(result) => FromHostResult(result),
            DOMOperation::Mutate {
                mutation, result, ..
            } => {
                self.mutation = Some(mutation);
                FromHostResult(result)
            }
        }
    }

    // cpp: element.cc:7652-7665 Element::CanAttachShadowRoot (with the
    // ShadowRootNamespaceCheck) and 7667-7730 ErrorMessageForAttachShadow
    // (for_declarative unset).
    fn ErrorMessageForAttachShadow(&self) -> Option<&'static str> {
        let node = self.document.Node(self.index);
        let local_name = node.Name();
        if node.Namespace() != DOMNamespace::kHTML
            || !(dom::custom_elements::IsValidCustomElementName(local_name)
                || IsValidShadowHostName(local_name))
        {
            return Some("This element does not support attachShadow");
        }
        // Rechrom's DOM owner keeps no declarative-shadow-root flag: any
        // existing root is the "already hosts a shadow tree" case.
        if self.document.ShadowRoot(self.index).is_some() {
            return Some("Shadow root cannot be created on a host which already hosts a shadow tree.");
        }
        None
    }

    /// Element::attachShadow (element.cc:7732-7820): the DOM owner's
    /// kAttachShadowRoot mutation allocates the root.
    pub(crate) fn AttachShadow(&mut self, init: ShadowRootInit) -> IDLResult<HostObjectRef> {
        if let Some(message) = self.ErrorMessageForAttachShadow() {
            return Err(IDLException::DOM("NotSupportedError", message));
        }
        let mode = match init.mode {
            ShadowRootMode::Open => "open",
            ShadowRootMode::Closed => "closed",
        };
        let slot_assignment = match init.slotAssignment {
            Some(SlotAssignmentMode::Manual) => "manual",
            _ => "named",
        };
        let reference_target = match init.referenceTarget {
            Some(Some(target)) => HostValue::String(target.ToText()),
            _ => HostValue::Null(Default::default()),
        };
        let operation = crate::element::AttachShadow(
            self.document,
            self.receiver,
            &[
                HostValue::String(mode.into()),
                HostValue::String(slot_assignment.into()),
                HostValue::Boolean(init.delegatesFocus.unwrap_or(false)),
                reference_target,
            ],
        );
        match self.TakeOperation(operation)? {
            HostValue::Object(root) => Ok(root),
            _ => Err(IDLException::TypeError("attachShadow failed".into())),
        }
    }

    /// Element::OpenShadowRoot (element.cc:7959-7962).
    pub(crate) fn OpenShadowRootOf(&self) -> Option<HostObjectRef> {
        let root = self.document.ShadowRoot(self.index)?;
        (self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kOpen)).then(|| HostObjectRef {
            id: self.document.Node(root).Id(),
        })
    }
}

impl ShadowRootImpl for NodeBinding<'_> {
    // shadow_root.h mode(): a user-agent root reads as closed.
    fn mode(&self) -> IDLResult<ShadowRootMode> {
        Ok(match self.document.ShadowRootMode(self.index) {
            Some(DOMShadowRootMode::kOpen) => ShadowRootMode::Open,
            _ => ShadowRootMode::Closed,
        })
    }

    // shadow_root.h host().
    fn host(&self) -> IDLResult<HostObjectRef> {
        let host = self.ShadowHostIndex()?;
        Ok(HostObjectRef {
            id: self.document.Node(host).Id(),
        })
    }

    // shadow_root.cc ShadowRoot::innerHTML: the root's children's markup.
    fn innerHTML(&self) -> IDLResult<HostValue> {
        Ok(HostValue::String(crate::serialization::InnerHTML(
            self.document,
            self.index,
        )))
    }

    // shadow_root.cc ShadowRoot::setInnerHTML: the fragment parse with the
    // host as context (the DOM owner's kSetInnerHTML on the root).
    fn setInnerHTML(&mut self, value: HostValue) -> IDLResult<()> {
        match crate::operations::SetNodeAttribute(
            self.document,
            self.index,
            self.receiver,
            "innerHTML",
            &[value],
        ) {
            Some(operation) => self.TakeOperation(operation).map(drop),
            None => Err(IDLException::NotImplemented),
        }
    }

    // shadow_root.h delegatesFocus(): the host's root flag.
    fn delegatesFocus(&self) -> IDLResult<bool> {
        Ok(self.document.ShadowRootDelegatesFocus(self.ShadowHostIndex()?))
    }

    // shadow_root.h slotAssignment().
    fn slotAssignment(&self) -> IDLResult<SlotAssignmentMode> {
        Ok(match self.document.ShadowRootSlotAssignment(self.index) {
            Some(DOMSlotAssignmentMode::kManual) => SlotAssignmentMode::Manual,
            _ => SlotAssignmentMode::Named,
        })
    }

    // shadow_root.h serializable() / clonable(): the DOM owner does not
    // retain them yet; attachShadow's defaults (false).
    fn serializable(&self) -> IDLResult<bool> {
        Ok(false)
    }

    fn clonable(&self) -> IDLResult<bool> {
        Ok(false)
    }

    fn referenceTarget(&self) -> IDLResult<Option<DOMString>> {
        let operation = crate::element::ShadowReferenceTarget(
            self.document,
            self.index,
            self.receiver,
            "__shadowReferenceTargetGet",
            &[],
        );
        let value = match operation {
            DOMOperation::Done(result) => FromHostResult(result)?,
            DOMOperation::Mutate { result, .. } => FromHostResult(result)?,
        };
        Ok(match value {
            HostValue::String(text) => Some(DOMString::Text(text)),
            _ => None,
        })
    }

    // DocumentOrShadowRoot::activeElement on a ShadowRoot (tree_scope.cc
    // TreeScope::AdjustedFocusedElement -> AdjustedElement): the
    // Document's focused element (Element::IsFocused, the user-action
    // focused flag) retargeted to this root's tree scope through its shadow
    // hosts; null when the focused element is not in this scope's
    // shadow-including subtree. A ShadowRoot has no body fallback.
    fn activeElement(&self) -> IDLResult<Option<HostObjectRef>> {
        let Some(focused) = self.document.FocusedUserActionElements().next() else {
            return Ok(None);
        };
        let focused = self.document.Node(focused).Id();
        Ok(self
            .document
            .AdjustedFocusedElementForTreeScope(focused, self.index)
            .map(|element| HostObjectRef {
                id: self.document.Node(element).Id(),
            }))
    }

    fn setReferenceTarget(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        let argument = value.map_or(HostValue::Null(Default::default()), |value| {
            HostValue::String(value.ToText())
        });
        let operation = crate::element::ShadowReferenceTarget(
            self.document,
            self.index,
            self.receiver,
            "__shadowReferenceTargetSet",
            &[argument],
        );
        self.TakeOperation(operation).map(drop)
    }
}
