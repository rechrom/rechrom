use cc_raster::ui_resource::{HostUICanvas, HostUISourceBitmap, HostUISurface};
use gfx::geometry::Size;
use raster::{IRasterEngine, RasterEngine, RasterOutput, RasterRequest};
use std::sync::Arc;

#[test]
fn translated_ui_source_image_draws_into_real_surface() {
    let engine: Arc<dyn IRasterEngine> = Arc::new(RasterEngine::new(
        71,
        Default::default(),
        Default::default(),
    ));
    let info = |size| match engine.Raster(RasterRequest::UiInfo(size)).unwrap() {
        RasterOutput::UiInfo(info) => info,
        _ => panic!("expected image info"),
    };
    let source_info = info(Size::new(1, 1));
    let source_pixels = [17, 43, 91, 255];
    let RasterOutput::UiBitmap(mut bitmap) = engine.Raster(RasterRequest::UiBitmap).unwrap() else {
        panic!("expected source bitmap")
    };
    bitmap.setInfo(source_info.clone(), source_info.min_row_bytes);
    bitmap.setPixels(&source_pixels);
    let image = bitmap.asImage();

    let target_info = info(Size::new(2, 2));
    let mut surface = engine
        .Raster(RasterRequest::UiSurface {
            info: target_info,
            pixels: None,
        })
        .unwrap()
        .IntoSurface()
        .unwrap()
        .expect("translated UI raster surface");
    {
        let canvas = surface.getCanvas();
        canvas.clearTransparent();
        canvas.drawImage(&image, 1.0, 1.0);
    }
    let pixels = surface.peekPixels().pixels;
    assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
    assert_eq!(&pixels[12..16], &source_pixels);
}
