//! The Window's Performance (`webapi_window::performance`, Chromium
//! third_party/blink/renderer/core/timing at 6c1d401f) in its wrapper
//! store: the PerformanceTimeline is the native object of
//! `window.performance` (DOMWindowPerformance::performance), its entries,
//! PerformanceObservers and PerformanceObserverEntryLists are wrappers of
//! this store, and the generated members run in the Window's script
//! invocation ([CallWith=ScriptState]: User Timing details serialize and
//! deserialize). The Event Timing and resource timing feeds report here,
//! and the observer delivery timer (Performance::deliver_observations_timer_,
//! a zero-delay TaskType::kPerformanceTimeline task, performance.cc:
//! 1277-1284) is a task posted on the Window's task source.
use super::*;
use webapi_bindings::idl::IDLOperation;
use webapi_window::performance::{
    DispatchPerformance, PerformanceBinding, PerformanceObserverCallbackArguments,
    PerformanceTimingAttributes, PerformanceWrapperStore, ReportEventTimingRecord,
    WindowPerformanceTiming,
};

/// [ActiveScriptWrappable] root reason of a registered PerformanceObserver
/// (PerformanceObserver::HasPendingActivity, performance_observer.cc:
/// 390-392), as XMLHttpRequest's.
const PENDING_ACTIVITY_ROOT: u64 = 13;
/// The host graph root reason of a Window-owned wrapper (the History's).
const WINDOW_OWNED_ROOT: u64 = 9;

/// Posts one task on the Window's task source (TaskType::
/// kPerformanceTimeline).
pub(in crate::dom_bindings) type PerformanceTimelineTaskRunner =
    Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>;

/// The Window's script value conversion (as History's).
struct PerformanceValues;
impl webapi_window::history::HistoryScriptValues for PerformanceValues {
    fn Value(&self, argument: HostValue) -> Value {
        value(argument)
    }
    fn Host(&self, script: &Value) -> HostValue {
        host(script)
    }
}

/// PerformanceTiming's named attributes as the Window exposes them today:
/// `performance.timing` is the Window-owned PERFORMANCE_TIMING object whose
/// every attribute reads the time origin (no navigation timing is
/// recorded), so a measure() naming one starts at 0.
struct WindowTimingAttributes(u64);
impl PerformanceTimingAttributes for WindowTimingAttributes {
    fn GetNamedAttribute(&self, _name: &str) -> u64 {
        self.0
    }
    fn navigationStart(&self) -> u64 {
        self.0
    }
}

impl PerformanceWrapperStore for WindowWrapperStore {
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        WindowWrapperStore::EnsureObject(self, object)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        self.objects.borrow().get(&id).cloned()
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        WindowWrapperStore::Trace(self, object)
    }
    fn WrapValue(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue {
        self.WrapNative(object)
    }
}

impl WindowWrapperStore {
    /// The Window's clock and time origin, and the task runner of its
    /// observer delivery task (bound once by the engine).
    pub(in crate::dom_bindings) fn BindPerformance(&self, timing: Rc<WindowPerformanceTiming>) {
        let _ = self.performance_timing.set(timing);
    }
    pub(in crate::dom_bindings) fn BindPerformanceTimelineTaskRunner(
        &self,
        runner: PerformanceTimelineTaskRunner,
    ) {
        let _ = self.performance_task.set(runner);
    }

    /// The native object of wrapper `id`.
    pub(in crate::dom_bindings) fn ScriptNativeObjectOf(
        &self,
        id: u64,
    ) -> Option<Rc<dyn ScriptNativeObject>> {
        self.objects.borrow().get(&id).cloned()
    }

    /// DOMWindowPerformance::performance (window_performance.cc): the
    /// Window's one Performance, an EventTarget of this store. `None` until
    /// the store's namespace exists (realm installation reads every global
    /// once before the namespace is bound) and after teardown.
    pub(in crate::dom_bindings) fn PerformanceWrapper(&self) -> Option<HostValue> {
        if self.destroyed.get() || self.namespace.borrow().Upgrade().is_none() {
            return None;
        }
        let timeline = self.performance.clone();
        if !timeline.HasEventTarget() {
            let id = self.Allocate();
            let target =
                event_listeners::CreateGenericTarget(self.document.clone(), self.graph.clone(), id)
                    .EventTarget()
                    .expect("a generic EventTarget");
            timeline.BindEventTarget(target);
            self.StoreAt(id, timeline.clone());
            // DOMWindowPerformance::performance_ is traced by the Window:
            // the wrapper is a root for the context's lifetime.
            self.Publish([C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: true,
            }]);
            // The entries buffered before the wrapper existed.
            let _ = timeline.TakeTraceChanges();
            let entries = timeline.BufferedEntries();
            self.PublishEntryEdges(id, &entries, true);
        }
        Some(self.WrapNative(timeline))
    }

    /// Performance::Trace (performance.cc:1418-1433): the Performance
    /// wrapper `owner` references each buffered entry's wrapper, one edge
    /// per entry (slot: the entry's id), so an entry keeps its wrapper (and
    /// expandos) while buffered.
    fn PublishEntryEdges(
        &self,
        owner: u64,
        entries: &[Rc<webapi_window::performance::PerformanceEntry>],
        retained: bool,
    ) {
        let changes: Vec<C> = entries
            .iter()
            .filter_map(|entry| {
                let entry = entry.clone() as Rc<dyn ScriptNativeObject>;
                let id = if retained {
                    WindowWrapperStore::EnsureObject(self, entry)
                } else {
                    self.identities.borrow().get(&entry.ScriptIdentity()).copied()?
                };
                Some(C::Reference {
                    owner,
                    slot: id,
                    target: retained.then_some(id),
                })
            })
            .collect();
        if !changes.is_empty() {
            self.Publish(changes);
        }
    }

    /// One generated Performance-family member (`webapi_window::
    /// performance::DispatchPerformance`) on wrapper `receiver` (0 for a
    /// constructor or a static member), in this Window's script
    /// invocation. Returned entries, observers and lists are this store's
    /// wrappers.
    pub(in crate::dom_bindings) fn DispatchPerformanceGenerated(
        &self,
        interface: &'static str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let Some(timing) = self.performance_timing.get().cloned() else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        if self.destroyed.get() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            );
        }
        let attributes = WindowTimingAttributes(timing.TimeOrigin() as u64);
        let result = {
            let invocation = self.NavigationInvocation(runtime);
            let mut binding = PerformanceBinding {
                timing: &timing,
                timeline: &self.performance,
                store: self,
                invocation: &invocation,
                values: &PerformanceValues,
                timing_attributes: Some(&attributes),
                receiver,
            };
            DispatchPerformance(&mut binding, interface, operation, member, args)
        };
        self.UpdatePerformanceActivity();
        let mut result = result.filter(|result| result.handled).unwrap_or_else(|| {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
        });
        result.value = self.RetainStoreObjects(std::mem::take(&mut result.value));
        result
    }

    /// This store's objects in `value` as values of its namespace (the
    /// generated wire names them by id).
    fn RetainStoreObjects(&self, value: HostValue) -> HostValue {
        match value {
            HostValue::Object(object) if self.objects.borrow().contains_key(&object.id) => {
                self.NativeValue(object.id)
            }
            HostValue::Array(items) => HostValue::Array(
                items
                    .into_iter()
                    .map(|item| self.RetainStoreObjects(item))
                    .collect(),
            ),
            value => value,
        }
    }

    /// WindowPerformance::ReportEventTimings for one ready entry
    /// (window_performance.cc:1230-1284): first-input and the Event Timing
    /// buffer and observers.
    pub(in crate::dom_bindings) fn ReportEventTiming(&self, record: &HostValue) {
        if self.destroyed.get() {
            return;
        }
        ReportEventTimingRecord(&self.performance, record);
        self.UpdatePerformanceActivity();
    }

    /// Performance::AddResourceTiming (performance.cc:641-669) for a
    /// finished XMLHttpRequest / fetch() load.
    pub(in crate::dom_bindings) fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        start: f64,
        end: f64,
    ) {
        if self.destroyed.get() {
            return;
        }
        self.performance
            .AddResourceTiming(name, initiator_type.into(), start, end - start);
        self.UpdatePerformanceActivity();
    }

    /// After a timeline change: a registered observer's wrapper is a root
    /// (PerformanceObserver::HasPendingActivity), and a started delivery
    /// timer posts its task.
    fn UpdatePerformanceActivity(&self) {
        let destroyed = self.destroyed.get();
        let (added, removed) = self.performance.TakeTraceChanges();
        let owner = self
            .identities
            .borrow()
            .get(&ScriptNativeObject::ScriptIdentity(&*self.performance))
            .copied();
        if let (Some(owner), false) = (owner, destroyed) {
            self.PublishEntryEdges(owner, &added, true);
            self.PublishEntryEdges(owner, &removed, false);
        }
        let registered: HashSet<u64> = if destroyed {
            HashSet::new()
        } else {
            let identities = self.identities.borrow();
            self.performance
                .RegisteredObservers()
                .iter()
                .filter_map(|observer| identities.get(&observer.ScriptIdentity()).copied())
                .collect()
        };
        let changes: Vec<C> = {
            let mut rooted = self.performance_observers_rooted.borrow_mut();
            let mut changes: Vec<C> = rooted
                .difference(&registered)
                .map(|&id| C::Root {
                    id,
                    reason: PENDING_ACTIVITY_ROOT,
                    rooted: false,
                })
                .collect();
            changes.extend(registered.difference(&rooted).map(|&id| C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: true,
            }));
            *rooted = registered;
            changes
        };
        if !changes.is_empty() {
            self.Publish(changes);
        }
        if self.performance.TakeDeliveryTaskRequest() && !destroyed {
            self.PostPerformanceDelivery();
        }
    }

    fn PostPerformanceDelivery(&self) {
        let Some(post) = self.performance_task.get().cloned() else {
            return;
        };
        let owner = self.self_.clone();
        post(Box::new(move |runtime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.destroyed.get() {
                return;
            }
            owner.DeliverPerformanceObservations(runtime);
        }));
    }

    /// Performance::DeliverObservationsTimerFired (performance.cc:
    /// 1295-1307): each active observer's callback is invoked with its
    /// entry list, the observer and the callback options, `this` being the
    /// observer (V8PerformanceObserverCallback::InvokeAndReportException).
    fn DeliverPerformanceObservations(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let deliveries = self.performance.DeliverObservationsTimerFired();
        for delivery in &deliveries {
            if self.destroyed.get() {
                break;
            }
            let (callback, this, arguments) =
                PerformanceObserverCallbackArguments(self, &PerformanceValues, delivery);
            let result = runtime.CallValue(&callback, &this, &arguments);
            if let Some(thrown) = result.thrown {
                runtime.ReportException(&thrown);
            }
        }
        self.UpdatePerformanceActivity();
    }

    /// ExecutionContext teardown: the observers' and the Performance
    /// wrapper's roots are released.
    pub(super) fn PerformanceContextDestroyed(&self) {
        self.UpdatePerformanceActivity();
        let owner = self
            .identities
            .borrow()
            .get(&ScriptNativeObject::ScriptIdentity(&*self.performance))
            .copied();
        if let Some(id) = owner {
            self.Publish([C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: false,
            }]);
        }
    }
}
