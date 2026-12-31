#![allow(non_snake_case)]

//! Shared, borrowed CSSAnimation and CSSTransition playback state.
mod state;
pub use state::{CSSAnimationObjectState, CSSAnimationPlayback, CSSPlaybackMut};
