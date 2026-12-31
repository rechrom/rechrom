//! Blink PaintLayer hit traversal and its accumulated transform state.
//! The frame and fragment owners live in interaction_hit_testing_core.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/paint/paint_layer.cc:1039-1116,1277-2042.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod hit_testing_transform_state;
mod paint_layer_hit_test;

pub struct HitTestTraversalEngine;
