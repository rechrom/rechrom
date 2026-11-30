//! The Window's host task source: native tasks Page, DOM and the Window
//! bindings post to the frame's task runner (Blink
//! ExecutionContext::GetTaskRunner / LocalDOMWindow task sources). Moved from
//! crates/webapi/webapi/src/window_bindings.rs. The facade's Window bindings
//! own the round-robin selection between this queue, network completions and
//! timers (`RunTaskTurn`); this module owns the tasks and their readiness.

use javascript::javascript_runtime::{JavaScriptRealm, JavaScriptRuntime};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

// Rust borrow adapter for the Page-owned runtime captured by C++ host tasks.
// The task receives the turn's active runtime after the Window borrow is released.
pub type RuntimeTask = Box<dyn FnOnce(&mut dyn JavaScriptRuntime, &JavaScriptRealm)>;
pub type RuntimeTaskReady = Rc<dyn Fn(&mut dyn JavaScriptRuntime, &JavaScriptRealm) -> bool>;

struct AbortTimeoutCancellation(Rc<RefCell<Option<RuntimeTask>>>);
impl interaction::default::core::dom::abort_signal::CancellableAbortTask
    for AbortTimeoutCancellation
{
    fn Cancel(&self) {
        self.0.borrow_mut().take();
    }
}

pub enum HostTaskCallback {
    Plain(Box<dyn FnOnce()>),
    WithRuntime(RuntimeTask),
}
#[derive(Clone)]
pub enum HostTaskReady {
    Plain(Rc<dyn Fn() -> bool>),
    WithRuntime(RuntimeTaskReady),
}
struct HostTask {
    identity: Option<u64>,
    ready_at: Option<Instant>,
    never_ready: bool,
    run: Option<HostTaskCallback>,
    ready: Option<HostTaskReady>,
}

/// What task selection reads about one queued task without running it.
pub struct HostTaskReadiness {
    pub ready: Option<HostTaskReady>,
    pub ready_at: Option<Instant>,
    pub never_ready: bool,
}

#[derive(Default)]
pub struct WindowTaskQueue {
    host_tasks: Vec<HostTask>,
    next_host_task: u64,
}

impl WindowTaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn EnqueueTask(&mut self, task: Box<dyn FnOnce()>, ready: Option<Rc<dyn Fn() -> bool>>) {
        self.host_tasks.push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            run: Some(HostTaskCallback::Plain(task)),
            ready: ready.map(HostTaskReady::Plain),
        });
    }

    /// Cancellable native task on the same Window task source. EventHandler
    /// timers are task-runner timers, so DOMTimer's nesting clamp does not apply.
    pub fn EnqueueDelayedNativeTask(&mut self, delay: Duration, task: Box<dyn FnOnce()>) -> u64 {
        let identity = self.next_host_task;
        self.next_host_task = identity
            .checked_add(1)
            .expect("native Window task identity");
        self.host_tasks.push(HostTask {
            identity: Some(identity),
            ready_at: Some(Instant::now() + delay),
            never_ready: false,
            run: Some(HostTaskCallback::Plain(task)),
            ready: None,
        });
        identity
    }

    /// AbortSignal::timeout uses the same Window task source with a
    /// cancellable callback payload, released synchronously on cancellation.
    pub fn EnqueueAbortTimeout(
        &mut self,
        delay: Duration,
        callback: RuntimeTask,
    ) -> Rc<dyn interaction::default::core::dom::abort_signal::CancellableAbortTask> {
        let callback = Rc::new(RefCell::new(Some(callback)));
        let captured = callback.clone();
        let ready_at = Instant::now().checked_add(delay);
        self.host_tasks.push(HostTask {
            identity: None,
            ready_at,
            never_ready: ready_at.is_none(),
            run: Some(HostTaskCallback::WithRuntime(Box::new(
                move |runtime, realm| {
                    let callback = captured.borrow_mut().take();
                    if let Some(callback) = callback {
                        callback(runtime, realm);
                    }
                },
            ))),
            ready: None,
        });
        Rc::new(AbortTimeoutCancellation(callback))
    }

    pub fn CancelNativeTask(&mut self, identity: u64) {
        self.host_tasks
            .retain(|task| task.identity != Some(identity));
    }

    // cpp: webapi/window_bindings.cc:354-360
    // Same host queue/readiness as EnqueueTask. Explicit runtime reborrowing
    // replaces C++ Page::Impl's retained JavaScriptRuntime pointer.
    pub fn EnqueueTaskWithRuntime(
        &mut self,
        task: RuntimeTask,
        ready: Option<Rc<dyn Fn() -> bool>>,
    ) {
        self.host_tasks.push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            run: Some(HostTaskCallback::WithRuntime(task)),
            ready: ready.map(HostTaskReady::Plain),
        });
    }

    /// Prepare/poll runtime-owned resources before a task becomes runnable.
    /// Called without a Window borrow. Readiness must not execute page script.
    pub fn EnqueueTaskWithRuntimeReadiness(&mut self, task: RuntimeTask, ready: RuntimeTaskReady) {
        self.host_tasks.push(HostTask {
            identity: None,
            ready_at: None,
            never_ready: false,
            run: Some(HostTaskCallback::WithRuntime(task)),
            ready: Some(HostTaskReady::WithRuntime(ready)),
        });
    }

    /// The host-task part of the Window's next wake: a task is due at its
    /// delay, now when ready, or polled again in one millisecond.
    pub fn NextDeadline(&self, now: Instant) -> Option<Instant> {
        let mut wake: Option<Instant> = None;
        for task in &self.host_tasks {
            if task.never_ready {
                continue;
            }
            let due = if let Some(due) = task.ready_at.filter(|due| *due > now) {
                due
            } else {
                let ready = match &task.ready {
                    None => true,
                    Some(HostTaskReady::Plain(ready)) => ready(),
                    Some(HostTaskReady::WithRuntime(_)) => false,
                };
                if ready {
                    now
                } else {
                    now + Duration::from_millis(1)
                }
            };
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        wake
    }

    /// Readiness inputs of the task at `index`, read without running any
    /// readiness callback (they may reenter the Window).
    pub fn ReadinessAt(&self, index: usize) -> Option<HostTaskReadiness> {
        self.host_tasks.get(index).map(|t| HostTaskReadiness {
            ready: t.ready.clone(),
            ready_at: t.ready_at,
            never_ready: t.never_ready,
        })
    }

    /// Remove the selected task and return its callback.
    pub fn TakeAt(&mut self, index: usize) -> HostTaskCallback {
        self.host_tasks.remove(index).run.take().unwrap()
    }

    pub fn IsEmpty(&self) -> bool {
        self.host_tasks.is_empty()
    }

    pub fn Clear(&mut self) {
        self.host_tasks.clear();
    }
}
