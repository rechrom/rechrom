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
