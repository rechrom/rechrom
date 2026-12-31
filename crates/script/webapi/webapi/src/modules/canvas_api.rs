//! Canvas IDL supplements. Each registration installs its signature dependencies
//! once, whether selected individually or through the embedding's preset.
use super::{WebApiFeature, WebApiFeatures, WebApiRegistry};
use webapi_bindings::bootstrap::CanvasModules;
use webapi_canvas::idl;

pub struct ImageData;
pub struct ImageBitmap;
pub struct OffscreenCanvas;
pub struct CanvasEncoding;
pub struct Canvas2D;

impl ImageData {
    pub const AVAILABLE: bool = CanvasModules::AVAILABLE.image_data;
}

impl WebApiFeature for ImageData {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "ImageData is disabled in this build");
        if !registry.canvas_modules.image_data {
            registry.bindings(idl::IMAGE_DATA_INTERFACES, idl::IMAGE_DATA_BOOTSTRAP_SOURCE);
            registry.canvas_modules.image_data = true;
        }
    }
}

impl ImageBitmap {
    pub const AVAILABLE: bool = CanvasModules::AVAILABLE.image_bitmap;
}

impl WebApiFeature for ImageBitmap {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "ImageBitmap is disabled in this build");
        if !registry.canvas_modules.image_bitmap {
            registry.bindings(idl::IMAGE_BITMAP_INTERFACES, idl::IMAGE_BITMAP_BOOTSTRAP_SOURCE);
            registry.bindings(&[], webapi_window::bindings::IMAGE_BITMAP_FACTORY_BOOTSTRAP_SOURCE);
            registry.canvas_modules.image_bitmap = true;
        }
    }
}

impl OffscreenCanvas {
    pub const AVAILABLE: bool = CanvasModules::AVAILABLE.offscreen;

    pub fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().canvas_modules.offscreen
    }
}

impl WebApiFeature for OffscreenCanvas {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "OffscreenCanvas is disabled in this build");
        if !registry.canvas_modules.offscreen {
            ImageBitmap.install(registry); // transferToImageBitmap()
            registry.bindings(idl::OFFSCREEN_INTERFACES, idl::OFFSCREEN_BOOTSTRAP_SOURCE);
            registry.bindings(&[], idl::OFFSCREEN_TRANSFER_BOOTSTRAP_SOURCE);
            registry.canvas_modules.offscreen = true;
            install_offscreen_context(registry);
        }
    }
}

impl CanvasEncoding {
    pub const AVAILABLE: bool = CanvasModules::AVAILABLE.encoding;

    pub(super) fn install_with(registry: &mut WebApiRegistry, encoder: canvas::canvas_async_blob_creator::CanvasEncoder) {
        assert!(Self::AVAILABLE, "Canvas encoding is disabled in this build");
        if !registry.canvas_modules.encoding {
            OffscreenCanvas.install(registry);
            registry.bindings(&[], idl::CANVAS_ENCODING_BOOTSTRAP_SOURCE);
            registry.canvas_encoder = Some(encoder);
            registry.canvas_modules.encoding = true;
        }
    }
}

impl WebApiFeature for CanvasEncoding {
    fn install(self, registry: &mut WebApiRegistry) {
        Self::install_with(registry, canvas::canvas_async_blob_creator::BuiltinEncoder);
    }
}

impl Canvas2D {
    pub const AVAILABLE: bool = CanvasModules::AVAILABLE.drawing;

    pub fn installed(features: &WebApiFeatures) -> bool {
        Self::AVAILABLE && features.modules().canvas_modules.drawing
    }
}

impl WebApiFeature for Canvas2D {
    fn install(self, registry: &mut WebApiRegistry) {
        assert!(Self::AVAILABLE, "Canvas2D is disabled in this build");
        if !registry.canvas_modules.drawing {
            ImageData.install(registry); // createImageData(), getImageData(), putImageData()
            registry.bindings(idl::CANVAS_2D_INTERFACES, idl::CANVAS_2D_BOOTSTRAP_SOURCE);
            registry.canvas_modules.drawing = true;
            install_offscreen_context(registry);
        }
    }
}

// Whichever module is installed second supplies their shared context.
fn install_offscreen_context(registry: &mut WebApiRegistry) {
    if Canvas2D::AVAILABLE && OffscreenCanvas::AVAILABLE
        && registry.canvas_modules.drawing && registry.canvas_modules.offscreen
    {
        registry.bindings(idl::OFFSCREEN_2D_INTERFACES, idl::OFFSCREEN_2D_BOOTSTRAP_SOURCE);
    }
}
