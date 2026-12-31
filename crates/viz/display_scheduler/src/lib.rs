#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Window presentation deadlines and swap accounting.
pub mod client;
pub mod deadline;
pub mod engine;
pub use engine::{
    BeginFrameId, DisplayScheduler, DisplayScheduler as DisplaySchedulerEngine, FrameDeadlines,
    FrameTiming, IDisplaySchedulerEngine, PendingSwapParams, ScheduledFrame,
};
