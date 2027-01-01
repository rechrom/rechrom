//! WebAPI animation area (Blink third_party/blink/renderer/core/animation):
//! the Web Animations API objects over the Document's `animation` engine.
//!
//! Group 9c replaced the hand-written bootstrap script
//! (`webapi_bindings`' animation_webidl.js: its own easing, interpolation,
//! requestAnimationFrame loop and inline-style writes) with generated
//! bindings over the existing engine:
//!
//! - `idl/`: Chromium's animation, animation_effect, keyframe_effect,
//!   animation_timeline, document_timeline and the timing / options
//!   dictionaries (CSSNumberish trimmed to double, scroll-driven ranges
//!   commented out; each file's header names its adaptation), and
//!   css/css_animation, css/css_transition. build.rs binds Animation,
//!   CSSAnimation, CSSTransition, AnimationEffect, KeyframeEffect,
//!   AnimationTimeline and DocumentTimeline natively. CSSAnimation /
//!   CSSTransition objects are views of the CSS engine's animations and
//!   transitions (`animation::CSSAnimationObjects`, the door's `RunCSS`).
//! - [`window_animations`]: the Window store's Animation / KeyframeEffect /
//!   DocumentTimeline objects, their ready / finished promises, the
//!   AnimationPlaybackEvents queued as animation-frame events, the
//!   async-finish microtask and the members' routing; the facade
//!   implements its `AnimationStore`.
//! - [`effect_input`]: EffectInput::Convert (both keyframe forms) over the
//!   realm runtime; [`timing_input`]: TimingInput and ParseTimingFunction.
//! - [`doors`]: the Page's AnimationEngine (`AnimationHost`). The timing
//!   model and the sampling into the Animation cascade bucket are the
//!   engine's (`animation::script_animation`).
//!
//! Dependencies: `webapi_bindings`, `javascript`, `interaction` (the Window
//! store's native objects and EventTargets), `animation`, `style`, `cssom`;
//! never `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

mod idl;
pub use animation::NotifyAnimationTaskStart;
pub mod bindings;
pub mod doors;
pub mod effect_input;
pub mod timing_input;
pub use animation::WEB_ANIMATIONS_ENABLED;
pub mod window_animations;

pub use window_animations::{AnimationStore, WindowAnimationState};
