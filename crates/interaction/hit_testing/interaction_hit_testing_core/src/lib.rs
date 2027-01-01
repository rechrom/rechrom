//! Chromium hit-test values and traversal over borrowed resident geometry.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod core;
pub mod platform;
pub mod ui;

pub mod resident;
pub mod prepared;

/// The borrowed per-query FrameView, the frame tree and the FrameHost doors.
pub mod frame;
