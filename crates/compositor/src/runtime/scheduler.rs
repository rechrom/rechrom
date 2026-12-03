//! Production construction of the canonical scheduler. This module creates no
//! clock, task runner, thread or metrics owner. The Page supplies independent
//! external capabilities and a fresh borrowed client for every synchronous call.
use crate::{
    adapter::scheduler_host::{CompositorFrameReportingController, SchedulerHost},
    cc::{
        metrics::compositor_timing_history::CompositorTimingHistory,
        scheduler::{
            scheduler::{Scheduler, SchedulerClient},
            scheduler_settings::SchedulerSettings,
        },
    },
};
use std::sync::{Arc, Mutex};

/// Scheduler::new keeps the Classic/Headless/Webview/Slim source branch
/// (cc/scheduler/scheduler.cc:66-77). No scheduler/client pointer is retained
/// by an embedding wrapper.
pub fn CreateScheduler(
    client: &mut dyn SchedulerClient<Types = crate::adapter::scheduler_host::FacadeSchedulerTypes>,
    settings: &SchedulerSettings,
    layer_tree_host_id: i32,
    host: Arc<dyn SchedulerHost>,
    timing_history: Arc<Mutex<CompositorTimingHistory>>,
    reporting: Arc<
        dyn CompositorFrameReportingController<
            crate::adapter::scheduler_host::FacadeSchedulerTypes,
        >,
    >,
) -> Scheduler {
    Scheduler::new(
        client,
        settings,
        layer_tree_host_id,
        host,
        timing_history,
        reporting,
    )
}

// A production, non-test type assertion for this actual constructor. Keeping
// the function pointer typed makes changes to native ownership/call-scoped
// client signatures fail normal library compilation.
const _: fn(
    &mut dyn SchedulerClient<Types = crate::adapter::scheduler_host::FacadeSchedulerTypes>,
    &SchedulerSettings,
    i32,
    Arc<dyn SchedulerHost>,
    Arc<Mutex<CompositorTimingHistory>>,
    Arc<
        dyn CompositorFrameReportingController<
            crate::adapter::scheduler_host::FacadeSchedulerTypes,
        >,
    >,
) -> Scheduler = CreateScheduler;
