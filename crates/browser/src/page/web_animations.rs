//! The Page's door for the Web Animations API (`webapi::AnimationHost`,
//! the animation area's `doors::AnimationHost`): script operations run on
//! the Document's AnimationEngine (its script animations) at the current
//! DOMHighResTimeStamp, and the samples they produce are applied to the
//! Document as animation style (Element::SetNeedsAnimationStyleRecalc),
//! with the next frame requested while an animation needs one.

use super::PageState;
use std::rc::{Rc, Weak};

pub(super) struct PageAnimationHost {
    pub(super) state: Weak<PageState>,
}

impl webapi::AnimationHost for PageAnimationHost {
    fn Run(
        &self,
        operation: &mut dyn FnMut(&mut animation::script_animation::ScriptAnimations),
    ) {
        let Some(state) = self.state.upgrade() else {
            return;
        };
        // AnimationClock::CurrentTime's dynamic update reads the Window's
        // clock (the DOMHighResTimeStamp of now).
        let now = state.window_performance_timing.Now();
        let output = state
            .animation_engine
            .borrow_mut()
            .RunScriptAnimations(now, operation);
        state.ApplyAnimationOutput(output);
    }

    /// Document::UpdateStyleAndLayoutTreeForElement for `node` (the CSS
    /// area's `update_style` door).
    fn UpdateStyle(&self, node: u64) {
        let Some(style) = self.state.upgrade() else {
            return;
        };
        style.ResolveStyles();
        let mut document = style.document.borrow_mut();
        let Some(index) = document.GetDocument().FindNodeById(node) else {
            return;
        };
        crate::style_services::EnsureComputedStyleForNode(
            &mut style.style_engine.borrow_mut(),
            &mut document,
            &style.constraints.borrow(),
            style.preferred_color_scheme.get(),
            style.forced_colors.get(),
            index,
        );
    }
}

impl PageState {
    /// The Document's AnimationEngine door.
    pub(super) fn WebAnimationHost(self: &Rc<Self>) -> Rc<dyn webapi::AnimationHost> {
        Rc::new(PageAnimationHost {
            state: Rc::downgrade(self),
        })
    }
}
