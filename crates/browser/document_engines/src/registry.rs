use layout::LayoutRegistry;

// Shared Layout registry; missing source package slots retain source
// capability errors, and are not replaced with generic boxes.
pub fn CreateLayoutRegistry() -> LayoutRegistry {
    use layout::registry::{SvgLayoutEngine, SvgTextAttributesEngine, SvgTextLayoutEngine};

    layout::CreateLayoutRegistry(layout::LayoutOptions {
        paint: Some(std::sync::Arc::new(
            layout::registry::LayoutPaintEngine::default(),
        )),
        svg: foundation::WEB_MODULES.svg.map(|_| {
            std::sync::Arc::new(SvgLayoutEngine::new(
                Box::new(paint_skia::svg_shape_path::CreateSvgShapePath),
                Box::new(SvgTextAttributesEngine),
                Box::new(SvgTextLayoutEngine),
            )) as std::sync::Arc<dyn layout::registry::ISvgLayoutEngine>
        }),
        geometry: layout::registry::LayoutGeometry {
            shape_coverage: Some(std::sync::Arc::new(
                paint_skia::shape_coverage::ShapeCoverageEngine,
            )),
            path_measure: Some(std::sync::Arc::new(layout::registry::PathMeasureEngine)),
        },
    })
}
