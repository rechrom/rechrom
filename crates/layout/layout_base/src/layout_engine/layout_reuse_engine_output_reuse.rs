use super::*;

/// A clean root may still be stale after frame constraint changes. A pending
/// paint-only input, on the other hand, never forces another geometry pass.
#[inline(never)]
pub(super) fn has_current_geometry(engine: &LayoutEngine) -> bool {
    engine.geometry_current_
        && engine.pending_subtree_layout_id_.is_none()
        && engine.tree_.as_ref().is_some_and(|tree| !tree.Root().FrameViewNeedsLayout())
}
