//! Declarative shadow DOM on the DOM owner: the Document's declarative
//! shadow root allow state (Document::GetDeclarativeShadowRootAllowState /
//! setAllowDeclarativeShadowRoots), Element::CanAttachShadowRoot,
//! ErrorMessageForAttachShadow, AttachDeclarativeShadowRoot and
//! AttachShadowRootInternal's existing-declarative-root branch, the
//! ShadowRoot "is declarative", serializable and clonable flags, and
//! HTMLTemplateElement's override insertion target.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! (core/dom/document.cc:7953-7960, core/dom/element.cc:7652-7935,
//! core/html/html_template_element.cc:63-115).
#![allow(non_snake_case)]
use super::{DOMNamespace, DOMNodeType, DOMShadowRootMode, DOMSlotAssignmentMode, PersistentDocument};

/// Document::DeclarativeShadowRootAllowState (document.h): kNotSet until a
/// parse entry chooses. The document parser includes declarative shadow
/// roots unless kDeny (html_document_parser.cc:359-362); the fragment parser
/// only when kAllow (html_document_parser.cc:380-384).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeclarativeShadowRootAllowState {
    #[default]
    kNotSet,
    kAllow,
    kDeny,
}

/// element.cc IsValidShadowHostName (the attach-a-shadow-root list).
fn IsValidShadowHostName(local_name: &str) -> bool {
    matches!(
        local_name,
        "article"
            | "aside"
            | "blockquote"
            | "body"
            | "div"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "main"
            | "nav"
            | "p"
            | "section"
            | "span"
    )
}

impl PersistentDocument {
    // cpp: document.cc:7953-7955 Document::GetDeclarativeShadowRootAllowState.
    pub fn GetDeclarativeShadowRootAllowState(
        &self,
        document: crate::Node,
    ) -> DeclarativeShadowRootAllowState {
        if document.arena_id != self.arena_id {
            return DeclarativeShadowRootAllowState::kNotSet;
        }
        self.declarative_shadow_root_allow_states
            .get(&document.node_id)
            .copied()
            .unwrap_or_default()
    }

    // cpp: document.cc:7957-7960 Document::setAllowDeclarativeShadowRoots.
    pub fn setAllowDeclarativeShadowRoots(&mut self, document: crate::Node, val: bool) {
        if document.arena_id != self.arena_id {
            return;
        }
        self.declarative_shadow_root_allow_states.insert(
            document.node_id,
            if val {
                DeclarativeShadowRootAllowState::kAllow
            } else {
                DeclarativeShadowRootAllowState::kDeny
            },
        );
    }

    // cpp: element.cc:7652-7665 Element::CanAttachShadowRoot (with the
    // ShadowRootNamespaceCheck). A parser-created element with a valid custom
    // element name is IsCustomElement() (state kUndefined).
    pub fn CanAttachShadowRoot(&self, host: usize) -> bool {
        let node = &self.arena[host];
        if node.Type() != DOMNodeType::kElement || node.Namespace() != DOMNamespace::kHTML {
            return false;
        }
        let local_name = node.Name();
        crate::custom_elements::IsValidCustomElementName(local_name)
            || IsValidShadowHostName(local_name)
    }

    /// Element::ErrorMessageForAttachShadow (element.cc:7667-7730): the mode
    /// on success, else the NotSupportedError message. The custom element
    /// definition's disableShadow (step 3) is checked by the script-side
    /// registry owner, which this DOM owner does not hold.
    pub fn ErrorMessageForAttachShadow(
        &self,
        host: usize,
        mode: &str,
        for_declarative: bool,
    ) -> Result<DOMShadowRootMode, &'static str> {
        if !self.CanAttachShadowRoot(host) {
            return Err("This element does not support attachShadow");
        }
        let mode_out = if mode.eq_ignore_ascii_case("open") {
            DOMShadowRootMode::kOpen
        } else if mode.eq_ignore_ascii_case("closed") {
            DOMShadowRootMode::kClosed
        } else {
            debug_assert!(for_declarative);
            return Err("Invalid declarative shadowrootmode attribute value. Valid values \
                        are \"open\" and \"closed\".");
        };
        let Some(root) = self.ShadowRoot(host) else {
            return Ok(mode_out);
        };
        if for_declarative {
            return Err("A second declarative shadow root cannot be created on a host.");
        }
        if !self.IsDeclarativeShadowRoot(root) {
            return Err(
                "Shadow root cannot be created on a host which already hosts a shadow tree.",
            );
        }
        Ok(mode_out)
    }

    /// Element::AttachShadowRootInternal (element.cc:7890-7935): a host
    /// whose existing root is declarative keeps that root, emptied of its
    /// children (the "NEW" step); otherwise a new root is attached with the
    /// given flags. Returns the root.
    #[allow(clippy::too_many_arguments)]
    pub fn AttachShadowRootInternal(
        &mut self,
        host: usize,
        mode: DOMShadowRootMode,
        delegates_focus: bool,
        slot_assignment: DOMSlotAssignmentMode,
        serializable: bool,
        clonable: bool,
        reference_target: Option<String>,
    ) -> usize {
        if let Some(root) = self.ShadowRoot(host) {
            debug_assert!(self.IsDeclarativeShadowRoot(root));
            // ShadowRoot::RemoveChildren.
            while let Some(&child) = self.arena[root].children.first() {
                self.Remove(child);
            }
            return root;
        }
        let root = self.AttachShadowRootWithSlotAssignment(host, mode, slot_assignment);
        self.SetShadowRootDelegatesFocus(root, delegates_focus);
        self.SetIsDeclarativeShadowRoot(root, false);
        if serializable {
            self.serializable_shadow_roots.insert(root);
        }
        if clonable {
            self.clonable_shadow_roots.insert(root);
        }
        if reference_target.is_some() {
            self.SetShadowReferenceTarget(root, reference_target);
        }
        root
    }

    /// Element::AttachDeclarativeShadowRoot (element.cc:7824-7878) for the
    /// HTML parser's `<template shadowrootmode>` (html_construction_site.cc:
    /// 1104-1152): false when the host cannot have this shadow root (the
    /// parser then attaches an ordinary template). The custom element
    /// registry assignment (`shadowrootcustomelementregistry`) belongs to the
    /// script-side registry owner.
    #[allow(clippy::too_many_arguments)]
    pub fn AttachDeclarativeShadowRoot(
        &mut self,
        host: usize,
        mode_string: &str,
        delegates_focus: bool,
        slot_assignment: DOMSlotAssignmentMode,
        serializable: bool,
        clonable: bool,
        reference_target: Option<String>,
    ) -> Option<usize> {
        // 12. Attach a shadow root; an exception is caught and ignored (the
        // console error message is Chromium's diagnostic only).
        let mode = self
            .ErrorMessageForAttachShadow(host, mode_string, /*for_declarative*/ true)
            .ok()?;
        let root = self.AttachShadowRootInternal(
            host,
            mode,
            delegates_focus,
            slot_assignment,
            serializable,
            clonable,
            reference_target,
        );
        // 10.8.5. Set the root's "is declarative shadow root" to true.
        self.SetIsDeclarativeShadowRoot(root, true);
        Some(root)
    }

    // cpp: shadow_root.h IsDeclarativeShadowRoot / SetIsDeclarativeShadowRoot.
    pub fn IsDeclarativeShadowRoot(&self, root: usize) -> bool {
        self.declarative_shadow_roots.contains(&root)
    }
    pub fn SetIsDeclarativeShadowRoot(&mut self, root: usize, flag: bool) {
        debug_assert!(self.ShadowHost(root).is_some());
        if flag {
            self.declarative_shadow_roots.insert(root);
        } else {
            self.declarative_shadow_roots.remove(&root);
        }
    }

    // cpp: shadow_root.h serializable() / clonable().
    pub fn ShadowRootSerializable(&self, root: usize) -> bool {
        self.serializable_shadow_roots.contains(&root)
    }
    pub fn ShadowRootClonable(&self, root: usize) -> bool {
        self.clonable_shadow_roots.contains(&root)
    }

    /// HTMLTemplateElement::SetOverrideInsertionTarget
    /// (html_template_element.h): a declarative shadow root template's
    /// contents are parsed into its host's shadow root.
    pub fn SetOverrideInsertionTarget(&mut self, template_element: usize, target: usize) {
        debug_assert!(self.arena[template_element].IsElement("template", DOMNamespace::kHTML));
        self.template_override_insertion_targets
            .insert(template_element, target);
    }

    /// HTMLTemplateElement::InsertionTarget (html_template_element.cc:
    /// 90-93): the override target, else the template contents.
    pub fn TemplateInsertionTarget(&self, template_element: usize) -> Option<usize> {
        self.template_override_insertion_targets
            .get(&template_element)
            .copied()
            .or_else(|| self.TemplateContents(template_element))
    }
}
