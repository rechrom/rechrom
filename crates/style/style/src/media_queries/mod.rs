//! Blink media-query values, parsing and MediaQueryEvaluator live in the sheet
//! layer (`style_sheets::media_queries`); the container-query evaluation that
//! reads computed custom properties (ContainerQueryEvaluator's style() and
//! anchored() features) lives in `style_resolve::media_queries`. This facade
//! module re-exports both.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
pub use style_sheets::media_queries::*;

pub use style_resolve::media_queries::{media_query_container, production_container_query};
