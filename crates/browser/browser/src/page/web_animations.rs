//! The frame's door for the Web Animations API (`webapi::AnimationHost`,
//! the animation area's `doors::AnimationHost`): script operations run on
//! the frame's Document's AnimationEngine (its script animations) at the
//! frame Window's current DOMHighResTimeStamp, and the samples they produce
//! reach that Document as animation style (Element::
//! SetNeedsAnimationStyleRecalc), with the frame's next animation frame
//! requested while an animation needs one. The main frame's door is an
//! iframe's.

use super::FrameDocument;
use std::rc::{Rc, Weak};

pub(super) struct FrameAnimationHost {
    /// The Document this door serves: a replaced Document's door does
    /// nothing.
    document: Weak<FrameDocument>,
}

impl webapi::AnimationHost for FrameAnimationHost {
    fn Run(
        &self,
        operation: &mut dyn FnMut(&mut animation::script_animation::ScriptAnimations),
    ) {
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        // AnimationClock::CurrentTime's dynamic update reads the Window's
        // clock (the DOMHighResTimeStamp of now).
        let now = frame.window_performance_timing.borrow().Now();
        let output = doc
            .engines.animation
            .borrow_mut()
            .RunScriptAnimations(now, operation);
        page.ApplyFrameAnimationOutput(&frame, &doc, output);
    }

    /// CSSAnimation / CSSTransition operations on the frame's Document's
    /// AnimationEngine: the output reaches the Document like a CSS
    /// animation update's, and a changed compositor animation is cancelled
    /// or restarted (Animation::UpdateCompositorAnimation...) in the next
    /// lifecycle, as after CSSAnimations::MaybeApplyPendingUpdate.
    fn RunCSS(
        &self,
        operation: &mut dyn FnMut(&mut animation::CSSAnimationObjects<'_>),
    ) {
        if !animation::CSS_ANIMATIONS_ENABLED {
            return;
        }
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        // A retained Animation.currentTime can be read without a prior
        // getAnimations() or computed style flush in this task.
        page.UpdateAnimationTimingIfNeeded(&frame, &doc);
        let output = {
            let mut animations = doc.engines.animation.borrow_mut();
            let output = animations.RunCSSAnimationObjects(operation);
            animations.UpdateCompositorAnimations(&|time| page.compositor_executor.TimeTicks(time));
            output
        };
        page.ApplyFrameAnimationOutput(&frame, &doc, output);
    }

    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954)
    /// for `node` (the CSS area's `update_style` door): the frame's style
    /// update, then the element's ensured style when it is outside the flat
    /// tree (Element::EnsureComputedStyle).
    fn UpdateStyle(&self, node: u64) {
        let Some(doc) = self.document.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        page.UpdateFrameStyle(&frame, &doc);
        let mut document = doc.engines.document.borrow_mut();
        let element = {
            let owner = document.GetDocument();
            owner
                .FindNodeById(node)
                .and_then(|index| owner.NodeHandle(index).AsElement(owner))
        };
        let Some(element) = element else {
            return;
        };
        let mut heap_scope = foundation::LayoutHeapScope::new();
        doc.Style()
            .borrow_mut()
            .UpdateForElement(&mut document, element)
            .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
        heap_scope.DeferCollection();
    }
}

/// The Web Animations door of `document`'s frame (bound into the frame's
/// DOMBindingsHost when its Window installs).
pub(super) fn CreateFrameAnimationHost(
    document: &Rc<FrameDocument>,
) -> Option<Rc<dyn webapi::AnimationHost>> {
    let mut engine = document.engines.animation.borrow_mut();
    engine.EnableScriptAnimations();
    if !engine.HasScriptAnimations() {
        return None;
    }
    Some(Rc::new(FrameAnimationHost {
        document: Rc::downgrade(document),
    }))
}
