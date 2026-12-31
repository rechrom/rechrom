#![allow(non_snake_case)]

//! The Window activates its document's selected Web Animations service.
mod engine;
mod keyframes;
mod objects;
mod timing;

/// The Web API and CSS playback share the document's existing object model.
pub mod script_animation {
    pub use crate::{keyframes::*, objects::*, timing::*};
}

pub use engine::{IWebAnimationEngine, ScriptAnimationSlot, WebAnimationEngine};
pub const WEB_ANIMATIONS_ENABLED: bool = foundation::WEB_MODULES.api.web_animations;
