//! Resolution modules exposed through the Style facade.
pub use matching::{cascade_origin, match_flags, match_result, media_query_result};
pub use ::resolver::{
    cascade_expansion, cascade_filter, cascade_map, cascade_priority, css_to_style_map,
    element_style_resources, matched_properties_cache, position_repeat_application,
    selector_filter_parent_scope, style_builder_converter, style_cascade, style_resolver,
    style_resolver_state,
};
pub use style_sheets::style_resolver_utils;

pub(crate) mod document_cascade;
pub mod style_adjuster;
pub mod style_builder;
