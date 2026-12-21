#![allow(non_snake_case)]

//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/platform/graphics/paint/paint_record_builder.h`
//! and `paint_record_builder.cc`.
//!
//! A PaintRecordBuilder paints into its own transient PaintController (no
//! cache, no previous artifact) and turns the result into one record in a
//! replay state: PaintArtifact::GetPaintRecord, which converts every chunk
//! from its own property state (PaintChunksToCcLayer::Convert). The caller
//! draws that record into its containing context's open DrawingRecorder
//! (`EndRecording(cc::PaintCanvas&, replay_state)`), so property scopes of
//! the nested content never appear as ops between the containing
//! artifact's display items.

use std::cell::RefCell;
use std::sync::Arc;

use foundation::TrustedIdentityHashMap as HashMap;
use paint_artifact::paint_property_tree::PropertyTreeState;
use paint_artifact::PaintRecording;

use crate::paint_context::PaintContext;
use crate::painter_registry::PainterRegistry;

pub struct PaintRecordBuilder<'o> {
    recording: PaintRecording,
    painters: &'o PainterRegistry,
    foreign_layers: Option<&'o HashMap<u64, Arc<dyn paint_artifact::ForeignLayer>>>,
    document_element_is_invisible: bool,
    paint_timing_root_properties: Option<PropertyTreeState>,
}

impl<'o> PaintRecordBuilder<'o> {
    /// `PaintRecordBuilder(GraphicsContext& containing_context)`.
    pub fn new(containing_context: &PaintContext<'o>) -> Self {
        let (painters, foreign_layers, document_element_is_invisible, paint_timing_root_properties) =
            containing_context.PaintRecordBuilderState();
        Self {
            recording: PaintRecording::default(),
            painters,
            foreign_layers,
            document_element_is_invisible,
            paint_timing_root_properties,
        }
    }

    /// `Context()`: the builder's GraphicsContext over its transient
    /// PaintController. The caller paints through it, then finishes it with
    /// `FinishContext` before `EndRecording`.
    pub fn Context(&mut self) -> RefCell<PaintContext<'_>> {
        RefCell::new(PaintContext::ForPaintRecordBuilder(
            &mut self.recording,
            self.painters,
            self.foreign_layers,
            self.document_element_is_invisible,
            self.paint_timing_root_properties.clone(),
        ))
    }

    /// `EndRecording(cc::PaintCanvas& canvas, replay_state)`
    /// (paint_record_builder.cc:31-41): draws the finished transient
    /// artifact's record in `replay_state` into `canvas`'s open
    /// DrawingRecorder. The nested paint's document paint signals (first
    /// paint, painted images and text) move to the containing recording,
    /// where the content is drawn.
    pub fn EndRecording(
        self,
        finished: FinishedContext,
        canvas: &RefCell<PaintContext<'_>>,
        replay_state: &PropertyTreeState,
    ) {
        let FinishedContext(()) = finished;
        let mut recording = self.recording;
        let mut canvas = canvas.borrow_mut();
        if recording.first_painted {
            canvas.SetFirstPainted();
        }
        if recording.first_contentful_painted {
            canvas.SetFirstContentfulPaint();
        }
        if recording.image_painted {
            canvas.SetImagePainted();
        }
        if recording.text_painted {
            canvas.SetTextPainted();
        }
        for image_id in recording.painted_layout_image_resource_ids.iter() {
            canvas.RecordPaintedLayoutImage(*image_id);
        }
        for observation in std::mem::take(&mut recording.text_paint_observations) {
            canvas.RecordTextPaintObservation(observation);
        }
        for observation in std::mem::take(&mut recording.image_paint_observations) {
            canvas.RecordImagePaintObservation(observation);
        }
        let artifact = Arc::new(recording);
        let ops =
            paint_chunk_conversion::artifact_record::GetPaintRecordOps(&artifact, replay_state);
        canvas.DrawRecord(ops);
    }
}

/// Proof that the builder's context was finished
/// (PaintController::CommitNewDisplayItems) before `EndRecording` reads its
/// artifact.
pub struct FinishedContext(());

/// Finishes the transient PaintController of a `PaintRecordBuilder::Context`.
pub fn FinishContext(context: RefCell<PaintContext<'_>>) -> FinishedContext {
    context.into_inner().Finish();
    FinishedContext(())
}
