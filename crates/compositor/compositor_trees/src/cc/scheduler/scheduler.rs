pub use compositor_scheduler::scheduler::{FrameSkippedReason, SchedulerClient};

pub type Scheduler =
    compositor_scheduler::scheduler::Scheduler<crate::adapter::scheduler_host::FacadeSchedulerTypes>;
