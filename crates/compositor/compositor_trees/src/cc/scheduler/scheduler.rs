pub use compositor_scheduler::scheduler::{FrameSkippedReason, SchedulerClient};

pub type Scheduler = compositor_scheduler::scheduler::Scheduler<FacadeSchedulerTypes>;

/// The concrete SubmitInfo and FrameTimingDetails the cc::Scheduler and
/// CompositorFrameReportingController run on: compositor_scheduler is a leaf
/// package and names neither impl-side metrics value.
pub struct FacadeSchedulerTypes;

pub type SubmitInfo =
    crate::cc::metrics::submit_info::SubmitInfo<crate::runtime::input::EventMetricsSet>;

impl compositor_scheduler::scheduler_host::SchedulerTypes for FacadeSchedulerTypes {
    type SubmitInfo = SubmitInfo;
    type FrameTimingDetails = crate::runtime::metadata::FrameTimingDetails;
}
