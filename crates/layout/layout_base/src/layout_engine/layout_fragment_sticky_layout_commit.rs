// Post-layout sticky constraint update publishes fragment-local paint
// geometry, so both its trace and sampling frame belong to layout_fragment.

use super::*;

// Source: LocalFrameView::PerformPostLayoutTasks -> ExecutePendingStickyUpdates
// (core/frame/local_frame_view.cc:1916,5566-5578). Only the scroll containers
// that PaintLayerScrollableArea::UpdateAfterLayout queued during this layout
// are visited, each over its own consumed StickyDescendants().
#[inline(never)]
pub(super) fn execute_pending_sticky_updates_after_layout(root: &mut LayoutObject) {
    let _phase = crate::layout_commit::fragment_trace::span(
        crate::layout_commit::fragment_trace::TracePhase::UpdateStickyOffsets,
    );
    assert!(root.IsLayoutView());
    unsafe { &*(root as *const LayoutObject as *const crate::internal::layout_view::LayoutView) }
        .ExecutePendingStickyUpdates();
}

// Source: LocalFrameView::ExecutePendingStickyUpdates (core/frame/
// local_frame_view.cc:5566-5578). A scroll queues its area
// (PaintLayerScrollableArea::UpdateScrollOffset ->
// EnqueueForStickyUpdateIfNeeded) on a layout-clean tree; when the update
// then reuses the resident result, the queued areas still recompute their
// sticky offsets so geometry reads see the new scroll position.
#[inline(never)]
pub(super) fn execute_pending_sticky_updates_for_clean_layout(engine: &LayoutEngine) {
    let Some(tree) = engine.tree_.as_ref() else {
        return;
    };
    let root = tree.Root();
    if !root.IsLayoutView() {
        return;
    }
    let view = unsafe {
        &*(root as *const LayoutObject as *const crate::internal::layout_view::LayoutView)
    };
    if !view.HasPendingStickyUpdates() {
        return;
    }
    let _phase = crate::layout_commit::fragment_trace::span(
        crate::layout_commit::fragment_trace::TracePhase::UpdateStickyOffsets,
    );
    let mut heap = LayoutHeapScope::new();
    let _pass = LayoutPassScope::new(&engine.registry_.algorithms, &engine.registry_.objects);
    view.ExecutePendingStickyUpdates();
    heap.DeferCollection();
}
