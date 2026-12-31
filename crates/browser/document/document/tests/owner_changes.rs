//! `DocumentEngine` changes the scroll, viewport and animation state it owns
//! synchronously, in place, and reports only the `LifecycleInvalidation` the
//! change made dirty (AGENTS.md 1.6, "Live objects change only through their
//! owner"). The scroll offset itself lives on Layout's resident
//! PaintLayerScrollableArea; the Document records the scroll event and the
//! pending paint-property update.

use document::{DocumentEngine, IDocumentEngine};
use dom::persistent_document::DOMNamespace;
use foundation::LifecycleInvalidation;
use layout::values::{Offset, Size};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;

fn connected_div(engine: &DocumentEngine) -> u64 {
    let mut owner = engine.borrow_mut();
    let tree = owner.GetDocumentMut();
    let div = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    tree.AppendChild(tree.Root(), div);
    tree.Node(div).Id()
}

// Source: ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc):
// an unchanged offset is a no-op.
#[test]
fn set_scroll_offset_applies_in_place_and_invalidates_scroll_offset_only() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 0.0, y: 40.0 };

    let invalidation = engine.SetScrollOffset(
        node_id,
        Offset::default(),
        offset,
        ScrollType::kProgrammatic,
    );
    assert_eq!(invalidation, LifecycleInvalidation::SCROLL_OFFSET);
    assert_eq!(engine.PendingScrollUpdateCount(), 1);
    assert!(engine.HasPendingScrollEvents());

    assert_eq!(
        engine.SetScrollOffset(node_id, offset, offset, ScrollType::kProgrammatic),
        LifecycleInvalidation::NONE
    );
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(pending.updates.len(), 1);
    assert!(!pending.compositor_owned);
}

#[test]
fn compositor_scroll_is_always_queued_as_compositor_owned() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 5.0, y: 0.0 };

    assert_eq!(
        engine.DidCompositorScroll(node_id, Offset::default(), offset),
        LifecycleInvalidation::SCROLL_OFFSET
    );
    // The area already shows the offset; the acknowledgement is still queued.
    assert_eq!(
        engine.DidCompositorScroll(node_id, offset, offset),
        LifecycleInvalidation::SCROLL_OFFSET
    );
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(
        pending.updates,
        [document::PendingScrollUpdate {
            node_id,
            before: Offset::default()
        }]
    );
    assert!(pending.compositor_owned);
}

// Source: LocalFrameView::SetLayoutSizeInternal
// (core/frame/local_frame_view.cc:4075-4085).
#[test]
fn resize_viewport_sets_layout_size_and_invalidates_style_and_layout() {
    let engine = DocumentEngine::default();
    let mut layout_size = Size::default();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    let changed = engine.ResizeViewport(&mut layout_size, size);
    assert_eq!(layout_size, size);
    assert!(engine.borrow().GetStyleImpact().layout);
    assert_eq!(
        changed,
        LifecycleInvalidation {
            style: true,
            layout: true,
            image_sources: true,
            ..LifecycleInvalidation::NONE
        }
    );

    // An unchanged size keeps the style and layout pass but discovers no
    // new image sources.
    assert_eq!(
        engine.ResizeViewport(&mut layout_size, size),
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    );
}

#[test]
fn animation_property_flags_invalidate_style_only_when_changed() {
    let engine = DocumentEngine::default();
    let node_id = connected_div(&engine);
    let flags = || {
        animation_data::DocumentMutation::SetPropertyFlags(vec![
            animation_data::AnimationPropertyFlags {
                node_id,
                transform: true,
                opacity: false,
            },
        ])
    };

    let effects = engine.ApplyAnimationMutation(flags());
    assert_eq!(
        engine
            .borrow()
            .GetDocument()
            .AnimationPropertyFlags(node_id),
        (true, false)
    );
    assert_eq!(effects.invalidation, LifecycleInvalidation::STYLE);

    assert_eq!(
        engine.ApplyAnimationMutation(flags()).invalidation,
        LifecycleInvalidation::NONE
    );
}

// Replace the entire markup engine. Validating just its built-in children
// cannot protect the DOM transaction when this parser is selected.
#[test]
fn markup_replacement_rejects_foreign_fragments_and_missing_documents() {
    use document::{DocumentComponents, DocumentMutationEngine, IMarkupParserEngine};
    use dom::{
        dom_mutation::{DOMMutation, DOMMutationError, DOMMutationType},
        error::DOMExceptionKind,
        Document, Node, DOM,
    };
    use std::{cell::RefCell, rc::Rc};

    struct WrongResult(Node);
    impl IMarkupParserEngine for WrongResult {
        fn Parse(
            &self,
            doc: &mut Document,
            request: &DOMMutation,
        ) -> Result<Node, DOMMutationError> {
            if request.mutation_type == DOMMutationType::kParseFromString {
                return Ok(doc.RootHandle());
            }
            Ok(self.0)
        }
    }

    let mut local = DOM::new();
    let mut other = DOM::new();
    let doc = local.GetDocumentMut();
    let fragment = doc.CreateDocumentFragment();
    let unrelated = doc.AppendText(fragment, "unrelated");
    let foreign = other.GetDocumentMut().CreateDocumentFragment();
    let supplied = other.GetDocument().NodeHandle(foreign);
    assert_eq!(doc.Node(fragment).Id(), supplied.Id());
    let parent = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    let target = doc.CreateElementDefault(DOMNamespace::kHTML, "p".into());
    doc.AppendChild(doc.Root(), parent);
    doc.AppendChild(parent, target);
    let old = doc.AppendText(target, "old");
    let target_id = doc.Node(target).Id();
    let engine = DocumentEngine::new(
        Rc::new(RefCell::new(local)),
        DocumentComponents {
            mutations: Rc::new(DocumentMutationEngine::new(Box::new(WrongResult(supplied)))),
            ..Default::default()
        },
    );

    for mutation_type in [
        DOMMutationType::kSetInnerHTML,
        DOMMutationType::kSetOuterHTML,
        DOMMutationType::kInsertAdjacentHTML,
    ] {
        let request = DOMMutation {
            mutation_type,
            target_node_id: target_id,
            source_node_id: target_id,
            value: "new".into(),
            ..Default::default()
        };
        let error = engine.ApplyDOMMutation(&request).unwrap_err();
        assert_eq!(error.kind, DOMExceptionKind::LogicError);
        let owner = engine.borrow();
        let doc = owner.GetDocument();
        assert_eq!(doc.Node(parent).Children(), [target]);
        assert_eq!(doc.Node(target).Children(), [old]);
        assert_eq!(doc.Node(fragment).Children(), [unrelated]);
    }

    let request = DOMMutation::ParseFromString(
        engine.borrow().GetDocument(),
        "text/html",
        "<p>new</p>".into(),
        None,
    );
    let error = engine.ApplyDOMMutation(&request).unwrap_err();
    assert_eq!(error.kind, DOMExceptionKind::LogicError);
    assert_eq!(
        engine.borrow().GetDocument().NextNodeId(),
        request.child_node_id
    );
}
