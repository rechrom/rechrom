//! `DocumentEngine` changes the scroll, viewport and animation state it owns
//! synchronously, in place, and reports only the `LifecycleInvalidation` the
//! change made dirty (AGENTS.md 1.6, "Live objects change only through their
//! owner").

use document::DocumentEngine;
use dom::persistent_document::DOMNamespace;
use foundation::LifecycleInvalidation;
use layout::values::{ConstraintSpace, Offset, Size};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;

fn connected_div(engine: &DocumentEngine) -> u64 {
    let mut owner = engine.borrow_mut();
    let tree = owner.GetDocumentMut();
    let div = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
    tree.AppendChild(tree.Root(), div);
    tree.Node(div).Id()
}

fn scroll_offset(engine: &DocumentEngine, node_id: u64) -> Offset {
    let owner = engine.borrow();
    let tree = owner.GetDocument();
    tree.ScrollOffsetFor(tree.FindNodeById(node_id).unwrap())
}

// Source: ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc):
// an unchanged offset is a no-op.
#[test]
fn set_scroll_offset_applies_in_place_and_invalidates_scroll_offset_only() {
    let engine = DocumentEngine::new();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 0.0, y: 40.0 };

    let invalidation = engine.SetScrollOffset(node_id, offset, ScrollType::kProgrammatic);
    assert_eq!(scroll_offset(&engine, node_id), offset);
    assert_eq!(invalidation, LifecycleInvalidation::SCROLL_OFFSET);
    assert_eq!(engine.PendingScrollUpdateCount(), 1);
    assert!(engine.HasPendingScrollEvents());

    assert_eq!(
        engine.SetScrollOffset(node_id, offset, ScrollType::kProgrammatic),
        LifecycleInvalidation::NONE
    );
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(pending.updates.len(), 1);
    assert!(!pending.compositor_owned);
}

#[test]
fn compositor_scroll_is_always_queued_as_compositor_owned() {
    let engine = DocumentEngine::new();
    let node_id = connected_div(&engine);
    let offset = Offset { x: 5.0, y: 0.0 };

    assert_eq!(
        engine.DidCompositorScroll(node_id, offset),
        LifecycleInvalidation::SCROLL_OFFSET
    );
    assert_eq!(scroll_offset(&engine, node_id), offset);
    // The DOM already shows the offset; the acknowledgement is still queued.
    assert_eq!(
        engine.DidCompositorScroll(node_id, offset),
        LifecycleInvalidation::SCROLL_OFFSET
    );
    let pending = engine.TakePendingScrollUpdates();
    assert_eq!(pending.updates.len(), 1);
    assert!(pending.compositor_owned);
}

// Source: LocalFrameView::SetLayoutSizeInternal
// (core/frame/local_frame_view.cc:4075-4085).
#[test]
fn resize_viewport_sets_layout_size_and_invalidates_style_and_layout() {
    let engine = DocumentEngine::new();
    let mut constraints = ConstraintSpace::default();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    let changed = engine.ResizeViewport(&mut constraints, size);
    assert_eq!(constraints.available_size, size);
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
        engine.ResizeViewport(&mut constraints, size),
        LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT
    );
}

#[test]
fn animation_property_flags_invalidate_style_only_when_changed() {
    let engine = DocumentEngine::new();
    let node_id = connected_div(&engine);
    let flags = || {
        animation::DocumentMutation::SetPropertyFlags(vec![animation::AnimationPropertyFlags {
            node_id,
            transform: true,
            opacity: false,
        }])
    };

    let effects = engine.ApplyAnimationMutation(flags());
    assert_eq!(
        engine.borrow().GetDocument().AnimationPropertyFlags(node_id),
        (true, false)
    );
    assert_eq!(effects.invalidation, LifecycleInvalidation::STYLE);

    assert_eq!(
        engine.ApplyAnimationMutation(flags()).invalidation,
        LifecycleInvalidation::NONE
    );
}
