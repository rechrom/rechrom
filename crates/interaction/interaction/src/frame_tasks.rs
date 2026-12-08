//! The frame's [`FrameTaskQueue`]: the typed bodies of the tasks a frame's
//! Interaction posts on its FrameScheduler (EventHandler timers, scrollbar
//! timers, popover / dialog tasks, select restore and other closures), kept
//! under the handle the scheduler returned. Blink's task runner only holds
//! and fires a cancellable task whose body is core's
//! (TaskRunner::PostCancellableDelayedTask, task_handle.h); here the
//! embedder holds only the handle and runs it back through
//! `InteractionMutation::RunTask`, so no task payload crosses the door and
//! the embedder keeps no main/child task branches.
//!
//! The queue belongs to the frame's Interaction: its entries die with it
//! (a detached frame's tasks are discarded, as Blink's FrameScheduler drops
//! a detached frame's task queues).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! base/task/single_thread_task_runner.h, platform/scheduler/public/
//! post_cancellable_task.h (TaskHandle), platform/scheduler/public/
//! frame_scheduler.h.
#![allow(non_snake_case)]

use std::{cell::RefCell, collections::HashMap, io, time::Duration};

use crate::frame_host::FrameTask;
use interaction_hit_testing::frame::{
    FrameScheduler, FrameTaskHandle, FrameTaskType, InteractionFrameId,
};

/// One frame's posted task bodies, keyed by their scheduler handle.
#[derive(Default)]
pub struct FrameTaskQueue {
    tasks: RefCell<HashMap<FrameTaskHandle, FrameTask>>,
}

impl FrameTaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// FrameScheduler::GetTaskRunner(task_type)->PostCancellableDelayedTask:
    /// the scheduler takes the handle-only task; this queue keeps `task`
    /// under the handle it returned.
    pub fn Post(
        &self,
        scheduler: &dyn FrameScheduler,
        frame: InteractionFrameId,
        task_type: FrameTaskType,
        task: FrameTask,
        delay: Duration,
    ) -> io::Result<FrameTaskHandle> {
        let handle = scheduler.PostDelayedTask(frame, task_type, delay)?;
        self.tasks.borrow_mut().insert(handle, task);
        Ok(handle)
    }

    /// TaskHandle::Cancel: the body is dropped here and the scheduler forgets
    /// the handle.
    pub fn Cancel(
        &self,
        scheduler: &dyn FrameScheduler,
        frame: InteractionFrameId,
        handle: FrameTaskHandle,
    ) {
        let task = self.tasks.borrow_mut().remove(&handle);
        drop(task);
        scheduler.CancelTask(frame, handle);
    }

    /// The body of a due task, once (`InteractionMutation::RunTask`); None
    /// when it was cancelled or already ran.
    pub fn Take(&self, handle: FrameTaskHandle) -> Option<FrameTask> {
        self.tasks.borrow_mut().remove(&handle)
    }

    /// Whether a body is pending under `handle`.
    pub fn IsPending(&self, handle: FrameTaskHandle) -> bool {
        self.tasks.borrow().contains_key(&handle)
    }

    /// LocalFrame::Detach / a new Document: every pending body is dropped
    /// (their handles run nothing afterwards).
    pub fn Clear(&self) {
        let tasks = std::mem::take(&mut *self.tasks.borrow_mut());
        drop(tasks);
    }
}
