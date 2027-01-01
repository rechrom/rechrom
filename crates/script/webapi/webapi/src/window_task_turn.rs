//! The Window's event loop turn (Blink's frame task runners, as the
//! embedding's event loop selects them): the Window's task sources (the
//! networking task of the fetch area's loader, the host task queue, the
//! DOMTimer / animation frame fallback source, the requestIdleCallback
//! timeouts and scheduler.postTask's queues) serviced by priority, and
//! within a priority by the oldest EnqueueOrder (TaskQueueSelector), then an
//! idle period for requestIdleCallback, each task followed by its
//! microtask checkpoint; and ScriptedAnimationController's frame callbacks.
//!
//! Moved from the facade's `window_bindings.rs` (group 12b). It joins the
//! Window area's `WindowGlobalScope` with the fetch area's loader, so it
//! stays in the facade.

use foundation::StableSort;
use crate::realm_global::WindowJavaScriptBindings;
use javascript::javascript_runtime::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use webapi_bindings::arguments::milliseconds;
use webapi_fetch::xml_http_request::NativeCompletion;
use webapi_window::scripted_idle_task_controller::IdleTaskInvocation;
use webapi_window::task_queue::{
    DueTaskKey, HostTaskCallback, HostTaskReadiness, HostTaskReady, NextEnqueueOrder, WindowTaskQueue,
};
use webapi_window::timers::Timer;
use webapi_window::window_global::WindowTimerTask;

/// The Window's normal-priority (kNormalPriority) task sources: network,
/// host tasks, timers (DOMTimer and the animation frame fallback), the
/// kIdleTask timeout tasks and the user-visible web scheduling queues. The
/// turn services the one whose front task has the oldest EnqueueOrder; the
/// other web scheduling priorities run around them (`TakeWebScheduling`).
#[derive(Clone, Copy)]
enum NormalSource {
    Network,
    /// The host task at this index.
    Host(usize),
    Timer,
    IdleTimeout,
    WebScheduling,
}

const SOURCE_COUNT: usize = 5;

impl NormalSource {
    fn Index(self) -> usize {
        match self {
            Self::Network => 0,
            Self::Host(_) => 1,
            Self::Timer => 2,
            Self::IdleTimeout => 3,
            Self::WebScheduling => 4,
        }
    }
}

/// How long one nonblocking turn keeps running ready Window tasks: one
/// BeginFrame interval (viz::BeginFrameArgs::DefaultInterval, 1/60 s), so a
/// frame or input the embedding holds waits at most one interval behind
/// ordinary tasks.
const NONBLOCKING_TURN_SLICE: Duration = Duration::from_micros(16_667);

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
        // A networking task an XMLHttpRequest's or fetch()'s transport
        // posted (its URLLoaderClient message on the kNetworking task
        // runner) is ready now; the transport already woke the loop. A
        // request still in flight needs no wake: its transport posts.
        if self.xhr.borrow().HasPostedTask() {
            wake = Some(now);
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
    /// TaskQueueImpl::MoveReadyDelayedTasksToWorkQueue over the Window's
    /// task sources: the delayed host and web scheduling tasks, DOMTimers
    /// and requestIdleCallback timeout tasks that became due take their
    /// EnqueueOrders, in due-time order.
    fn OrderDueTasks(window: &Rc<RefCell<Self>>, host_tasks: &WindowTaskQueue, now: Instant) {
        enum Due {
            Queue(DueTaskKey),
            Timer(u64),
            IdleTimeout(i32),
        }
        let mut due: Vec<(Instant, Due)> = host_tasks
            .DueUnordered(now)
            .into_iter()
            .map(|(at, key)| (at, Due::Queue(key)))
            .collect();
        {
            let w = window.borrow();
            due.extend(w.scope.timers.DueUnordered(now).into_iter().map(|(at, id)| (at, Due::Timer(id))));
            due.extend(
                w.scope
                    .idle
                    .DueUnorderedTimeouts(now)
                    .into_iter()
                    .map(|(at, id)| (at, Due::IdleTimeout(id))),
            );
        }
        if due.is_empty() {
            return;
        }
        due.stable_sort_by_key(|(at, _)| *at);
        for (_, entry) in due {
            let order = NextEnqueueOrder();
            match entry {
                Due::Queue(key) => host_tasks.SetDueOrder(key, order),
                Due::Timer(id) => window.borrow_mut().scope.timers.SetEnqueueOrder(id, order),
                Due::IdleTimeout(id) => window.borrow_mut().scope.idle.SetTimeoutOrder(id, order),
            }
        }
    }

    /// The normal-priority task source whose front task has the oldest
    /// EnqueueOrder (TaskQueueSelector::SelectWorkQueueToService among the
    /// kNormalPriority work queues), skipping the `exhausted` ones. Asks
    /// the host tasks' readiness gates (`NoteGate`); a gated task takes its
    /// EnqueueOrder when its gate is first seen open.
    fn OldestNormalSource(
        window: &Rc<RefCell<Self>>,
        host_tasks: &WindowTaskQueue,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        exhausted: &[bool; SOURCE_COUNT],
    ) -> Option<NormalSource> {
        let now = Instant::now();
        let mut best: Option<(u64, NormalSource)> = None;
        let mut consider = |order: u64, source: NormalSource| {
            if best.is_none_or(|(current, _)| order < current) {
                best = Some((order, source));
            }
        };
        // A networking task its transport posted: its order is taken when
        // the turn first sees it.
        if !exhausted[NormalSource::Network.Index()] {
            let mut w = window.borrow_mut();
            let posted = {
                let xhr = w.xhr.borrow();
                xhr.HasPostedTask() || xhr.NextNativeDeadline().is_some_and(|due| due <= now)
            };
            if posted {
                let order = *w.network_order.get_or_insert_with(NextEnqueueOrder);
                consider(order, NormalSource::Network);
            }
        }
        // The host task queue: its runnable task with the oldest order.
        if !exhausted[NormalSource::Host(0).Index()] {
            let mut index = 0;
            while let Some(HostTaskReadiness {
                ready,
                ready_at,
                never_ready,
                known_ready,
                ..
            }) = host_tasks.ReadinessAt(index)
            {
                let due = !never_ready && ready_at.is_none_or(|due| due <= now);
                let runnable = due
                    && (known_ready
                        || match ready {
                            None => true,
                            Some(gate) => {
                                let open = match gate {
                                    HostTaskReady::Plain(ready) => ready(),
                                    HostTaskReady::WithRuntime(ready) => ready(runtime, realm),
                                };
                                host_tasks.NoteGate(index, open);
                                open
                            }
                        });
                if runnable {
                    consider(host_tasks.EnsureOrderAt(index), NormalSource::Host(index));
                }
                index += 1;
            }
        }
        // The timer queue's front task; the headless animation frame
        // fallback (rendering) goes first when it is due.
        if !exhausted[NormalSource::Timer.Index()] {
            let w = window.borrow();
            if w.scope.animation.FallbackDue().is_some_and(|due| due <= now) {
                consider(0, NormalSource::Timer);
            } else if let Some(order) = w.scope.timers.FrontOrder(now) {
                consider(order, NormalSource::Timer);
            }
        }
        if !exhausted[NormalSource::IdleTimeout.Index()] {
            if let Some(order) = window.borrow().scope.idle.FrontTimeoutOrder(now) {
                consider(order, NormalSource::IdleTimeout);
            }
        }
        if !exhausted[NormalSource::WebScheduling.Index()] {
            if let Some(order) = host_tasks.FrontWebSchedulingOrder(now, &|class| class == 3) {
                consider(order, NormalSource::WebScheduling);
            }
        }
        best.map(|(_, source)| source)
    }

    /// The next ready scheduler.postTask / yield task whose TaskPriority
    /// class `admit` accepts (`task_queue::WebSchedulingClass`).
    fn TakeWebScheduling(host_tasks: &WindowTaskQueue, admit: &dyn Fn(u8) -> bool) -> Option<Task> {
        host_tasks
            .TakeWebSchedulingTask(Instant::now(), admit)
            .map(|run| Task::Host(HostTaskCallback::WithRuntime(run)))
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
        // PageAnimator::ServiceScriptedAnimations (page_animator.cc:326-337):
        // ScriptedAnimationController::ExecuteVideoFrameCallbacks runs the
        // queued video frame callback executions before the
        // requestAnimationFrame callbacks, with the same frame time; a rAF
        // they register runs in this frame.
        if crate::modules::HTMLMedia::AVAILABLE {
            let video_frame_callbacks = {
                let mut w = window.borrow_mut();
                if w.scope.animation.TakeVideoFrameCallbacksExecution(frame_time) {
                    w.MediaElements().map(|media| {
                        let timestamp = w.scope.performance_timing.MonotonicTimeToDOMHighResTimeStamp(frame_time);
                        (media, timestamp)
                    })
                } else {
                    None
                }
            };
            if let Some((media, timestamp)) = video_frame_callbacks {
                if realm.IsValid() {
                    let _trace = browser_tracing::span("task", "Window.VideoFrameCallbacks");
                    media.ExecuteVideoFrameCallbacks(runtime, realm, timestamp, frame_time, report_error);
                }
            }
        }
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
            let entry =
                window.borrow_mut().scope.animation.TakeCallbackToInvoke(index);
            let Some(callback) = entry else {
                break;
            };
            index += 1;
            let Some((id, callback)) = callback else {
                continue;
            };
            let _fire = browser_tracing::timeline::callback("FireAnimationFrame", "id", id);
            let result = runtime.Call(
                realm,
                &callback,
                &HostValue::Object(HostObjectRef { id: 0 }),
                &[HostValue::Number(timestamp)],
            );
            if let Some(error) = result.UncaughtException(runtime, realm) {
                report_error(error);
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
        let mut _trace = browser_tracing::span("task", "Window.RunTaskTurn");
        // A nonblocking host turn is one task of the embedding's event loop
        // (the SequenceManager task the Page runs). Inside it the Window runs
        // its ready tasks back to back, each followed by its microtask
        // checkpoint, as ThreadControllerWithMessagePumpImpl::DoWork keeps
        // selecting ready tasks from the main thread's queues
        // (base/task/sequence_manager/thread_controller_with_message_pump_impl.cc),
        // until none is ready or one frame interval has passed. It never
        // blocks; returning lets the embedding select input and BeginFrame,
        // which Blink's MainThreadSchedulerImpl runs ahead of normal-priority
        // tasks once rendering waits (main_thread_scheduler_impl.cc:2863-2906,
        // kDefaultRenderingStarvationThreshold 100 ms,
        // main_thread_scheduler_impl.h:118-119). The first ready task always
        // runs.
        let nonblocking = !(duration_ms > 0.0);
        let started = Instant::now();
        let deadline = if nonblocking {
            started + NONBLOCKING_TURN_SLICE
        } else {
            started + milliseconds(duration_ms)
        };
        let mut ran = 0usize;
        for _ in 0..10000 {
            // Cross-thread posted tasks join the host task queue before task
            // selection (the queue handle is taken without holding the
            // Window, which the moved tasks never borrow).
            let host_tasks = window.borrow().scope.host_tasks.clone();
            host_tasks.TakeCrossThreadTasks();
            let flusher = window.borrow().task_registration_flusher.clone();
            if let Some(flusher) = flusher {
                flusher();
            }
            if (!nonblocking || ran != 0) && Instant::now() >= deadline {
                break;
            }
            // TaskQueueImpl::MoveReadyDelayedTasksToWorkQueue: every task
            // source's delayed tasks that became due take their EnqueueOrder
            // now, in due-time order.
            Self::OrderDueTasks(window, &host_tasks, Instant::now());
            // scheduler.postTask / yield's queues of a higher TaskPriority
            // than the frame's normal task queues (user-blocking tasks and
            // continuations, kHighPriority / kHighPriorityContinuation, and
            // user-visible continuations, kNormalPriorityContinuation;
            // frame_scheduler_impl.cc:1166-1181) run before them.
            let mut selected = Self::TakeWebScheduling(&host_tasks, &|class| class <= 2);
            // Among the normal-priority task sources, TaskQueueSelector
            // services the queue whose front task has the oldest
            // EnqueueOrder (task_queue_selector.cc SelectWorkQueueToService,
            // work_queue_sets.cc), not a round robin. A source that answers
            // no task after all (a network post that only carried headers)
            // leaves the selection to the others.
            let mut exhausted = [false; SOURCE_COUNT];
            while selected.is_none() {
                let Some(source) =
                    Self::OldestNormalSource(window, &host_tasks, runtime, realm, &exhausted)
                else {
                    break;
                };
                exhausted[source.Index()] = true;
                selected = match source {
                    NormalSource::Network => {
                        let task = window.borrow_mut().take_network();
                        window.borrow_mut().network_order = None;
                        task
                    }
                    NormalSource::Host(index) => {
                        Some(Task::Host(window.borrow_mut().scope.host_tasks.TakeAt(index)))
                    }
                    NormalSource::Timer => window.borrow_mut().take_timer(),
                    // The requestIdleCallback timeout task: Blink posts it as
                    // an ordinary delayed task on the kIdleTask task runner
                    // (scripted_idle_task_controller.cc:211-220), so once due
                    // it competes with the other task sources instead of
                    // waiting for an idle period.
                    NormalSource::IdleTimeout => window
                        .borrow_mut()
                        .scope
                        .TakeIdleTask(false)
                        .map(Task::Idle),
                    // A user-visible scheduler.postTask task: its queue has
                    // the frame's normal TaskPriority (kNormalPriority).
                    NormalSource::WebScheduling => {
                        Self::TakeWebScheduling(&host_tasks, &|class| class == 3)
                    }
                };
            }
            if selected.is_none() {
                // Background scheduler tasks and continuations
                // (kLowPriority / kLowPriorityContinuation) run only when no
                // normal-priority task is ready, before an idle period.
                selected = Self::TakeWebScheduling(&host_tasks, &|class| class >= 4);
            }
            if selected.is_none() {
                // Nothing else is runnable: an idle period
                // (ThreadScheduler::PostIdleTask's scheduler idle task).
                selected = window.borrow_mut().scope.TakeIdleTask(true).map(Task::Idle);
            }
            if let Some(task) = selected {
                // BlinkInitializer::EndOfTaskRunner::WillProcessTask
                // (blink_initializer.cc:104-110). A single outer turn can
                // run several tasks, each including its microtask checkpoint.
                webapi_animation::NotifyAnimationTaskStart();
                ran += 1;
                // PerformanceMonitor::WillProcessTask's start time.
                let long_task_started = Instant::now();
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
                        let trace_fields = [
                            ("window", completion.window as f64),
                            ("request", completion.id as f64),
                            ("client", completion.client.TraceKind()),
                        ];
                        browser_tracing::instant("fetch", "WindowNetworkTaskRun", &trace_fields);
                        let mut completion = Some(completion);
                        let result = match handler {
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
                        };
                        // A completion no client received (no handler bound,
                        // or the realm refused the host runtime) is lost.
                        if completion.is_some() {
                            browser_tracing::instant(
                                "fetch",
                                "WindowNetworkTaskDropped",
                                &trace_fields,
                            );
                        }
                        result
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
                        let _fire = browser_tracing::timeline::callback("TimerFire", "timerId", timer.id);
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
                if let Some(e) = result.UncaughtException(runtime, realm) {
                    report_error(e);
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
                // PerformanceMonitor::DidProcessTask (performance_monitor.cc):
                // a task longer than kLongTaskObserverThreshold (50 ms,
                // window_performance.cc:135-136) that ran in this Window is a
                // long task of its WindowPerformance.
                let long_task_ended = Instant::now();
                if long_task_ended.duration_since(long_task_started) > Duration::from_millis(50) {
                    let (reporter, timing) = {
                        let w = window.borrow();
                        (w.long_task_reporter.clone(), w.scope.performance_timing.clone())
                    };
                    if let Some(reporter) = reporter {
                        reporter(
                            timing.MonotonicTimeToDOMHighResTimeStamp(long_task_started),
                            timing.MonotonicTimeToDOMHighResTimeStamp(long_task_ended),
                        );
                    }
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
            // Nothing is ready: a nonblocking turn returns to the embedding's
            // event loop, which wakes at `NextTaskDeadline`.
            if nonblocking {
                break;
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
            // Delayed host tasks at their delay.
            if let Some(due) = scope.host_tasks.NextDeadline(now) {
                wake = wake.min(due);
            }
            // This bounded helper blocks the thread, so the embedding's
            // wakes for a readiness gate's producer cannot reach it: it
            // re-checks a closed gate after a millisecond. The embedding's
            // event loop (`NextTaskDeadline` + `RunTask`) never does.
            if scope.host_tasks.HasUnreadyGatedTasks(now) {
                wake = wake.min(now + Duration::from_millis(1));
            }
            // A native request's ThreadableLoader timeout timer.
            if let Some(due) = w.xhr.borrow().NextNativeDeadline() {
                wake = wake.min(due);
            }
            if let Some(due) = scope.idle.NextTimeoutDue() {
                wake = wake.min(due);
            }
            if scope.host_tasks.HasCrossThreadTasks() || w.xhr.borrow().HasPostedTask() {
                wake = now;
            }
            // In-flight requests wake this wait through the networking
            // queue their transports post to.
            let network = w.xhr.borrow().PostedTasks();
            drop(w);
            network.WaitUntil(wake);
        }
        _trace.set("tasks", ran as f64);
        // The readiness gates the turn did not reach: a gate whose producer
        // woke the loop for this turn is seen open here, so the task is
        // runnable (and the next deadline is now) even when this turn ran
        // another task source's task.
        Self::NoteReadyHostTasks(window, runtime, realm);
    }

    /// Ask every due, not yet open readiness gate once and remember the
    /// answer (`WindowTaskQueue::NoteGate`).
    fn NoteReadyHostTasks(
        window: &Rc<RefCell<Self>>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) {
        let host_tasks = window.borrow().scope.host_tasks.clone();
        let mut index = 0;
        while let Some(HostTaskReadiness {
            ready,
            ready_at,
            never_ready,
            known_ready,
            ..
        }) = host_tasks.ReadinessAt(index)
        {
            if let Some(ready) = ready {
                if !never_ready
                    && !known_ready
                    && ready_at.is_none_or(|due| due <= Instant::now())
                {
                    let open = match ready {
                        HostTaskReady::Plain(ready) => ready(),
                        HostTaskReady::WithRuntime(ready) => ready(runtime, realm),
                    };
                    host_tasks.NoteGate(index, open);
                }
            }
            index += 1;
        }
    }
}
