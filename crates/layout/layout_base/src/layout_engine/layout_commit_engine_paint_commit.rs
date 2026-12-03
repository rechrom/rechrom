// LayoutEngine's Paint commit: validate the clients the completed paint used
// on their source owners and republish the same fragment owner.
//
// Source: platform/graphics/paint/paint_controller.cc:127-143
// (CommitNewDisplayItems validates each used client on its own object) and
// core/frame/local_frame_view.cc PaintTree (clears the repaint dirty paths
// after completed paint).

use super::*;
use crate::layout_commit::{trace_span, TracePhase};

pub(super) struct PaintCommit<'engine, 'caret> {
    pub(super) engine: &'engine mut LayoutEngine,
    pub(super) editing: Option<&'caret LayoutEditingState>,
}

impl PaintCommit<'_, '_> {
    #[inline(never)]
    pub(super) fn CommitPaintResult<P: PaintCommitOutput>(
        &mut self,
        mut layout: LayoutPaintOutput,
        paint: P,
    ) -> (LayoutResultHandle, P::Artifact) {
        let mut trace = trace_span(TracePhase::CommitPaint);
        let (artifact, commit) = paint.IntoLayoutCommit();
        trace.set("used_clients", commit.UsedClients().len() as f64);
        {
            let _phase = trace_span(TracePhase::ValidateAuxiliaryClients);
            self.ValidateAuxiliaryClients(&commit);
        }
        {
            let _phase = trace_span(TracePhase::CommitClients);
            self.CommitClients(&commit, &mut layout);
        }
        // Chromium's PaintController commit validates the used clients on the
        // LayoutObjects themselves; PrePaint certification keeps no copied
        // client lifecycle to mirror.
        drop(trace_span(TracePhase::CommitPrePaintInputs));
        let published = {
            let _phase = trace_span(TracePhase::PublishPaintResult);
            self.PublishLayout(layout)
        };
        (published, artifact)
    }

    #[inline(never)]
    fn ValidateAuxiliaryClients(&mut self, commit: &PaintClientCommit) {
        if let Some(editing) = self.editing {
            let caret = editing.caret.borrow();
            let caret_id = caret.display_item_client().Id();
            if commit.UsedClients().contains(&caret_id) {
                caret.ValidateForCommittedPaint(caret_id);
            }
            let drag_caret = editing.drag_caret.borrow();
            let drag_id = drag_caret.display_item_client().Id();
            if commit.UsedClients().contains(&drag_id) {
                drag_caret.ValidateForCommittedPaint(drag_id);
            }
        }
    }

    #[inline(never)]
    fn CommitClients(&mut self, commit: &PaintClientCommit, layout: &mut LayoutPaintOutput) {
        let _scope = self.engine.NativeScrollPassScope();
        // The caret clients were validated by ValidateAuxiliaryClients; the
        // source walk only has the remaining ids to find.
        let used = commit.UsedClients();
        let mut source_clients = used.len();
        if let Some(editing) = self.editing {
            for id in [
                editing.caret.borrow().display_item_client().Id(),
                editing.drag_caret.borrow().display_item_client().Id(),
            ] {
                if used.contains(&id) {
                    source_clients = source_clients.saturating_sub(1);
                }
            }
        }
        if let Some(tree) = &self.engine.tree_ {
            tree.CommitPaintClientState(used, source_clients, &mut layout.fragments);
            // LocalFrameView::PaintTree clears only the source dirty paths
            // after completed paint; display-locked subtrees retain theirs.
            if let Some(layer) = unsafe { tree.Root().PaintingLayerDefault().as_mut() } {
                layer.ClearNeedsRepaintRecursively();
            }
        }
    }

    #[inline(never)]
    fn PublishLayout(&mut self, layout: LayoutPaintOutput) -> LayoutResultHandle {
        self.engine.output_kind = LayoutUpdateKind::Paint;
        self.engine.invalidated_fragments_ = None;
        self.engine.published_result_stale_ = false;
        self.engine.fragments = Some(layout.fragments.clone());
        layout.fragments
    }
}
