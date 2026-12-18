//! WorkerThread / DedicatedWorkerThread (core/workers/worker_thread.cc and
//! dedicated_worker_thread.cc at 6c1d401f) on the backing thread the Page's
//! `WorkerThreadHost` spawned: InitializeOnWorkerThread (a new runtime and
//! realm whose global is the DedicatedWorkerGlobalScope, the worker
//! bootstrap), FetchAndRunClassicScriptOnWorkerThread (WorkerClassicScript
//! Loader, then the evaluation), the worker's event loop and
//! PrepareForShutdownOnWorkerThread / PerformShutdownOnWorkerThread.
//!
//! The event loop selects one task at a time, round-robin over its task
//! sources (posted messages, DOMTimers, fetch completions), each followed
//! by its microtask checkpoint and the report of its exceptions
//! (WorkerOrWorkletScriptController / V8 error reporting: an ErrorEvent at
//! the global scope, then DedicatedWorkerObjectProxy::ReportException when
//! it was not canceled). It blocks on its task runner until a message
//! arrives or the next timer is due; a fetch in flight polls the transport
//! every millisecond. Termination (Worker.terminate, the parent's
//! detachment) or WorkerGlobalScope::close stop it before the next task;
//! a task already running runs to completion (no forcible V8-style
//! TerminateExecution yet).

use crate::workers::messaging_proxy::{
    CrossThreadSourceLocation, DedicatedWorkerObjectProxy, WorkerChannels, WorkerTask,
};
use crate::workers::worker_global_scope::{
    DedicatedWorkerGlobalScope, FetchCompletion, TimerHandler, WorkerGlobalScopeParams,
    WorkerGlobalScopeState,
    BOOTSTRAP_SOURCE,
};
use crate::workers::worker_script_loader::{self, WorkerMainScript};
use crate::doors::WorkerThreadHost;
use javascript::javascript_runtime::{
    HostObjectRef, HostValue, JavaScriptException, JavaScriptHostBindings, JavaScriptRealm,
    JavaScriptRuntime,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// What the parent hands the new worker thread (GlobalScopeCreationParams
/// plus the main script's source location).
pub struct WorkerStartup {
    pub params: WorkerGlobalScopeParams,
    pub main_script: WorkerMainScript,
}

/// The thread's exit (PerformShutdownOnWorkerThread ->
/// WorkerThreadTerminated), also on unwinding.
struct ExitNotifier(Arc<WorkerChannels>);
impl Drop for ExitNotifier {
    fn drop(&mut self) {
        self.0.MarkExited();
    }
}

/// The longest the loop blocks with nothing scheduled; the parent's
/// termination closes the task runner, which wakes it at once.
const IDLE_WAIT: Duration = Duration::from_secs(60);

/// The worker loop's task sources.
const TASK_SOURCES: usize = 3;

/// The body of the worker's backing thread.
pub fn Run(
    startup: WorkerStartup,
    channels: Arc<WorkerChannels>,
    inbox: mpsc::Receiver<WorkerTask>,
    host: Arc<dyn WorkerThreadHost>,
) {
    let _exit = ExitNotifier(channels.clone());
    let proxy = DedicatedWorkerObjectProxy::new(channels.clone());
    // WorkerBackingThread::InitializeOnBackingThread: this thread's runtime.
    let mut runtime = host.CreateWorkerRuntime();
    let transport = host.CreateWorkerTransport();
    let script_url = startup.params.url.clone();
    let state = WorkerGlobalScopeState::new(startup.params, proxy.clone(), transport);
    let bindings: Rc<RefCell<dyn JavaScriptHostBindings>> =
        Rc::new(RefCell::new(DedicatedWorkerGlobalScope::new(state.clone())));
    // WorkerThread::InitializeOnWorkerThread -> WorkerOrWorkletScript
    // Controller::Initialize: the global scope's realm and its bindings.
    let realm = runtime.CreateRealm(bindings);
    let bootstrap = runtime.EvaluateBootstrap(&realm, BOOTSTRAP_SOURCE, "browser:worker-webidl");
    if let Some(exception) = bootstrap.exception {
        eprintln!(
            "rechrom-worker-error\tbootstrap failed: {} ({}:{})",
            exception.message, exception.source_name, exception.line
        );
    }
    let mut thread = WorkerEventLoop {
        runtime: &mut *runtime,
        realm: &realm,
        state: &state,
        proxy: &proxy,
        queue: VecDeque::new(),
        completed_fetches: VecDeque::new(),
        next_source: 0,
    };
    // DedicatedWorkerGlobalScope::FetchAndRunClassicScript
    // (dedicated_worker_global_scope.cc:315-363) and DidFetchClassicScript
    // (:474-530): load, then InitializeURL with the response URL and run.
    let loaded = state.WithTransport(|transport| {
        worker_script_loader::LoadTopLevel(
            transport,
            &script_url,
            state.Referrer(),
            &startup.main_script,
            &proxy,
        )
    });
    match loaded {
        Ok(script) if !channels.IsRequestedToTerminate() => {
            if let Ok(url) = url::Url::parse(&script.response_url) {
                state.InitializeURL(url);
            }
            let result = thread.runtime.Evaluate(thread.realm, &script.source, script_url.as_str());
            thread.FinishTask(result.exception);
            // The task runner opens to the parent's messages once the script
            // ran (DedicatedWorkerMessagingProxy::DidEvaluateScript).
            thread.RunLoop(&inbox, &channels);
        }
        Ok(_) => {}
        Err(message) => {
            eprintln!("rechrom-worker-error\t{message}");
            proxy.DidFailToFetchClassicScript();
        }
    }
    // PrepareForShutdownOnWorkerThread: the global scope releases its
    // script values before the realm and the runtime.
    drop(thread);
    state.Dispose();
    drop(realm);
    drop(runtime);
}

/// One selected task of the worker loop.
enum Task {
    Message(WorkerTask),
    Timer(crate::workers::worker_global_scope::WorkerTimer),
    Fetch(FetchCompletion),
}

struct WorkerEventLoop<'a> {
    runtime: &'a mut dyn JavaScriptRuntime,
    realm: &'a JavaScriptRealm,
    state: &'a Rc<WorkerGlobalScopeState>,
    proxy: &'a DedicatedWorkerObjectProxy,
    /// Messages received from the task runner and not run yet.
    queue: VecDeque<WorkerTask>,
    /// Finished fetches, each settled in its own task, in order.
    completed_fetches: VecDeque<FetchCompletion>,
    next_source: usize,
}

impl WorkerEventLoop<'_> {
    fn ShouldStop(&self, channels: &WorkerChannels) -> bool {
        channels.IsRequestedToTerminate() || self.state.IsClosing()
    }

    fn RunLoop(&mut self, inbox: &mpsc::Receiver<WorkerTask>, channels: &WorkerChannels) {
        loop {
            if self.ShouldStop(channels) {
                return;
            }
            loop {
                match inbox.try_recv() {
                    Ok(task) => self.queue.push_back(task),
                    Err(mpsc::TryRecvError::Empty) => break,
                    // The parent's task runner closed: TerminateGlobalScope
                    // or ParentObjectDestroyed.
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }
            if let Some(task) = self.SelectTask() {
                self.RunTask(task);
                continue;
            }
            let now = Instant::now();
            let mut wait = IDLE_WAIT;
            if let Some(due) = self.state.Timers().borrow().NextDue() {
                wait = wait.min(due.saturating_duration_since(now));
            }
            if self.state.HasPendingFetches() {
                wait = wait.min(Duration::from_millis(1));
            }
            match inbox.recv_timeout(wait) {
                Ok(task) => self.queue.push_back(task),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// The next runnable task, round-robin over the task sources.
    fn SelectTask(&mut self) -> Option<Task> {
        for attempt in 0..TASK_SOURCES {
            let source = (self.next_source + attempt) % TASK_SOURCES;
            let task = match source {
                0 => self.queue.pop_front().map(Task::Message),
                1 => self
                    .state
                    .Timers()
                    .borrow_mut()
                    .TakeDue(Instant::now())
                    .map(Task::Timer),
                _ => {
                    if self.completed_fetches.is_empty() {
                        self.completed_fetches.extend(self.state.TakeCompletedFetches());
                    }
                    self.completed_fetches.pop_front().map(Task::Fetch)
                }
            };
            if task.is_some() {
                self.next_source = (source + 1) % TASK_SOURCES;
                return task;
            }
        }
        None
    }


    fn RunTask(&mut self, task: Task) {
        let exception = match task {
            // WorkerGlobalScope::ReceiveMessage (worker_global_scope.cc:
            // 643-676): a MessageEvent with the deserialized data, or a
            // messageerror event when the value cannot be deserialized here.
            Task::Message(WorkerTask::Message(message)) => {
                let message_callback = self.state.Callback("message");
                let error_callback = self.state.Callback("messageerror");
                let serialized = javascript::SerializedScriptValue::FromStorageBytes(message.message);
                self.WithHostRuntime(&mut |runtime| {
                    let (callback, arguments) = match runtime.Deserialize(&serialized) {
                        Ok(data) => (message_callback.clone(), vec![data]),
                        Err(_) => (error_callback.clone(), Vec::new()),
                    };
                    if let Some(callback) = callback {
                        let result = runtime.CallValue(
                            &HostValue::JavaScriptFunction(callback),
                            &HostValue::default(),
                            &arguments,
                        );
                        if let Some(thrown) = result.thrown {
                            runtime.ReportException(&thrown);
                        }
                    }
                })
            }
            // DOMTimer::Fired: the handler with the timer's nesting level.
            Task::Timer(timer) => {
                self.state.Timers().borrow_mut().nesting_level = timer.nesting_level;
                let result = match timer.handler {
                    TimerHandler::Function(function) => self.runtime.Call(
                        self.realm,
                        &function,
                        &HostValue::Object(HostObjectRef { id: 0 }),
                        &timer.arguments,
                    ),
                    TimerHandler::Source(source) => {
                        self.runtime.Evaluate(self.realm, &source, "browser:worker-timer")
                    }
                };
                result.exception
            }
            Task::Fetch(completion) => {
                let mut completion = Some(completion);
                self.WithHostRuntime(&mut |runtime| {
                    if let Some(completion) = completion.take() {
                        completion.Settle(runtime);
                    }
                })
            }
        };
        self.FinishTask(exception);
        self.state.Timers().borrow_mut().nesting_level = 0;
    }

    fn WithHostRuntime(
        &mut self,
        run: &mut dyn FnMut(&mut dyn javascript::javascript_runtime::JavaScriptHostRuntime),
    ) -> Option<JavaScriptException> {
        self.runtime.WithHostRuntime(self.realm, run).err()
    }

    /// The end of a task: its exception, the microtask checkpoint and the
    /// exceptions the checkpoint reported.
    fn FinishTask(&mut self, exception: Option<JavaScriptException>) {
        if let Some(exception) = exception {
            self.ReportException(exception);
        }
        self.runtime.PerformMicrotaskCheckpoint();
        for exception in self.runtime.TakePendingExceptions(self.realm) {
            self.ReportException(exception);
        }
    }

    /// An uncaught exception of the worker (WorkerGlobalScope::
    /// ExceptionThrown via the realm's error reporting): the bootstrap
    /// dispatches the ErrorEvent at the global scope; one it did not
    /// cancel goes to the Worker object (DedicatedWorkerObjectProxy::
    /// ReportException).
    fn ReportException(&mut self, exception: JavaScriptException) {
        let message = if exception.message.starts_with("Uncaught") {
            exception.message.clone()
        } else {
            format!("Uncaught {}", exception.message)
        };
        let line = u32::try_from(exception.line).unwrap_or(0);
        let column = u32::try_from(exception.column)
            .ok()
            .filter(|&column| column != u32::MAX)
            .map_or(0, |column| column + 1);
        let mut canceled = false;
        if let Some(callback) = self.state.Callback("error") {
            let arguments = [
                HostValue::String(message.clone()),
                HostValue::String(exception.source_name.clone()),
                HostValue::Number(f64::from(line)),
                HostValue::Number(f64::from(column)),
            ];
            let _ = self.runtime.WithHostRuntime(self.realm, &mut |runtime| {
                let result = runtime.CallValue(
                    &HostValue::JavaScriptFunction(callback.clone()),
                    &HostValue::default(),
                    &arguments,
                );
                canceled = result.thrown.is_none()
                    && result.exception.is_none()
                    && runtime.ToBoolean(&result.value);
            });
        }
        if !canceled {
            self.proxy.ReportException(
                message,
                CrossThreadSourceLocation {
                    url: exception.source_name,
                    line,
                    column,
                },
            );
        }
    }
}
