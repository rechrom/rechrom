//! The Window area's members over the Window's wrapper store: History
//! (LocalDOMWindow::history()), Performance (core/timing), the Web Storage
//! areas (modules/storage) and the MediaQueryLists (core/css
//! media_query_matcher / media_query_list).
//!
//! The facade owns the store (wrapper identities, trace graph, script
//! invocations) and lends it as [`WindowAreaStore`]; the per-API state is
//! [`WindowAreaState`], held by the store, and the per-API logic is
//! [`WindowMembers`], implemented for every store.
//!
//! Performance (Chromium third_party/blink/renderer/core/timing at
//! 6c1d401f): the PerformanceTimeline belongs to the native object of
//! `window.performance` when enabled. Its entries,
//! PerformanceObservers and PerformanceObserverEntryLists are wrappers of
//! the store, and the generated members run in the Window's script
//! invocation ([CallWith=ScriptState]: User Timing details serialize and
//! deserialize). The Event Timing and resource timing feeds report here,
//! and the observer delivery timer (Performance::deliver_observations_timer_,
//! a zero-delay TaskType::kPerformanceTimeline task, performance.cc:
//! 1277-1284) is a task posted on the Window's task source.
//!
//! Storage: Window.localStorage / sessionStorage (DOMWindowStorage, host
//! members of the generated Window), the generated Storage members and the
//! named-property interceptor of a Storage wrapper (V8Storage's
//! NamedPropertyHandlerConfiguration -> StorageArea::AnonymousNamedGetter /
//! AnonymousNamedSetter / NamedPropertyQuery, Chromium
//! modules/storage/storage_area.cc:129-175 at 6c1d401f).
//!
//! MediaQueryList: matchMedia (MediaQueryMatcher::MatchMedia, a host member
//! of the generated Window), the generated MediaQueryList members, the
//! deprecated addListener / removeListener, and the `change` events
//! MediaQueryMatcher::MediaFeaturesChanged queues after Page's viewport /
//! preference mutations. Blink enqueues them as unique animation-frame
//! events (Document::EnqueueUniqueAnimationFrameEvent), dispatched before
//! the next frame's requestAnimationFrame callbacks, as trusted `change`
//! MediaQueryListEvents.

use crate::history::{HistoryOwner, HistoryScriptValues};
use crate::media_query_list::{
    DispatchMediaQueryList, MediaQueryList, MediaQueryListStore, MediaQueryMatcher,
};
use crate::performance::{
    DispatchPerformance, PerformanceBinding, PerformanceEntry, PerformanceObserverCallbackArguments,
    Performance, PerformanceTimelineReport, PerformanceTimingAttributes, TIMELINE_AVAILABLE,
    PerformanceWrapperStore, ReportEventTimingRecord, ResourceTimingInfo, WindowPerformanceTiming,
};
use crate::storage::{DispatchStorage, StorageArea, StorageType, WindowStorage};
use crate::viewport::WindowViewport;
use interaction::navigation::History;
use interaction::script::{ScriptInvocation, ScriptNativeObject};
use interaction::events::{EventClock, EventRef, EventTargetRef};
use interaction::events::{EventTarget, ScopedEventListenerInvoker};
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostNamedSetterConversion,
    HostObjectTraceChange as C, HostResult,
    HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull,
    JavaScriptValue,
};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use webapi_bindings::idl::IDLOperation;
use webapi_bindings::named_properties::NamedPropertyCallback;
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

/// [ActiveScriptWrappable] root reason of a registered PerformanceObserver
/// (PerformanceObserver::HasPendingActivity, performance_observer.cc:
/// 390-392), as XMLHttpRequest's.
const PENDING_ACTIVITY_ROOT: u64 = 13;
/// The host graph root reason of a Window-owned wrapper (the History's).
pub const WINDOW_OWNED_ROOT: u64 = 9;

/// Posts one task on the Window's task source (TaskType::
/// kPerformanceTimeline).
pub type PerformanceTimelineTaskRunner =
    Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>;

/// The Window area's per-Window state in the Window's wrapper store.
#[derive(Default)]
pub struct WindowAreaState {
    /// The Window's History (LocalDOMWindow::history()).
    pub history: HistoryOwner,
    /// The Window's Performance (its timeline, clock and delivery task
    /// runner) and the registered observers whose wrappers are rooted.
    performance: Rc<Performance>,
    performance_timing: OnceCell<Rc<WindowPerformanceTiming>>,
    performance_task: OnceCell<PerformanceTimelineTaskRunner>,
    performance_observers_rooted: RefCell<HashSet<u64>>,
    /// The Window's MediaQueryMatcher, the media values it evaluates, the
    /// lists whose change event the next animation frame dispatches and
    /// EventTarget's initial add / removeEventListener.
    media_viewport: RefCell<WindowViewport>,
    media_matcher: MediaQueryMatcher,
    media_changes: RefCell<Vec<Rc<MediaQueryList>>>,
    event_target_operations: RefCell<(Option<JavaScriptFunction>, Option<JavaScriptFunction>)>,
    /// The Window's localStorage / sessionStorage areas and the ids whose
    /// named-property wrapper exists.
    storage: WindowStorage,
    storage_wrappers: RefCell<HashSet<u64>>,
    /// The Window's VisualViewport, ScreenOrientation, NetworkInformation
    /// and UserActivation (`window_supplements`).
    pub(crate) supplements: crate::window_supplements::WindowSupplementState,
}

impl WindowAreaState {
    pub fn new(performance_timeline: bool) -> Self {
        Self {
            performance: Rc::new(Performance::new(performance_timeline)),
            ..Self::default()
        }
    }

    /// The Window's last media values (viewport size and scale), which the
    /// supplements read (the screen is the viewport).
    pub(crate) fn MediaViewport(&self) -> WindowViewport {
        self.media_viewport.borrow().clone()
    }
}

/// The Window's wrapper store as the Window area's members borrow it.
pub trait WindowAreaStore: NativeObjectStore<Native = dyn ScriptNativeObject> {
    /// The Window area's state of this Window.
    fn WindowState(&self) -> &WindowAreaState;
    /// This store, weakly (tasks outlive the call).
    fn WeakSelf(&self) -> Weak<Self>
    where
        Self: Sized;
    /// The embedding's event clock, once bound.
    fn Clock(&self) -> Option<Rc<dyn EventClock>>;
    /// A generic EventTarget of this realm for the native object bound at
    /// `id` (EventTarget::Create's target).
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// The Window's script value conversion.
    fn ScriptValues(&self) -> &dyn HistoryScriptValues;
    /// Run `callback` with the Window's listener invoker over `runtime`.
    fn WithEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    );
    /// Run `callback` with the Window's script invocation over `runtime`.
    fn WithScriptInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScriptInvocation),
    );
    /// A trusted MediaQueryListEvent (the events area's).
    fn CreateMediaQueryListEvent(
        &self,
        clock: &dyn EventClock,
        media: String,
        matches: bool,
    ) -> EventRef;
    /// DOMRectReadOnly::FromRectF (the DOM area's geometry object) for a
    /// timing entry's rect (LayoutShiftAttribution, PerformanceElementTiming).
    fn CreateDOMRectReadOnly(&self, x: f64, y: f64, width: f64, height: f64) -> Rc<dyn ScriptNativeObject>;
    /// The Window's new StorageArea of `storage_type` (StorageArea::Create)
    /// over the shared area it reads: DOMWindowStorage::
    /// GetOrCreateLocalStorage's StorageController::GetLocalStorageArea,
    /// GetOrCreateSessionStorage's StorageNamespace::From(page)->
    /// GetCachedArea, for the Window's storage key (dom_window_storage.cc:
    /// 134-148, 182-185), registered as a source of that area whose storage
    /// events become this Window's tasks.
    fn CreateStorageArea(&self, storage_type: StorageType) -> Rc<StorageArea>;
}

impl<S: WindowAreaStore> PerformanceWrapperStore for S {
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64 {
        NativeObjectStore::EnsureObject(self, object)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        NativeObjectStore::ScriptObject(self, id)
    }
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>) {
        NativeObjectStore::Trace(self, object)
    }
    fn WrapValue(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue {
        let id = NativeObjectStore::EnsureObject(self, object);
        self.NativeValue(id)
    }
    fn CreateDOMRectReadOnly(&self, x: f64, y: f64, width: f64, height: f64) -> Rc<dyn ScriptNativeObject> {
        WindowAreaStore::CreateDOMRectReadOnly(self, x, y, width, height)
    }
}

impl<S: WindowAreaStore> MediaQueryListStore for S {
    fn Allocate(&self) -> u64 {
        NativeObjectStore::Allocate(self)
    }
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>) {
        NativeObjectStore::StoreAt(self, id, object)
    }
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>> {
        NativeObjectStore::ScriptObject(self, id)
    }
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget> {
        WindowAreaStore::CreateEventTarget(self, id)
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

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

fn Native<T: Any>(store: &impl NativeObjectStore<Native = dyn ScriptNativeObject>, id: u64) -> Option<Rc<T>> {
    let object: Rc<dyn Any> = NativeObjectStore::ScriptObject(store, id)?;
    object.downcast().ok()
}

/// The Window area's members, for every Window store.
pub trait WindowMembers: WindowAreaStore + Sized {
    // ---- History ----

    /// LocalDOMWindow::history: install the Window's History; its wrapper
    /// is rooted for the context's lifetime.
    fn InstallHistory(&self, history: Rc<History>) {
        let id = NativeObjectStore::EnsureObject(self, history.clone());
        self.WindowState().history.Install(history.clone());
        self.Publish(vec![C::Root {
            id,
            reason: WINDOW_OWNED_ROOT,
            rooted: true,
        }]);
        NativeObjectStore::Trace(self, history);
    }

    /// The History bound to wrapper `receiver` of this Window's store.
    fn HistoryOf(&self, receiver: u64) -> Option<Rc<History>> {
        Native::<History>(self, receiver)
    }

    /// One generated History member (`bindings::DispatchHistory`,
    /// history.idl) on wrapper `receiver`, in this Window's current script
    /// invocation ([CallWith=ScriptState]). The History is traced after the
    /// call (its per-world state cache).
    fn DispatchHistoryGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let Some(history) = self.HistoryOf(receiver) else {
            return IllegalInvocation();
        };
        let mut result = None;
        self.WithScriptInvocation(runtime, &mut |invocation| {
            result = crate::bindings::DispatchHistory(
                &history,
                invocation,
                self.ScriptValues(),
                operation,
                member,
                args,
            );
        });
        NativeObjectStore::Trace(self, history);
        result
            .filter(|result| result.handled)
            .unwrap_or_else(IllegalInvocation)
    }

    /// ExecutionContext teardown releases the History's root.
    fn HistoryContextDestroyed(&self) {
        if let Some(history) = self.WindowState().history.ContextDestroyed() {
            if let Some(id) = self.WrapperId(history.ScriptIdentity()) {
                self.Publish(vec![C::Root {
                    id,
                    reason: WINDOW_OWNED_ROOT,
                    rooted: false,
                }]);
            }
        }
    }

    // ---- Performance ----

    fn ObserveMetrics(&self, observer: Option<crate::performance::MetricObserver>) -> bool {
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return false;
        };
        timeline.ObserveMetrics(observer);
        true
    }

    /// The Window's clock and time origin, and the task runner of its
    /// observer delivery task (bound once by the engine).
    fn BindPerformance(&self, timing: Rc<WindowPerformanceTiming>) {
        let _ = self.WindowState().performance_timing.set(timing);
    }
    fn BindPerformanceTimelineTaskRunner(&self, runner: PerformanceTimelineTaskRunner) {
        let _ = self.WindowState().performance_task.set(runner);
    }

    /// DOMWindowPerformance::performance (window_performance.cc): the
    /// Window's one Performance, an EventTarget of this store. `None` until
    /// the store's namespace exists (realm installation reads every global
    /// once before the namespace is bound) and after teardown.
    fn PerformanceWrapper(&self) -> Option<HostValue> {
        if self.IsContextDestroyed() || !self.HasNamespace() {
            return None;
        }
        let performance = self.WindowState().performance.clone();
        if !performance.HasEventTarget() {
            let id = NativeObjectStore::Allocate(self);
            let target = WindowAreaStore::CreateEventTarget(self, id);
            performance.BindEventTarget(target);
            NativeObjectStore::StoreAt(self, id, performance.clone());
            // DOMWindowPerformance::performance_ is traced by the Window:
            // the wrapper is a root for the context's lifetime.
            self.Publish(vec![C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: true,
            }]);
            // The entries buffered before the wrapper existed.
            if TIMELINE_AVAILABLE {
                if let Some(timeline) = performance.Timeline() {
                    let _ = timeline.TakeTraceChanges();
                    let entries = timeline.BufferedEntries();
                    self.PublishEntryEdges(id, &entries, true);
                }
            }
        }
        Some(self.WrapValue(performance))
    }

    /// Performance::Trace (performance.cc:1418-1433): the Performance
    /// wrapper `owner` references each buffered entry's wrapper, one edge
    /// per entry (slot: the entry's id), so an entry keeps its wrapper (and
    /// expandos) while buffered.
    fn PublishEntryEdges(&self, owner: u64, entries: &[Rc<PerformanceEntry>], retained: bool) {
        let changes: Vec<C> = entries
            .iter()
            .filter_map(|entry| {
                let entry = entry.clone() as Rc<dyn ScriptNativeObject>;
                let id = if retained {
                    NativeObjectStore::EnsureObject(self, entry)
                } else {
                    self.WrapperId(entry.ScriptIdentity())?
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

    /// One generated Performance-family member (`performance::
    /// DispatchPerformance`) on wrapper `receiver` (0 for a constructor or
    /// a static member), in this Window's script invocation. Returned
    /// entries, observers and lists are this store's wrappers.
    fn DispatchPerformanceGenerated(
        &self,
        interface: &'static str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let Some(timing) = self.WindowState().performance_timing.get().cloned() else {
            return IllegalInvocation();
        };
        if self.IsContextDestroyed() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            );
        }
        if interface == "Performance" {
            let value = match (operation, member) {
                (IDLOperation::Get, "timeOrigin") => Some(HostValue::Number(timing.TimeOrigin())),
                (IDLOperation::Call, "toJSON") => Some(crate::performance::PerformanceJSON(&timing)),
                _ => None,
            };
            if let Some(value) = value {
                return HostResult { value, ..Default::default() };
            }
        }
        if !TIMELINE_AVAILABLE {
            return IllegalInvocation();
        }
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return IllegalInvocation();
        };
        let attributes = WindowTimingAttributes(timing.TimeOrigin() as u64);
        // The navigation entry of the Window's committed navigation
        // (WindowPerformance::CreateNavigationTimingInstance) and the
        // constructor's visibility-state entry.
        timeline.EnsureNavigationTiming(&timing);
        timeline.EnsureInitialVisibilityState(&timing);
        let mut result = None;
        self.WithScriptInvocation(runtime, &mut |invocation| {
            let mut binding = PerformanceBinding {
                timing: &timing,
                timeline,
                store: self,
                invocation,
                values: self.ScriptValues(),
                timing_attributes: Some(&attributes),
                receiver,
            };
            result = DispatchPerformance(&mut binding, interface, operation, member, args);
        });
        if member == "eventCounts" {
            // Performance traces its EventCounts.
            NativeObjectStore::Trace(self, self.WindowState().performance.clone());
        }
        self.UpdatePerformanceActivity();
        let mut result = result
            .filter(|result| result.handled)
            .unwrap_or_else(IllegalInvocation);
        result.value = self.RetainStoreObjects(std::mem::take(&mut result.value));
        result
    }

    /// This store's objects in `value` as values of its namespace (the
    /// generated wire names them by id).
    fn RetainStoreObjects(&self, value: HostValue) -> HostValue {
        match value {
            HostValue::Object(object)
                if NativeObjectStore::ScriptObject(self, object.id).is_some() =>
            {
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
    fn ReportEventTiming(&self, record: &HostValue) {
        if !TIMELINE_AVAILABLE || self.IsContextDestroyed() {
            return;
        }
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return;
        };
        ReportEventTimingRecord(timeline, record);
        self.UpdatePerformanceActivity();
    }

    /// WindowPerformance::ReportLongTask (window_performance.cc:610-636) for
    /// a task this Window ran (its task turn's task, start and end on the
    /// Window's time origin): the task's ExecutionContext is this Window, so
    /// SanitizedAttribution names it "self" (window_performance.cc:525-580)
    /// with no culprit frame owner, and Performance::AddLongTaskTiming
    /// creates the entry (performance.cc:821-853).
    fn ReportLongTask(&self, start: f64, end: f64) {
        if !TIMELINE_AVAILABLE || self.IsContextDestroyed() {
            return;
        }
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return;
        };
        timeline.AddLongTaskTiming(start, end, "self", "window", "", "", "");
        self.UpdatePerformanceActivity();
    }

    /// A timing fact the Page reports for this Window (paint timing,
    /// largest contentful paint, layout shift, long task, element timing,
    /// visibility state: `performance::PerformanceTimelineReport`), entered
    /// into the timeline as its Blink WindowPerformance callee does.
    fn ReportPerformanceTimelineEntry(&self, report: PerformanceTimelineReport) {
        if !TIMELINE_AVAILABLE || self.IsContextDestroyed() {
            return;
        }
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return;
        };
        let Some(timing) = self.WindowState().performance_timing.get().cloned() else {
            return;
        };
        timeline.Report(&timing, report);
        self.UpdatePerformanceActivity();
    }

    /// Performance::AddResourceTiming (performance.cc:641-669) for a
    /// finished XMLHttpRequest / fetch() load: its ResourceTimingInfo
    /// (resource_timing.mojom) as Rechrom's load reports it. The
    /// Timing-Allow-Origin check is not translated: every load allows
    /// timing details, as a same-origin load does. `is_secure_transport`
    /// is the URL's scheme.
    #[allow(clippy::too_many_arguments)]
    fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        start: f64,
        end: f64,
        response_status: u16,
        content_type: &str,
        body_size: u64,
    ) {
        if !TIMELINE_AVAILABLE || self.IsContextDestroyed() {
            return;
        }
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return;
        };
        let info = ResourceTimingInfo {
            allow_timing_details: true,
            is_secure_transport: name.starts_with("https:") || name.starts_with("wss:"),
            response_status,
            content_type: content_type.into(),
            encoded_body_size: body_size,
            decoded_body_size: body_size,
        };
        timeline.AddResourceTiming(
            name,
            initiator_type,
            info,
            start,
            end - start,
        );
        self.UpdatePerformanceActivity();
    }

    /// After a timeline change: a registered observer's wrapper is a root
    /// (PerformanceObserver::HasPendingActivity), and a started delivery
    /// timer posts its task.
    fn UpdatePerformanceActivity(&self) {
        let state = self.WindowState();
        let destroyed = self.IsContextDestroyed();
        let Some(timeline) = state.performance.Timeline() else {
            return;
        };
        let (added, removed) = timeline.TakeTraceChanges();
        let owner = self.WrapperId(ScriptNativeObject::ScriptIdentity(&*state.performance));
        if let (Some(owner), false) = (owner, destroyed) {
            self.PublishEntryEdges(owner, &added, true);
            self.PublishEntryEdges(owner, &removed, false);
        }
        let registered: HashSet<u64> = if destroyed {
            HashSet::new()
        } else {
            timeline.RegisteredObservers()
                .iter()
                .filter_map(|observer| self.WrapperId(observer.ScriptIdentity()))
                .collect()
        };
        let changes: Vec<C> = {
            let mut rooted = state.performance_observers_rooted.borrow_mut();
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
        if timeline.TakeDeliveryTaskRequest() && !destroyed {
            self.PostPerformanceDelivery();
        }
    }

    fn PostPerformanceDelivery(&self) {
        let Some(post) = self.WindowState().performance_task.get().cloned() else {
            return;
        };
        let owner = self.WeakSelf();
        post(Box::new(move |runtime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() {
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
        let Some(timeline) = self.WindowState().performance.Timeline() else {
            return;
        };
        let deliveries = timeline.DeliverObservationsTimerFired();
        for delivery in &deliveries {
            if self.IsContextDestroyed() {
                break;
            }
            let (callback, this, arguments) =
                PerformanceObserverCallbackArguments(self, self.ScriptValues(), delivery);
            let result = runtime.CallValue(&callback, &this, &arguments);
            if let Some(thrown) = result.thrown {
                runtime.ReportException(&thrown);
            }
        }
        self.UpdatePerformanceActivity();
    }

    /// ExecutionContext teardown: the observers' and the Performance
    /// wrapper's roots are released.
    fn PerformanceContextDestroyed(&self) {
        if TIMELINE_AVAILABLE {
            self.UpdatePerformanceActivity();
        }
        let owner =
            self.WrapperId(ScriptNativeObject::ScriptIdentity(&*self.WindowState().performance));
        if let Some(id) = owner {
            self.Publish(vec![C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: false,
            }]);
        }
    }

    // ---- Storage ----

    /// The Storage area bound to wrapper `id`.
    fn StorageOf(&self, id: u64) -> Option<Rc<StorageArea>> {
        Native::<StorageArea>(self, id)
    }

    /// DOMWindowStorage::GetOrCreateLocalStorage / GetOrCreateSessionStorage
    /// (dom_window_storage.cc:109-187): the Window's StorageArea of
    /// `storage_type`, created on first use, without its wrapper; None
    /// once the context is destroyed.
    fn GetOrCreateStorageArea(&self, storage_type: StorageType) -> Option<Rc<StorageArea>> {
        if self.IsContextDestroyed() {
            return None;
        }
        Some(
            self.WindowState()
                .storage
                .GetOrCreate(storage_type, || self.CreateStorageArea(storage_type)),
        )
    }

    /// ExecutionContext teardown: the Window's StorageAreas leave their
    /// areas' sources (StorageArea::EnqueueStorageEvent returns false
    /// without a DomWindow, storage_area.cc:220-221, and the area forgets
    /// the source, cached_storage_area.cc:703-711).
    fn StorageContextDestroyed(&self) {
        for area in self.WindowState().storage.Existing() {
            area.DetachSource();
        }
    }

    /// DOMWindowStorage::localStorage / sessionStorage: the Window's one
    /// StorageArea of each kind, over the shared area of its storage key
    /// (dom_window_storage.cc:76-91, 109-187). Its wrapper is a platform object with Storage's
    /// named-property interceptor, created on the first read; later reads
    /// return the same wrapper.
    fn StorageWrapper(
        &self,
        local: bool,
        prototype: Option<JavaScriptValue>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let storage_type = if local {
            StorageType::LocalStorage
        } else {
            StorageType::SessionStorage
        };
        let Some(area) = WindowMembers::GetOrCreateStorageArea(self, storage_type) else {
            return HostResult::default();
        };
        let state = self.WindowState();
        let id = NativeObjectStore::EnsureObject(self, area);
        if state.storage_wrappers.borrow().contains(&id) {
            return HostResult {
                value: self.NativeValue(id),
                ..Default::default()
            };
        }
        // storage.idl's named getter / setter / deleter (getItem / setItem /
        // removeItem, the generated registry entry) and the supported
        // property names (StorageArea::NamedPropertyDeleter /
        // NamedPropertyEnumerator, storage_area.cc:139-148, 167-183);
        // V8Storage::NamedPropertySetterCallback converts the value with
        // NativeValueTraits<IDLString>.
        let binding = webapi_bindings::named_properties::NamedPropertiesBinding(
            &crate::idl::Storage_INTERFACE,
            self.NativeValue(id),
            prototype
                .map(HostValue::JavaScriptValue)
                .unwrap_or(HostValue::Null(JavaScriptNull)),
            HostNamedSetterConversion::DOMString,
            true,
        );
        let result = runtime.CreateNamedPropertiesObject(&binding);
        if result.thrown.is_none() && result.exception.is_none() {
            state.storage_wrappers.borrow_mut().insert(id);
        }
        result
    }

    /// One generated Storage member on wrapper `receiver`.
    fn DispatchStorageGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
    ) -> HostResult {
        let Some(area) = self.StorageOf(receiver) else {
            return IllegalInvocation();
        };
        match DispatchStorage(&area, operation, member, args) {
            Some(result) if result.handled => result,
            _ => IllegalInvocation(),
        }
    }

    /// The named-property callbacks (storage_area.cc:129-175): a read of a
    /// stored key returns its value (other names fall through to the
    /// ordinary lookup), a write stores the converted value, the query
    /// answers NamedPropertyQuery.
    fn StorageNamedProperty(&self, receiver: u64, callback: NamedPropertyCallback, args: &[HostValue]) -> HostResult {
        let Some(area) = self.StorageOf(receiver) else {
            return IllegalInvocation();
        };
        // StorageArea::NamedPropertyEnumerator: the stored keys, in key
        // order (storage_area.cc:167-183).
        if callback == NamedPropertyCallback::Enumerator {
            return HostResult {
                value: HostValue::Array(
                    area.Keys()
                        .into_iter()
                        .map(|key| HostValue::String16(key.into()))
                        .collect(),
                ),
                ..Default::default()
            };
        }
        let units = |value: Option<&HostValue>| -> Option<Vec<u16>> {
            match value? {
                HostValue::String(text) => Some(text.encode_utf16().collect()),
                HostValue::String16(units) => Some(units.to_vec()),
                _ => None,
            }
        };
        let Some(name) = units(args.first()) else {
            return HostResult {
                handled: false,
                ..Default::default()
            };
        };
        match callback {
            NamedPropertyCallback::Query => HostResult {
                value: HostValue::Boolean(area.NamedPropertyQuery(&name)),
                ..Default::default()
            },
            // StorageArea::NamedPropertyDeleter -> removeItem
            // (storage_area.cc:139-148).
            NamedPropertyCallback::Deleter => {
                area.RemoveItem(&name);
                HostResult {
                    value: HostValue::Boolean(true),
                    ..Default::default()
                }
            }
            NamedPropertyCallback::Setter => {
                let Some(value) = units(args.get(1)) else {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kTypeError,
                        "Storage value must be a string",
                    );
                };
                if !area.SetItem(name.clone(), value) {
                    return HostResult {
                        thrown: Some(self.Exception(
                            "QuotaExceededError",
                            &format!(
                                "Setting the value of '{}' exceeded the quota.",
                                String::from_utf16_lossy(&name)
                            ),
                        )),
                        ..Default::default()
                    };
                }
                HostResult::default()
            }
            _ => match area.GetItem(&name) {
                Some(value) => HostResult {
                    value: HostValue::String16(value.into()),
                    ..Default::default()
                },
                None => HostResult {
                    handled: false,
                    ..Default::default()
                },
            },
        }
    }

    // ---- MediaQueryList ----

    /// The bootstrap's capture of EventTarget's initial addEventListener /
    /// removeEventListener.
    fn BindEventTargetListenerOperation(&self, name: &str, callback: &JavaScriptFunction) {
        let mut operations = self.WindowState().event_target_operations.borrow_mut();
        match name {
            "__eventTargetAddListener" => operations.0 = Some(callback.clone()),
            "__eventTargetRemoveListener" => operations.1 = Some(callback.clone()),
            _ => {}
        }
    }

    /// The MediaQueryList bound to wrapper `id`.
    fn MediaQueryListOf(&self, id: u64) -> Option<Rc<MediaQueryList>> {
        Native::<MediaQueryList>(self, id)
    }

    /// LocalDOMWindow::matchMedia (local_dom_window.cc): a new list from
    /// the Window's MediaQueryMatcher.
    fn MatchMedia(&self, args: &[HostValue]) -> HostResult {
        if self.IsContextDestroyed() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            );
        }
        let query = match args.first() {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let state = self.WindowState();
        let viewport = state.media_viewport.borrow().clone();
        let list = state.media_matcher.MatchMedia(self, &viewport, &query);
        HostResult {
            value: self.NativeValue(list.id),
            ..Default::default()
        }
    }

    /// One generated MediaQueryList member on wrapper `receiver`.
    /// addListener / removeListener (addDeprecatedListener /
    /// removeDeprecatedListener, media_query_list.cc:53-59) add or remove a
    /// `change` listener; a null listener does nothing.
    fn DispatchMediaQueryListGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if self.MediaQueryListOf(receiver).is_none() {
            return IllegalInvocation();
        }
        let state = self.WindowState();
        if operation == IDLOperation::Call && matches!(member, "addListener" | "removeListener") {
            let listener = args.first().cloned().unwrap_or_default();
            if matches!(listener, HostValue::Null(_) | HostValue::Undefined(_)) {
                return HostResult::default();
            }
            let operations = state.event_target_operations.borrow().clone();
            let function = if member == "addListener" {
                operations.0
            } else {
                operations.1
            };
            let Some(function) = function else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "EventTarget listener operations are unavailable",
                );
            };
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(function),
                &self.NativeValue(receiver),
                &[HostValue::String("change".into()), listener],
            );
            if result.thrown.is_some() || result.exception.is_some() {
                return result;
            }
            return HostResult::default();
        }
        let viewport = state.media_viewport.borrow().clone();
        DispatchMediaQueryList(self, &viewport, receiver, operation, member, args)
            .filter(|result| result.handled)
            .unwrap_or_else(IllegalInvocation)
    }

    /// Page changed a media value (viewport size, scale or a preference):
    /// MediaQueryMatcher::MediaFeaturesChanged re-evaluates the lists and
    /// queues the change events of those whose result changed.
    fn MediaFeaturesChanged(&self, viewport: WindowViewport) {
        let state = self.WindowState();
        *state.media_viewport.borrow_mut() = viewport.clone();
        let changed = state.media_matcher.MediaFeaturesChanged(&viewport);
        let mut queued = state.media_changes.borrow_mut();
        for list in changed {
            // EnqueueUniqueAnimationFrameEvent: one event per list.
            if !queued.iter().any(|queued| Rc::ptr_eq(queued, &list)) {
                queued.push(list);
            }
        }
    }

    fn HasPendingMediaQueryChanges(&self) -> bool {
        !self.WindowState().media_changes.borrow().is_empty()
    }

    /// ExecutionContext teardown drops the queued change events.
    fn MediaQueryContextDestroyed(&self) {
        self.WindowState().media_changes.borrow_mut().clear();
    }

    /// Dispatch the queued `change` events (ScriptedAnimationController's
    /// DispatchEvents, before the frame's animation frame callbacks).
    fn DispatchMediaQueryChanges(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let lists = std::mem::take(&mut *self.WindowState().media_changes.borrow_mut());
        let Some(clock) = self.Clock() else {
            return;
        };
        if self.IsContextDestroyed() {
            return;
        }
        self.WithEventInvocation(runtime, &mut |invoker| {
            for list in &lists {
                let target = list.Target().clone();
                if target.GetExecutionContext().is_none() {
                    continue;
                }
                // MediaQueryMatcher::MediaFeaturesChanged: a trusted
                // MediaQueryListEvent carrying the list's media and matches.
                let event =
                    self.CreateMediaQueryListEvent(clock.as_ref(), list.Media(), list.Matches());
                let current: EventTargetRef = target.clone();
                target.DispatchEventInternalWithTarget(&event, current, Some(invoker));
            }
        });
    }
}

impl<S: WindowAreaStore> WindowMembers for S {}

// ---- Routing of the generated members on the store's wrappers ----
//
// Each `Prepare*Member` recognises a generated getter, setter, operation,
// constructor or static member (`GeneratedCall`) of its interface on a
// wrapper of the Window's store and prepares it as a continuation, run once
// the bindings borrow is released. `local` resolves a receiver to its
// wrapper id in the store's namespace.

/// The generated MediaQueryList members (media / matches getters,
/// addListener / removeListener) on a MediaQueryList wrapper, with the
/// script invocation (the deprecated listener operations call
/// EventTarget's).
pub fn PrepareMediaQueryListMember<S: WindowMembers>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let list = |value: &HostValue| -> Option<u64> {
        let id = local(value)?;
        store.MediaQueryListOf(id).map(|_| id)
    };
    let (receiver, operation, member, arguments): (u64, IDLOperation, &str, &[HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Getter {
                receiver,
                interface,
                member,
            } if interface == "MediaQueryList" => (list(receiver)?, IDLOperation::Get, member, &[]),
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(member, "addListener" | "removeListener") => {
                (list(receiver)?, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |runtime| {
        owner.DispatchMediaQueryListGenerated(receiver, operation, &member, &arguments, runtime)
    }))
}

/// The generated Storage members (length, key, getItem, setItem,
/// removeItem, clear) on a Storage wrapper.
pub fn PrepareStorageMember<S: WindowMembers>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let area = |value: &HostValue| -> Option<u64> {
        let id = local(value)?;
        store.StorageOf(id).map(|_| id)
    };
    let (receiver, operation, member, arguments): (u64, IDLOperation, &str, &[HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Getter {
                receiver,
                interface,
                member,
            } if interface == "Storage" => (area(receiver)?, IDLOperation::Get, member, &[]),
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(member, "key" | "getItem" | "setItem" | "removeItem" | "clear") => {
                (area(receiver)?, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |_| {
        owner.DispatchStorageGenerated(receiver, operation, &member, &arguments)
    }))
}

/// The generated IdleDeadline members (timeRemaining, didTimeout) on an
/// IdleDeadline wrapper.
pub fn PrepareIdleDeadlineMember<S: WindowMembers>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    use crate::scripted_idle_task_controller::{DispatchIdleDeadline, IdleDeadline};
    let deadline =
        |value: &HostValue| -> Option<Rc<IdleDeadline>> { Native(&**store, local(value)?) };
    let (deadline, operation, member): (Rc<IdleDeadline>, IDLOperation, &str) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Getter {
                receiver,
                interface,
                member,
            } if interface == "IdleDeadline" => (deadline(receiver)?, IDLOperation::Get, member),
            GeneratedCall::Operation {
                receiver, member, ..
            } if member == "timeRemaining" => (deadline(receiver)?, IDLOperation::Call, member),
            _ => return None,
        };
    let member = member.to_owned();
    Some(Box::new(move |_| {
        DispatchIdleDeadline(&deadline, operation, &member, &[]).unwrap_or_else(IllegalInvocation)
    }))
}

/// Whether wrapper `receiver` is an IdleDeadline of the store.
pub fn IdleDeadlineImplements<S: WindowMembers>(store: &S, receiver: u64) -> bool {
    Native::<crate::scripted_idle_task_controller::IdleDeadline>(store, receiver).is_some()
}

/// The generated Performance-family members (performance*.idl): getters,
/// operations, the PerformanceMark / PerformanceObserver constructors and
/// the static supportedEntryTypes on the store's Performance, entries,
/// observers and entry lists, in the script invocation (User Timing details
/// serialize and deserialize).
pub fn PreparePerformanceMember<S: WindowMembers>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    use crate::performance::{
        PerformanceImplements, PerformanceInterface, PerformanceOperationInterface,
    };
    let object = |value: &HostValue| -> Option<(u64, Rc<dyn ScriptNativeObject>)> {
        let id = local(value)?;
        Some((id, NativeObjectStore::ScriptObject(&**store, id)?))
    };
    let known = |interface: &str| -> Option<&'static str> {
        if interface != "Performance" && store.WindowState().performance.Timeline().is_none() {
            return None;
        }
        PerformanceInterface(interface)
    };
    let (receiver, interface, operation, member, arguments): (
        u64,
        &'static str,
        IDLOperation,
        &str,
        &[HostValue],
    ) = match GeneratedCall::Read(call)? {
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } => {
            let interface = known(interface)?;
            let (id, object) = object(receiver)?;
            if !PerformanceImplements(&object, interface) {
                return None;
            }
            // Performance.timing ([SameObject]): the Window-owned
            // PerformanceTiming (window_performance.cc timing()).
            // Performance.navigation ([SameObject]): the Window-owned
            // PerformanceNavigation (window_performance.cc:343-349).
            let window_owned = match (interface, member) {
                ("Performance", "timing") => Some(crate::window_objects::PERFORMANCE_TIMING),
                ("Performance", "navigation") => {
                    Some(crate::window_objects::PERFORMANCE_NAVIGATION)
                }
                _ => None,
            };
            if let Some(id) = window_owned {
                return Some(Box::new(move |_| HostResult {
                    value: HostValue::Object(javascript::javascript_runtime::HostObjectRef { id }),
                    ..Default::default()
                }));
            }
            (id, interface, IDLOperation::Get, member, &[])
        }
        GeneratedCall::Construct {
            interface,
            arguments,
        } => {
            let interface = known(interface).filter(|interface| {
                matches!(*interface, "PerformanceMark" | "PerformanceObserver")
            })?;
            (0, interface, IDLOperation::Construct, "constructor", arguments)
        }
        // A static attribute (PerformanceObserver.supportedEntryTypes).
        GeneratedCall::Static {
            interface,
            member,
            arguments,
        } => (0, known(interface)?, IDLOperation::Get, member, arguments),
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if !member.starts_with("__") || member == "__idlIterate" => {
            let (id, object) = object(receiver)?;
            let interface = PerformanceOperationInterface(&object, member)?;
            (id, interface, IDLOperation::Call, member, arguments)
        }
        _ => return None,
    };
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |runtime| {
        owner.DispatchPerformanceGenerated(interface, receiver, operation, &member, &arguments, runtime)
    }))
}

/// Whether wrapper `receiver` of the store implements the
/// Performance-family `interface`.
pub fn PerformanceObjectImplements<S: WindowMembers>(
    store: &S,
    receiver: u64,
    interface: &str,
) -> bool {
    NativeObjectStore::ScriptObject(store, receiver)
        .is_some_and(|object| crate::performance::PerformanceImplements(&object, interface))
}

/// The generated History members (history.idl) on the Window's History
/// wrapper: getter, setter and operations, in the current script
/// invocation (state deserialization, pushState serialization and the
/// navigate event run script).
pub fn PrepareHistoryMember<S: WindowMembers>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let history = |value: &HostValue| -> Option<u64> {
        let id = local(value)?;
        store.HistoryOf(id).map(|_| id)
    };
    let (receiver, operation, member, arguments): (u64, IDLOperation, &str, &[HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Getter {
                receiver,
                interface,
                member,
            } if interface == "History" => (history(receiver)?, IDLOperation::Get, member, &[]),
            GeneratedCall::Setter {
                receiver,
                interface,
                member,
                value,
            } if interface == "History" => (
                history(receiver)?,
                IDLOperation::Set,
                member,
                std::slice::from_ref(value),
            ),
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(member, "go" | "back" | "forward" | "pushState" | "replaceState") => {
                (history(receiver)?, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |runtime| {
        owner.DispatchHistoryGenerated(receiver, operation, &member, &arguments, runtime)
    }))
}
