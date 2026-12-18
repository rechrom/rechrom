//! The Window's event loop turn (Blink's frame task runners, as the
//! embedding's event loop selects them): one round-robin over the Window's
//! task sources (the networking task of the fetch area's loader, the host
//! task queue, the DOMTimer / animation frame fallback source), then an
//! idle period for requestIdleCallback, each task followed by its
//! microtask checkpoint; and ScriptedAnimationController's frame callbacks.
//!
//! Moved from the facade's `window_bindings.rs` (group 12b). It joins the
//! Window area's `WindowGlobalScope` with the fetch area's loader, so it
//! stays in the facade.

use crate::realm_global::WindowJavaScriptBindings;
use javascript::javascript_runtime::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webapi_bindings::arguments::milliseconds;
use webapi_fetch::xml_http_request::NativeCompletion;
use webapi_window::scripted_idle_task_controller::IdleTaskInvocation;
use webapi_window::task_queue::{HostTaskCallback, HostTaskReadiness, HostTaskReady};
use webapi_window::timers::Timer;
use webapi_window::window_global::WindowTimerTask;

/// The round-robin task sources: network, host tasks, timers (DOMTimer and
/// the animation frame fallback) and the kIdleTask timeout tasks.
const TASK_SOURCES: usize = 4;

enum Task {
    /// A native XMLHttpRequest's or fetch()'s loader completion.
    NativeNetwork(NativeCompletion),
    Host(HostTaskCallback),
    Timer(Timer),
    AnimationFrame(Instant),
    /// A requestIdleCallback callback (idle period or timeout).
    Idle(IdleTaskInvocation),
}

impl WindowJavaScriptBindings {
    /// Earliest owner-thread turn which can advance a Window task source.
    /// The embedding event loop supplies `now`; Window never blocks or owns a
    /// clock-driven message pump.
    pub fn NextTaskDeadline(&self, now: Instant) -> Option<Instant> {
        let mut wake = self.scope.NextOwnTaskDeadline(now);
        // A task another thread posted (a dedicated worker's message to its
        // Worker object) is ready now; its poster already woke the loop.
        if self.scope.host_tasks.HasCrossThreadTasks() {
            wake = Some(now);
        }
        if self.xhr.borrow().HasPending() {
            // XMLHttpRequestOperation is a poll interface. Polling remains a
            // Window task until the transport grows a typed wake callback.
            let due = now + Duration::from_millis(1);
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        // A native XMLHttpRequest's ThreadableLoader timeout timer.
        if let Some(due) = self.xhr.borrow().NextNativeDeadline() {
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        wake
    }

    fn take_network(&mut self) -> Option<Task> {
        self.xhr
            .borrow_mut()
            .TakeCompletedNative()
            .map(Task::NativeNetwork)
    }
    fn take_timer(&mut self) -> Option<Task> {
        self.scope
            .TakeTimerTask(Instant::now())
            .map(|task| match task {
                WindowTimerTask::Timer(timer) => Task::Timer(timer),
                WindowTimerTask::AnimationFrame(frame_time) => Task::AnimationFrame(frame_time),
            })
    }

    /// Blink FrameRequestCallbackCollection snapshots registrations before
    /// invoking callbacks; cancellation remains live throughout that snapshot.
    pub fn RunAnimationFrameCallbacks(
        window: &Rc<RefCell<Self>>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        frame_time: Instant,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) {
        let _trace = browser_tracing::span("task", "Window.AnimationFrameCallbacks");
        let (timestamp, tick) = {
            let mut w = window.borrow_mut();
            if !w.scope.animation.BeginFrame(frame_time) {
                return;
            }
            (
                w.scope
                    .performance_timing
                    .MonotonicTimeToDOMHighResTimeStamp(frame_time),
                w.animation_tick.clone(),
            )
        };
        if let Some(tick) = tick {
            tick.borrow_mut()(timestamp);
        }
        let mut index = 0;
        loop {
            if !realm.IsValid() {
                break;
            }
            // Release Window's borrow before script/checkpoints reenter it.
            // A reset Window empties the list; a cancelled entry is None.
            let entry: Option<Option<JavaScriptFunction>> =
                window.borrow_mut().scope.animation.TakeCallbackToInvoke(index);
            let Some(callback) = entry else {
                break;
            };
            index += 1;
            let Some(callback) = callback else {
                continue;
            };
            let result = runtime.Call(
                realm,
                &callback,
                &HostValue::Object(HostObjectRef { id: 0 }),
                &[HostValue::Number(timestamp)],
            );
            if let Some(error) = result.exception {
                report_error(&error);
            }
            runtime.PerformMicrotaskCheckpoint();
            for error in runtime.TakePendingExceptions(realm) {
                report_error(&error);
            }
        }
        // FrameRequestCallbackCollection::ExecuteFrameCallbacks makes one V8
        // call per callback; tasks the callbacks registered (prepared
        // scripts; image and stylesheet events post their own tasks) only run after this rendering step, so
        // they are queued once for the whole collection, in the same order.
        let flusher = window.borrow().task_registration_flusher.clone();
        if let Some(flusher) = flusher {
            let _flush = browser_tracing::span("task", "Window.FlushTaskRegistrations");
            flusher();
        }
        window.borrow_mut().scope.animation.FinishFrame();
    }

    // cpp: webapi/window_bindings.cc:362-453
    // Borrow Window only to pick a task; callbacks can reenter its host API.
    pub fn RunTaskTurn(
        window: &Rc<RefCell<Self>>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        duration_ms: f64,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) {
        let _trace = browser_tracing::span("task", "Window.RunTaskTurn");
        let deadline = Instant::now() + milliseconds(duration_ms);
        // A nonblocking host turn runs one macrotask and its complete microtask
        // checkpoint, then returns to input/render scheduling. Work posted by
        // that task belongs to a later turn, even when it is already ready.
        let task_limit = if duration_ms > 0.0 { 10000 } else { 1 };
        for _ in 0..task_limit {
            // Cross-thread posted tasks join the host task queue before task
            // selection (the queue handle is taken without holding the
            // Window, which the moved tasks never borrow).
            let host_tasks = window.borrow().scope.host_tasks.clone();
            host_tasks.TakeCrossThreadTasks();
            let flusher = window.borrow().task_registration_flusher.clone();
            if let Some(flusher) = flusher {
                flusher();
            }
            if duration_ms > 0.0 && Instant::now() >= deadline {
                break;
            }
            let next_source = window.borrow().next_task_source;
            let mut selected = None;
            for attempt in 0..TASK_SOURCES {
                let source = (next_source + attempt) % TASK_SOURCES;
                selected = match source {
                    0 => window.borrow_mut().take_network(),
                    1 => {
                        let mut index = 0;
                        let mut task = None;
                        loop {
                            let readiness = window.borrow().scope.host_tasks.ReadinessAt(index);
                            let Some(HostTaskReadiness {
                                ready,
                                ready_at,
                                never_ready,
                            }) = readiness
                            else {
                                break;
                            };
                            let runnable = !never_ready
                                && ready_at.is_none_or(|due| due <= Instant::now())
                                && match ready {
                                    None => true,
                                    Some(HostTaskReady::Plain(ready)) => ready(),
                                    Some(HostTaskReady::WithRuntime(ready)) => {
                                        ready(runtime, realm)
                                    }
                                };
                            if runnable {
                                task = Some(Task::Host(
                                    window.borrow_mut().scope.host_tasks.TakeAt(index),
                                ));
                                break;
                            }
                            index += 1;
                        }
                        task
                    }
                    2 => window.borrow_mut().take_timer(),
                    // The requestIdleCallback timeout task: Blink posts it as
                    // an ordinary delayed task on the kIdleTask task runner
                    // (scripted_idle_task_controller.cc:211-220), so once due
                    // it competes with the other task sources instead of
                    // waiting for an idle period.
                    _ => window
                        .borrow_mut()
                        .scope
                        .TakeIdleTask(false)
                        .map(Task::Idle),
                };
                if selected.is_some() {
                    window.borrow_mut().next_task_source = (source + 1) % TASK_SOURCES;
                    break;
                }
            }
            if selected.is_none() {
                // Nothing else is runnable: an idle period
                // (ThreadScheduler::PostIdleTask's scheduler idle task).
                selected = window.borrow_mut().scope.TakeIdleTask(true).map(Task::Idle);
            }
            if let Some(task) = selected {
                // Profile the one selected macrotask, without interrupting its
                // callback or splitting the mandatory microtask checkpoint.
                // Callback time includes checkpoints performed by a host task.
                let task_started = browser_tracing::profile_input()
                    .then(Instant::now);
                let task_kind = match &task {
                    Task::NativeNetwork(_) => "network",
                    Task::Host(HostTaskCallback::Plain(_)) => "host-plain",
                    Task::Host(HostTaskCallback::WithRuntime(_)) => "host-runtime",
                    Task::AnimationFrame(_) => "animation-frame",
                    Task::Idle(_) => "idle",
                    Task::Timer(timer) => match &timer.callback {
                        HostValue::String(_) => "timer-source",
                        _ => "timer-function",
                    },
                };
                let task_id = if browser_tracing::enabled() {
                    browser_tracing::next_id()
                } else {
                    0
                };
                let _task_context = browser_tracing::scope(browser_tracing::Context {
                    task_id,
                    ..Default::default()
                });
                let mut _task_trace = browser_tracing::span("task", task_kind);
                if let Task::Timer(timer) = &task {
                    _task_trace.set("nesting", timer.nesting_level as f64);
                    _task_trace.set("interval_ms", timer.interval_ms);
                    _task_trace.set("repeating", timer.repeating as u8 as f64);
                }
                let timer_task = matches!(&task, Task::Timer(_));
                let result = match task {
                    Task::NativeNetwork(completion) => {
                        // ThreadableLoaderClient callbacks of the request;
                        // its listeners run in the Window's wrapper store.
                        let (handler, timing) = {
                            let w = window.borrow();
                            (w.xhr_completion.clone(), w.scope.performance_timing.clone())
                        };
                        let start = timing.MonotonicTimeToDOMHighResTimeStamp(completion.started);
                        let end = timing.MonotonicTimeToDOMHighResTimeStamp(Instant::now());
                        let mut completion = Some(completion);
                        match handler {
                            Some(handler) => match runtime.WithHostRuntime(realm, &mut |runtime| {
                                if let Some(completion) = completion.take() {
                                    handler(completion, start, end, runtime);
                                }
                            }) {
                                Ok(()) => JavaScriptResult::default(),
                                Err(error) => JavaScriptResult {
                                    exception: Some(error),
                                    ..Default::default()
                                },
                            },
                            None => JavaScriptResult::default(),
                        }
                    }
                    Task::Host(run) => {
                        match run {
                            HostTaskCallback::Plain(run) => run(),
                            HostTaskCallback::WithRuntime(run) => run(runtime, realm),
                        }
                        JavaScriptResult::default()
                    }
                    Task::AnimationFrame(frame_time) => {
                        Self::RunAnimationFrameCallbacks(
                            window,
                            runtime,
                            realm,
                            frame_time,
                            report_error,
                        );
                        if let Some(started) = task_started {
                            let elapsed = started.elapsed();
                            if elapsed >= Duration::from_millis(16) {
                                // Animation dispatch performs its own checkpoints.
                                eprintln!(
                                    "javascript-selected-task-profile kind={task_kind} total_ms={:.3}",
                                    elapsed.as_secs_f64() * 1000.0
                                );
                            }
                        }
                        continue;
                    }
                    Task::Idle(invocation) => {
                        // ScriptedIdleTaskController::RunIdleTask: invoke the
                        // callback with its IdleDeadline, then remove the
                        // task (cancelling its timeout task).
                        let wrapper = window.borrow().idle_deadline_wrapper.clone();
                        let IdleTaskInvocation { id, callback, deadline } = invocation;
                        let result = match wrapper {
                            Some(wrap) => runtime.Call(
                                realm,
                                &callback,
                                &HostValue::Object(HostObjectRef { id: 0 }),
                                &[wrap(deadline)],
                            ),
                            None => JavaScriptResult::default(),
                        };
                        window.borrow_mut().scope.idle.RemoveIdleTask(id);
                        result
                    }
                    Task::Timer(timer) => {
                        // Timer callbacks install descendants at this timer's
                        // inherited level. Reset after the callback's required
                        // microtask checkpoint, matching DOMTimer::Fired.
                        window
                            .borrow_mut()
                            .scope
                            .timers
                            .SetNestingLevel(timer.nesting_level);
                        match timer.callback {
                            HostValue::JavaScriptFunction(f) => runtime.Call(
                                realm,
                                &f,
                                &HostValue::Object(HostObjectRef { id: 0 }),
                                &timer.arguments,
                            ),
                            HostValue::String(s) => runtime.Evaluate(realm, &s, "browser:timer"),
                            _ => unreachable!("validated timer callback"),
                        }
                    }
                };
                let callback_elapsed = task_started.map(|started| started.elapsed());
                if let Some(e) = result.exception {
                    report_error(&e);
                }
                let checkpoint_started = task_started.map(|_| Instant::now());
                runtime.PerformMicrotaskCheckpoint();
                for e in runtime.TakePendingExceptions(realm) {
                    report_error(&e);
                }
                let posted_message_errors = {
                    let errors = window.borrow().posted_message_errors.clone();
                    let pending = std::mem::take(&mut *errors.borrow_mut());
                    pending
                };
                for error in posted_message_errors {
                    report_error(&error);
                }
                if timer_task {
                    window.borrow_mut().scope.timers.SetNestingLevel(0);
                }
                if let Some(started) = task_started {
                    let elapsed = started.elapsed();
                    if elapsed >= Duration::from_millis(16) {
                        eprintln!(
                            "javascript-selected-task-profile kind={task_kind} callback_ms={:.3} checkpoint_ms={:.3} total_ms={:.3}",
                            callback_elapsed.unwrap().as_secs_f64() * 1000.0,
                            checkpoint_started.unwrap().elapsed().as_secs_f64() * 1000.0,
                            elapsed.as_secs_f64() * 1000.0
                        );
                    }
                }
                continue;
            }
            let now = Instant::now();
            let w = window.borrow();
            let scope = &w.scope;
            if now >= deadline
                || (scope.timers.IsEmpty()
                    && scope.animation.FallbackDue().is_none()
                    && !w.xhr.borrow().HasPending()
                    && scope.host_tasks.IsEmpty()
                    && !scope.host_tasks.HasCrossThreadTasks()
                    && scope.idle.NextTimeoutDue().is_none())
            {
                break;
            }
            let mut wake = scope
                .timers
                .Next()
                .map_or(deadline, |(_, due)| due.min(deadline));
            if let Some(due) = scope.animation.FallbackDue() {
                wake = wake.min(due);
            }
            if w.xhr.borrow().HasPending() || !scope.host_tasks.IsEmpty() {
                wake = wake.min(now + Duration::from_millis(1));
            }
            if let Some(due) = scope.idle.NextTimeoutDue() {
                wake = wake.min(due);
            }
            if scope.host_tasks.HasCrossThreadTasks() {
                wake = now;
            }
            drop(w);
            std::thread::sleep(wake.saturating_duration_since(Instant::now()));
        }
    }
}
