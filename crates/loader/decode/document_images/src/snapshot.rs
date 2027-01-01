//! Hold the same live image for sizing and drawing a container snapshot.
use image_resource::DocumentImage;
use std::{cell::RefCell, io, rc::Rc};

pub(super) struct DecodedImageBitmapProvider {
    pub(super) rasterizer: Rc<dyn image_resource::ImageBitmapRasterizer>,
    pub(super) document: Option<Rc<RefCell<Box<dyn DocumentImage>>>>,
}
impl image_resource::ImageBitmapProvider for DecodedImageBitmapProvider {
    fn ConcreteImageSize(
        &self,
        image: &image_resource::PaintImage,
        mut multiplier: f32,
        default_size: (f32, f32),
    ) -> io::Result<Option<(f32, f32)>> {
        if !image.IsDocumentImage() {
            return Ok(None);
        }
        // StyleFetchedImage::ApplyImageResolution: SVG ignores image-set's
        // override resolution, but honors the real Content-DPR response.
        if let Some(dpr) = image.content_dpr {
            multiplier /= dpr as f32;
        }
        self.document
            .as_ref()
            .ok_or_else(|| io::Error::other("SVG sizing has no live image producer"))?
            .borrow()
            .concrete_image_size(multiplier, default_size)
    }
    fn BitmapForCurrentFrame(
        &self,
        image: &image_resource::PaintImage,
        container: Option<image_resource::DocumentImageBitmapRequest>,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        if !image.IsDocumentImage() {
            return self.rasterizer.Bitmap(image);
        }
        let request = container
            .ok_or_else(|| io::Error::other("SVG bitmap requires its container geometry"))?;
        let owner = self
            .document
            .as_ref()
            .ok_or_else(|| io::Error::other("SVG bitmap has no live image producer"))?;
        let frame = owner.borrow_mut().frame_for_container(request)?;
        self.rasterizer.Document(&frame)
    }
}
