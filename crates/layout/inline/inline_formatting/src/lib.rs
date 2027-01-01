//! Prepare inline items and serve their editing queries.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod editing;
mod empty_offset_mapping_builder;
mod engine;
mod item;
mod items_builder;
mod node;
mod offset_mapping_builder;
mod segmentation;
mod shaping;
mod text_auto_space;
mod transformed_string;

pub use engine::InlineFormattingEngine;

use layout_base::{inline_items_data, layout_counter, layout_text_fragment, offset_mapping};
