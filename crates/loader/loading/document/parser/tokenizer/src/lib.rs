//! The HTML tokenizer state machine. Streaming input and reusable token
//! storage retain their identity across parser and scanner calls.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod markup;
pub mod options;
pub mod tokenizer;

pub use html_input::{
    entities, entity_search, entity_table, preprocessor, stream as segmented_string,
};
pub use html_tokens::{buffer as literal_buffer, idioms, ranges, tags, token};
