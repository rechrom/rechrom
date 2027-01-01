// Layout commits geometry on the resident LayoutBox. A provisional pass
// may still need fonts before that geometry can be consumed.

use super::*;

#[inline(never)]
pub(super) fn run_layout_without_publication(engine: &mut LayoutEngine) {
    let _trace = crate::layout_commit::trace_span(crate::layout_commit::TracePhase::RunLayoutWithoutPublication);
    engine.scroll_paint_cache_.Invalidate();
    engine.pending_scroll_ids_.clear();
    engine.scrolled_ids_.clear();
    let root = engine.RootPointer();
    if let Some(previous) = engine.fragments.take() {
        engine.invalidated_fragments_ = Some(previous);
    }
    engine.pending_subtree_layout_id_ = None;
    let constraints = engine.frame_state_.clone();
    engine.RunLayout(unsafe { &mut *root }, &constraints);
    if UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root }) {
        engine.RunLayout(unsafe { &mut *root }, &constraints);
    }
}
