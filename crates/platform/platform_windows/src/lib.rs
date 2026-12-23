//! Native Windows services for the embedding.
#![cfg(target_os = "windows")]
#![allow(non_snake_case)]

#[cfg(feature = "desktop")]
pub mod display;

#[cfg(feature = "desktop")]
pub mod audio_output;
#[cfg(feature = "desktop")]
pub mod color_chooser;
#[cfg(feature = "desktop")]
pub mod cursor_screen_info;
#[cfg(feature = "desktop")]
pub mod file_chooser;
#[cfg(feature = "desktop")]
pub mod high_resolution_timer;
#[cfg(feature = "desktop")]
pub mod native_crash_report;
pub mod native_system_colors;
pub mod pointer_device;
pub mod system_font_provider;
pub mod thread_priority;
#[cfg(feature = "desktop")]
pub mod video_decoder;
