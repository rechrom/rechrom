//! Subscriptions for widget updates after layout and from frame timers.
//! The registry stores only lifetimes. Each policy keeps its own slots and
//! its original typed listener. Delivery never borrows a mutable list.
use std::rc::{Rc, Weak};

/// The widget or its child owns the sole strong reference. Never upgrade
/// during delivery: a listener can cancel itself before nested dispatch.
#[must_use = "retain the registration until delivery should stop"]
pub struct WidgetUpdateRegistration {
    _lifetime: Rc<()>,
}

/// One listener per widget policy. A child can own each path separately
/// or return one registration for both paths to its parent.
#[derive(Default)]
pub struct WidgetUpdateRegistry {
    post_layout: Weak<()>,
    timer: Weak<()>,
}

impl WidgetUpdateRegistry {
    pub fn Register(&mut self) -> WidgetUpdateRegistration {
        let registration = self.RegisterPostLayout();
        self.timer = self.post_layout.clone();
        registration
    }

    pub fn RegisterPostLayout(&mut self) -> WidgetUpdateRegistration {
        let lifetime = Rc::new(());
        self.post_layout = Rc::downgrade(&lifetime);
        WidgetUpdateRegistration {
            _lifetime: lifetime,
        }
    }

    pub fn RegisterTimer(&mut self) -> WidgetUpdateRegistration {
        let lifetime = Rc::new(());
        self.timer = Rc::downgrade(&lifetime);
        WidgetUpdateRegistration {
            _lifetime: lifetime,
        }
    }

    pub fn ListensForPostLayout(&self) -> bool {
        self.post_layout.strong_count() != 0
    }

    pub fn ListensForTimer(&self) -> bool {
        self.timer.strong_count() != 0
    }
}
