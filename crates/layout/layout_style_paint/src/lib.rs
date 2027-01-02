//! ComputedStyle -> paint-value conversions read at paint time.
//!
//! Chromium painters read `ComputedStyle` directly. These pure value
//! functions convert the live `ComputedStyle` (borrowed through the painted
//! fragment) into the `paint_input_types` values Paint's property trees and
//! recorders consume, at the point Paint reads them; nothing is copied or
//! stored per fragment.
//! Shared CSS color resolution and viewport-unit metrics live with ComputedStyle.

#![allow(non_snake_case)]

// Link the layout facade (and layout_base's untranslated-symbol stubs) into the unit-test binary
// (layout_style declares extern functions MSVC link.exe must resolve).
#[cfg(test)]
extern crate layout as _;

pub mod scrollbar_metrics;
pub mod style_paint_values;
