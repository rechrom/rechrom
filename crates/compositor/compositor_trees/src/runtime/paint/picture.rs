//! gfx AxisTransform2d for the impl-side recording values. The values and
//! their PictureLayerImpl reads live in layerize_commit::paint (cc/paint) and
//! cc_raster; the micro-benchmark and the main Layer service bundle in
//! layerize::runtime::paint.
// gfx::AxisTransform2d is a cc/gfx shared value.
pub use compositor_values::axis_transform2d::RasterTransform;
