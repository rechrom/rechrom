//! Adoption of a node of another Document arena (a same-origin frame's
//! Document): TreeScopeAdopter::Execute (Chromium core/dom/
//! tree_scope_adopter.cc:44-51 at 6c1d401f) when the old and the new
//! Document are different arenas.
//!
//! Blink has one heap: the adopted Node object itself changes its tree scope
//! and Document (MoveTreeToNewScope, tree_scope_adopter.cc:53-163;
//! MoveNodeToNewDocument, :296-354), keeping everything the Node owns.
//! Rechrom's Documents are separate arenas whose node ids count
//! independently, so the node and its subtree are rebuilt in this arena from
//! the original read in place (the same Node::Clone reader `importNode`
//! uses, `NodeCloneOriginal`), with the state an adoption keeps but a clone
//! does not: the author shadow roots and their flags (MoveShadowTreeToNewDocument,
//! :165-209), the live control state and the custom element state. The
//! original stays, parentless, in its own arena; its Document already ran
//! the removal steps (document.cc:1819-1834, container_node.cc:168-184).
//! `AdoptedNodeIds` pairs every moved node with its new id, so the bindings
//! rebind the moved nodes' wrappers and listeners (Node::
//! MoveEventListenersToNewDocument, :327-329) to the new ids.
#![allow(non_snake_case)]
use super::{DOMNodeType, DOMShadowRootMode, DOMSlotAssignmentMode, PersistentDocument};
use crate::custom_elements::CustomElementState;

impl PersistentDocument {
    /// TreeScopeAdopter::Execute of `source` (a parentless node of
    /// `source_document`, another arena) into the Document node `document`
    /// of this arena. Returns the adopted subtree's root, allocated as this
    /// Document's next node id.
    pub fn AdoptNodeFromDocument(
        &mut self,
        source_document: &Self,
        source: usize,
        document: usize,
    ) -> usize {
        if self.arena[document].node_type != DOMNodeType::kDocument
            || source_document.arena_id == self.arena_id
            || source_document.arena[source].node_type == DOMNodeType::kDocument
            || source_document.ShadowHost(source).is_some()
            || source_document.arena[source].Parent().is_some()
        {
            crate::error::invalid_argument("invalid cross-document adoption");
        }
        let owner = crate::Node {
            arena_id: self.arena_id,
            node_id: self.arena[document].id,
        };
        // The node and its descendants, payload and attributes (with the
        // AttributeChanged hooks the new Document's ParseAttribute runs for
        // its event handler attributes and image loaders: Node::
        // DidMoveToNewDocument -> HTMLImageElement / ImageLoader::
        // ElementDidMoveToNewDocument).
        let original = source_document.NodeCloneOriginal(source);
        let adopted = self.CloneFromOriginal(Some(source_document), original, true, Some(owner));
        self.AdoptSubtreeStateFrom(source_document, source, adopted, owner);
        adopted
    }

    /// The moved nodes of an adoption, `(id in the source arena, id here)`,
    /// in tree order: the inclusive descendants, the template contents and
    /// the author shadow trees (tree_scope_adopter.cc:78-162 visits the
    /// same nodes). `adopted` is the root `AdoptNodeFromDocument` returned
    /// for `source`.
    pub fn AdoptedNodeIds(
        &self,
        source_document: &Self,
        source: usize,
        adopted: usize,
    ) -> Vec<(u64, u64)> {
        let mut ids = Vec::new();
        let mut pending = vec![(source, adopted)];
        while let Some((from, to)) = pending.pop() {
            ids.push((source_document.arena[from].id, self.arena[to].id));
            for (from, to) in self.AdoptedChildPairs(source_document, from, to).into_iter().rev() {
                pending.push((from, to));
            }
        }
        ids
    }

    /// The pairs one level below an adopted node: its author shadow root,
    /// its template contents and its children, each with its counterpart.
    /// A level whose shape differs (never for a completed adoption) pairs
    /// nothing below it.
    fn AdoptedChildPairs(
        &self,
        source_document: &Self,
        from: usize,
        to: usize,
    ) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        if let (Some(from_root), Some(to_root)) =
            (source_document.AuthorShadowRoot(from), self.AuthorShadowRoot(to))
        {
            pairs.push((from_root, to_root));
        }
        if source_document.arena[from].node_type == DOMNodeType::kElement {
            if let (Some(from_contents), Some(to_contents)) =
                (source_document.TemplateContents(from), self.TemplateContents(to))
            {
                pairs.push((from_contents, to_contents));
            }
        }
        let (from_children, to_children) = (
            source_document.arena[from].Children(),
            self.arena[to].Children(),
        );
        if from_children.len() == to_children.len() {
            pairs.extend(from_children.iter().copied().zip(to_children.iter().copied()));
        }
        pairs
    }

    /// An element's attached shadow root other than a user-agent root (the
    /// UA roots of form controls and details are rebuilt by the clone).
    fn AuthorShadowRoot(&self, host: usize) -> Option<usize> {
        let root = self.ShadowRoot(host)?;
        (self.ShadowRootMode(root) != Some(DOMShadowRootMode::kUserAgent)).then_some(root)
    }

    /// What MoveTreeToNewScope keeps of each moved node beyond its clone:
    /// the author shadow tree (MoveShadowTreeToNewDocument,
    /// tree_scope_adopter.cc:155-161,165-209), the node's live state, then
    /// the same for its template contents, shadow tree and children.
    fn AdoptSubtreeStateFrom(
        &mut self,
        source_document: &Self,
        from: usize,
        to: usize,
        owner: crate::Node,
    ) {
        self.AdoptNodeStateFrom(source_document, from, to);
        if let Some(from_root) = source_document.AuthorShadowRoot(from) {
            if self.arena[to].node_type == DOMNodeType::kElement && self.ShadowRoot(to).is_none() {
                let mode = source_document
                    .ShadowRootMode(from_root)
                    .expect("an attached shadow root has a mode");
                let slot_assignment = source_document
                    .ShadowRootSlotAssignment(from_root)
                    .unwrap_or(DOMSlotAssignmentMode::kNamed);
                let to_root = self.AttachShadowRootWithSlotAssignment(to, mode, slot_assignment);
                // ShadowRoot's own flags travel with it (shadow_root.h
                // delegates_focus_, serializable_, clonable_,
                // is_declarative_shadow_root_, reference_target_).
                if source_document
                    .shadow_roots_delegating_focus
                    .contains(&from_root)
                {
                    self.shadow_roots_delegating_focus.insert(to_root);
                }
                if source_document.serializable_shadow_roots.contains(&from_root) {
                    self.serializable_shadow_roots.insert(to_root);
                }
                if source_document.clonable_shadow_roots.contains(&from_root) {
                    self.clonable_shadow_roots.insert(to_root);
                }
                if source_document.declarative_shadow_roots.contains(&from_root) {
                    self.declarative_shadow_roots.insert(to_root);
                }
                if let Some(target) = source_document.shadow_reference_targets.get(&from_root) {
                    self.shadow_reference_targets.insert(to_root, target.clone());
                }
                for child in source_document.arena[from_root].Children().to_vec() {
                    let moved = self.CloneChildFrom(Some(source_document), child, Some(owner));
                    self.AppendChild(to_root, moved);
                }
            }
        }
        for (from, to) in self.AdoptedChildPairs(source_document, from, to) {
            self.AdoptSubtreeStateFrom(source_document, from, to, owner);
        }
    }

    /// The live state Node::Clone does not copy but the adopted Node keeps
    /// (it is the same object in Blink): HTMLInputElement::is_indeterminate_,
    /// HTMLOptionElement::is_selected_ / is_dirty_, HTMLFormControlElement::
    /// autofill_state_, TextControlElement::value_before_first_user_edit_,
    /// last_change_was_user_edit_ and its cached selection, and the custom
    /// element state.
    fn AdoptNodeStateFrom(&mut self, source_document: &Self, from: usize, to: usize) {
        let (from_id, to_id) = (source_document.arena[from].id, self.arena[to].id);
        if let Some(&indeterminate) = source_document.control_indeterminate_state.get(&from_id) {
            self.control_indeterminate_state.insert(to_id, indeterminate);
        }
        if let Some(&selected) = source_document.option_selected_state.get(&from_id) {
            self.option_selected_state.insert(to_id, selected);
        }
        if source_document.option_dirty_state.contains(&from_id) {
            self.option_dirty_state.insert(to_id);
        }
        if let Some(&state) = source_document.control_autofill_state.get(&from_id) {
            self.control_autofill_state.insert(to_id, state);
        }
        if let Some(value) = source_document.value_before_first_user_edit.get(&from_id) {
            self.value_before_first_user_edit.insert(to_id, value.clone());
        }
        if source_document
            .text_control_last_change_was_user_edit
            .contains(&from_id)
        {
            self.text_control_last_change_was_user_edit.insert(to_id);
        }
        if let Some(&selection) = source_document.text_control_selections.borrow().get(&from_id) {
            self.text_control_selections
                .borrow_mut()
                .insert(to_id, selection);
        }
        if source_document.arena[from].node_type == DOMNodeType::kElement {
            let state = source_document.CustomElementState(from);
            self.AdoptCustomElementState(to, state);
        }
    }

    /// The adopted element's custom element state (Node::
    /// GetCustomElementState travels with the Node). Definitions belong to
    /// their Window's registry and its realm's constructors, so a defined
    /// (custom, pre-custom or failed) element keeps no definition here: it
    /// is recorded as failed, which neither upgrades again nor runs this
    /// registry's callbacks for it.
    fn AdoptCustomElementState(&mut self, element: usize, state: CustomElementState) {
        match state {
            CustomElementState::Uncustomized | CustomElementState::Undefined => {}
            CustomElementState::Precustomized
            | CustomElementState::Custom
            | CustomElementState::Failed => self.MarkAdoptedCustomElementFailed(element),
        }
    }
}
