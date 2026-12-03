// The end of the Paint cycle on the LayoutObjects of one frame. Paint calls it
// from its own commit through the borrowed root fragment
// (LayoutPaintOutput::CommitPaintClients); no result changes owner.

use super::*;

/// PaintController::FinishCycle validates the clients the committed display
/// items name (platform/graphics/paint/paint_controller.cc:127-143), and
/// LocalFrameView::PaintTree clears the painted layers' repaint flags
/// (core/frame/local_frame_view.cc:3220-3241). The FrameSelection and
/// DragCaret clients live on the tree's editing state; the rest are the
/// source LayoutObject clients.
#[inline(never)]
pub(super) fn commit_paint_clients(tree: &LayoutObjectTree, used: &HashSet<u64>) {
    let mut trace = layout_commit::trace_span(layout_commit::TracePhase::CommitPaint);
    trace.set("used_clients", used.len() as f64);
    let editing = tree.EditingState();
    let mut source_clients = used.len();
    {
        let _phase = layout_commit::trace_span(layout_commit::TracePhase::ValidateAuxiliaryClients);
        let caret = editing.caret.borrow();
        let caret_id = caret.display_item_client().Id();
        if used.contains(&caret_id) {
            caret.ValidateForCommittedPaint(caret_id);
            source_clients = source_clients.saturating_sub(1);
        }
        let drag_caret = editing.drag_caret.borrow();
        let drag_id = drag_caret.display_item_client().Id();
        if used.contains(&drag_id) {
            drag_caret.ValidateForCommittedPaint(drag_id);
            source_clients = source_clients.saturating_sub(1);
        }
    }
    let _phase = layout_commit::trace_span(layout_commit::TracePhase::CommitClients);
    // The caret clients were validated above; the source walk only has the
    // remaining ids to find.
    tree.CommitPaintClientState(used, source_clients);
    // LocalFrameView::PaintTree clears only the source dirty paths after
    // completed paint; display-locked subtrees retain theirs.
    if let Some(layer) = unsafe { tree.Root().PaintingLayerDefault().as_mut() } {
        layer.ClearNeedsRepaintRecursively();
    }
}
