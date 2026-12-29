//! Native macOS services for the embedding.
#![cfg(target_os = "macos")]
#![allow(non_snake_case)]

#[cfg(feature = "desktop")]
pub mod display;

pub mod thread_priority;
pub mod timer_queue;
pub mod video_frame_decoder;
pub mod vsync;
