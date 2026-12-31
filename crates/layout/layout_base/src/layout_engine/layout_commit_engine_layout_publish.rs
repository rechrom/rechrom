// Layout commits geometry on the resident LayoutBox. A provisional pass
// may still need fonts before that geometry can be consumed.

use super::*;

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
    if let Some(previous) = engine.fragments.take() {
        engine.invalidated_fragments_ = Some(previous);
    }
    engine.pending_subtree_layout_id_ = None;
    let constraints = engine.frame_state_.clone();
    engine.RunLayout(unsafe { &mut *root }, &constraints);
    if paint_lifecycle && UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root }) {
        engine.RunLayout(unsafe { &mut *root }, &constraints);
    }
}
