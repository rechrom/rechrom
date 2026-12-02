//! The sheet layer's CSS parser lives in `style_sheets::parser`; this facade
//! module re-exports it and keeps the parser tests that check parsed values
//! against StyleBuilder (`style_resolve`).
pub use style_sheets::parser::*;

// Parsed longhands must be accepted by StyleBuilder's Apply.
#[cfg(test)]
mod production_property_parser_test;
