#![allow(non_snake_case)]

//! Document animation assembly. Style delivers updates and the caller applies
//! the resulting mutations without lending the animation engine a DOM or Paint.
pub mod engine;
pub use animation_data::*;
pub use compositor_animations::{
    CompositorAnimationCandidate, CompositorAnimationKey, CompositorPropertyCurve,
    CompositorTransformCurve,
};
pub use css_animations::{
    compositor_planning as compositor_animations, objects as css_animation_objects,
    transitions as css_transitions, CSSAnimationObjectAccess, CSSAnimationObjectInfo,
    CSSAnimationObjectKind, CSSAnimationObjects, ImageAnimationSample,
};
pub use document_timeline::NotifyAnimationTaskStart;
pub use engine::{AnimationEngine, IAnimationEngine};
pub use web_animations::{script_animation, WEB_ANIMATIONS_ENABLED};
/// Only stylesheet-driven effects need the CSS animation state and the
/// compositor bindings it produces. Script effects share the document clock.
pub const CSS_ANIMATIONS_ENABLED: bool = style_values::css_registry::CSS_REGISTRY
    .Contains(style_values::css_registry::CSSModule::Animations);

pub const DOCUMENT_ANIMATIONS_ENABLED: bool = CSS_ANIMATIONS_ENABLED || WEB_ANIMATIONS_ENABLED;

/// Inject only direct children. The CSS base assembles its two children.
pub mod embedder {
    pub use crate::{AnimationEngine, IAnimationEngine};
    pub use css_animations::compositor_planning::*;
    pub use css_animations::transitions::{
        CSSTransitionEngine, CSSTransitionObject, ICSSTransitionEngine, TransitionSample,
    };
    pub use css_animations::{
        CSSAnimationContext, CSSAnimationEngine, CSSAnimationObjectState, CSSAnimationPlayback,
        CSSPlaybackMut, ICSSAnimationEngine,
    };
    pub use document_timeline::{AnimationTimelineEngine, DocumentTime, IAnimationTimelineEngine};
    pub use web_animations::{IWebAnimationEngine, ScriptAnimationSlot, WebAnimationEngine};
}
#[cfg(test)]
mod tests;
