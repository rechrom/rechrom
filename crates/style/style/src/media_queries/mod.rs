//! Blink media-query values, parsing and MediaQueryEvaluator live in the sheet
//! layer (`style_sheets::media_queries`); this facade module re-exports them and
//! adds the container-query evaluation that reads computed custom properties
//! (ContainerQueryEvaluator's style() and anchored() features).
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
pub use style_sheets::media_queries::*;

pub mod media_query_container;
pub mod production_container_query;
