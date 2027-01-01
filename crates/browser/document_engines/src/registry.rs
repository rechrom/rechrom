use layout::LayoutRegistry;

// Shared Layout registry; missing source package slots retain source
// capability errors, and are not replaced with generic boxes.
pub fn CreateLayoutRegistry() -> LayoutRegistry {
    layout::CreateLayoutRegistry(layout::LayoutOptions::with_geometry(
        Box::new(paint_skia::svg_shape_path::CreateSvgShapePath),
        std::sync::Arc::new(paint_skia::shape_coverage::ShapeCoverageEngine),
    ))
}
