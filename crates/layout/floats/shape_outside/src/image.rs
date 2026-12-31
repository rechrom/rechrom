#![allow(non_snake_case)]

use foundation::UnsupportedLayout;
use layout_base::internal::layout_input::PaintImage;
use layout_base::internal::shapes::shape_image_services::CurrentShapeImageResolver;

// cpp: layoutng_float/shape_image_services.cc:8-19
pub fn CurrentShapeImage(resource_id: u64) -> *const PaintImage {
    let resolver = CurrentShapeImageResolver().unwrap_or_else(|| {
        std::panic::panic_any(UnsupportedLayout::new(
            "shape image lookup requires Layout's FrameLayoutState",
        ))
    });
    let image = unsafe { &*resolver }.Resolve(resource_id);
    if image.is_null() {
        std::panic::panic_any(UnsupportedLayout::new(
            "shape-outside image is missing from FrameLayoutState::images",
        ));
    }
    image
}
