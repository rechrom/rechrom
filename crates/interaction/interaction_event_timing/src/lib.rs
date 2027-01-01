//! Blink WindowPerformance, responsiveness metrics and presentation feedback.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod time_clamper;

pub mod event_timing;
pub use interaction_event_dispatch::performance_event_timing;
pub mod performance_timeline_entry_id_generator;
pub mod responsiveness_metrics;
pub mod window_performance;

pub mod widget_presentation_timing;
