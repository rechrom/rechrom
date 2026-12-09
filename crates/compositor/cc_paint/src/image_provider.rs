//! cc/paint image provider values (ImageProvider::ScopedResult,
//! DecodedDrawImage) through which raster playback reaches decoded images.
use super::{CpuDrawImage, CpuFilterQuality, CpuPaintRecord, CpuWorkletInput};
use compositor_values::shared_image_format::SharedImageFormat;

pub trait CpuDecodedImageLease: Send {
    fn size(&self) -> crate::geometry::Size;
    fn format(&self) -> &SharedImageFormat;
    fn row_bytes(&self) -> usize;
    fn pixels(&self) -> &[u8];
    // Source: cc/paint/decoded_draw_image.h:75-87. These belong to the actual
    // decoded allocation, not guesses from requested size or cache identity.
    fn scale_adjustment(&self) -> crate::geometry::SizeF;
    // Source SkSize is signed: subrect cache entries use (-src.x, -src.y).
    // Vector2dF preserves that contract; gfx::SizeF clamps negatives to zero.
    fn src_rect_offset(&self) -> crate::geometry::Vector2dF;
    fn filter_quality(&self) -> CpuFilterQuality;
}
pub enum CpuScopedRasterResult {
    Decoded(Box<dyn CpuDecodedImageLease>),
    Record(CpuPaintRecord),
    Unavailable,
}
pub trait CpuImageProvider {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult;
}
pub trait CpuWorkletImageProvider {
    fn GetPaintRecordResult(&mut self, input: &CpuWorkletInput) -> CpuScopedRasterResult;
}
pub struct CpuPlaybackImageProvider(pub Box<dyn CpuImageProvider + Send>);
pub struct CpuWorkletProvider(pub Box<dyn CpuWorkletImageProvider + Send>);
pub struct RasterImageProviderRef<'a>(pub &'a mut dyn CpuImageProvider);
impl CpuImageProvider for RasterImageProviderRef<'_> {
    fn GetRasterContent(&mut self, image: &CpuDrawImage) -> CpuScopedRasterResult {
        self.0.GetRasterContent(image)
    }
}
