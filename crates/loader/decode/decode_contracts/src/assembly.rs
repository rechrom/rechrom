//! Services installed before the Page shares its decoder with Fetch.
use image_codec::ImageDecoder;
use image_resource::DocumentImageDecoder;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use web_font_base::IWebFontEngine;

/// Capabilities supplied once by the embedding. A local decoder may
/// support synchronous images without a background decoder factory.
/// Missing web fonts disable both binary FontFace and network font data.
#[derive(Default)]
pub struct DecodeServices {
    pub bitmap_decoder: Option<Rc<RefCell<dyn ImageDecoder>>>,
    pub document_image_decoder: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
    pub web_fonts: Option<Arc<dyn IWebFontEngine>>,
    pub video_frame_decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    pub bitmap_rasterizer: Option<Rc<dyn image_resource::ImageBitmapRasterizer>>,
    pub executor: Option<Arc<dyn executor::Executor>>,
}
