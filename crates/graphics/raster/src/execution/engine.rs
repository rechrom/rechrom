//! One provider serves cc tiles, UI resources, video and drag images. Sharing
//! its Arc preserves the command-buffer identity across these clients.
use super::*;

pub trait IRasterEngine:
    cc_raster::raster_buffer_provider::CompositorRasterProvider
    + cc_raster::ui_resource::UiRasterServices
    + 'static
{
    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        text: &[((f32, f32), font_engine::embedder::PlainTextPaint)],
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
    fn RasterizeDragImageRecord(
        &self,
        record: &cc_paint::CpuPaintRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &std::collections::BTreeMap<
            u32,
            canvas::child_paint_record::CanvasSnapshotReplacement,
        >,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
    fn CreateImmutableVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<RasterTransferableResource>;
}
impl IRasterEngine for super::RasterEngine {
    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        text: &[((f32, f32), font_engine::embedder::PlainTextPaint)],
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
        super::RasterEngine::RasterizeLinkDragImage(self, size, scale, text)
    }
    fn RasterizeDragImageRecord(
        &self,
        record: &cc_paint::CpuPaintRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &std::collections::BTreeMap<
            u32,
            canvas::child_paint_record::CanvasSnapshotReplacement,
        >,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
        super::RasterEngine::RasterizeDragImageRecord(
            self,
            record,
            layout_size,
            paint_offset,
            scale,
            opacity,
            snapshots,
        )
    }
    fn CreateImmutableVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<RasterTransferableResource> {
        super::RasterEngine::CreateImmutableVideoTransferableResource(self, frame)
    }
}
