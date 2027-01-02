//! LocalFrameView::PrintPage and PaintOutsideOfLifecycle
//! (Blink core/frame/local_frame_view.cc:4303-4344).

use super::*;

impl PaintEngine {
    pub(super) fn RecordPrintPage(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        index: usize,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
        document: Option<canvas::CanvasDocumentIdentity>,
    ) -> Arc<PaintArtifact> {
        use paint_artifact::ignore_paint_timing_scope::IgnorePaintTimingScope;
        let _ignore = IgnorePaintTimingScope::new();
        IgnorePaintTimingScope::IncrementIgnoreDepth();
        let _source = layout::result::ResidentPaintSourceScope::new();
        let root = layout.PaintCursor();
        let mut output = PaintRecording::new_in(self.allocator.clone());
        output.canvas_document = document;
        output.resources = RecordingResources(
            self.pre_paint.as_ref(),
            root.DocumentResources().cloned(),
            &mut self.document.frame_resources,
        );
        let mut context = PaintContext::new(&mut output);
        context.page_index = index;
        context.BindForeignLayers(&self.document.foreign_layers);
        context.BindPainterRegistry(&self.painters);
        context.SetNextPropertyId(self.pre_paint.NextPropertyId());
        let context = RefCell::new(context);
        if let Some(observer) = lifecycle {
            observer.AdvanceTo(PaintLifecyclePhase::InPaint);
        }
        self.layer_painter.Paint(
            root,
            &context,
            self.pre_paint.as_ref(),
            PaintFlag::kOmitCompositingInfo | PaintFlag::kAddUrlMetadata,
        );
        context.borrow_mut().Finish();
        drop(context);
        if let Some(observer) = lifecycle {
            observer.AdvanceTo(PaintLifecyclePhase::PaintClean);
        }
        crate::paint_commit::CommitArtifact(output)
    }
}
