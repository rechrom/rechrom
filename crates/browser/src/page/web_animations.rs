//! The Page's door for the Web Animations API (`webapi::AnimationHost`,
//! the animation area's `doors::AnimationHost`): script operations run on
//! the Document's AnimationEngine (its script animations) at the current
//! DOMHighResTimeStamp, and the samples they produce are applied to the
//! Document as animation style (Element::SetNeedsAnimationStyleRecalc),
//! with the next frame requested while an animation needs one.

use super::MainDocumentPage;
use std::rc::Rc;

pub(super) struct PageAnimationHost {
    /// The Document this door serves: a replaced main Document's door
    /// does nothing.
    pub(super) state: MainDocumentPage,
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
        let now = state.MainWindowPerformanceTiming().Now();
        let output = state
            .MainDocument().animation_engine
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
        let handle = {
            let current_main = style.MainDocument();
            let document = current_main.document.borrow();
            let document = document.GetDocument();
            document
                .FindNodeById(node)
                .map(|index| document.NodeHandle(index))
        };
        let Some(handle) = handle else {
            style.ResolveStyles();
            return;
        };
        style.UpdateStyleAndLayoutTreeForNode(handle);
    }
}

/// The Document's AnimationEngine door, for the main Document `state`.
pub(super) fn WebAnimationHost(state: MainDocumentPage) -> Rc<dyn webapi::AnimationHost> {
    Rc::new(PageAnimationHost { state })
}
