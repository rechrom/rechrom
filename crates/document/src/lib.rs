#![allow(non_snake_case)]

//! Resident DOM/CSSOM ownership and typed document mutations.
//!
//! `DocumentEngine` owns the mutable document arena. It does not resolve
//! style, run layout, fetch resources, execute scripts or schedule frames.

use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use html::markup_fragment::ParseInnerHTMLFragment;
use layout::input::Offset;
use std::{
    cell::{Ref, RefCell, RefMut},
    rc::Rc,
};

// The typed DOM-mutation entry and its effect values live in DOM
// (`dom::document_mutation`) so script bindings reach them without this
// assembly-tier owner; re-exported for the Page callers that name them here.
pub use dom::document_mutation::{
    ConnectedSubtreeRequest, DocumentEffects, ResourceRequest, ScrollEffect,
};
use foundation::LifecycleInvalidation;

/// Owns one resident DOM/CSSOM arena. Clone only the explicit `Handle` when an
/// existing parser or Web API requires a shared arena reference.
pub struct DocumentEngine {
    dom: Rc<RefCell<DOM>>,
}

impl Default for DocumentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentEngine {
    pub fn new() -> Self {
        Self::FromDOM(DOM::new())
    }
    /// Adopt an initially parsed native arena without cloning its nodes.
    pub fn FromDOM(document: DOM) -> Self {
        Self {
            dom: Rc::new(RefCell::new(document)),
        }
    }
    /// Own the arena the Loader created at commit (document_loader.cc
    /// InstallNewDocument): the same shared owner, never a copy.
    pub fn FromHandle(dom: Rc<RefCell<DOM>>) -> Self {
        Self { dom }
    }

    pub fn Handle(&self) -> Rc<RefCell<DOM>> {
        self.dom.clone()
    }

    pub fn borrow(&self) -> Ref<'_, DOM> {
        self.dom.borrow()
    }

    pub fn borrow_mut(&self) -> RefMut<'_, DOM> {
        self.dom.borrow_mut()
    }

    /// The document-side half of the initial rendering barrier. Navigation
    /// and frame policy stay with Page/LoaderEngine; DOM tree inspection stays
    /// with the document owner.
    pub fn HasRenderableRoot(&self) -> bool {
        fn Contains(document: &Document, index: usize) -> bool {
            document.Node(index).IsHTMLElement("body")
                || document.Node(index).IsHTMLElement("frameset")
                || document
                    .Node(index)
                    .Children()
                    .iter()
                    .any(|&child| Contains(document, child))
        }
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        Contains(document, document.Root())
    }

    pub fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects {
        Self::AppendStyleSheetTo(self.dom.borrow_mut().GetDocumentMut(), sheet)
    }

    pub fn ApplyAnimationMutation(&self, mutation: animation::DocumentMutation) -> DocumentEffects {
        match mutation {
            animation::DocumentMutation::ApplyStyleBatch(samples) => {
                let mut dom = self.dom.borrow_mut();
                for sample in samples {
                    if dom.GetDocument().FindNodeById(sample.node_id).is_none() {
                        dom::error::invalid_argument("Animation target missing");
                    }
                    match sample.cascade_origin {
                        animation::AnimationCascadeOrigin::Animation => dom.SetAnimationStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                        animation::AnimationCascadeOrigin::Transition => dom.SetTransitionStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                    }
                }
                // Element::SetNeedsAnimationStyleRecalc: an element style
                // change that connects no style sheet owner and changes no
                // image request.
                let invalidation = LifecycleInvalidation::STYLE;
                dom::document_mutation::ScheduleDocumentLifecycle(dom.GetDocument(), invalidation);
                DocumentEffects {
                    invalidation,
                    resource: Vec::new(),
                }
            }
            animation::DocumentMutation::SetPropertyFlags(flags) => {
                let mut dom = self.dom.borrow_mut();
                let changed = dom.GetDocumentMut().SetAnimationPropertyFlags(
                    flags
                        .into_iter()
                        .map(|flags| (flags.node_id, flags.transform, flags.opacity)),
                );
                let invalidation = if changed {
                    LifecycleInvalidation::STYLE
                } else {
                    LifecycleInvalidation::NONE
                };
                dom::document_mutation::ScheduleDocumentLifecycle(dom.GetDocument(), invalidation);
                DocumentEffects {
                    invalidation,
                    ..Default::default()
                }
            }
        }
    }

    /// Update the DOM-visible scroll state and return the semantic event
    /// target. Lifecycle admission and compositor synchronization remain with
    /// the Page which connects Document, Paint and Compositor.
    pub fn ApplyScrollOffset(&self, target_node_id: u64, offset: Offset) -> Option<ScrollEffect> {
        dom::document_mutation::ApplyScrollOffset(&self.dom, target_node_id, offset)
    }

    /// The streaming parser temporarily owns the same arena while the DOM
    /// facade holds an empty swap slot. Route that borrowed-arena case through
    /// the same document boundary without re-borrowing the facade.
    pub fn AppendStyleSheetTo(document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects {
        dom::document_mutation::AppendStyleSheetTo(document, sheet)
    }

    pub fn ApplyDOMMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<DocumentEffects, DOMMutationError> {
        self.ApplyDOMMutationInTurn(mutation, None)
    }

    /// `ApplyDOMMutation` for a caller that lends its script turn to the
    /// mutation: a removal's synchronous focus step (blur, focusout) runs
    /// with that turn's listeners (`dom::node_removal_observer::MutationFocusTurn`).
    pub fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        dom::document_mutation::ApplyDOMMutationInTurn(
            &self.dom,
            mutation,
            ParseInnerHTMLFragment,
            turn,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::{
        dom_mutation::DOMMutationType,
        persistent_document::{DOMAttribute, DOMNamespace},
    };

    fn connected_image(engine: &DocumentEngine) -> u64 {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let image = tree.CreateElementDefault(DOMNamespace::kHTML, "img".into());
        tree.SetAttribute(
            image,
            DOMAttribute {
                local_name: "src".into(),
                value: "before.png".into(),
                ..Default::default()
            },
        );
        tree.AppendChild(tree.Root(), image);
        tree.Node(image).Id()
    }

    #[test]
    fn attribute_mutation_schedules_style_and_resource_without_eager_layout() {
        let engine = DocumentEngine::new();
        let image_id = connected_image(&engine);
        let effects = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: image_id,
                name: "src".into(),
                value: "after.png".into(),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(effects.invalidation.style, true);
        assert!(!effects.invalidation.layout);
        assert_eq!(
            effects.resource,
            vec![
                ResourceRequest::ResetImage { node_id: image_id },
                ResourceRequest::DiscoverConnectedSubtree(ConnectedSubtreeRequest {
                    root_node_id: image_id,
                    prepare_scripts: true,
                    image_request: true,
                }),
            ]
        );
    }

    #[test]
    fn tree_mutation_invalidates_geometry_and_routes_subtree_discovery() {
        let engine = DocumentEngine::new();
        let (root_id, child_id) = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let child = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            (tree.Node(tree.Root()).Id(), tree.Node(child).Id())
        };
        let effects = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: root_id,
                child_node_id: child_id,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(effects.invalidation.style, true);
        assert_eq!(effects.invalidation.layout, true);
        assert_eq!(
            effects.resource,
            vec![ResourceRequest::DiscoverConnectedSubtree(
                ConnectedSubtreeRequest {
                    root_node_id: child_id,
                    prepare_scripts: true,
                    image_request: true,
                }
            )]
        );
        let detached_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let detached = tree.CreateElementDefault(DOMNamespace::kHTML, "section".into());
            tree.Node(detached).Id()
        };
        let moved = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: detached_id,
                child_node_id: child_id,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(moved.invalidation.layout, true);
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        let detached = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: child_id,
                value: "detached text".into(),
                ..Default::default()
            })
            .unwrap();
        assert!(!detached.invalidation.style);
        assert!(!detached.invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        let attached = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: root_id,
                child_node_id: detached_id,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(attached.invalidation.style, true);
        assert_eq!(attached.invalidation.layout, true);
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
        // A style element has no layout subtree. Its CSS invalidation still
        // reaches StyleEngine; Document must preserve query geometry meanwhile.
        let (sheet_id, option_id) = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let sheet = tree.CreateElementDefault(DOMNamespace::kHTML, "style".into());
            let select = tree.CreateElementDefault(DOMNamespace::kHTML, "select".into());
            let option = tree.CreateElementDefault(DOMNamespace::kHTML, "option".into());
            let root = tree.Root();
            tree.AppendChild(root, sheet);
            tree.AppendChild(root, select);
            tree.AppendChild(select, option);
            tree.SetResolvedStyle(
                select,
                dom::persistent_document::ResolvedNodeStyle::default(),
            );
            tree.StyleStateMut().all_dirty = false;
            (tree.Node(sheet).Id(), tree.Node(option).Id())
        };
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        let stylesheet = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: sheet_id,
                value: "div{color:red}".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(stylesheet.invalidation.style, true);
        assert!(!stylesheet.invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        // Option text also feeds a rendered select even without option style.
        let option = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: option_id,
                value: "new menu label".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(option.invalidation.layout, true);
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
        let textarea_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let textarea = tree.CreateElementDefault(DOMNamespace::kHTML, "textarea".into());
            let root = tree.Root();
            tree.AppendChild(root, textarea);
            tree.StyleStateMut().all_dirty = true;
            tree.Node(textarea).Id()
        };
        let value = DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: textarea_id,
            value: "same value".into(),
            ..Default::default()
        };
        assert_eq!(
            engine.ApplyDOMMutation(&value).unwrap().invalidation.layout,
            true
        );
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        assert!(!engine.ApplyDOMMutation(&value).unwrap().invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        let changed = DOMMutation {
            value: "different value".into(),
            ..value
        };
        assert_eq!(
            engine.ApplyDOMMutation(&changed).unwrap().invalidation.layout,
            true
        );
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
    }

    #[test]
    fn scroll_mutation_updates_document_state_and_suppresses_noop() {
        let engine = DocumentEngine::new();
        let node_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let node = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            tree.AppendChild(tree.Root(), node);
            tree.Node(node).Id()
        };
        let offset = Offset { x: 3.0, y: 14.0 };
        let effect = engine.ApplyScrollOffset(node_id, offset).unwrap();

        assert_eq!(effect.target_node_id, node_id);
        assert_eq!(effect.event_target_node_id, node_id);
        assert_eq!(effect.before, Offset::default());
        assert_eq!(effect.offset, offset);
        let owner = engine.borrow();
        let tree = owner.GetDocument();
        assert_eq!(
            tree.ScrollOffsetFor(tree.FindNodeById(node_id).unwrap()),
            offset
        );
        drop(owner);
        assert!(engine.ApplyScrollOffset(node_id, offset).is_none());
    }
}
