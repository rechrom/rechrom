//! Embedding clock shared by Page dispatch and queued native input. Source
//! TimeTicks remains a value; this adapter alone maps the host Instant domain.
use crate::base::time::time::TimeTicks;
use std::{sync::OnceLock, time::Instant};

pub struct HostEventClock;
// Kept: embedder service (base::TickClock), impls HostEventClock here and the Page's compositor executor in browser.
pub trait HostInputClock: Send + Sync {
    fn TimeForInstant(&self, instant: Instant) -> TimeTicks;
}
impl HostEventClock {
    pub fn TimeForInstant(instant: Instant) -> TimeTicks {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        let origin = *ORIGIN.get_or_init(Instant::now);
        let micros = if instant >= origin {
            i64::try_from(instant.duration_since(origin).as_micros()).unwrap_or(i64::MAX - 1)
        } else {
            -i64::try_from(origin.duration_since(instant).as_micros()).unwrap_or(i64::MAX - 1)
        };
        TimeTicks::FromInternalValue(micros.saturating_add(1))
    }
}
// Page dispatch reads this clock as Blink's EventClock; that impl lives with
// the trait in `interaction_event_dispatch` (core/dom/events/event.rs).
impl HostInputClock for HostEventClock {
    fn TimeForInstant(&self, instant: Instant) -> TimeTicks {
        HostEventClock::TimeForInstant(instant)
    }
}
