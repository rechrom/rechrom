// A successful source layout becomes resident output through one commit-owned
// transaction. Fragment population and scroll-index construction retain
// their fragment subphases beneath this out-of-line publication frame.

use super::*;

pub(super) struct LayoutOutputPreparation {
    pub(super) root: *mut LayoutObject,
    pub(super) targeted_layout: bool,
}

#[inline(never)]
pub(super) fn begin_layout_output(
    engine: &mut LayoutEngine,
    purpose: LayoutUpdateKind,
) -> LayoutOutputPreparation {
    if let Some(index) = engine.scroll_paint_index_.take() {
        engine.scroll_paint_index_spare_ = Some(index);
    }
    engine.pending_scroll_ids_.clear();
    engine.scrolled_ids_.clear();
    engine.scroll_paint_index_replay_pending_ = false;
    let root = engine.RootPointer();
    let subtree_id = (purpose == LayoutUpdateKind::Paint)
        .then_some(engine.pending_subtree_layout_id_)
        .flatten();
    engine.pending_subtree_layout_id_ = None;
    let _resident_fragments = if let Some(fragments) = engine.fragments.take() {
        engine.invalidated_fragments_ = None;
        Some(fragments)
    } else {
        engine.invalidated_fragments_.take()
    };
    engine.output_kind = purpose;
    LayoutOutputPreparation {
        root,
        targeted_layout: subtree_id.is_some(),
    }
}

#[inline(never)]
pub(super) fn run_layout_without_publication(engine: &mut LayoutEngine) {
    run_layout_without_publication_impl(engine, true);
}

#[inline(never)]
pub(super) fn run_provisional_layout_without_publication(engine: &mut LayoutEngine) {
    run_layout_without_publication_impl(engine, false);
}

fn run_layout_without_publication_impl(
    engine: &mut LayoutEngine,
    paint_lifecycle: bool,
) {
    let _trace = crate::layout_commit::trace_span(crate::layout_commit::TracePhase::RunLayoutWithoutPublication);
    if let Some(index) = engine.scroll_paint_index_.take() {
        engine.scroll_paint_index_spare_ = Some(index);
    }
    engine.pending_scroll_ids_.clear();
    engine.scrolled_ids_.clear();
    engine.scroll_paint_index_replay_pending_ = false;
    let root = engine.RootPointer();
    engine.fragments = None;
    let constraints = engine.frame_state_.clone();
    if paint_lifecycle {
        let _ = engine.RunPaintLayoutLifecycle(
            unsafe { &mut *root },
            &constraints,
            false,
            LayoutUpdateKind::Paint,
        );
    } else {
        let _ = engine.RunLayout(unsafe { &mut *root }, &constraints, false);
    }
}

#[inline(never)]
pub(super) fn publish_layout_output(
    engine: &mut LayoutEngine,
    root: *mut LayoutObject,
    purpose: LayoutUpdateKind,
    fragments: LayoutResultHandle,
) {
    if purpose == LayoutUpdateKind::Paint {
        let reuse = engine
            .scroll_paint_index_
            .take()
            .or(engine.scroll_paint_index_spare_.take());
        engine.scroll_paint_index_ = Some({
            let _trace = crate::layout_commit::fragment_trace::span(
                crate::layout_commit::fragment_trace::TracePhase::BuildScrollIndex,
            );
            let cached_objects = engine.CachedScrollIndexObjects();
            // RunLayout's temporary pass has ended. Walking source SVG
            // children still needs this engine's real virtual factories.
            let _pass = LayoutPassScope::new(&engine.algorithms_, &engine.objects_);
            ScrollPaintPropertyIndex::new(unsafe { &mut *root }, &fragments, cached_objects, reuse)
        });
    }
    engine.published_result_stale_ = false;
    engine.fragments = Some(fragments);
    // Layout set dirty bits on the LayoutObjects it laid out; the next
    // PrePaint visit reads them (pre_paint_tree_walk.cc:418-436), also on
    // the slots of reused fragments.
    PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
    // FrameSelection::DidLayout -> UpdateAppearance (frame_selection.cc:
    // 1254-1261): offsets are recomputed against the new native OffsetMapping.
    if let Some(tree) = engine.tree_.as_ref() {
        tree.EditingState()
            .selections
            .layout_selection
            .borrow_mut()
            .SetHasPendingSelection();
    }
}
