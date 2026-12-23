//! Native Linux services for the embedding.
#![cfg(target_os = "linux")]
#![allow(non_snake_case)]

#[cfg(feature = "desktop")]
pub mod display;

pub mod memory;
pub mod pointer_device;
pub mod system_font_provider;
pub mod thread_priority;
