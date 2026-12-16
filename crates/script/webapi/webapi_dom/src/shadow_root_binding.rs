//! ShadowRoot (idl/shadow_root.idl, shadow_root_init.idl) and
//! Element.attachShadow / shadowRoot (element.idl) over the DOM owner's
//! shadow roots (`PersistentDocument::AttachShadowRootWithSlotAssignment`,
//! `ShadowRoot`, `ShadowHost`, `ShadowRootMode`): Blink core/dom
//! shadow_root.cc and element.cc:7652-7850,7959-7962 at 6c1d401fcca5.
//! A ShadowRoot receiver is a node, so the binding is `NodeBinding`.

use dom::persistent_document::{DOMShadowRootMode, DOMSlotAssignmentMode};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, FromHostResult, IDLException, IDLResult};

use crate::idl::*;
use crate::node_binding::NodeBinding;
use crate::operations::DOMOperation;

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

    /// Element::attachShadow (element.cc:7732-7820): the DOM owner's
    /// kAttachShadowRoot mutation allocates the root, or empties and reuses
    /// a declarative one (AttachShadowRootInternal).
    pub(crate) fn AttachShadow(&mut self, init: ShadowRootInit) -> IDLResult<HostObjectRef> {
        let mode = match init.mode {
            ShadowRootMode::Open => "open",
            ShadowRootMode::Closed => "closed",
        };
        // cpp: element.cc:7774-7780 ErrorMessageForAttachShadow
        // (for_declarative unset), over the DOM owner's
        // Element::CanAttachShadowRoot and declarative-root flag.
        let requested = self
            .document
            .ErrorMessageForAttachShadow(self.index, mode, /*for_declarative*/ false)
            .map_err(|message| IDLException::DOM("NotSupportedError", message))?;
        // cpp: element.cc:7792-7804: an existing declarative root must have
        // the requested mode.
        if let Some(existing) = self.document.ShadowRoot(self.index) {
            if self.document.ShadowRootMode(existing) != Some(requested) {
                return Err(IDLException::DOM(
                    "NotSupportedError",
                    "The requested mode does not match the existing declarative shadow root's mode",
                ));
            }
        }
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

    // shadow_root.h serializable() / clonable(): the DOM owner's flags (set
    // by a declarative root's shadowrootserializable / shadowrootclonable;
    // attachShadow does not carry its init values yet, so they stay false).
    fn serializable(&self) -> IDLResult<bool> {
        Ok(self.document.ShadowRootSerializable(self.index))
    }

    fn clonable(&self) -> IDLResult<bool> {
        Ok(self.document.ShadowRootClonable(self.index))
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
