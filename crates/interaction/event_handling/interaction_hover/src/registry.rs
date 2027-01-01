//! One widget has one hover policy. Each delivery calls the same injected
//! instance. The two subscriptions can end independently of that instance.
use crate::{HoverInput, IHoverEngine, IHoverTimerFrame, WebMouseEvent};
pub use interaction_input::platform::widget::input::widget_update::{
    WidgetUpdateRegistration as HoverRegistration, WidgetUpdateRegistry as HoverRegistry,
};

/// One subscriber can produce a synthetic move. The listener stays in
/// its original Box even if the two delivery paths have different owners.
pub struct HoverDispatch {
    listener: Box<dyn IHoverEngine>,
    events: HoverRegistry,
    _registration: Option<HoverRegistration>,
}

impl HoverDispatch {
    pub fn new(mut listener: Box<dyn IHoverEngine>) -> Self {
        let mut events = HoverRegistry::default();
        let registration = listener.RegisterHover(&mut events);
        Self {
            listener,
            events,
            _registration: registration,
        }
    }

    pub fn ListensForPostLayout(&self) -> bool {
        self.events.ListensForPostLayout()
    }
}

// The frame borrows the same narrow input interface for a timer and for
// a post-layout move. It has no access to subscription ownership.
impl IHoverEngine for HoverDispatch {
    fn RecomputeMouseHoverState(&self, input: &HoverInput<'_>) -> Option<WebMouseEvent> {
        // Obtaining the frame view may have reentered the embedding.
        if !self.ListensForPostLayout() {
            return None;
        }
        self.listener.RecomputeMouseHoverState(input)
    }

    fn HoveredElementDetached(&self, cursor_visible: bool) -> bool {
        if !self.events.ListensForTimer() {
            return false;
        }
        // The listener can unregister itself while handling detach.
        let schedule = self.listener.HoveredElementDetached(cursor_visible);
        schedule && self.events.ListensForTimer()
    }

    fn HoverTimerFired(&self, frame: &dyn IHoverTimerFrame) {
        if self.events.ListensForTimer() {
            self.listener.HoverTimerFired(frame);
        }
    }
}
