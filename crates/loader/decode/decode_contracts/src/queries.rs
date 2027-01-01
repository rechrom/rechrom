//! Borrow the selected Page decoder for a single read. The caller retains
//! only the requested resource or service, never the engine's image table.
use crate::DeferredImageDecoder;
use image_resource::ImageId;
use std::{rc::Rc, sync::Arc};
use web_font_base::IWebFontEngine;

/// FontResource::BackgroundFontProcessor (font_resource.cc:81–109,
/// 197–226). The engine selects the codec and the task runner. The
/// requesting fetch context submits the work and validates its output.
pub struct FontDecodeServices<'a> {
    pub codec: Option<Arc<dyn IWebFontEngine>>,
    pub executor: Option<&'a dyn executor::Executor>,
}

pub trait DecodeQueries {
    /// Before binding, None leaves this slot open for the host.
    fn BitmapTypes(&self) -> Option<&'static [&'static str]>;
    fn HasVideoFrameDecoder(&self) -> bool;
    /// A frame-only provider may keep the pixels it produced. Fetch supplies
    /// the allocator for either the retained frame or its replacement source.
    fn DeferredFromFrame(
        &self,
        frame: &image_codec::DecodedImage,
        encoded: &image_resource::EncodedImageData,
        mime_type: &str,
    ) -> Option<DeferredImageDecoder>;
    fn ImageBitmapProvider(
        &self,
        resource_id: ImageId,
    ) -> Option<Rc<dyn image_resource::ImageBitmapProvider>>;
    fn FontServices(&self) -> FontDecodeServices<'_>;
    fn HasDocumentImage(&self, resource_id: ImageId) -> bool;
    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool;
}
