//! Assembly of DataTransfer/DragController's existing native Layout, Paint,
//! FontEngine, compositor conversion and Raster leaves. No page-artifact crop.
use super::*;
use interaction::embedder::drag::{DragOverlay, DragLabelFontContext, drag_image::{self as source}};
use interaction::{
    clipboard::{DataTransfer, DragImageResource},
    embedder::drag::{DragImageBitmap, DragVisualViewportClip},
};

/// DataTransfer.cc:422-425,509-515. Retain CachedImage itself so completion and
/// the current animation frame are read when DragController creates the image.
struct CachedDragImageResource(Rc<dom::persistent_document::DOMImageResourceContent>);
pub(super) fn RetainImageResource(
    content: Rc<dom::persistent_document::DOMImageResourceContent>,
) -> Rc<dyn DragImageResource> {
    Rc::new(CachedDragImageResource(content))
}
impl CachedDragImageResource {
    fn CurrentBitmap(&self) -> Option<image_resource::ImmutableImageBitmap> {
        let image = self.0.ImageSnapshot()?;
        if image.IsDocumentImage() {
            let size = self
                .0
                .ConcreteImageSize(1., (image.width as f32, image.height as f32))
                .ok()??;
            return self
                .0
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
        raster::ResizeAndOrientDragImage(&image, true, (1., 1.), 1., false)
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
        raster::ResizeDragImageBitmap(&bitmap, (scale, scale), 1., false)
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
struct DraggedNode {
    /// The main frame; the dragged node is in its current Document.
    frame: Rc<local_frame::LocalFrame>,
    node: u64,
}
impl DraggedNode {
    fn Set(&self, dragged: bool) {
        let Some(main) = self.frame.Tree().and_then(|tree| tree.FrameDocument(tree.root)) else {
            return;
        };
        let mut owner = main.document.borrow_mut();
        let tree = owner.GetDocumentMut();
        let Some(root) = tree.FindNodeById(self.node) else {
            return;
        };
        // NodeTraversal::InclusiveDescendantsOf, data_transfer.cc:94-104.
        // This is a live DOM traversal and stores no duplicate document tree.
        let mut current = Some(root);
        let layout = main.layout.borrow();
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
        drop(layout);
        drop(owner);
        if let Some(page) = self.frame.Page() {
            page.InvalidateStylePreservingGeometry();
        }
    }
}
impl Drop for DraggedNode {
    fn drop(&mut self) {
        self.Set(false);
    }
}
/// The main frame's visual viewport (its Document shares the Page's
/// ConstraintSpace).
struct Viewport<'a>(&'a FrameDocument);
impl DragVisualViewportClip for Viewport<'_> {
    fn VisibleRect(&self) -> gfx::RectF {
        let c = self.0.constraints.borrow();
        gfx::RectF::new(
            gfx::PointF::default(),
            gfx::SizeF::new(
                c.viewport
                    .map_or(c.available_size.width as f32, |v| v.size.width as f32),
                c.viewport
                    .map_or(c.available_size.height as f32, |v| v.size.height as f32),
            ),
        )
    }
    fn ConvertRectFromRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        let scroll = self
            .0
            .layout
            .borrow()
            .Pointer().MouseLayoutViewportScrollOffsetInt()
            .unwrap_or_default();
        gfx::Rect::new(
            gfx::Point::new(rect.x() + scroll.0, rect.y() + scroll.1),
            rect.size(),
        )
    }
}
impl PageState {
    fn RasterDragRecording(
        &self,
        recording: paint::artifact::drag_image::DragImageRecording,
        opacity: f32,
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        // The recording conversion is main-side (the LayerizeEngine's Paint
        // services); the raster engine is the document sequence's.
        let (record, raster) = (
            self.ConvertPaintArtifactSubsetToRecord(
                recording.artifact,
                &recording.border_box_properties,
            )
            .ok_or_else(|| {
                io::Error::other("drag image requires the Page compositor's Paint services")
            })?,
            self.raster_engine.clone(),
        );
        let snapshots = self.SnapshotCanvasCustomData(|visitor| record.VisitCustomData(visitor));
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
}
/// The local root's PrePaintClean lifecycle barrier a drag image paints
/// after (LocalFrameView::UpdateAllLifecyclePhasesExceptPaint), for the
/// client's current Document.
fn PrepareDragLifecycle(client: &FrameClient) -> io::Result<()> {
    super::pointer_geometry::ClientOwners(client)
        .and_then(|_| super::pointer_geometry::PreparePointerLifecycle(client))
        .map_err(|error| io::Error::other(format!("{error:?}")))
}

/// The main frame's drag images: they paint through the local root's
/// PaintController (LocalFrameView::PaintOutsideOfLifecycle).
impl FrameClient {
    pub(super) fn MainFrameNodeDragImage(&self, node: u64) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let state = self
            .Page()
            .ok_or_else(|| io::Error::other("detached drag document"))?;
        let guard = DraggedNode {
            frame: state.FrameTree().main_frame.clone(),
            node,
        };
        guard.Set(true);
        PrepareDragLifecycle(self)?;
        let main = state.MainDocument();
        let geometry = {
            let layout = main.layout.borrow();
            layout
                .Pointer().MouseCoordinateLayout(node)
                .and_then(|source| layout.Pointer().DragNodeImageGeometry(&source))
        };
        let Some(geometry) = geometry else {
            return Ok(None);
        };
        let b = geometry.bounding_box;
        // LocalFrameView::PaintOutsideOfLifecycle still paints on the
        // document's sequence (LayoutObject::GetNode).
        let document_lease = super::LeaseLayoutDocument(&main.document);
        let recording = state.paint_engine.borrow_mut().RecordNodeDragImage(
            geometry.layer_client_id,
            paint::artifact::PaintRect {
                x: f64::from(b.x()),
                y: f64::from(b.y()),
                width: f64::from(b.width()),
                height: f64::from(b.height()),
            },
            main.editing.PaintState(),
            &PagePaintLifecycle(state.DocumentLifecycle()),
        );
        drop(document_lease);
        let result = recording
            .map(|record| state.RasterDragRecording(record, 1.))
            .transpose()
            .map(Option::flatten);
        drop(guard);
        result
    }
    pub(super) fn MainFrameSelectionDragOverlay(&self) -> io::Result<DragOverlay> {
        let state = self
            .Page()
            .ok_or_else(|| io::Error::other("detached drag document"))?;
        let Some(selection) = PageMouseFrameGeometry::CurrentSelection(&state) else {
            return Ok(DragOverlay::default());
        };
        if selection.anchor == selection.focus {
            return Ok(DragOverlay::default());
        }
        PrepareDragLifecycle(self)?;
        let main = state.MainDocument();
        // FrameSelection::AbsoluteSelectionBounds of the main frame's selection.
        let bounds = main
            .Interaction()
            .and_then(|interaction| interaction.FrameSelectionOwner())
            .map(|selection| selection.AbsoluteSelectionBounds())
            .unwrap_or_default();
        let rect = DataTransfer::ClipByVisualViewport(
            gfx::RectF::from(bounds),
            &Viewport(&main),
        );
        let document_lease = super::LeaseLayoutDocument(&main.document);
        let recording = state.paint_engine.borrow_mut().RecordSelectionDragImage(
            paint::artifact::PaintRect {
                x: f64::from(rect.x()),
                y: f64::from(rect.y()),
                width: f64::from(rect.width()),
                height: f64::from(rect.height()),
            },
            main.editing.PaintState(),
            &PagePaintLifecycle(state.DocumentLifecycle()),
        );
        drop(document_lease);
        let image = recording
            .map(|record| state.RasterDragRecording(record, 0.75))
            .transpose()?
            .flatten();
        Ok(DragOverlay {
            image,
            rect: gfx::ToEnclosingRect(rect),
        })
    }
    pub(super) fn MainFrameResourceDragImage(
        &self,
        node: u64,
        size: (i32, i32),
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let state = self
            .Page()
            .ok_or_else(|| io::Error::other("detached drag document"))?;
        let main = state.MainDocument();
        let Some(facts) = main
            .layout
            .borrow()
            .Pointer().MouseCoordinateLayout(node)
            .and_then(|source| source.DragResourceImageFacts())
        else {
            return Ok(None);
        };
        let Some(content) = facts.resource_id.and_then(|id| {
            main
                .document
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
        let scale = source::ClampedImageScale(
            natural,
            size,
            state.constraints.borrow().device_pixel_ratio as f32,
        );
        let nearest = matches!(
            facts.image_rendering,
            style_values::EImageRendering::kPixelated | style_values::EImageRendering::kCrispEdges
        );
        let bitmap = if let image_resource::PaintImageContent::Document(document) = &image.content {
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
            raster::RasterizeDocumentDragImage(
                crate::paint_artifact_raster::DocumentPaintRecord(record),
                natural,
                scale,
                0.75,
            )?
        } else {
            raster::ResizeAndOrientDragImage(
                &image,
                facts.respect_orientation,
                scale,
                0.75,
                nearest,
            )?
        };
        Ok(bitmap.map(Packet))
    }
    pub(super) fn MainFrameLinkDragImage(
        &self,
        url: &str,
        label: &[u16],
    ) -> io::Result<Option<Arc<DragImageBitmap>>> {
        let state = self
            .Page()
            .ok_or_else(|| io::Error::other("detached drag document"))?;
        let scale = state.constraints.borrow().device_pixel_ratio as f32;
        let main = state.MainDocument();
        let fonts = DragFontContext {
            document: &main,
            system_fonts: &state.system_fonts,
        };
        let image = source::CreateLinkDragImage(&fonts, url, label, scale)?;
        let result = state
            .raster_engine
            .RasterizeLinkDragImage(image.size, scale, &image.text)
            .map(|image| image.map(Packet));
        result
    }
}
/// The main frame Document's FontEngine, completed through the Page's
/// system-font session.
struct DragFontContext<'a> {
    document: &'a FrameDocument,
    system_fonts: &'a RefCell<crate::page::lifecycle::font_step::SystemFontSession>,
}
impl DragFontContext<'_> {
    fn Compute<T>(
        &self,
        mut compute: impl FnMut(&mut font_engine::FontEngine) -> font_engine::FontCompute<T>,
    ) -> io::Result<T> {
        loop {
            let result = self.document.DocumentFontInputs().engine.with_mut(&mut compute);
            match result {
                font_engine::FontCompute::Ready(value) => return Ok(value),
                font_engine::FontCompute::Error(error) => {
                    return Err(io::Error::other(format!("drag label font: {error:?}")));
                }
                font_engine::FontCompute::Pending(pending) => self
                    .system_fonts
                    .borrow_mut()
                    .CompletePending(pending, &mut self.document.constraints.borrow_mut())
                    .map_err(|error| io::Error::other(format!("drag label font: {error:?}")))?,
            }
        }
    }
}
impl DragLabelFontContext for DragFontContext<'_> {
    type Error = io::Error;
    fn Metrics(
        &self,
        description: &font_engine::description::FontDescription,
    ) -> io::Result<font_engine::description::FontMetrics> {
        self.Compute(|engine| engine.GetMetrics(description, engine.Query().ContextVersion()))
    }
    fn Shape(
        &self,
        text: &[u16],
        description: &font_engine::description::FontDescription,
        direction: foundation::TextDirection,
        bidi: bool,
    ) -> io::Result<font_engine::embedder::PlainTextPaint> {
        self.Compute(|engine| {
            font_engine::embedder::PlainTextPainter::Shape(
                engine,
                text,
                description,
                direction,
                bidi,
            )
        })
    }
}
