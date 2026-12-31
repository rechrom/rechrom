//! Blink's resident PaintArtifactCompositor and its canvas publication.
use super::*;
use crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::PaintArtifactCompositor;
use crate::commit::{layerize_error::LayerizeErrorKind, paint::canvas_child_record::CanvasChildRecordReplay};
use crate::mutation::LayerizeUpdateResult;

pub struct PaintArtifactCompositorEngine;
impl IPaintArtifactCompositorEngine for PaintArtifactCompositorEngine {
    fn CreateCompositor(
        &mut self,
        mut init: PaintArtifactCompositorInit<'_>,
    ) -> Box<dyn IPaintArtifactCompositor> {
        let pac = init.paint.CreateCompositor(init.callbacks, &mut init.layer);
        Box::new(ArtifactCompositor {
            pac,
            paint: init.paint,
        })
    }
}

struct ArtifactCompositor {
    pac: PaintArtifactCompositor,
    paint: Arc<MainPaintServices>,
}

impl IPaintArtifactCompositor for ArtifactCompositor {
    fn RootLayer(&self) -> Option<&LayerRef> {
        self.pac.RootLayer()
    }

    fn Apply(&mut self, mutation: PaintArtifactMutation<'_>, mut layer: LayerContext<'_>) -> bool {
        use PaintArtifactMutation::*;
        match mutation {
            ScrollbarPaint {
                element,
                opacity,
                thumb_width,
                needs_repaint,
            } => self.paint.ApplyScrollbarPaintMutation(
                &self.pac,
                element,
                opacity,
                thumb_width,
                needs_repaint,
                &mut layer,
            ),
            CompositedAnimationProperties(update) => self
                .paint
                .ApplyCompositedAnimationProperties(&self.pac, update, &mut layer),
            DirectlySetScrollOffset(element, offset) => self
                .pac
                .DirectlySetScrollOffset(element, offset, &mut layer),
            DropScrollDeltaNextCommit(element) => {
                self.pac
                    .DropCompositorScrollDeltaNextCommit(element, &mut layer);
                true
            }
        }
    }

    fn Update(
        &mut self,
        update: PaintArtifactUpdate<'_>,
        mut context: LayerContext<'_>,
    ) -> Result<LayerizeUpdateResult, LayerizeError> {
        let PaintArtifactUpdate {
            input,
            previous,
            source_frame,
            lcd_text_preference,
        } = update;
        let pac = &mut self.pac;
        // LocalFrameView::PushPaintArtifactToCompositor, local_frame_view.cc:3276-3348.
        pac.SetLCDTextPreference(lcd_text_preference);
        let had_canvas_children = pac.CanvasChildIds().next().is_some();
        let document = input.artifact().canvas_document.clone();
        self.paint
            .UpdateCompositor(pac, input, previous, Vec::new(), &mut context)?;
        let _publication_trace =
            browser_tracing::span("layerize", "Layerize.UpdatePaintArtifact.CanvasPublication");
        let publication = match document {
            Some(_) if !had_canvas_children && pac.CanvasChildIds().next().is_none() => None,
            Some(document) => {
                let mut records = Vec::new();
                for child in pac.CanvasChildIds() {
                    // Source getter may have no cached recording. It does not
                    // turn that case into an empty PaintRecord.
                    let Some(record) = pac.GetCanvasChildPaintRecordReadLease(child, &context)
                    else {
                        continue;
                    };
                    let canvas_id = u64::try_from(record.state.paint_state.canvas_node_id)
                        .map_err(|_| LayerizeError {
                            kind: LayerizeErrorKind::InvalidDomNodeId,
                            detail: "canvas child record has a negative canvas identity".into(),
                        })?;
                    let child_id = u64::try_from(child.0).map_err(|_| LayerizeError {
                        kind: LayerizeErrorKind::InvalidDomNodeId,
                        detail: "canvas child record has a negative element identity".into(),
                    })?;
                    records.push(canvas::draw_element_image::CanvasChildPaintRecord {
                        paint_state: record.state.paint_state.clone(),
                        record: Arc::new(CanvasChildRecordReplay {
                            list: record.list,
                            offset: record.offset,
                        }) as canvas::CanvasRecord,
                        canvas: document.Element(canvas_id),
                        element: document.Element(child_id),
                    });
                }
                Some(Arc::new(canvas::CanvasChildRecordPublication::new(
                    document,
                    source_frame,
                    records,
                )))
            }
            None => {
                if pac.CanvasChildIds().next().is_some() {
                    return Err(LayerizeError {
                        kind: LayerizeErrorKind::MissingCanvasDocument,
                        detail: "canvas child record publication requires its canonical document identity".into(),
                    });
                }
                None
            }
        };

        Ok(LayerizeUpdateResult {
            canvas_child_records: publication,
        })
    }

    fn Destroy(self: Box<Self>, mut layer: LayerContext<'_>) {
        self.pac.Destroy(&mut layer);
    }
}
