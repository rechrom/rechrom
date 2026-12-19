//! The Page callbacks of the animation area (crates/script/webapi/README.md
//! "Doors only for backward edges"): the Document's AnimationEngine is
//! owned by the Page, which applies the style samples an operation produces
//! to the Document (the Animation cascade bucket) and schedules the frame
//! the engine requests.

use animation::script_animation::ScriptAnimations;
use animation::CSSAnimationObjects;

/// The Document's AnimationEngine, lent to the area for one operation.
pub trait AnimationHost {
    /// Run `operation` on the Document's script animations with the
    /// animation clock at the current time (AnimationClock::CurrentTime's
    /// dynamic update outside frames); afterwards the Page applies the
    /// samples the operation produced (the target's animation style, as
    /// Element::SetNeedsAnimationStyleRecalc) and requests the next frame
    /// while an animation needs one.
    fn Run(&self, operation: &mut dyn FnMut(&mut ScriptAnimations));
    /// Run `operation` on the Document's CSSAnimation / CSSTransition
    /// objects (the CSS engine's animations,
    /// `AnimationEngine::RunCSSAnimationObjects`); afterwards the Page
    /// applies the output (animation style, events, the next frame) and the
    /// compositor half of a changed animation
    /// (Animation::UpdateCompositorAnimation...).
    fn RunCSS(&self, operation: &mut dyn FnMut(&mut CSSAnimationObjects<'_>));
    /// Document::UpdateStyleAndLayoutTreeForElement for `node` before its
    /// underlying (neutral keyframe) values are read; for a node that is not
    /// an element (the Document) the Document's style update
    /// (Document::UpdateStyleAndLayoutTree, which CSSAnimation::playState /
    /// pending and getAnimations run first).
    fn UpdateStyle(&self, node: u64);
}
