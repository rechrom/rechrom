//! WebAPI topic: Blink core/timing WindowPerformance and its event-timing
//! environment (crate `interaction_default`).

pub use interaction_default::core::timing::performance_timeline_entry_id_generator::PerformanceRandom;
pub use interaction_default::core::timing::window_performance::{
    EventTimingEnvironment, WindowPerformance, WindowPerformanceEffect,
};
