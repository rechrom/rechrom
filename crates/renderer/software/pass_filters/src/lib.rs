//! Filter software pass images and retain validated backdrop pixels.
#![allow(non_snake_case)]
mod engine;

pub use engine::RenderPassFilterEngine;
pub use software_contracts::{Backdrop, BackdropMask, Foreground, IRenderPassFilterEngine};
