//! The standalone Event time-stamp clock (moved from
//! crates/webapi/webapi/src/dom_bindings/services.rs). Page supplies its own
//! clock domain through `DOMBindingsHost::event_clock`; bindings without an
//! embedding override use a real local monotonic clock.
//! Chromium core/dom/events/event.cc Event::Event (platform_time_stamp_).

/// A monotonic clock starting at construction; `Now` is never zero.
pub struct StandaloneEventClock(std::time::Instant);
impl StandaloneEventClock {
    pub fn new() -> Self {
        Self(std::time::Instant::now())
    }
}
impl Default for StandaloneEventClock {
    fn default() -> Self {
        Self::new()
    }
}
impl interaction::dispatch::core::dom::events::event::EventClock for StandaloneEventClock {
    fn Now(&self) -> interaction::input::base::time::time::TimeTicks {
        interaction::input::base::time::time::TimeTicks::FromInternalValue(
            self.0.elapsed().as_micros().min((i64::MAX - 1) as u128) as i64 + 1,
        )
    }
}
