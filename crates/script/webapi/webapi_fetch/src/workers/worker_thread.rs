//! WorkerThread / DedicatedWorkerThread (core/workers/worker_thread.cc and
//! dedicated_worker_thread.cc at 6c1d401f) on the backing thread the Page's
//! `WorkerThreadHost` spawned: InitializeOnWorkerThread (a new runtime and
//! realm whose global is the DedicatedWorkerGlobalScope, the worker
//! bootstrap), FetchAndRunClassicScriptOnWorkerThread (WorkerClassicScript
//! Loader, then the evaluation), the worker's event loop and
//! PrepareForShutdownOnWorkerThread / PerformShutdownOnWorkerThread.
//!
//! A module worker (WorkerOptions.type "module") instead runs
//! DedicatedWorkerGlobalScope::FetchAndRunModuleScript
//! (dedicated_worker_global_scope.cc:365-410): the top-level module tree is
//! fetched through the worker's module map (`worker_module_map`), then
//! evaluated (WorkerGlobalScope::RunWorkerScript -> ModuleScript::
//! RunScriptOnScriptState). A fetch failure is DidFailToFetchModuleScript
//! (the Worker's `error` Event); a parse error is reported like any
//! uncaught exception of the worker.
//!
//! The event loop selects one task at a time as the worker thread's
//! SequenceManager does (TaskQueueSelector): by TaskPriority first (the
//! scheduler.postTask queues of a higher priority than the worker's normal
//! task queues, user-blocking tasks and continuations and user-visible
//! continuations, run before them; background ones after them), then among
//! the normal-priority task sources (posted messages, DOMTimers, fetch
//! completions, MessagePort and BroadcastChannel messages, module fetch
//! progress for dynamic import(), SubtleCrypto results, networking tasks,
//! the global scope's own posted tasks such as Web Locks answers, and
//! user-visible scheduler tasks) the one whose front task has the oldest
//! EnqueueOrder (`worker_task_queue`): an immediate task takes its order
//! when posted, a delayed one (DOMTimer, delayed postTask) when it becomes
//! due, and a task another thread posted (a message, a network or crypto
//! completion) when the loop first sees it. Each task is followed by its
//! microtask checkpoint and the report of its exceptions
//! (WorkerOrWorkletScriptController / V8 error reporting: an ErrorEvent at
//! the global scope, then DedicatedWorkerObjectProxy::ReportException when
//! it was not canceled). It blocks on its task runner until a message
//! arrives or the next timer is due; a fetch in flight polls the transport
//! every millisecond. Termination (Worker.terminate, the parent's
//! detachment) also interrupts running script. WorkerGlobalScope::close
//! lets the current task finish before stopping the loop.

use foundation::StableSort;
use crate::workers::cross_thread_port::CrossThreadPortMessage;
use crate::workers::messaging_proxy::{
    CrossThreadSourceLocation, DedicatedWorkerObjectProxy, WorkerChannels, WorkerTask,
};
use crate::workers::worker_global_scope::{
    DedicatedWorkerGlobalScope, FetchCompletion, TimerHandler, WorkerGlobalScopeParams,
    WorkerGlobalScopeState, WorkerScriptType,
    BootstrapSource,
};
use crate::workers::worker_module_map::{ModuleLoadError, WorkerModuleMap};
use crate::workers::worker_task_queue::{
    PostedTask, ScheduledWebSchedulingTask, WorkerSchedulerTaskContext, WorkerSchedulingTaskState,
    NORMAL_CLASS,
};
use dom_values::task_attribution::{TaskAttributionTaskState, TaskScopeType};
use crate::workers::worker_script_loader::{self, WorkerMainScript};
use crate::doors::WorkerThreadHost;
use javascript::javascript_runtime::{
    HostObjectRef, HostValue, JavaScriptException, JavaScriptHostBindings,
    JavaScriptModuleResolver, JavaScriptRealm, JavaScriptRuntime,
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

/// The worker loop's normal-priority (kNormalPriority) task sources; the
/// loop services the one whose front task has the oldest EnqueueOrder.
#[derive(Clone, Copy)]
enum NormalSource {
    Message,
    Timer,
    Fetch,
    Port,
    Broadcast,
    Modules,
    Crypto,
    Network,
    /// The global scope's own posted tasks (Web Locks answers, the
    /// LockManager / PermissionService / QuotaManagerHost replies).
    Posted,
    /// The user-visible scheduler.postTask queues.
    WebScheduling,
}

const SOURCE_COUNT: usize = 10;

impl NormalSource {
    const ALL: [NormalSource; SOURCE_COUNT] = [
        Self::Message,
        Self::Timer,
        Self::Fetch,
        Self::Port,
        Self::Broadcast,
        Self::Modules,
        Self::Crypto,
        Self::Network,
        Self::Posted,
        Self::WebScheduling,
    ];
    fn Index(self) -> usize {
        self as usize
    }
}

/// How often the loop polls the transport while a fetch is in flight.
const FETCH_POLL: Duration = Duration::from_millis(1);

/// The body of the worker's backing thread.
pub fn Run(
    startup: WorkerStartup,
    channels: Arc<WorkerChannels>,
    inbox: mpsc::Receiver<WorkerTask>,
    host: Arc<dyn WorkerThreadHost>,
) {
    let _exit = ExitNotifier(channels.clone());
    if channels.IsRequestedToTerminate() {
        return;
    }
    let proxy = DedicatedWorkerObjectProxy::new(channels.clone());
    // WorkerBackingThread::InitializeOnBackingThread: this thread's runtime.
    let mut runtime = host.CreateWorkerRuntime();
    // Blink worker_thread.cc:265-306,551-569. Interrupt this worker's
    // isolate even when a script cannot return to the task queue. QuickJS
    // checks the shared flag at VM safe points, starting after realm setup.
    runtime.SetTerminationSignal(channels.TerminationSignal());
    let transport = host.CreateWorkerTransport();
    let script_url = startup.params.url.clone();
    let source = BootstrapSource(&startup.params);
    let canvas = startup.params.canvas_modules;
    let state = WorkerGlobalScopeState::new(startup.params, proxy.clone(), transport);
    // The parent already resolved a blob token, so this root bypasses StartLoad.
    if matches!(startup.main_script, WorkerMainScript::Blob { .. }) {
        let request = state.ScriptRequest(script_url.as_str(), loader::network::FetchMode::SameOrigin, true);
        if request.fetch.as_ref().is_some_and(|fetch| !fetch.AllowsCSP(&request.url, &request.url, false)) {
            proxy.DidFailToFetchClassicScript();
            return;
        }
        state.Initialize(script_url.clone(), &[]);
    }
    // The worker's canvas resource provider factory and FontCache, made on
    // this thread (OffscreenCanvas in a WorkerGlobalScope).
    if webapi_bindings::bootstrap::CANVAS_2D_AVAILABLE && canvas.drawing && canvas.offscreen {
        state.Canvas().BindServices(host.CreateWorkerCanvasServices());
    }
    let bindings: Rc<RefCell<dyn JavaScriptHostBindings>> =
        Rc::new(RefCell::new(DedicatedWorkerGlobalScope::new(state.clone())));
    // WorkerThread::InitializeOnWorkerThread -> WorkerOrWorkletScript
    // Controller::Initialize: the global scope's realm and its bindings.
    let realm = runtime.CreateRealm(bindings);
    if !channels.IsRequestedToTerminate() {
        let bootstrap = runtime.EvaluateBootstrap(&realm, &source, "browser:worker-webidl");
        if let Some(exception) = bootstrap.exception.filter(|_| !channels.IsRequestedToTerminate()) {
            eprintln!(
                "rechrom-worker-error\tbootstrap failed: {} ({}:{})",
                exception.message, exception.source_name, exception.line
            );
        }
    }
    // The worker's Modulator: its module map serves import() from every
    // script of the realm, classic ones included (Modulator::From(script_
    // state) -> DynamicModuleResolver).
    let modules = WorkerModuleMap::new(state.clone());
    let resolver: Rc<dyn JavaScriptModuleResolver> = modules.clone();
    runtime.EnsureModuleResolver(&realm, resolver.clone());
    let mut thread = WorkerEventLoop {
        runtime: &mut *runtime,
        realm: &realm,
        state: &state,
        proxy: &proxy,
        modules: &modules,
        queue: VecDeque::new(),
        completed_fetches: VecDeque::new(),
        completed_crypto: VecDeque::new(),
        port_order: None,
        broadcast_order: None,
        network_order: None,
        modules_order: None,
    };
    let evaluated = !channels.IsRequestedToTerminate() && match state.ScriptType() {
        WorkerScriptType::Classic => thread.RunClassicScript(&script_url, &startup.main_script),
        WorkerScriptType::Module => {
            thread.RunModuleScript(&script_url, &startup.main_script, &resolver, &channels)
        }
    };
    if evaluated && !channels.IsRequestedToTerminate() {
        // The task runner opens to the parent's messages once the script
        // ran (DedicatedWorkerMessagingProxy::DidEvaluateScript).
        thread.RunLoop(&inbox, &channels);
    }
    // PrepareForShutdownOnWorkerThread: the global scope releases its
    // script values before the realm and the runtime.
    drop(thread);
    modules.Dispose();
    drop(resolver);
    state.Dispose();
    drop(realm);
    drop(runtime);
}

/// One selected task of the worker loop.
enum Task {
    Message(WorkerTask),
    Timer(crate::workers::worker_global_scope::WorkerTimer),
    Fetch(FetchCompletion),
    /// A message on one of the worker's MessagePorts (MessagePort::Accept).
    Port(u64, CrossThreadPortMessage),
    /// A message delivered to one of the worker's BroadcastChannels
    /// (BroadcastChannel::OnMessage).
    Broadcast(u64, Arc<[u8]>),
    /// Module fetches or compilations progressed: the microtask checkpoint
    /// resumes the dynamic imports whose tree finished.
    Modules,
    /// A networking task of a WebSocket or EventSource channel
    /// (`worker_network`).
    Network(u64),
    /// A SubtleCrypto operation's result (CryptoResultImpl's reply task).
    Crypto(webapi_bindings::web_crypto::PendingCryptoOperation),
    /// A task the global scope posted to its own task runner.
    Posted(PostedTask),
    /// A scheduler.postTask task or scheduler.yield continuation.
    WebScheduling(ScheduledWebSchedulingTask),
}

struct WorkerEventLoop<'a> {
    runtime: &'a mut dyn JavaScriptRuntime,
    realm: &'a JavaScriptRealm,
    state: &'a Rc<WorkerGlobalScopeState>,
    proxy: &'a DedicatedWorkerObjectProxy,
    modules: &'a Rc<WorkerModuleMap>,
    /// Messages received from the task runner and not run yet, with their
    /// EnqueueOrders.
    queue: VecDeque<(u64, WorkerTask)>,
    /// Finished fetches, each settled in its own task, in order.
    completed_fetches: VecDeque<(u64, FetchCompletion)>,
    /// Arrived SubtleCrypto results, each settled in its own task.
    completed_crypto: VecDeque<(u64, webapi_bindings::web_crypto::PendingCryptoOperation)>,
    /// The EnqueueOrder of the front task of the task sources whose
    /// producers post from another thread (MessagePort and BroadcastChannel
    /// pipes, the network channels) or whose progress the loop polls
    /// (module fetches): taken when the loop first sees it.
    port_order: Option<u64>,
    broadcast_order: Option<u64>,
    network_order: Option<u64>,
    modules_order: Option<u64>,
}

impl WorkerEventLoop<'_> {
    fn ShouldStop(&self, channels: &WorkerChannels) -> bool {
        channels.IsRequestedToTerminate() || self.state.IsClosing()
    }

    /// DedicatedWorkerGlobalScope::FetchAndRunClassicScript
    /// (dedicated_worker_global_scope.cc:315-363) and DidFetchClassicScript
    /// (:474-530): load, then InitializeURL with the response URL and run.
    /// Returns whether the script was evaluated.
    fn RunClassicScript(&mut self, script_url: &url::Url, main_script: &WorkerMainScript) -> bool {
        match worker_script_loader::LoadTopLevel(self.state, script_url, main_script) {
            Ok(script) => {
                if self.proxy.IsRequestedToTerminate() {
                    return false;
                }
                let result = self.runtime.Evaluate(self.realm, &script.source, script_url.as_str());
                self.FinishTask(result.exception);
                true
            }
            Err(_) if self.proxy.IsRequestedToTerminate() => false,
            Err(message) => {
                eprintln!("rechrom-worker-error\t{message}");
                self.proxy.DidFailToFetchClassicScript();
                false
            }
        }
    }

    /// DedicatedWorkerGlobalScope::FetchAndRunModuleScript
    /// (dedicated_worker_global_scope.cc:365-410): WorkerModulatorImpl
    /// fetches the module tree (ModuleTreeLinker) with the worker's
    /// credentials mode; nothing else of the worker runs meanwhile, so the
    /// thread blocks on the tree. Then DidFetchModuleScript /
    /// RunWorkerScript: InitializeURL with the root's response URL and the
    /// module's evaluation (its top-level await settles in later tasks).
    fn RunModuleScript(
        &mut self,
        script_url: &url::Url,
        main_script: &WorkerMainScript,
        resolver: &Rc<dyn JavaScriptModuleResolver>,
        channels: &WorkerChannels,
    ) -> bool {
        let root = script_url.as_str().to_owned();
        match main_script {
            WorkerMainScript::Blob {
                bytes,
                content_type,
            } => self.modules.InsertSource(&root, bytes, content_type),
            WorkerMainScript::Fetch => self.modules.StartFetch(&root),
        }
        let result = loop {
            if channels.IsRequestedToTerminate() {
                return false;
            }
            let progressed = self.modules.Pump(&mut *self.runtime, self.realm);
            if let Some(result) = self.modules.TreeResult(&root) {
                break result;
            }
            if progressed == 0 {
                std::thread::sleep(FETCH_POLL);
            }
        };
        match result {
            Ok(module) => {
                let Some(record) = module.module.as_ref() else {
                    return false;
                };
                let evaluated = self.runtime.EvaluateCompiledModule(
                    self.realm,
                    record,
                    &module.url,
                    Some(resolver.clone()),
                );
                self.FinishTask(evaluated.exception);
                true
            }
            // A null module script: DidFailToFetchModuleScript.
            Err(ModuleLoadError::Fetch { url, message }) => {
                eprintln!("rechrom-worker-error\tThe module at '{url}' failed to load: {message}");
                self.proxy.DidFailToFetchClassicScript();
                false
            }
            // A module script with a parse error (or an unresolvable
            // specifier): its error is reported as the worker's uncaught
            // exception, and the worker keeps running.
            Err(ModuleLoadError::Parse(exception)) => {
                self.FinishTask(Some(exception));
                true
            }
        }
    }

    fn RunLoop(&mut self, inbox: &mpsc::Receiver<WorkerTask>, channels: &WorkerChannels) {
        loop {
            if self.ShouldStop(channels) {
                return;
            }
            loop {
                match inbox.try_recv() {
                    // A MessagePort pipe's wake: the port source has it.
                    Ok(WorkerTask::Wake) => {}
                    Ok(task) => self.queue.push_back((self.state.Tasks().NextEnqueueOrder(), task)),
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
            // A delayed scheduler.postTask task.
            if let Some(due) = self.state.Tasks().NextWebSchedulingDeadline() {
                wait = wait.min(due.saturating_duration_since(now));
            }
            if self.state.HasPendingFetches() || self.modules.HasPendingWork() {
                wait = wait.min(FETCH_POLL);
            }
            // A WebSocket or EventSource channel's timer; their network
            // messages wake the loop themselves.
            if let Some(due) = self.state.Network().NextDeadline() {
                wait = wait.min(due.saturating_duration_since(now));
            }
            if self.state.Network().HasPostedTask() {
                wait = Duration::ZERO;
            }
            match inbox.recv_timeout(wait) {
                Ok(WorkerTask::Wake) => {}
                Ok(task) => self.queue.push_back((self.state.Tasks().NextEnqueueOrder(), task)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// The tasks the loop finds posted: every cross-thread completion and
    /// polled source takes its EnqueueOrder when first seen, the Web Locks
    /// answers in the worker's inbox become posted tasks, and the DOMTimers
    /// and delayed scheduler tasks that became due take theirs in due-time
    /// order (TaskQueueImpl::MoveReadyDelayedTasksToWorkQueue).
    fn ObserveSources(&mut self, now: Instant) {
        let tasks = self.state.Tasks();
        for completion in self.state.TakeCompletedFetches() {
            self.completed_fetches.push_back((tasks.NextEnqueueOrder(), completion));
        }
        while let Some(operation) = self.state.TakeCompletedCryptoOperation() {
            self.completed_crypto.push_back((tasks.NextEnqueueOrder(), operation));
        }
        if self.port_order.is_none() && self.state.HasPortMessage() {
            self.port_order = Some(tasks.NextEnqueueOrder());
        }
        if self.broadcast_order.is_none() && self.state.HasBroadcastMessage() {
            self.broadcast_order = Some(tasks.NextEnqueueOrder());
        }
        if self.network_order.is_none() {
            let network = self.state.Network();
            if network.HasPostedTask() || network.NextDeadline().is_some_and(|due| due <= now) {
                self.network_order = Some(tasks.NextEnqueueOrder());
            }
        }
        if self.modules_order.is_none() {
            let requested = self.modules.TakeDynamicRequest();
            let progressed =
                self.modules.HasPendingWork() && self.modules.Pump(&mut *self.runtime, self.realm) > 0;
            if requested || progressed {
                self.modules_order = Some(tasks.NextEnqueueOrder());
            }
        }
        crate::workers::worker_platform::DrainLockInbox(self.state);
        enum Due {
            Timer(i32),
            WebScheduling(u64),
        }
        let mut due: Vec<(Instant, Due)> = self
            .state
            .Timers()
            .borrow()
            .DueUnordered(now)
            .into_iter()
            .map(|(at, id)| (at, Due::Timer(id)))
            .collect();
        due.extend(
            tasks
                .DueUnordered(now)
                .into_iter()
                .map(|(at, id)| (at, Due::WebScheduling(id))),
        );
        due.stable_sort_by_key(|(at, _)| *at);
        for (_, entry) in due {
            let order = tasks.NextEnqueueOrder();
            match entry {
                Due::Timer(id) => self.state.Timers().borrow_mut().SetEnqueueOrder(id, order),
                Due::WebScheduling(id) => tasks.SetDueOrder(id, order),
            }
        }
    }

    /// The EnqueueOrder of `source`'s front task, if it has one.
    fn FrontOrder(&self, source: NormalSource, now: Instant) -> Option<u64> {
        match source {
            NormalSource::Message => self.queue.front().map(|(order, _)| *order),
            NormalSource::Timer => self.state.Timers().borrow().FrontOrder(now),
            NormalSource::Fetch => self.completed_fetches.front().map(|(order, _)| *order),
            NormalSource::Port => self.port_order,
            NormalSource::Broadcast => self.broadcast_order,
            NormalSource::Modules => self.modules_order,
            NormalSource::Crypto => self.completed_crypto.front().map(|(order, _)| *order),
            NormalSource::Network => self.network_order,
            NormalSource::Posted => self.state.Tasks().FrontPostedOrder(),
            NormalSource::WebScheduling => self
                .state
                .Tasks()
                .FrontWebSchedulingOrder(now, &|class| class == NORMAL_CLASS),
        }
    }

    /// Take `source`'s front task (None when a polled source answers no
    /// task after all, such as a network post that only carried headers).
    fn TakeFrom(&mut self, source: NormalSource, now: Instant) -> Option<Task> {
        match source {
            NormalSource::Message => self.queue.pop_front().map(|(_, task)| Task::Message(task)),
            NormalSource::Timer => self.state.Timers().borrow_mut().TakeDue(now).map(Task::Timer),
            NormalSource::Fetch => self.completed_fetches.pop_front().map(|(_, fetch)| Task::Fetch(fetch)),
            NormalSource::Port => {
                self.port_order = None;
                self.state
                    .TakePortMessage()
                    .map(|(port, message)| Task::Port(port, message))
            }
            NormalSource::Broadcast => {
                self.broadcast_order = None;
                self.state
                    .TakeBroadcastMessage()
                    .map(|(channel, message)| Task::Broadcast(channel, message))
            }
            // The checkpoint after the task resumes the dynamic imports whose
            // tree finished.
            NormalSource::Modules => self.modules_order.take().map(|_| Task::Modules),
            NormalSource::Crypto => self
                .completed_crypto
                .pop_front()
                .map(|(_, operation)| Task::Crypto(operation)),
            NormalSource::Network => {
                self.network_order = None;
                self.state.Network().TakeTask().map(Task::Network)
            }
            NormalSource::Posted => self.state.Tasks().TakePosted().map(Task::Posted),
            NormalSource::WebScheduling => self
                .state
                .Tasks()
                .TakeWebSchedulingTask(now, &|class| class == NORMAL_CLASS)
                .map(Task::WebScheduling),
        }
    }

    /// The next runnable task (TaskQueueSelector::SelectWorkQueueToService):
    /// the scheduler queues above the normal TaskPriority, then the
    /// normal-priority source whose front task has the oldest EnqueueOrder
    /// (task_queue_selector.cc, work_queue_sets.cc), then the background
    /// scheduler queues.
    fn SelectTask(&mut self) -> Option<Task> {
        let now = Instant::now();
        self.ObserveSources(now);
        // kHighPriorityContinuation, kHighPriority and
        // kNormalPriorityContinuation (non_main_thread_task_queue.cc
        // OnWebSchedulingPriorityChanged).
        if let Some(task) = self
            .state
            .Tasks()
            .TakeWebSchedulingTask(now, &|class| class < NORMAL_CLASS)
        {
            return Some(Task::WebScheduling(task));
        }
        let mut exhausted = [false; SOURCE_COUNT];
        loop {
            let mut best: Option<(u64, NormalSource)> = None;
            for source in NormalSource::ALL {
                if exhausted[source.Index()] {
                    continue;
                }
                if let Some(order) = self.FrontOrder(source, now) {
                    if best.is_none_or(|(current, _)| order < current) {
                        best = Some((order, source));
                    }
                }
            }
            let Some((_, source)) = best else {
                break;
            };
            exhausted[source.Index()] = true;
            if let Some(task) = self.TakeFrom(source, now) {
                return Some(task);
            }
        }
        // kLowPriorityContinuation and kLowPriority: background scheduler
        // tasks run when no normal-priority task is runnable.
        self.state
            .Tasks()
            .TakeWebSchedulingTask(now, &|class| class > NORMAL_CLASS)
            .map(Task::WebScheduling)
    }


    fn RunTask(&mut self, task: Task) {
        let exception = match task {
            // WorkerGlobalScope::ReceiveMessage (worker_global_scope.cc:
            // 643-676): a MessageEvent with the deserialized data, or a
            // messageerror event when the value cannot be deserialized here.
            // The transferred ports are entangled with new ports of this
            // global scope (MessagePort::EntanglePorts): the bootstrap's
            // callback receives their ids after the data.
            Task::Message(WorkerTask::Message(message)) => {
                let ports: Vec<u64> = message
                    .ports
                    .into_iter()
                    .map(|end| self.state.EntanglePort(end))
                    .collect();
                self.DispatchMessage("message", "messageerror", None, message.message, ports)
            }
            Task::Message(WorkerTask::Wake) => None,
            // WorkerAnimationFrameProvider::BeginFrame (worker_animation_
            // frame_provider.cc): the animation frame callbacks run with the
            // frame's timestamp; the canvases' frames are pushed after them
            // (FinishTask).
            Task::Message(WorkerTask::BeginFrame(frame_time)) => {
                let timestamp = self.state.MonotonicTimeToDOMHighResTimeStamp(frame_time);
                match self.state.Callback("animationframe") {
                    Some(callback) => self.WithHostRuntime(&mut |runtime| {
                        let result = runtime.CallValue(
                            &HostValue::JavaScriptFunction(callback.clone()),
                            &HostValue::default(),
                            &[HostValue::Number(timestamp)],
                        );
                        if let Some(thrown) = result.thrown {
                            runtime.ReportException(&thrown);
                        }
                    }),
                    None => None,
                }
            }
            // MessagePort::Accept -> DispatchMessageEvent at the port
            // (message_port.cc:347-472), with its transferred ports.
            Task::Port(port, message) => {
                let ports: Vec<u64> = message
                    .ports
                    .into_iter()
                    .map(|end| self.state.EntanglePort(end))
                    .collect();
                self.DispatchMessage(
                    "portmessage",
                    "portmessageerror",
                    Some(port),
                    message.message,
                    ports,
                )
            }
            // BroadcastChannel::OnMessage (broadcast_channel.cc): a
            // MessageEvent at the channel, or messageerror when the value
            // cannot be deserialized here.
            Task::Broadcast(channel, message) => self.DispatchMessage(
                "broadcastmessage",
                "broadcastmessageerror",
                Some(channel),
                message,
                Vec::new(),
            ),
            // The checkpoint below resumes finished dynamic imports.
            Task::Modules => None,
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
            // The settlement of a SubtleCrypto operation's promise.
            Task::Crypto(operation) => match operation.Settlement() {
                Some((complete, arguments)) => self.WithHostRuntime(&mut |runtime| {
                    let result = runtime.CallValue(
                        &HostValue::JavaScriptFunction(complete.clone()),
                        &HostValue::default(),
                        &arguments,
                    );
                    if let Some(thrown) = result.thrown {
                        runtime.ReportException(&thrown);
                    }
                }),
                None => None,
            },
            Task::Fetch(completion) => {
                let mut completion = Some(completion);
                self.WithHostRuntime(&mut |runtime| {
                    if let Some(completion) = completion.take() {
                        completion.Settle(runtime);
                    }
                })
            }
            Task::Posted(task) => {
                let mut task = Some(task);
                self.WithHostRuntime(&mut |runtime| {
                    if let Some(task) = task.take() {
                        task(runtime);
                    }
                })
            }
            // DOMTask::Invoke: the task body in the task's
            // WebSchedulingTaskState, which carries its SchedulerTaskContext
            // into the callback's promise reactions (a later
            // scheduler.yield() inherits it); DOMTaskContinuation::Invoke
            // resolves the yield() promise.
            Task::WebScheduling(task) => self.WithHostRuntime(&mut |runtime| {
                let scope = match (&task.context, task.continuation) {
                    (Some(context), false) => {
                        let state: Rc<dyn TaskAttributionTaskState> = Rc::new(WorkerSchedulingTaskState {
                            parent: task.parent.clone(),
                            context: Rc::new(WorkerSchedulerTaskContext {
                                context: context.clone(),
                            }),
                        });
                        Some(
                            runtime
                                .TaskAttributionTracker()
                                .SetCurrentTaskState(state, TaskScopeType::SchedulerPostTask),
                        )
                    }
                    _ => None,
                };
                let result = runtime.CallValue(
                    &HostValue::JavaScriptFunction(task.run.clone()),
                    &HostValue::default(),
                    &[],
                );
                drop(scope);
                if let Some(thrown) = result.thrown {
                    runtime.ReportException(&thrown);
                }
            }),
            // A WebSocket's or EventSource's networking task: its network
            // steps, then each event they dispatch through the bootstrap's
            // `network` callback (the script object's EventTarget), while
            // the client still dispatches it.
            Task::Network(id) => {
                let state = self.state.clone();
                let host = state.NetworkHost();
                match state.Network().RunTask(&host, id) {
                    Some((object, client, events)) => {
                        let callback = state.Callback("network");
                        let mut events = Some(events);
                        let exception = self.WithHostRuntime(&mut |runtime| {
                            for event in events.take().unwrap_or_default() {
                                if !client.ShouldDispatch(&event) {
                                    continue;
                                }
                                let arguments = crate::workers::worker_network::WorkerNetworkChannels::EventArguments(
                                    object, &*client, event,
                                );
                                let Some(callback) = &callback else {
                                    continue;
                                };
                                let result = runtime.CallValue(
                                    &HostValue::JavaScriptFunction(callback.clone()),
                                    &HostValue::default(),
                                    &arguments,
                                );
                                if let Some(thrown) = result.thrown {
                                    runtime.ReportException(&thrown);
                                }
                            }
                        });
                        state.Network().FinishTask(object);
                        exception
                    }
                    None => None,
                }
            }
        };
        self.FinishTask(exception);
        self.state.Timers().borrow_mut().nesting_level = 0;
    }

    /// A MessageEvent of serialized `message` (WorkerGlobalScope::
    /// ReceiveMessage at the global scope, MessagePort::
    /// DispatchMessageEvent at port `port`): the bootstrap's callback with
    /// ([port,] data, port ids...), or its messageerror callback when the
    /// value cannot be deserialized here.
    fn DispatchMessage(
        &mut self,
        message_name: &str,
        error_name: &str,
        port: Option<u64>,
        message: Arc<[u8]>,
        ports: Vec<u64>,
    ) -> Option<JavaScriptException> {
        let state = self.state.clone();
        let message_callback = self.state.Callback(message_name);
        let error_callback = self.state.Callback(error_name);
        let serialized = javascript::SerializedScriptValue::FromStorageBytes(message);
        let leading: Vec<HostValue> = port
            .map(|port| HostValue::Number(port as f64))
            .into_iter()
            .collect();
        self.WithHostRuntime(&mut |runtime| {
            let mut arguments = leading.clone();
            // MessageEvent.data and MessageEvent.ports share the same
            // entangled wrappers (v8_script_value_deserializer.cc:732-740).
            let received = state.WrapMessagePorts(runtime, ports.iter().copied());
            let callback = match received.ok().and_then(|ports| {
                runtime.DeserializeWithMessagePorts(&serialized, &ports)
                    .map(|data| (data, ports))
                    .ok()
            }) {
                Some((data, ports)) => {
                    arguments.push(data);
                    arguments.extend(ports);
                    message_callback.clone()
                }
                None => error_callback.clone(),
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

    fn WithHostRuntime(
        &mut self,
        run: &mut dyn FnMut(&mut dyn javascript::javascript_runtime::JavaScriptHostRuntime),
    ) -> Option<JavaScriptException> {
        self.runtime.WithHostRuntime(self.realm, run).err()
    }

    /// The end of a task: its exception, the microtask checkpoint and the
    /// exceptions the checkpoint reported.
    fn FinishTask(&mut self, exception: Option<JavaScriptException>) {
        // Termination skips script error dispatch and the microtask checkpoint.
        if self.proxy.IsRequestedToTerminate() {
            return;
        }
        if let Some(exception) = exception {
            self.ReportException(exception);
        }
        self.runtime.PerformMicrotaskCheckpoint();
        if self.proxy.IsRequestedToTerminate() {
            return;
        }
        for exception in self.runtime.TakePendingExceptions(self.realm) {
            self.ReportException(exception);
        }
        // CanvasRenderingContext::DidProcessTask: the OffscreenCanvases that
        // drew in this task push their frames to their placeholders.
        self.state.Canvas().PushFrames();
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
