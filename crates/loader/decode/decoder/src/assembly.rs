//! Default choices for Page and standalone callers.
use crate::{BitmapDecodeEngine, DecodeEngine, DocumentImageEngine, WebFontEngine};
use decode_contracts::{
    DecodeServices, IBitmapDecodeEngine, IDecodeEngine, IDocumentImageEngine, IWebFontEngine,
};
use std::{rc::Rc, sync::Arc};

/// Direct children of a Page decoder. An embedding can select either image
/// engine independently. DecodeServices selects the built-in pair.
pub struct DecodeParts {
    pub bitmap: Box<dyn IBitmapDecodeEngine>,
    pub documents: Box<dyn IDocumentImageEngine>,
    pub web_fonts: Option<Arc<dyn IWebFontEngine>>,
    pub video_frame_decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    pub bitmap_rasterizer: Option<Rc<dyn image_resource::ImageBitmapRasterizer>>,
    pub executor: Option<Arc<dyn executor::Executor>>,
}

impl From<DecodeServices> for DecodeParts {
    fn from(services: DecodeServices) -> Self {
        Self {
            bitmap: Box::new(BitmapDecodeEngine::new(services.bitmap_decoder)),
            documents: Box::new(DocumentImageEngine::new(services.document_image_decoder)),
            web_fonts: services.web_fonts,
            video_frame_decoder: services.video_frame_decoder,
            bitmap_rasterizer: services.bitmap_rasterizer,
            executor: services.executor,
        }
    }
}

pub fn default_decode_engine(services: DecodeServices) -> Rc<dyn IDecodeEngine> {
    Rc::new(DecodeEngine::new(services))
}

impl Default for DecodeEngine {
    /// Standalone loaders use the standard web font decoder.
    fn default() -> Self {
        Self::new(DecodeServices {
            web_fonts: Some(Arc::new(WebFontEngine)),
            ..Default::default()
        })
    }
}
