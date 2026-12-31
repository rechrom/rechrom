//! The resident PaintArtifactCompositor and its canvas publication.
use crate::{
    cc::layers::layer::{LayerContext, LayerRef},
    commit::{
        input_types::ElementId,
        layerize_error::{LayerizeError, LayerizeErrorKind},
        paint::canvas_child_record::CanvasChildRecordReplay,
    },
    runtime::{
        pac_scroll::PacScrollCallbacks,
        paint::{PaintArtifact, PaintInput},
        paint_services::MainPaintServices,
    },
    third_party::blink::renderer::platform::graphics::compositing::{
        paint_artifact_compositor::{
            ILayerizationEngine, IPropertyTreeEngine, LayerizationEngine, PaintArtifactCompositor,
            PropertyTreeEngine,
        },
        pending_layer::LcdTextPreference,
    },
};
use std::{rc::Rc, sync::Arc};

/// The output of LayerizeEngine::Update.
pub struct LayerizeUpdateResult {
    /// PAC's canvas-child recordings of this source frame, for the
    /// document's drawElementImage canvases (`None` when the frame has none).
    pub canvas_child_records: Option<Arc<canvas::CanvasChildRecordPublication>>,
}

/// The callback owner outlives the resident compositor. The compositor
/// retains a weak reference, as in Blink's PropertyTreeManager.
pub struct PaintArtifactCompositorInit<'a> {
    pub callbacks: std::sync::Weak<PacScrollCallbacks>,
    pub layer: LayerContext<'a>,
    pub paint: Arc<MainPaintServices>,
}

// Kept: blink::LocalFrameView::PushPaintArtifactToCompositor, local_frame_view.cc:3253-3277.
pub trait IPaintArtifactCompositorEngine {
    fn CreateCompositor(
        &mut self,
        init: PaintArtifactCompositorInit<'_>,
    ) -> Box<dyn IPaintArtifactCompositor>;
}

pub enum PaintArtifactMutation<'a> {
    ScrollbarPaint {
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    },
    CompositedAnimationProperties(&'a ::paint::artifact::CompositedAnimationPropertyUpdate),
    DirectlySetScrollOffset(ElementId, &'a crate::commit::geometry::PointF),
    DropScrollDeltaNextCommit(ElementId),
}

pub struct PaintArtifactUpdate<'a> {
    pub input: PaintInput,
    pub previous: Option<&'a Arc<PaintArtifact>>,
    pub source_frame: u64,
    pub lcd_text_preference: LcdTextPreference,
}

// Kept: blink::PaintArtifactCompositor, local_frame_view.cc:3253-3348.
pub trait IPaintArtifactCompositor {
    fn RootLayer(&self) -> Option<&LayerRef>;
    fn Apply(&mut self, mutation: PaintArtifactMutation<'_>, layer: LayerContext<'_>) -> bool;
    fn Update(
        &mut self,
        update: PaintArtifactUpdate<'_>,
        layer: LayerContext<'_>,
    ) -> Result<LayerizeUpdateResult, LayerizeError>;
    fn Destroy(self: Box<Self>, layer: LayerContext<'_>);
}

pub struct PaintArtifactCompositorEngine {
    layerization: Rc<dyn ILayerizationEngine>,
    property_trees: Rc<dyn IPropertyTreeEngine>,
}

impl Default for PaintArtifactCompositorEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(LayerizationEngine::default()),
            Rc::new(PropertyTreeEngine::default()),
        )
    }
}

impl PaintArtifactCompositorEngine {
    pub fn new(
        layerization: Rc<dyn ILayerizationEngine>,
        property_trees: Rc<dyn IPropertyTreeEngine>,
    ) -> Self {
        Self {
            layerization,
            property_trees,
        }
    }
}

impl IPaintArtifactCompositorEngine for PaintArtifactCompositorEngine {
    fn CreateCompositor(
        &mut self,
        mut init: PaintArtifactCompositorInit<'_>,
    ) -> Box<dyn IPaintArtifactCompositor> {
        let pac = PaintArtifactCompositor::new(
            Rc::clone(&self.layerization),
            Rc::clone(&self.property_trees),
            init.callbacks,
            &mut init.layer,
            &init.paint,
        );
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
            } => self.pac.ApplyScrollbarPaintMutation(
                element,
                opacity,
                thumb_width,
                needs_repaint,
                &mut layer,
            ),
            CompositedAnimationProperties(update) => self
                .pac
                .ApplyCompositedAnimationProperties(update, &mut layer),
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
        pac.UpdateCompositor(&self.paint, input, previous, Vec::new(), &mut context)?;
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
