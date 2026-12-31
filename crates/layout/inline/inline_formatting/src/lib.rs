//! Inline measurement, paragraph contexts, line layout and editing offsets.
//! One implementation owns the context type used during the callback into
//! the block container. Node-specific state is borrowed for each call.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod algorithm;
mod box_state;
mod context;
mod empty_offset_mapping_builder;
mod hyphen_result;
mod initial_letter_utils;
mod item;
mod item_result;
mod item_segment;
mod items_builder;
mod justification_utils;
mod leading_floats;
mod line_box_fragment_builder;
mod line_break_candidate;
mod line_break_point;
mod line_breaker;
mod line_info;
mod line_info_list;
mod line_truncator;
mod line_utils;
mod line_widths;
mod logical_line_builder;
mod node;
mod offset_mapping_builder;
mod paragraph_line_breaker;
mod physical_line_box_fragment_builder;
mod ruby_column;
mod ruby_utils;
mod score_line_break_context;
mod score_line_breaker;
mod text_auto_space;
mod text_diff_range;
mod text_fit_utils;
mod transformed_string;

mod engine;
pub use engine::InlineFormattingEngine;

use layout_base::{
    block_break_token, box_fragment_builder, break_token, fragment_builder, fragment_item,
    fragment_items_builder, inline_break_token, inline_cursor, inline_items_data, layout_counter,
    layout_result, layout_text_fragment, logical_box_fragment, logical_fragment,
    logical_line_container, logical_line_item, offset_mapping, physical_box_fragment,
    physical_fragment, physical_line_box_fragment,
};
