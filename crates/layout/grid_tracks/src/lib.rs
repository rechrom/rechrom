//! Grid and Grid Lanes share line resolution, item sizing and track geometry.
//! Each algorithm owns its placement order and supplies item contributions.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod baselines;
pub mod contributions;
pub mod gaps;
pub mod groups;
mod item_data;
pub mod items;
pub mod lanes;
pub mod lines;
pub mod positioned;
mod names;
mod track_data;
pub mod track_sizing;
pub mod track_style;
pub mod tracks;
