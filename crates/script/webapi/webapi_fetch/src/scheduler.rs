//! Prioritized Task Scheduling behind the generated `SchedulerImpl`,
//! `TaskControllerImpl`, `TaskSignalImpl` and `TaskPriorityChangeEventImpl`
//! (idl/scheduler.idl, task_controller.idl, task_signal.idl,
//! task_priority_change_event.idl; Chromium core/scheduler/
//! dom_scheduler.cc, dom_task.cc, dom_task_continuation.cc,
//! dom_task_signal.cc, dom_task_controller.cc and
//! task_priority_change_event.cc at 6c1d401f).
//!
//! The Window's DOMScheduler posts each scheduler.postTask callback (a
//! DOMTask) and each scheduler.yield continuation (a DOMTaskContinuation) to
//! the frame's web scheduling task queues: the Window task runner's
//! priority queues the facade binds ([`WebSchedulingTaskRunner`]), whose
//! selection follows FrameSchedulerImpl's TaskPriority of a
//! WebSchedulingTaskQueue (user-blocking above the frame's normal task
//! queues, user-visible with them, background below them; continuations
//! one step above their priority's tasks). A queue's priority is read at
//! selection: a task posted with a TaskSignal follows that signal's
//! priority changes (DOMScheduler::OnPriorityChange).
//!
//! A TaskSignal is an AbortSignal (DOMTaskSignal : AbortSignal): its
//! AbortSignal half is `interaction`'s AbortSignal, which the native
//! TaskSignal wraps and whose identity it shares, so AbortSignal's members,
//! `abort` events and every consumer of a signal (fetch, addEventListener)
//! see the same object. TaskController (DOMTaskController :
//! AbortController) owns the AbortController whose signal it wraps.
//!
//! scheduler.yield() inherits the running postTask task's abort and
//! priority sources through task attribution: DOMTask::Invoke sets a
//! WebSchedulingTaskState carrying its SchedulerTaskContext as the current
//! task state, which the VM's continuation-preserved data carries into the
//! callback's promise reactions (DOMScheduler::
//! GetSchedulerTaskContextForYield).
//!
//! An abort algorithm cannot reach the script runtime, so the rejection it
//! causes is settled when the aborting invocation ends
//! (`WindowFetchState::DeferSettlement`), before any microtask of the
//! aborting script runs.

use crate::doors::WebSchedulingTaskRunner;
use crate::idl::{
    self, SchedulerImpl, TaskControllerImpl, TaskPriority, TaskPriorityChangeEventImpl,
    TaskSignalImpl,
};
use crate::script_tasks::{NewResolver, Settle, Thrown};
use crate::script_value::{host, value};
use crate::window_fetch::WindowFetchStore;
use crate::wrapper_store::NativeFromValue;
use dom_values::task_attribution::{TaskAttributionInfo, TaskAttributionTaskState, TaskScopeType};
use interaction::abort::{
    AbortAlgorithm, AbortController, AbortSignal, AbortSignalInvocation, AlgorithmHandle,
};
use interaction::events::{
    Event as NativeEvent, EventInit as NativeEventInit, EventInterface, EventRef, EventTarget,
    EventTargetRef,
};
use interaction::script::{ScriptNativeObject, Value};
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// The interfaces this module binds.
pub fn IsScheduler(interface: &str) -> bool {
    matches!(
        interface,
        "Scheduler" | "TaskController" | "TaskSignal" | "TaskPriorityChangeEvent"
    )
}

/// WebSchedulingPriority's index (web_scheduling_priority.h): 0
/// user-blocking, 1 user-visible, 2 background.
fn Rank(priority: TaskPriority) -> u8 {
    match priority {
        TaskPriority::UserBlocking => 0,
        TaskPriority::UserVisible => 1,
        TaskPriority::Background => 2,
    }
}

/// DOMScheduler's kDefaultPriority.
const DEFAULT_PRIORITY: TaskPriority = TaskPriority::UserVisible;

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

// ---- TaskPriorityChangeEvent (task_priority_change_event.cc) ----

/// TaskPriorityChangeEvent: an Event with its previous priority.
pub struct TaskPriorityChangeEvent {
    event: NativeEvent,
    previous_priority: TaskPriority,
}

impl EventInterface for TaskPriorityChangeEvent {
    fn BaseEvent(&self) -> &NativeEvent {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut NativeEvent {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "TaskPriorityChangeEvent"
    }
}

// ---- TaskSignal (dom_task_signal.cc) ----

/// DOMTaskSignal: an AbortSignal with a priority. `signal` is its
/// AbortSignal half (the AbortSignal object itself: the native shares its
/// identity, ScriptIdentity, and its EventTarget).
pub struct DOMTaskSignal {
    self_: Weak<Self>,
    signal: Rc<AbortSignal>,
    priority: Cell<TaskPriority>,
    /// `is_priority_changing_`.
    is_priority_changing: Cell<bool>,
    /// The priority composition manager: settled (a fixed priority, or a
    /// dependent signal whose priority source is fixed), and the dependent
    /// signals of a source signal (SourceSignalCompositionManager::
    /// GetDependentSignals).
    priority_settled: Cell<bool>,
    dependents: RefCell<Vec<Weak<DOMTaskSignal>>>,
}

impl DOMTaskSignal {
    fn new(signal: Rc<AbortSignal>, priority: TaskPriority, settled: bool) -> Rc<Self> {
        Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            signal,
            priority: Cell::new(priority),
            is_priority_changing: Cell::new(false),
            priority_settled: Cell::new(settled),
            dependents: RefCell::new(Vec::new()),
        })
    }
    /// The AbortSignal half.
    pub fn AbortSignal(&self) -> &Rc<AbortSignal> {
        &self.signal
    }
    /// DOMTaskSignal::priority.
    pub fn Priority(&self) -> TaskPriority {
        self.priority.get()
    }
    /// DOMTaskSignal::HasFixedPriority.
    pub fn HasFixedPriority(&self) -> bool {
        self.priority_settled.get()
    }
    /// DOMTaskSignal::SignalPriorityChange (dom_task_signal.cc): the new
    /// priority (which the web scheduling queues following this signal read
    /// at their next selection), then a `prioritychange` event with the
    /// previous priority through `dispatch`, then the dependent signals.
    fn SignalPriorityChange(
        &self,
        priority: TaskPriority,
        dispatch: &dyn Fn(&DOMTaskSignal, TaskPriority),
    ) -> IDLResult<()> {
        if self.is_priority_changing.get() {
            return Err(IDLException::DOM(
                "NotAllowedError",
                "Cannot change priority when a prioritychange event is in progress.",
            ));
        }
        if self.priority.get() == priority {
            return Ok(());
        }
        self.is_priority_changing.set(true);
        let previous = self.priority.replace(priority);
        dispatch(self, previous);
        let dependents: Vec<Rc<DOMTaskSignal>> =
            self.dependents.borrow().iter().filter_map(Weak::upgrade).collect();
        let mut result = Ok(());
        for dependent in dependents {
            if let Err(error) = dependent.SignalPriorityChange(priority, dispatch) {
                result = Err(error);
                break;
            }
        }
        self.is_priority_changing.set(false);
        result
    }
    /// DOMTaskSignal::DetachFromController: the priority composition
    /// settles with the controller.
    fn DetachFromController(&self) {
        self.priority_settled.set(true);
        self.dependents.borrow_mut().clear();
    }
}

impl ScriptNativeObject for DOMTaskSignal {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    /// The AbortSignal half's identity: a DOMTaskSignal is that object, so
    /// every path naming the AbortSignal (its trace, its `abort` event
    /// target) finds this wrapper.
    fn ScriptIdentity(&self) -> usize {
        ScriptNativeObject::ScriptIdentity(&*self.signal)
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TaskSignal"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        ScriptNativeObject::EventTarget(&*self.signal)
    }
    fn DidAddEventListener(&self, kind: &str) {
        ScriptNativeObject::DidAddEventListener(&*self.signal, kind)
    }
    fn DidRemoveEventListener(&self, kind: &str) {
        ScriptNativeObject::DidRemoveEventListener(&*self.signal, kind)
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        ScriptNativeObject::VisitScriptValues(&*self.signal, visit)
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        ScriptNativeObject::VisitNativeObjects(&*self.signal, visit)
    }
}

// ---- TaskController (dom_task_controller.cc) ----

/// DOMTaskController: an AbortController whose signal is a TaskSignal.
pub struct DOMTaskController {
    controller: Rc<AbortController>,
    signal: Rc<DOMTaskSignal>,
}

impl Drop for DOMTaskController {
    fn drop(&mut self) {
        self.signal.DetachFromController();
    }
}

impl ScriptNativeObject for DOMTaskController {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TaskController"
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.signal.clone());
    }
}

// ---- Scheduler (dom_scheduler.cc) ----

/// DOMScheduler: the Window's `scheduler` (its state is
/// [`SchedulerState`]).
pub struct DOMScheduler;

impl ScriptNativeObject for DOMScheduler {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Scheduler"
    }
}

/// Where a task queue's priority comes from (DOMScheduler::GetTaskQueue): a
/// fixed-priority queue, or the dynamic-priority queue of a TaskSignal.
#[derive(Clone)]
enum PrioritySource {
    Fixed(TaskPriority),
    Signal(Rc<DOMTaskSignal>),
}

impl PrioritySource {
    fn Priority(&self) -> TaskPriority {
        match self {
            Self::Fixed(priority) => *priority,
            Self::Signal(signal) => signal.Priority(),
        }
    }
    /// The queue's priority as the task runner reads it at selection.
    fn RankSource(&self) -> Rc<dyn Fn() -> u8> {
        match self {
            Self::Fixed(priority) => {
                let rank = Rank(*priority);
                Rc::new(move || rank)
            }
            Self::Signal(signal) => {
                let signal = Rc::downgrade(signal);
                Rc::new(move || signal.upgrade().map_or(1, |signal| Rank(signal.Priority())))
            }
        }
    }
}

/// SchedulerTaskContext (scheduler_task_context.h): a postTask task's abort
/// and priority sources, which scheduler.yield() inherits, and the
/// ExecutionContext they belong to (CanPropagateTo).
struct SchedulerTaskContext {
    context: usize,
    abort_source: Option<Rc<AbortSignal>>,
    priority_source: PrioritySource,
}

/// WebSchedulingTaskState (web_scheduling_task_state.cc): the task state a
/// DOMTask runs its callback in: the posting task's attribution and the
/// task's SchedulerTaskContext.
struct WebSchedulingTaskState {
    parent: Option<Rc<TaskAttributionInfo>>,
    context: Rc<SchedulerTaskContext>,
}

impl TaskAttributionTaskState for WebSchedulingTaskState {
    fn GetTaskAttributionInfo(&self) -> Option<Rc<TaskAttributionInfo>> {
        self.parent.clone()
    }
    fn GetSchedulerTaskContext(&self) -> Option<Rc<dyn Any>> {
        Some(self.context.clone())
    }
}

/// DOMTask::ExecutionState.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExecutionState {
    NotStarted,
    RunningSync,
}

/// A posted DOMTask or DOMTaskContinuation.
struct PendingTask {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    /// The postTask callback (None for a yield continuation).
    callback: Option<JavaScriptFunction>,
    task_state: Option<Rc<WebSchedulingTaskState>>,
    /// The web scheduling task runner's task (TaskHandle).
    posted: u64,
    /// The abort source and its algorithm (`abort_handle_`).
    abort_source: Option<Rc<AbortSignal>>,
    _abort: Option<Rc<AlgorithmHandle>>,
    state: ExecutionState,
}

/// The Window's DOMScheduler state.
#[derive(Default)]
pub struct SchedulerState {
    scheduler: RefCell<Option<Rc<DOMScheduler>>>,
    runner: OnceCell<WebSchedulingTaskRunner>,
    tasks: RefCell<HashMap<u64, PendingTask>>,
    next_task: Cell<u64>,
}

impl SchedulerState {
    /// The DOMScheduler, once created.
    pub(crate) fn Existing(&self) -> Option<Rc<DOMScheduler>> {
        self.scheduler.borrow().clone()
    }
    /// Bind the Window's web scheduling task queues.
    pub fn BindTaskRunner(&self, runner: WebSchedulingTaskRunner) {
        let _ = self.runner.set(runner);
    }
    /// The Window's one DOMScheduler (DOMScheduler::scheduler, a
    /// Supplement of the ExecutionContext).
    pub(crate) fn Scheduler(&self) -> Rc<DOMScheduler> {
        self.scheduler
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(DOMScheduler))
            .clone()
    }
}

/// The abort algorithm of a posted task (DOMTask::OnAbort,
/// DOMTaskContinuation::OnAbort).
struct TaskAbortAlgorithm<S> {
    owner: Weak<S>,
    id: u64,
    signal: Weak<AbortSignal>,
}

impl<S: WindowFetchStore> AbortAlgorithm for TaskAbortAlgorithm<S> {
    fn Run(&self, invocation: &dyn AbortSignalInvocation) {
        let (Some(owner), Some(signal)) = (self.owner.upgrade(), self.signal.upgrade()) else {
            return;
        };
        let reason = host(&signal.Reason(invocation));
        let weak = self.owner.clone();
        let id = self.id;
        owner.FetchState().DeferSettlement(Box::new(move |runtime| {
            if let Some(owner) = weak.upgrade() {
                TaskAborted(&*owner, id, reason, runtime);
            }
        }));
    }
}

/// DOMTask::OnAbort / DOMTaskContinuation::OnAbort: a task that has not
/// run is cancelled and its promise rejected with the abort reason; a
/// running postTask callback's promise is rejected; a finished task (or
/// one whose callback returned a promise) is unaffected.
fn TaskAborted<S: WindowFetchStore>(
    owner: &S,
    id: u64,
    reason: HostValue,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    let state = &owner.FetchState().scheduler;
    let (reject, posted) = {
        let mut tasks = state.tasks.borrow_mut();
        let Some(execution) = tasks.get(&id).map(|task| task.state) else {
            return;
        };
        match execution {
            ExecutionState::NotStarted => {
                let Some(task) = tasks.remove(&id) else {
                    return;
                };
                (task.reject, Some(task.posted))
            }
            ExecutionState::RunningSync => match tasks.get(&id) {
                Some(task) => (task.reject.clone(), None),
                None => return,
            },
        }
    };
    // task_handle_.Cancel(): the task that has not run never runs.
    if let (Some(posted), Some(runner)) = (posted, state.runner.get()) {
        (runner.cancel)(posted);
    }
    if owner.IsContextDestroyed() {
        return;
    }
    Settle(runtime, &reject, reason);
}

/// Post a DOMTask or DOMTaskContinuation on the queue of `priority`;
/// `delay_ms` 0 for a continuation.
#[allow(clippy::too_many_arguments)]
fn PostTask<S: WindowFetchStore>(
    owner: &S,
    priority: &PrioritySource,
    delay_ms: u64,
    continuation: bool,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    callback: Option<JavaScriptFunction>,
    task_state: Option<Rc<WebSchedulingTaskState>>,
    abort_source: Option<Rc<AbortSignal>>,
) -> IDLResult<()> {
    let state = &owner.FetchState().scheduler;
    let runner = state.runner.get().cloned().ok_or_else(|| {
        IDLException::DOM("NotSupportedError", "Current window is detached")
    })?;
    let id = state.next_task.get() + 1;
    state.next_task.set(id);
    // `abort_source->CanAbort()`: the abort algorithm.
    let abort = abort_source.as_ref().filter(|signal| signal.CanAbort()).and_then(|signal| {
        signal.AddScopedAlgorithm(Rc::new(TaskAbortAlgorithm {
            owner: owner.WeakSelf(),
            id,
            signal: Rc::downgrade(signal),
        }))
    });
    let weak = owner.WeakSelf();
    let posted = (runner.post)(
        priority.RankSource(),
        delay_ms,
        continuation,
        Box::new(move |runtime| {
            if let Some(owner) = weak.upgrade() {
                RunTask(&*owner, id, runtime);
            }
        }),
    );
    state.tasks.borrow_mut().insert(
        id,
        PendingTask {
            resolve,
            reject,
            callback,
            task_state,
            posted,
            abort_source,
            _abort: abort,
            state: ExecutionState::NotStarted,
        },
    );
    Ok(())
}

/// DOMTask::Invoke / DOMTaskContinuation::Invoke.
fn RunTask<S: WindowFetchStore>(owner: &S, id: u64, runtime: &mut dyn JavaScriptHostRuntime) {
    let state = &owner.FetchState().scheduler;
    let (callback, task_state, resolve, reject) = {
        let mut tasks = state.tasks.borrow_mut();
        let Some(task) = tasks.get_mut(&id) else {
            return;
        };
        task.state = ExecutionState::RunningSync;
        (
            task.callback.take(),
            task.task_state.clone(),
            task.resolve.clone(),
            task.reject.clone(),
        )
    };
    if owner.IsContextDestroyed() {
        state.tasks.borrow_mut().remove(&id);
        return;
    }
    match callback {
        // DOMTaskContinuation::Invoke: resolve the yield() promise.
        None => Settle(runtime, &resolve, HostValue::default()),
        // DOMTask::InvokeInternal: the callback in the task's
        // WebSchedulingTaskState; its result resolves the promise, its
        // exception rejects it.
        Some(callback) => {
            let tracker = runtime.TaskAttributionTracker();
            let scope = task_state.map(|task_state| {
                let task_state: Rc<dyn TaskAttributionTaskState> = task_state;
                tracker.SetCurrentTaskState(task_state, TaskScopeType::SchedulerPostTask)
            });
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(callback),
                &HostValue::default(),
                &[],
            );
            drop(scope);
            match Thrown(runtime, &result) {
                Some(thrown) => Settle(runtime, &reject, thrown),
                None => Settle(runtime, &resolve, result.value),
            }
        }
    }
    // ExecutionState::kFinished: the abort algorithm is removed (an abort
    // while the callback's promise is pending changes nothing).
    let finished = state.tasks.borrow_mut().remove(&id);
    if let Some(task) = finished {
        if let (Some(signal), Some(handle)) = (&task.abort_source, &task._abort) {
            signal.RemoveAlgorithm(handle);
        }
    }
}

/// The receiver of one generated Scheduler / TaskController / TaskSignal /
/// TaskPriorityChangeEvent member: wrapper `receiver` of the Window's store
/// (0 for a constructor or static operation), the Window's event
/// invocation (abort and prioritychange dispatch) and the turn's runtime.
pub struct SchedulerBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub invocation: Option<&'a dyn AbortSignalInvocation>,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    pub receiver: u64,
}

impl<S: WindowFetchStore> SchedulerBinding<'_, S> {
    fn Runtime(&mut self) -> IDLResult<&mut dyn JavaScriptHostRuntime> {
        match self.runtime.as_deref_mut() {
            Some(runtime) => Ok(runtime),
            None => Err(IDLException::NotImplemented),
        }
    }
    fn TaskSignal(&self) -> IDLResult<Rc<DOMTaskSignal>> {
        NativeFromValue::<DOMTaskSignal>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(Illegal)
    }
    fn TaskController(&self) -> IDLResult<Rc<DOMTaskController>> {
        NativeFromValue::<DOMTaskController>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(Illegal)
    }
    /// The `prioritychange` event of DOMTaskSignal::SignalPriorityChange: a
    /// trusted TaskPriorityChangeEvent at the signal, in this invocation.
    fn DispatchPriorityChange(&self, signal: &DOMTaskSignal, previous: TaskPriority) {
        let (Some(clock), Some(invocation)) = (self.store.Clock(), self.invocation) else {
            return;
        };
        let target = signal.AbortSignal().target.clone();
        if target.GetExecutionContext().is_none() {
            return;
        }
        let event = EventRef::new(TaskPriorityChangeEvent {
            event: NativeEvent::CreateWithType("prioritychange", clock.as_ref()),
            previous_priority: previous,
        });
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        let current: EventTargetRef = target.clone();
        target.DispatchEventInternalWithTarget(
            &event,
            current,
            Some(invocation.EventListenerInvoker()),
        );
    }
    /// Bind `signal` at the allocated wrapper `id`.
    fn BindSignal(&self, id: u64, signal: Rc<DOMTaskSignal>) -> HostObjectRef {
        self.store.StoreAt(id, signal.clone());
        self.store.Trace(signal);
        HostObjectRef { id }
    }
    /// The current task's SchedulerTaskContext this Window may use
    /// (GetSchedulerTaskContextForYield, CanPropagateTo).
    fn InheritedContext(&mut self) -> Option<Rc<SchedulerTaskContext>> {
        let context = self.store.FetchState() as *const _ as usize;
        let tracker = self.runtime.as_deref_mut()?.TaskAttributionTracker();
        let inherited: Rc<dyn Any> = tracker.CurrentSchedulerTaskContext()?;
        inherited
            .downcast::<SchedulerTaskContext>()
            .ok()
            .filter(|inherited| inherited.context == context)
    }
}

// cpp: third_party/blink/renderer/core/scheduler/dom_scheduler.cc
impl<S: WindowFetchStore> SchedulerImpl for SchedulerBinding<'_, S> {
    /// DOMScheduler::postTask.
    fn postTask(
        &mut self,
        callback: JavaScriptFunction,
        options: idl::SchedulerPostTaskOptions,
    ) -> IDLResult<HostValue> {
        if self.store.IsContextDestroyed() {
            return Err(IDLException::DOM("NotSupportedError", "Current window is detached"));
        }
        let signal_option: Option<(Rc<AbortSignal>, Option<Rc<DOMTaskSignal>>)> = match options.signal {
            Some(signal) => {
                let value = HostValue::Object(signal);
                let task_signal = NativeFromValue::<DOMTaskSignal>(self.store, &value);
                let abort = self.store.SignalFromValue(&value).ok_or_else(|| {
                    IDLException::TypeError(
                        "Failed to read the 'signal' property from 'SchedulerPostTaskOptions': Failed to convert value to 'AbortSignal'."
                            .into(),
                    )
                })?;
                Some((abort, task_signal))
            }
            None => None,
        };
        if let Some((signal, _)) = &signal_option {
            if let Err(reason) = signal.ThrowIfAborted() {
                let runtime = self.Runtime()?;
                return crate::promise::RejectedWith(runtime, host(&reason));
            }
        }
        // The priority option overrides the signal for priority.
        let priority_source = match (options.priority, &signal_option) {
            (Some(priority), _) => PrioritySource::Fixed(priority),
            (None, Some((_, Some(task_signal)))) => PrioritySource::Signal(task_signal.clone()),
            _ => PrioritySource::Fixed(DEFAULT_PRIORITY),
        };
        let priority_source = match priority_source {
            PrioritySource::Signal(signal) if signal.HasFixedPriority() => {
                PrioritySource::Fixed(signal.Priority())
            }
            source => source,
        };
        let abort_source = signal_option.map(|(signal, _)| signal);
        let context = self.store.FetchState() as *const _ as usize;
        let runtime = self.Runtime()?;
        let parent = runtime.TaskAttributionTracker().CurrentTaskState();
        let task_state = Rc::new(WebSchedulingTaskState {
            parent,
            context: Rc::new(SchedulerTaskContext {
                context,
                abort_source: abort_source.clone(),
                priority_source: priority_source.clone(),
            }),
        });
        let resolver = NewResolver(runtime)?;
        PostTask(
            self.store,
            &priority_source,
            options.delay,
            false,
            resolver.resolve,
            resolver.reject,
            Some(callback),
            Some(task_state),
            abort_source,
        )?;
        Ok(resolver.promise)
    }
    /// DOMScheduler::yield: a continuation inheriting the current postTask
    /// task's abort and priority sources.
    fn r#yield(&mut self) -> IDLResult<HostValue> {
        if self.store.IsContextDestroyed() {
            return Err(IDLException::DOM("NotSupportedError", "Current window is detached"));
        }
        let inherited = self.InheritedContext();
        let abort_source = inherited.as_ref().and_then(|context| context.abort_source.clone());
        if let Some(signal) = &abort_source {
            if let Err(reason) = signal.ThrowIfAborted() {
                let runtime = self.Runtime()?;
                return crate::promise::RejectedWith(runtime, host(&reason));
            }
        }
        let priority_source = inherited
            .map(|context| context.priority_source.clone())
            .unwrap_or(PrioritySource::Fixed(DEFAULT_PRIORITY));
        let runtime = self.Runtime()?;
        let resolver = NewResolver(runtime)?;
        PostTask(
            self.store,
            &priority_source,
            0,
            true,
            resolver.resolve,
            resolver.reject,
            None,
            None,
            abort_source,
        )?;
        Ok(resolver.promise)
    }
}

// cpp: third_party/blink/renderer/core/scheduler/dom_task_controller.cc
impl<S: WindowFetchStore> TaskControllerImpl for SchedulerBinding<'_, S> {
    /// DOMTaskController::Create: an AbortController whose signal is a
    /// TaskSignal of the init's priority.
    fn Constructor(&mut self, init: idl::TaskControllerInit) -> IDLResult<HostObjectRef> {
        let store = self.store;
        let signal_id = store.Allocate();
        let controller = AbortController::new(store.AbortSignalContext(signal_id));
        let signal = DOMTaskSignal::new(controller.Signal().clone(), init.priority, false);
        self.BindSignal(signal_id, signal.clone());
        let id = store.Allocate();
        let task_controller = Rc::new(DOMTaskController {
            controller,
            signal,
        });
        store.StoreAt(id, task_controller.clone());
        store.Trace(task_controller);
        Ok(HostObjectRef { id })
    }
    /// DOMTaskController::setPriority.
    fn setPriority(&mut self, priority: TaskPriority) -> IDLResult<()> {
        let controller = self.TaskController()?;
        controller
            .signal
            .SignalPriorityChange(priority, &|signal, previous| self.DispatchPriorityChange(signal, previous))
    }
}

// cpp: third_party/blink/renderer/core/scheduler/dom_task_signal.cc
impl<S: WindowFetchStore> TaskSignalImpl for SchedulerBinding<'_, S> {
    /// DOMTaskSignal::any: a composite AbortSignal of `signals` whose
    /// priority follows the init's TaskSignal, or is the init's fixed
    /// priority.
    fn any(&mut self, signals: Vec<HostObjectRef>, init: idl::TaskSignalAnyInit) -> IDLResult<HostObjectRef> {
        let sources = signals
            .into_iter()
            .map(|signal| self.store.SignalFromValue(&HostValue::Object(signal)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(Illegal)?;
        let priority_source = NativeFromValue::<DOMTaskSignal>(self.store, &init.priority);
        let priority = match &priority_source {
            Some(source) => source.Priority(),
            None => match &init.priority {
                HostValue::String(text) => match text.as_str() {
                    "user-blocking" => TaskPriority::UserBlocking,
                    "background" => TaskPriority::Background,
                    "user-visible" => TaskPriority::UserVisible,
                    _ => return Err(Illegal()),
                },
                _ => return Err(Illegal()),
            },
        };
        let id = self.store.Allocate();
        let composite = AbortSignal::Composite(self.store.AbortSignalContext(id), &sources);
        let settled = priority_source.as_ref().is_none_or(|source| source.HasFixedPriority());
        let signal = DOMTaskSignal::new(composite, priority, settled);
        if let Some(source) = priority_source.filter(|source| !source.HasFixedPriority()) {
            source.dependents.borrow_mut().push(Rc::downgrade(&signal));
        }
        Ok(self.BindSignal(id, signal))
    }
    fn priority(&self) -> IDLResult<TaskPriority> {
        Ok(self.TaskSignal()?.Priority())
    }
}

// cpp: third_party/blink/renderer/core/scheduler/task_priority_change_event.cc
impl<S: WindowFetchStore> TaskPriorityChangeEventImpl for SchedulerBinding<'_, S> {
    fn previousPriority(&self) -> IDLResult<TaskPriority> {
        let event = self
            .store
            .BoundEvent(self.receiver)
            .and_then(|event| event.Typed::<TaskPriorityChangeEvent>())
            .ok_or_else(Illegal)?;
        let priority = event.borrow().previous_priority;
        Ok(priority)
    }
    /// TaskPriorityChangeEvent::Create(type, init).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::TaskPriorityChangeEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock = self.store.Clock().ok_or_else(Illegal)?;
        let event = EventRef::new(TaskPriorityChangeEvent {
            event: NativeEvent::CreateWithInitializer(
                kind.ToText(),
                &NativeEventInit {
                    bubbles: init.bubbles,
                    cancelable: init.cancelable,
                    composed: init.composed,
                },
                clock.as_ref(),
            ),
            previous_priority: init.previousPriority,
        });
        Ok(HostObjectRef {
            id: self.store.BindConstructedEvent(&event),
        })
    }
}

/// One generated member of the scheduler interfaces on wrapper `receiver`
/// (0 for a constructor or TaskSignal.any). AbortController's `signal` and
/// `abort` on a TaskController and AbortSignal's members on a TaskSignal
/// run over the AbortController / AbortSignal halves.
#[allow(clippy::too_many_arguments)]
pub fn Dispatch<S: WindowFetchStore>(
    store: &S,
    invocation: Option<&dyn AbortSignalInvocation>,
    runtime: Option<&mut dyn JavaScriptHostRuntime>,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = SchedulerBinding {
        store,
        invocation,
        runtime,
        receiver,
    };
    match interface {
        "Scheduler" => idl::DispatchScheduler(&mut binding, operation, member, arguments),
        "TaskController" => match (operation, member) {
            // AbortController::signal ([SameObject]): the TaskSignal.
            (IDLOperation::Get, "signal") => Some(match binding.TaskController() {
                Ok(controller) => {
                    let signal: Rc<dyn ScriptNativeObject> = controller.signal.clone();
                    let id = store.EnsureObject(signal);
                    webapi_bindings::host_result::value(HostValue::Object(HostObjectRef { id }))
                }
                Err(error) => error.IntoHostResult(),
            }),
            // AbortController::abort(reason).
            (IDLOperation::Call, "abort") => Some(match (binding.TaskController(), invocation) {
                (Ok(controller), Some(invocation)) => {
                    let reason = value(arguments.first().cloned().unwrap_or_default());
                    controller.controller.Signal().SignalAbort(invocation, reason);
                    webapi_bindings::host_result::value(HostValue::default())
                }
                (Err(error), _) => error.IntoHostResult(),
                (Ok(_), None) => IDLException::NotImplemented.IntoHostResult(),
            }),
            _ => idl::DispatchTaskController(&mut binding, operation, member, arguments),
        },
        "TaskSignal" => idl::DispatchTaskSignal(&mut binding, operation, member, arguments)
            .or_else(|| {
                invocation.and_then(|invocation| {
                    crate::bindings::DispatchAbort(store, invocation, "AbortSignal", receiver, operation, member, arguments)
                })
            }),
        "TaskPriorityChangeEvent" => {
            idl::DispatchTaskPriorityChangeEvent(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}

/// ExecutionContext teardown (DOMScheduler::ContextDestroyed): the posted
/// tasks are dropped with their abort algorithms (the TaskSignals'
/// AbortSignal halves are destroyed with the other signals,
/// `abort_context::ContextDestroyed`).
pub fn ContextDestroyed<S: WindowFetchStore>(store: &S) {
    let state = &store.FetchState().scheduler;
    let tasks: Vec<PendingTask> = state.tasks.borrow_mut().drain().map(|(_, task)| task).collect();
    if let Some(runner) = state.runner.get() {
        for task in &tasks {
            (runner.cancel)(task.posted);
        }
    }
    drop(tasks);
}
/// The Window's `scheduler` wrapper ([SameObject], rooted for the
/// context's lifetime).
pub(crate) fn SchedulerObject<S: WindowFetchStore>(store: &S) -> Rc<dyn ScriptNativeObject> {
    store.FetchState().scheduler.Scheduler()
}

