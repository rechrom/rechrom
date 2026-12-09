//! Task/clock dependency of translated notifier code. Posting is enqueue-only:
//! implementations must not run the supplied once closure within PostDelayedTask.
//! The owner supplies its existing executor and sequence validation; this module
//! creates neither an OS thread nor a timer.
// Source: base/task/sequenced_task_runner.h (the base task-runner interface
// cc posts to; shared by the tile manager and the impl host).
use scroll_animation::{TimeDelta, TimeTicks};
use std::sync::Arc;

pub type OnceClosure = Box<dyn FnOnce() + Send + 'static>;
pub type RepeatingClosure = Arc<dyn Fn() + Send + Sync + 'static>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskLocation {
    pub function: &'static str,
    pub file: &'static str,
    pub line: u32,
}
// Kept: base::SequencedTaskRunner virtual, impl in compositor_trees (the owner's executor)
pub trait SequencedTaskRunner: Send + Sync {
    fn PostDelayedTask(&self, location: TaskLocation, closure: OnceClosure, delay: TimeDelta);
    fn Now(&self) -> TimeTicks;
    fn CalledOnValidThread(&self) -> bool;
}
