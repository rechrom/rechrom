//! Select the InlineItems that fit one line and measure intrinsic widths.
//! Inline supplies the per-pass breaker and owns the resulting line box.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod engine;
mod hyphen_result;
pub mod initial_letter_utils;
pub mod item_result;
pub mod justification_utils;
pub mod leading_floats;
pub mod line_break_candidate;
pub mod line_break_point;
pub mod line_breaker;
pub mod line_info;
pub mod line_utils;
mod measure;
pub mod node;
pub mod ruby_column;
mod ruby_utils;

pub use engine::{ILineLayoutEngine, LineLayoutEngine, LineLayoutParams};

use layout_base::{
    block_break_token, fragment_item, inline_break_token, inline_cursor, inline_items_data,
    layout_result, logical_fragment, logical_line_item, physical_box_fragment,
};
