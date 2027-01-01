use super::*;

/// A clean root may still be stale after frame constraint changes. A pending
/// paint-only input, on the other hand, never forces another geometry pass.
#[inline(never)]
pub(super) fn has_current_geometry(engine: &LayoutEngine) -> bool {
    engine.geometry_current_
        && engine.pending_subtree_layout_id_.is_none()
        && engine.tree_.as_ref().is_some_and(|tree| !tree.Root().FrameViewNeedsLayout())
}

#[inline(never)]
pub(super) fn has_current_output(engine: &LayoutEngine, purpose: LayoutUpdateKind) -> bool {
    has_current_geometry(engine)
        && (purpose == LayoutUpdateKind::Layout
            || (engine.fragments.is_some()
                && engine.pending_scroll_ids_.is_empty()
                && engine.pending_paint_ids_.is_empty()
                && engine.pending_inline_ink_ids_.is_empty()))
}
