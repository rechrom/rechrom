//! LocalFrameView::PaintOutsideOfLifecycle for drag images (the
//! `FrameHost::PaintDragImage` door, any frame of the Page): the native
//! Layout, Paint, FontEngine, compositor-conversion and Raster leaves of
//! DataTransfer::NodeImage, LocalFrame::DragImageForSelection and
//! DragController's DragImageForImage / DragImageForLink. The drag source
//! policy, overlay geometry and request assembly are DragController's
//! (Interaction). No page-artifact crop.
use super::*;
use interaction::embedder::drag::{drag_image as source, DragImageBitmap};
use interaction::embedder::frame::{DragImageRequest, DragImageResult, PaintedDragImage};
use interaction::clipboard::{DataTransfer, DragImageResource};

/// DataTransfer.cc:422-425,509-515. Retain CachedImage itself so completion and
/// the current animation frame are read when DragController creates the image.
struct CachedDragImageResource {
    content: Rc<dom::persistent_document::DOMImageResourceContent>,
    images: Arc<dyn raster::IImageDragEngine>,
}
pub(super) fn RetainImageResource(
    content: Rc<dom::persistent_document::DOMImageResourceContent>,
    images: Arc<dyn raster::IImageDragEngine>,
) -> Rc<dyn DragImageResource> {
    Rc::new(CachedDragImageResource { content, images })
}
impl CachedDragImageResource {
    fn CurrentBitmap(&self) -> Option<image_resource::ImmutableImageBitmap> {
        let image = self.content.ImageSnapshot()?;
        if image.IsDocumentImage() {
            let size = self
                .content
                .ConcreteImageSize(1., (image.width as f32, image.height as f32))
                .ok()??;
            return self
                .content
                .BitmapForCurrentFrame(Some(image_resource::DocumentImageBitmapRequest {
                    width: size.0,
                    height: size.1,
                    zoom: 1.,
                    preferred_color_scheme: image
                        .document_container_key
                        .as_ref()
                        .map_or(0, |key| key.preferred_color_scheme),
                }))
                .ok();
        }
        // DragImage::Create's default respects bitmap orientation and keeps
        // full opacity. Its later Scale is a separate native raster step.
        self.images
            .Draw(
                raster::DragImageSource::Image {
                    image: &image,
                    respect_orientation: true,
                    nearest: false,
                },
                (1., 1.),
                1.,
            )
            .ok()
            .flatten()
    }
}
impl DragImageResource for CachedDragImageResource {
    fn Bitmap(&self) -> Option<Arc<DragImageBitmap>> {
        self.CurrentBitmap().map(Packet)
    }
    fn BitmapScaled(&self, scale: f32) -> Option<Arc<DragImageBitmap>> {
        let bitmap = self.CurrentBitmap()?;
        if scale == 1. {
            return Some(Packet(bitmap));
        }
        self.images
            .Draw(raster::DragImageSource::Bitmap(&bitmap), (scale, scale), 1.)
            .ok()
            .flatten()
            .map(Packet)
    }
}

fn Packet(bitmap: image_resource::ImmutableImageBitmap) -> Arc<DragImageBitmap> {
    Arc::new(DragImageBitmap {
        width: bitmap.width,
        height: bitmap.height,
        row_bytes: bitmap.width as usize * 4,
        rgba8: bitmap.rgba8,
    })
}
/// DataTransfer::NodeImage's dragged marking (data_transfer.cc:94-104):
/// `node` and its inclusive descendants in the frame's Document are styled
/// `:-webkit-drag` while the image paints, and unmarked when dropped.
struct DraggedNode {
    frame: Rc<local_frame::LocalFrame>,
    doc: Rc<FrameDocument>,
    node: u64,
}
impl DraggedNode {
    fn Set(&self, dragged: bool) {
        {
            let mut owner = self.doc.engines.document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let Some(root) = tree.FindNodeById(self.node) else {
                return;
            };
            // NodeTraversal::InclusiveDescendantsOf, data_transfer.cc:94-104.
            // This is a live DOM traversal and stores no duplicate document
            // tree.
            let mut current = Some(root);
            let layout = self.doc.Layout().borrow();
            while let Some(node) = current {
                tree.SetNodeDragged(
                    node,
                    dragged,
                    layout.Pointer().MouseCoordinateLayout(tree.Node(node).Id()).is_some(),
                );
                current = if let Some(child) = tree.Node(node).Children().first() {
                    Some(*child)
                } else {
                    let mut next = node;
                    loop {
                        if next == root {
                            break None;
                        }
                        let Some(parent) = tree.Node(next).Parent() else {
                            break None;
                        };
                        let siblings = tree.Node(parent).Children();
                        let offset = siblings
                            .iter()
                            .position(|n| *n == next)
                            .expect("live child identity");
                        if let Some(sibling) = siblings.get(offset + 1) {
                            break Some(*sibling);
                        }
                        next = parent;
                    }
                };
            }
        }
        // The dragged style change recalculates the frame's style in its
        // next lifecycle.
        self.doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
        self.frame.ScheduleVisualUpdate();
    }
}
impl Drop for DraggedNode {
    fn drop(&mut self) {
        self.Set(false);
    }
}
impl local_frame::LocalFrame {
    fn RasterDragRecording(
        &self,
        doc: &FrameDocument,
        recording: paint::artifact::drag_image::DragImageRecording,
        opacity: f32,
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let page = self.Page().ok_or_else(|| io::Error::other("drag image of a detached frame"))?;
        // The recording conversion is main-side (the LayerizeEngine's Paint
        // services); the raster engine is the document sequence's.
        let (record, raster) = (
            page.widget.LayerTree().and_then(|tree| tree.ConvertPaintArtifactSubsetToRecord(
                recording.artifact,
                &recording.border_box_properties,
            ))
            .ok_or_else(|| {
                io::Error::other("drag image requires the Page compositor's Paint services")
            })?,
            page.widget.RasterEngine()?.clone(),
        );
        let snapshots = doc.SnapshotCanvasCustomData(|visitor| record.VisitCustomData(visitor));
        // Page's VisualViewport scale is currently 1; device scale is already
        // represented by its source Layout/Paint coordinate contract.
        raster
            .RasterizeDragImageRecord(
                &record,
                (recording.layout_size.width, recording.layout_size.height),
                (recording.paint_offset.x, recording.paint_offset.y),
                1.,
                opacity,
                &snapshots,
            )
            .map(|image| image.map(Packet))
    }

    /// LocalFrameView::PaintOutsideOfLifecycle for a drag image of `frame`
    /// (`FrameHost::PaintDragImage`): DataTransfer::NodeImage, LocalFrame::
    /// DragImageForSelection, DragController's DragImageForImage and
    /// DragImageForLink (drag_controller.cc, local_frame.cc), for any frame
    /// of the Page. The images paint through the local root's
    /// PaintController after the PrePaintClean barrier.
    pub(super) fn PaintDragImage(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
        request: DragImageRequest,
    ) -> io::Result<DragImageResult> {
        Ok(match request {
            DragImageRequest::Node(node) => {
                DragImageResult::Image(self.NodeDragImage(doc, node)?.map(Painted))
            }
            DragImageRequest::SelectionOverlay => {
                let (image, rect) = self.SelectionDragImage(doc)?;
                DragImageResult::Overlay {
                    image: image.map(Painted),
                    rect,
                }
            }
            DragImageRequest::Resource { node, size } => {
                DragImageResult::Image(self.ResourceDragImage(doc, node, size)?.map(Painted))
            }
            DragImageRequest::Link { url, label } => {
                DragImageResult::Image(self.LinkDragImage(doc, &url, &label)?.map(Painted))
            }
        })
    }

    /// DataTransfer::NodeImage (data_transfer.cc): the node painted on its own
    /// with its subtree marked dragged.
    fn NodeDragImage(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
        node: u64,
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let page = self.Page().ok_or_else(|| io::Error::other("drag image of a detached frame"))?;
        let guard = DraggedNode {
            frame: self.clone(),
            doc: doc.clone(),
            node,
        };
        guard.Set(true);
        PrepareDragLifecycle(self)?;
        let geometry = {
            let layout = doc.Layout().borrow();
            layout
                .Pointer()
                .MouseCoordinateLayout(node)
                .and_then(|source| layout.Pointer().DragNodeImageGeometry(&source))
        };
        let Some(geometry) = geometry else {
            return Ok(None);
        };
        let b = geometry.bounding_box;
        // LocalFrameView::PaintOutsideOfLifecycle still paints on the
        // document's sequence (LayoutObject::GetNode).
        let document_lease = super::LeaseLayoutDocument(&doc.engines.document);
        let recording = page.PaintEngine().borrow_mut().RecordNodeDragImage(
            geometry.layer_client_id,
            paint::artifact::PaintRect {
                x: f64::from(b.x()),
                y: f64::from(b.y()),
                width: f64::from(b.width()),
                height: f64::from(b.height()),
            },
            { let dom = doc.engines.document.borrow(); doc.editing.PaintState(dom.GetDocument()) },
            &PagePaintLifecycle(page.DocumentLifecycle()),
        );
        drop(document_lease);
        let result = recording
            .map(|record| self.RasterDragRecording(doc, record, 1.))
            .transpose()
            .map(Option::flatten);
        drop(guard);
        result
    }

    /// LocalFrame::DragImageForSelection (local_frame.cc): the selection's
    /// bounds clipped by the visual viewport (DataTransfer::
    /// ClipByVisualViewport), painted at 0.75 opacity, with its rect.
    fn SelectionDragImage(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
    ) -> io::Result<(Option<Arc<DragImageBitmap>>, gfx::Rect)> {
        let page = self.Page().ok_or_else(|| io::Error::other("drag image of a detached frame"))?;
        let frame = self;
        let selection = {
            let owner = doc.engines.document.borrow();
            doc.Interaction()
                .and_then(|frame| frame.Query().CurrentSelection(owner.GetDocument()))
        };
        let Some(selection) = selection else {
            return Ok((None, gfx::Rect::default()));
        };
        if selection.anchor == selection.focus {
            return Ok((None, gfx::Rect::default()));
        }
        PrepareDragLifecycle(frame)?;
        // FrameSelection::AbsoluteSelectionBounds of the frame's selection.
        let bounds = doc
            .Interaction()
            .and_then(|interaction| interaction.Query().AbsoluteSelectionBounds())
            .unwrap_or_default();
        // VisualViewport::VisibleRect of the Page (the main frame's
        // LocalFrameView layout size), into the frame by LocalFrameView::
        // ConvertFromRootFrame and the frame's layout-viewport scroll.
        let visible = {
            let view = page.MainFrame().View();
            let size = view.layout_size.get();
            let viewport = view.layout_viewport.get();
            gfx::RectF::new(
                gfx::PointF::default(),
                gfx::SizeF::new(
                    viewport.map_or(size.width as f32, |v| v.size.width as f32),
                    viewport.map_or(size.height as f32, |v| v.size.height as f32),
                ),
            )
        };
        let binding = super::frame_view_host::FrameViewHost::Binding(frame);
        let scroll = doc
            .Layout()
            .borrow()
            .Pointer()
            .MouseLayoutViewportScrollOffsetInt()
            .unwrap_or_default();
        let rect = DataTransfer::ClipByVisualViewport(gfx::RectF::from(bounds), visible, |rect| {
            let rect = binding
                .as_ref()
                .and_then(|binding| {
                    binding
                        .ReadView(|view| view.ConvertFromRootFrameIntRect(rect))
                        .ok()
                        .flatten()
                })
                .unwrap_or(rect);
            gfx::Rect::new(
                gfx::Point::new(rect.x() + scroll.0, rect.y() + scroll.1),
                rect.size(),
            )
        });
        let document_lease = super::LeaseLayoutDocument(&doc.engines.document);
        let recording = page.PaintEngine().borrow_mut().RecordSelectionDragImage(
            paint::artifact::PaintRect {
                x: f64::from(rect.x()),
                y: f64::from(rect.y()),
                width: f64::from(rect.width()),
                height: f64::from(rect.height()),
            },
            { let dom = doc.engines.document.borrow(); doc.editing.PaintState(dom.GetDocument()) },
            &PagePaintLifecycle(page.DocumentLifecycle()),
        );
        drop(document_lease);
        let image = recording
            .map(|record| self.RasterDragRecording(doc, record, 0.75))
            .transpose()?
            .flatten();
        Ok((image, gfx::ToEnclosingRect(rect)))
    }

    /// DragController::DragImageForImage (drag_controller.cc): the image
    /// element's resource, clamped and scaled to `size`, at 0.75 opacity.
    fn ResourceDragImage(
        &self,
        doc: &Rc<FrameDocument>,
        node: u64,
        size: (i32, i32),
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let Some(facts) = doc
            .Layout()
            .borrow()
            .Pointer()
            .MouseCoordinateLayout(node)
            .and_then(|source| source.DragResourceImageFacts())
        else {
            return Ok(None);
        };
        let Some(content) = facts.resource_id.and_then(|id| {
            doc.engines.document
                .borrow()
                .GetDocument()
                .ImageResourceContentById(id)
        }) else {
            return Ok(None);
        };
        let Some(image) = content.ImageSnapshot() else {
            return Ok(None);
        };
        let oriented = image.ForceOrientationIfNecessary(facts.respect_orientation)
            && image.orientation.uses_width_as_height();
        let natural = if oriented {
            (image.height, image.width)
        } else {
            (image.width, image.height)
        };
        // Pinned DragImageForLargeImages is stable: clamp before allocating.
        let page = self.Page().ok_or_else(|| io::Error::other("drag image of a detached frame"))?;
        let scale = source::ClampedImageScale(
            natural,
            size,
            page.FrameEnvironment().device_pixel_ratio as f32,
            page.settings.input.drag.max_image_size_dip,
        );
        let nearest = matches!(
            facts.image_rendering,
            style_values::EImageRendering::kPixelated | style_values::EImageRendering::kCrispEdges
        );
        let source = if let image_resource::PaintImageContent::Document(document) = &image.content {
            let key = image
                .document_container_key
                .as_ref()
                .ok_or_else(|| io::Error::other("SVG drag image has no source container"))?;
            let record = document
                .record_for(key)
                .and_then(
                    image_resource::downcast_document_paint_record::<
                        paint::artifact::DocumentPaintArtifactRecord,
                    >,
                )
                .ok_or_else(|| io::Error::other("SVG drag image has no exact container record"))?;
            raster::DragImageSource::Document {
                record: crate::paint_artifact_raster::DocumentPaintRecord(record),
                size: natural,
            }
        } else {
            raster::DragImageSource::Image {
                image: &image,
                respect_orientation: facts.respect_orientation,
                nearest,
            }
        };
        let bitmap = page.widget.RasterEngine()?.ImageDrag().Draw(source, scale, 0.75)?;
        Ok(bitmap.map(Packet))
    }

    /// DragController::DragImageForLink (drag_controller.cc; DragImage::
    /// Create, drag_image.cc:129-269): the label laid out with the frame
    /// Document's FontEngine, whose announced system-font lookups the Page's
    /// system-font session completes before the layout runs again.
    fn LinkDragImage(
        &self,
        doc: &Rc<FrameDocument>,
        url: &str,
        label: &[u16],
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let page = self.Page().ok_or_else(|| io::Error::other("drag image of a detached frame"))?;
        let scale = page.FrameEnvironment().device_pixel_ratio as f32;
        let image = loop {
            let result = doc.FontEngine().expect("Document FontCache").with_mut(|engine| {
                source::CreateLinkDragImage(engine, url, label, scale)
            });
            match result {
                font_engine::FontCompute::Ready(image) => break image,
                font_engine::FontCompute::Error(error) => {
                    return Err(io::Error::other(format!("drag label font: {error:?}")));
                }
                // FontCache's platform lookups complete through the Page's
                // system-font provider (FontEngine::CompletePendingQueries).
                font_engine::FontCompute::Pending(pending) => doc
                    .FontEngine()
                    .expect("Document FontCache")
                    .with_mut(|engine| {
                        engine.CompletePendingQueries(pending, &mut **page.system_fonts.borrow_mut())
                    })
                    .map_err(|error| io::Error::other(format!("drag label font: {error:?}")))?,
            }
        };
        page.widget.RasterEngine()?
            .RasterizeLinkDragImage(image.size, scale, &image.text)
            .map(|image| image.map(Packet))
    }
}

/// The PrePaintClean lifecycle barrier a drag image paints after
/// (LocalFrameView::UpdateAllLifecyclePhasesExceptPaint).
fn PrepareDragLifecycle(frame: &local_frame::LocalFrame) -> io::Result<()> {
    super::frame_view_host::PreparePrePaintClean(frame)
        .map_err(|error| io::Error::other(format!("drag image lifecycle: {error:?}")))
}

/// A drag image bitmap as the FrameHost door carries it.
fn Painted(bitmap: Arc<DragImageBitmap>) -> PaintedDragImage {
    PaintedDragImage {
        width: bitmap.width,
        height: bitmap.height,
        row_bytes: bitmap.row_bytes,
        rgba8: bitmap.rgba8.clone(),
    }
}
