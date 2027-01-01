//! WebAPI topic: Blink core/timing WindowPerformance and its event-timing
//! environment (crate `interaction_event_timing`).

pub use interaction_event_dispatch::performance_event_timing::PerformanceEventTiming;
pub use interaction_event_dispatch::timing::IEventTimingEngine;
pub use interaction_event_timing::performance_timeline_entry_id_generator::PerformanceRandom;
pub use interaction_event_timing::window_performance::{
    EventTimingEnvironment, WindowPerformance, WindowPerformanceEffect,
};
