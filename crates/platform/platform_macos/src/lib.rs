//! Native macOS services for the embedding.
#![cfg(target_os = "macos")]
#![allow(non_snake_case)]

#[cfg(feature = "desktop")]
pub mod display;

#[cfg(feature = "desktop")]
pub mod devtools_window;
pub mod system_font_provider;
pub mod thread_priority;
pub mod timer_queue;
pub mod video_frame_decoder;
pub mod vsync;
