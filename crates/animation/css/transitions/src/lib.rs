#![allow(non_snake_case)]

//! Running CSS transitions for one document.
mod engine;
pub use animation_data::{
    CSSTransitionPropertyUpdate, CSSTransitionTiming, ElementCSSTransitionUpdate,
};
pub use engine::{
    CSSTransitionEngine, CSSTransitionObject, ICSSTransitionEngine, TransitionSample,
};
pub use playback::{CSSAnimationPlayback, CSSPlaybackMut};
