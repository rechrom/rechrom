//! The SVG shape geometry projections shared by LayoutTreeBuilder and Style.
//! They read only the live DOM and its ComputedStyle owners, so they live
//! below Layout and Style; `dom::layout_mapping` (the LayoutTreeBuilder host
//! above Layout) re-exports them. SVG resources (clip paths, masks, filters,
//! paint servers) are built by their resource LayoutObjects, not here.

#![allow(non_snake_case)]

pub mod svg_mask_shape;
pub mod svg_shape_data;

pub use svg_mask_shape::SVGMaskShape;
pub use svg_shape_data::SVGShapeDataForResourceNode;
