//! Shared immutable image metadata and the narrow live content lease.
//! The resource/DOM producer owns decoding and completion. Layout retains the
//! same lease identity; it never re-resolves an element's current URL.
use crate::ImageResourceMetadata;

/// Source ImageResourceContent reads required by LayoutImageResource.
/// Rc<dyn ImageResourceContentLease> retains the producer's original owner.
pub trait ImageResourceContentLease {
    // Source ImageResourceContent::HasImage/IsAutomaticUpgrade/Url. The
    // response/request identity remains with the original resource producer.
    fn HasImage(&self) -> bool;
    fn IsAutomaticUpgrade(&self) -> bool;
    fn Url(&self) -> String;
    fn Metadata(&self) -> Option<ImageResourceMetadata>;
    fn ErrorOccurred(&self) -> bool;
    fn IsLoading(&self) -> bool;
    /// Immutable current-frame value published by the decoded resource owner.
    /// Metadata-only producers cannot manufacture drawable content.
    fn ImageSnapshot(&self) -> Option<std::sync::Arc<crate::PaintImage>> {
        None
    }
    /// Image::AsSkBitmapForCurrentFrame and SVGImageForContainer use the
    /// decoded image's existing producer; the consumer receives pixels only.
    fn BitmapForCurrentFrame(
        &self,
        _container: Option<crate::DocumentImageBitmapRequest>,
    ) -> std::io::Result<crate::ImmutableImageBitmap> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "image bitmap producer is not configured",
        ))
    }
    fn ConcreteImageSize(
        &self,
        _multiplier: f32,
        _default_size: (f32, f32),
    ) -> std::io::Result<Option<(f32, f32)>> {
        Ok(None)
    }
}
/// ImageLoader::UpdateLayoutObject passes current content and completion.
/// Layout owns whether to keep its old cached image until this one completes.
#[derive(Clone)]
pub struct ImageResourceContentUpdate {
    pub content: Option<std::rc::Rc<dyn ImageResourceContentLease>>,
    pub complete: bool,
}
