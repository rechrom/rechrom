//! requestIdleCallback / cancelIdleCallback and IdleDeadline (Chromium
//! core/scheduler/scripted_idle_task_controller.cc, idle_deadline.cc and
//! window_idle_tasks.idl at 6c1d401f).
//!
//! Routed: the controller is the Window's ScriptedIdleTaskController
//! supplement (`window_global::WindowGlobalScope::idle`). Its two task kinds are posted by the facade's Window task
//! turn, not here:
//!
//! - the "scheduler idle task" (ThreadScheduler::PostIdleTask): when the
//!   Window's event loop has an idle period, the facade takes
//!   [`ScriptedIdleTaskController::TakeSchedulerIdleTask`] with that period's
//!   deadline and invokes the callback with an IdleDeadline
//!   (`kCalledWhenIdle`);
//! - the timeout task (TaskType::kIdleTask, a cancelable delayed task): at
//!   [`ScriptedIdleTaskController::NextTimeoutDue`] the facade takes
//!   [`ScriptedIdleTaskController::TakeTimedOutTask`] and invokes it with a
//!   deadline of now (`kCalledByTimeout`).
//!
//! After an invocation the facade calls
//! [`ScriptedIdleTaskController::RemoveIdleTask`] (RunIdleTask keeps the task
//! in `idle_tasks_` while its callback runs so it stays traced).

use crate::idl::IdleDeadlineImpl;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::JavaScriptFunction;
use std::{
    any::Any,
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use webapi_bindings::idl::IDLResult;

/// ScriptedIdleTaskController::CallbackId (an IDL `long`).
pub type IdleCallbackId = i32;

/// IdleDeadline::CallbackType (idle_deadline.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleCallbackType {
    CalledWhenIdle,
    CalledByTimeout,
}

/// One registered callback (scripted_idle_task_controller.h IdleTask /
/// V8IdleTask).
struct IdleTask {
    callback: JavaScriptFunction,
    /// The timeout task's due time (`delayed_task_handle_`), when a
    /// positive timeout was requested.
    timeout_due: Option<Instant>,
    /// The timeout task's EnqueueOrder, taken when it becomes due.
    timeout_order: Option<u64>,
    /// `has_scheduler_idle_task_`.
    has_scheduler_idle_task: bool,
}

/// An idle callback to invoke: `callback(deadline)`.
pub struct IdleTaskInvocation {
    pub id: IdleCallbackId,
    pub callback: JavaScriptFunction,
    pub deadline: IdleDeadline,
}

/// The Window's ScriptedIdleTaskController (scripted_idle_task_controller.h).
#[derive(Default)]
pub struct ScriptedIdleTaskController {
    /// `next_callback_id_` (wraps around to 1, skipping live ids).
    next_callback_id: IdleCallbackId,
    idle_tasks: BTreeMap<IdleCallbackId, IdleTask>,
    /// The posted scheduler idle tasks in FIFO order (the scheduler's idle
    /// queue); an entry whose IdleTask is gone is skipped.
    scheduler_idle_tasks: VecDeque<IdleCallbackId>,
    paused: bool,
    /// `idle_tasks_to_reschedule_`: idle periods that arrived while paused.
    idle_tasks_to_reschedule: Vec<IdleCallbackId>,
}

/// ScriptedIdleTaskController::IsValidCallbackId: ids are positive.
fn IsValidCallbackId(id: IdleCallbackId) -> bool {
    id > 0
}

impl ScriptedIdleTaskController {
    /// ScriptedIdleTaskController::NextCallbackId
    /// (scripted_idle_task_controller.cc:127-144).
    fn NextCallbackId(&mut self) -> IdleCallbackId {
        loop {
            self.next_callback_id = self.next_callback_id.wrapping_add(1);
            if !IsValidCallbackId(self.next_callback_id) {
                self.next_callback_id = 1;
            }
            if !self.idle_tasks.contains_key(&self.next_callback_id) {
                return self.next_callback_id;
            }
        }
    }

    /// ScriptedIdleTaskController::RegisterCallback
    /// (scripted_idle_task_controller.cc:150-171) with
    /// PostSchedulerIdleAndTimeoutTasks (:197-223): the timeout task only
    /// for a positive `timeout_millis`, then the scheduler idle task.
    pub fn RegisterCallback(
        &mut self,
        callback: JavaScriptFunction,
        timeout_millis: u32,
        now: Instant,
    ) -> IdleCallbackId {
        let id = self.NextCallbackId();
        let timeout_due =
            (timeout_millis > 0).then(|| now + Duration::from_millis(timeout_millis as u64));
        self.idle_tasks.insert(
            id,
            IdleTask {
                callback,
                timeout_due,
                timeout_order: None,
                has_scheduler_idle_task: false,
            },
        );
        self.PostSchedulerIdleTask(id);
        id
    }

    /// ScriptedIdleTaskController::PostSchedulerIdleTask (:247-261).
    fn PostSchedulerIdleTask(&mut self, id: IdleCallbackId) {
        if let Some(task) = self.idle_tasks.get_mut(&id) {
            task.has_scheduler_idle_task = true;
            self.scheduler_idle_tasks.push_back(id);
        }
    }

    /// ScriptedIdleTaskController::CancelCallback (:225-241).
    pub fn CancelCallback(&mut self, id: IdleCallbackId) {
        if !IsValidCallbackId(id) {
            return;
        }
        self.RemoveIdleTask(id);
    }

    /// ScriptedIdleTaskController::RemoveIdleTask (:364-372): the timeout
    /// task is cancelled with it; its queued scheduler idle task finds no
    /// IdleTask and is skipped.
    pub fn RemoveIdleTask(&mut self, id: IdleCallbackId) {
        self.idle_tasks.remove(&id);
    }

    /// Whether a scheduler idle task is queued (the facade asks the event
    /// loop for an idle period).
    pub fn HasPendingSchedulerIdleTask(&self) -> bool {
        self.scheduler_idle_tasks
            .iter()
            .any(|id| self.idle_tasks.contains_key(id))
    }

    /// The earliest timeout task due time (the delayed kIdleTask task).
    pub fn NextTimeoutDue(&self) -> Option<Instant> {
        if self.paused {
            return None;
        }
        self.idle_tasks.values().filter_map(|task| task.timeout_due).min()
    }

    /// ScriptedIdleTaskController::SchedulerIdleTask (:263-303) for the next
    /// queued scheduler idle task, in an idle period ending at `deadline`:
    /// while paused the task is kept for ContextUnpaused. The caller invokes
    /// the returned callback, then calls [`Self::RemoveIdleTask`].
    pub fn TakeSchedulerIdleTask(&mut self, deadline: Instant) -> Option<IdleTaskInvocation> {
        while let Some(id) = self.scheduler_idle_tasks.pop_front() {
            let Some(task) = self.idle_tasks.get_mut(&id) else {
                continue;
            };
            task.has_scheduler_idle_task = false;
            if self.paused {
                self.idle_tasks_to_reschedule.push(id);
                continue;
            }
            let callback = task.callback.clone();
            // RunIdleTask: the timeout task is cancelled when the task is
            // removed after its invocation.
            return Some(IdleTaskInvocation {
                id,
                callback,
                deadline: IdleDeadline::new(deadline, IdleCallbackType::CalledWhenIdle),
            });
        }
        None
    }

    /// The due timeout tasks without an EnqueueOrder yet: (due time, id).
    pub fn DueUnorderedTimeouts(&self, now: Instant) -> Vec<(Instant, IdleCallbackId)> {
        if self.paused {
            return Vec::new();
        }
        self.idle_tasks
            .iter()
            .filter_map(|(id, task)| {
                let due = task.timeout_due.filter(|due| *due <= now)?;
                task.timeout_order.is_none().then_some((due, *id))
            })
            .collect()
    }

    /// Give the due timeout task of `id` its EnqueueOrder.
    pub fn SetTimeoutOrder(&mut self, id: IdleCallbackId, order: u64) {
        if let Some(task) = self.idle_tasks.get_mut(&id) {
            task.timeout_order.get_or_insert(order);
        }
    }

    /// The EnqueueOrder of the timeout task [`Self::TakeTimedOutTask`]
    /// takes at `now`, if one is due.
    pub fn FrontTimeoutOrder(&self, now: Instant) -> Option<u64> {
        if self.paused {
            return None;
        }
        self.idle_tasks
            .values()
            .filter(|task| task.timeout_due.is_some_and(|due| due <= now))
            .min_by_key(|task| task.timeout_due)
            .map(|task| task.timeout_order.unwrap_or(u64::MAX))
    }

    /// ScriptedIdleTaskController::SchedulerTimeoutTask (:305-324) for the    /// first task whose timeout is due at `now` (the deadline is now).
    pub fn TakeTimedOutTask(&mut self, now: Instant) -> Option<IdleTaskInvocation> {
        if self.paused {
            return None;
        }
        let (id, task) = self
            .idle_tasks
            .iter_mut()
            .filter(|(_, task)| task.timeout_due.is_some_and(|due| due <= now))
            .min_by_key(|(_, task)| task.timeout_due)?;
        task.timeout_due = None;
        Some(IdleTaskInvocation {
            id: *id,
            callback: task.callback.clone(),
            deadline: IdleDeadline::new(now, IdleCallbackType::CalledByTimeout),
        })
    }

    /// ScriptedIdleTaskController::ContextDestroyed / RemoveAllIdleTasks
    /// (:374-387).
    pub fn ContextDestroyed(&mut self) {
        self.idle_tasks.clear();
        self.scheduler_idle_tasks.clear();
        self.idle_tasks_to_reschedule.clear();
    }

    /// ScriptedIdleTaskController::ContextPaused / ContextUnpaused
    /// (:438-457): idle periods that arrived while paused are posted again.
    pub fn SetPaused(&mut self, paused: bool) {
        self.paused = paused;
        if !paused {
            for id in std::mem::take(&mut self.idle_tasks_to_reschedule) {
                self.PostSchedulerIdleTask(id);
            }
        }
    }

    /// The callbacks the controller retains (the Window traces them).
    pub fn Callbacks(&self) -> impl Iterator<Item = &JavaScriptFunction> {
        self.idle_tasks.values().map(|task| &task.callback)
    }
}

/// IdleDeadline (idle_deadline.h / idle_deadline.cc).
pub struct IdleDeadline {
    deadline: Instant,
    callback_type: IdleCallbackType,
}

impl IdleDeadline {
    pub fn new(deadline: Instant, callback_type: IdleCallbackType) -> Self {
        Self {
            deadline,
            callback_type,
        }
    }
    /// IdleDeadline::timeRemaining (idle_deadline.cc:20-29): 0 once the
    /// deadline passed (ShouldYieldForHighPriorityWork has no Rechrom
    /// scheduler signal), clamped like Performance::ClampTimeResolution
    /// (TimeClamper's coarse 100 microsecond resolution for a context
    /// without cross-origin isolation).
    pub fn TimeRemaining(&self, now: Instant) -> f64 {
        let Some(remaining) = self.deadline.checked_duration_since(now) else {
            return 0.0;
        };
        let micros = remaining.as_micros() as f64;
        (micros / 100.0).floor() * 100.0 / 1000.0
    }
    /// IdleDeadline::didTimeout (idle_deadline.h).
    pub fn DidTimeout(&self) -> bool {
        self.callback_type == IdleCallbackType::CalledByTimeout
    }
}

impl ScriptNativeObject for IdleDeadline {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "IdleDeadline"
    }
}

/// The receiver of one generated IdleDeadline member: the native deadline
/// of a Window store wrapper.
pub struct IdleDeadlineBinding<'a> {
    pub deadline: &'a IdleDeadline,
}

impl IdleDeadlineImpl for IdleDeadlineBinding<'_> {
    fn timeRemaining(&mut self) -> IDLResult<f64> {
        Ok(self.deadline.TimeRemaining(Instant::now()))
    }
    fn didTimeout(&self) -> IDLResult<bool> {
        Ok(self.deadline.DidTimeout())
    }
}

/// Dispatch `member` of IdleDeadline on `deadline`.
pub fn DispatchIdleDeadline(
    deadline: &IdleDeadline,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[javascript::javascript_runtime::HostValue],
) -> Option<javascript::javascript_runtime::HostResult> {
    crate::idl::DispatchIdleDeadline(
        &mut IdleDeadlineBinding { deadline },
        operation,
        member,
        arguments,
    )
}
