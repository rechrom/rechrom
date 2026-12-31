#![allow(non_snake_case, non_camel_case_types)]

mod engine;
pub use engine::{ISvgShapePathEngine, SvgLayoutEngine};
pub use layout_algo_svg_text::{ISvgTextLayoutEngine, SvgTextLayoutEngine};
pub use layout_algo_svg_text_attributes::{ISvgTextAttributesEngine, SvgTextAttributesEngine};

pub mod block_style;
pub mod layout_svg_foreign_object;
pub mod layout_svg_group;
pub mod layout_svg_hidden_container;
pub mod layout_svg_image;
pub mod layout_svg_inline;
pub mod layout_svg_inline_text;
pub mod layout_svg_resource_clipper;
pub mod layout_svg_root;
pub mod layout_svg_shape;
pub mod layout_svg_text;
pub mod layout_svg_text_path;
pub mod layout_svg_tspan;
pub mod subtree_content_transform_scope;
pub mod svg_length_functions;
pub mod svg_text_scale;

pub mod layout_svg_viewport_container;
mod svg_container_layout;
mod svg_viewport;

mod svg_text_visual_rect;
mod svg_visual_rect_mapping;

pub mod layout_svg_resource_container;
pub mod layout_svg_resource_filter;
pub mod layout_svg_resource_gradient;
pub mod layout_svg_resource_linear_gradient;
pub mod layout_svg_resource_marker;
pub mod layout_svg_resource_masker;
pub mod layout_svg_resource_paint_server;
pub mod layout_svg_resource_pattern;
pub mod layout_svg_resource_radial_gradient;

pub mod svg_resources;

mod svg_clip_content;

pub mod svg_effect_bounds;

mod svg_filter_builder;

mod svg_marker_data;

mod svg_length_context;
