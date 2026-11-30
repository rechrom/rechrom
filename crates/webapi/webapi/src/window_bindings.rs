#![allow(non_snake_case)]

//! The Window bindings object: the realm global host of one Window. It
//! dispatches host calls to the Window area's native members
//! (`webapi_window`: Location, History, Navigator, Screen, timers,
//! requestAnimationFrame, the task queue, Performance, matchMedia) and owns
//! the cross-area wiring: the fallback to the DOM bindings, the network task
//! source, URL records and the Window task turn that selects between them.

use foundation::begin_frame::BeginFrameSource;
use javascript::javascript_runtime::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use webapi_bindings::url_record::*;
use webapi_window::doors::{AnimationTick, LocationNavigator, TaskRegistrationFlusher};
use webapi_window::location::Location;
use webapi_window::scripted_animation::ScriptedAnimationController;
use webapi_window::task_queue::{
    HostTaskCallback, HostTaskReadiness, HostTaskReady, RuntimeTask, RuntimeTaskReady,
    WindowTaskQueue,
};
use webapi_window::timers::{Timer, WindowTimers};
use webapi_window::viewport::WindowViewport;
use webapi_window::window_objects::{
    LOCATION, NAVIGATOR, PERFORMANCE, PERFORMANCE_TIMING, SCREEN,
};
use xhr_transport::*;

// The Window area's native members keep their facade paths for Page, the
// loader and tests.
pub use webapi_window::doors::LocationNavigation;
pub use webapi_window::performance::WindowPerformanceTiming;
#[cfg(test)]
use webapi_window::timers::{MAX_TIMER_NESTING_LEVEL, MINIMUM_NESTED_TIMER_INTERVAL_MS};

const WINDOW_GLOBAL_NAMES: &[&str] = &[
    "performance",
    "location",
    "navigator",
    "screen",
    "structuredClone",
    "reportError",
    "__queueTask",
    "__request",
    "__requestSync",
    "__cancelRequest",
    "__urlParts",
    "__urlDecodeForm",
    "__queueScrollCompletion",
    "__bindEventTiming",
    "__randomHex",
    "__mediaQueryMatches",
    "__performanceNow",
    "__performanceTimeOrigin",
    "__performanceTiming",
];

// XMLHttpRequest / fetch() loading lives in the fetch area
// (`webapi_fetch::xml_http_request`); the Window keeps its networking task.
use webapi_fetch::xml_http_request::{NativeCompletion, NetworkJob, XMLHttpRequestLoader};

/// Hands a native XMLHttpRequest's loader completion to its request in the
/// Window's wrapper store, with the request's start and end as
/// DOMHighResTimeStamps (its resource timing entry) and the turn's host
/// runtime.
pub type XMLHttpRequestCompletion =
    Rc<dyn Fn(NativeCompletion, f64, f64, &mut dyn JavaScriptHostRuntime)>;

// cpp: webapi/window_bindings.h:21-75
pub struct WindowJavaScriptBindings {
    dom: Rc<RefCell<dyn JavaScriptHostBindings>>,
    dom_namespace: WeakJavaScriptHostObjectNamespace,
    window_dom: Rc<RefCell<dyn JavaScriptHostBindings>>,
    window_namespace: WeakJavaScriptHostObjectNamespace,
    // Shared with the Window wrapper store, whose native XMLHttpRequests
    // start their loads here (`XMLHttpRequestLoaderHost`).
    xhr: Rc<RefCell<XMLHttpRequestLoader>>,
    xhr_completion: Option<XMLHttpRequestCompletion>,
    user_agent: String,
    document_id: u64,
    globals: Vec<String>,
    location: Location,
    location_navigator: Option<LocationNavigator>,
    url_records: HashMap<u64, HashMap<String, HostValue>>,
    next_url_record: u64,
    viewport: WindowViewport,
    performance_timing: Rc<WindowPerformanceTiming>,
    event_timing_callback: Option<JavaScriptFunction>,
    // One id space for timers and animation frame callbacks.
    next_timer: u64,
    timers: WindowTimers,
    animation: ScriptedAnimationController,
    host_tasks: WindowTaskQueue,
    // Exceptions raised by posted-message callbacks are reported at the end
    // of their task, just like timer and network callback exceptions.  The
    // callback itself runs after releasing Window's borrow, so retain the
    // task-owned exception queue separately from the host-task vector.
    posted_message_errors: Rc<RefCell<Vec<JavaScriptException>>>,
    next_task_source: usize,
    animation_tick: Option<AnimationTick>,
    bound_realm: Option<WeakJavaScriptRealm>,
    // Releases the Window host borrow before registering Page's deferred Rust
    // ownership adapters. Source EnqueueTask itself remains synchronous.
    task_registration_flusher: Option<TaskRegistrationFlusher>,
}

// HostResult builders and argument readers live in the bindings runtime
// package (`webapi_bindings`).
use webapi_bindings::arguments::{function_arg, milliseconds, text_arg};
use webapi_bindings::host_result::{
    method, number, object, string, type_error as error, unhandled, value,
};

impl WindowJavaScriptBindings {
    // cpp: webapi/window_bindings.cc:35-64
    pub fn new(
        dom: Rc<RefCell<dyn JavaScriptHostBindings>>,
        xhr_transport: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        animation_tick: Option<Box<dyn FnMut(f64)>>,
    ) -> Self {
        Self::WithPerformanceTiming(
            dom,
            xhr_transport,
            user_agent,
            animation_tick,
            Rc::new(WindowPerformanceTiming::new()),
        )
    }
    pub fn WithPerformanceTiming(
        dom: Rc<RefCell<dyn JavaScriptHostBindings>>,
        xhr_transport: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        animation_tick: Option<Box<dyn FnMut(f64)>>,
        performance_timing: Rc<WindowPerformanceTiming>,
    ) -> Self {
        let mut globals = dom.borrow().GlobalNames();
        for &name in WINDOW_GLOBAL_NAMES {
            globals.push(name.into());
        }
        let document = dom.borrow_mut().Invoke(&HostCall {
            receiver: 0,
            operation: HostOperation::kGet,
            member: "document",
            symbol: HostSymbol::kNone,
            arguments: &[],
        });
        let document_id = if let HostValue::Object(o) = document.value {
            o.id
        } else {
            0
        };
        Self {
            window_dom: dom.clone(),
            window_namespace: Default::default(),
            dom,
            dom_namespace: Default::default(),
            xhr: Rc::new(RefCell::new(XMLHttpRequestLoader::new(xhr_transport))),
            xhr_completion: None,
            user_agent,
            document_id,
            globals,
            location: Location::new(),
            location_navigator: None,
            url_records: HashMap::new(),
            next_url_record: !4095,
            viewport: WindowViewport::default(),
            performance_timing,
            event_timing_callback: None,
            next_timer: 1,
            timers: WindowTimers::new(),
            animation: ScriptedAnimationController::new(),
            host_tasks: WindowTaskQueue::new(),
            posted_message_errors: Rc::new(RefCell::new(Vec::new())),
            next_task_source: 0,
            animation_tick: animation_tick.map(|f| Rc::new(RefCell::new(f))),
            bound_realm: None,
            task_registration_flusher: None,
        }
    }

    // Rust lifetime adapter: during InvokeWithRuntime the engine reborrows its
    // active realm, instead of Window retaining an aliased runtime pointer.
    pub fn BindRuntime(&mut self, realm: &JavaScriptRealm) {
        self.bound_realm = Some(realm.Downgrade());
    }
    /// Freeze this Document's native wrapper owner before installing WebIDL.
    /// ClearForReuse replaces this association, never the original namespace.
    pub fn BindInitialDocumentNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace) {
        assert!(self.dom_namespace.Upgrade().is_none());
        self.dom_namespace = namespace.Downgrade();
        self.window_namespace = namespace.Downgrade();
    }
    /// ClearForReuse keeps this Window's tasks, native objects and realm.
    /// The new DOM has a separate namespace and never replaces old wrappers.
    pub fn InstallDocumentForReuse(
        &mut self,
        dom: Rc<RefCell<dyn JavaScriptHostBindings>>,
        namespace: &JavaScriptHostObjectNamespace,
        url: String,
    ) {
        self.document_id = dom
            .borrow()
            .DocumentHostObjectId()
            .expect("Document native owner");
        self.dom = dom;
        self.dom_namespace = namespace.Downgrade();
        self.SetURL(url);
    }
    fn WindowMember<'a>(call: &'a HostCall<'_>) -> Option<&'a str> {
        if call.receiver != 0 {
            return None;
        }
        if call.member != "__domInvoke" {
            return Some(call.member);
        }
        let mut receiver = call.arguments.first()?;
        while let HostValue::Retained(_, value) = receiver {
            receiver = value;
        }
        if !matches!(receiver, HostValue::Object(object) if object.id == 0) {
            return None;
        }
        match call.arguments.get(1)? {
            HostValue::String(member) => Some(member),
            _ => None,
        }
    }
    fn IsWindowSupplementMember(member: &str) -> bool {
        matches!(
            member,
            "addEventListener" | "removeEventListener" | "__eventTargetCreate"
        ) || member.starts_with("on")
            || member.starts_with("__navigation")
            || member.starts_with("__abort")
            || member.starts_with("__closeWatcher")
    }
    /// Whether a Window-global host call runs in the Window's own bindings
    /// (its supplement members; `new EventTarget()`, whose generic target
    /// belongs to the Window like `__eventTargetCreate`'s; and a generated
    /// brand check of a wrapper of the Window's namespace).
    fn IsWindowSupplementCall(&self, call: &HostCall<'_>) -> bool {
        let Some(member) = Self::WindowMember(call) else {
            return false;
        };
        let arguments = if call.member == "__domInvoke" {
            call.arguments.get(2..).unwrap_or(&[])
        } else {
            call.arguments
        };
        match member {
            // The Window's generic EventTarget and AbortController, and the
            // static operations (AbortSignal.abort / timeout / any), belong
            // to the Window's own wrapper store like its `__abort*` members;
            // a constructed NavigateEvent reads the Window's Navigation.
            "__idlConstruct" => {
                matches!(arguments.first(), Some(HostValue::String(interface)) if matches!(interface.as_str(), "EventTarget" | "AbortController" | "NavigateEvent" | "XMLHttpRequest"))
            }
            "__idlStatic" => true,
            "__domHasInterface" => arguments
                .first()
                .and_then(webapi_bindings::native_reference::RetainedNamespace)
                .is_some_and(|namespace| namespace.Is(&self.window_namespace)),
            member => Self::IsWindowSupplementMember(member),
        }
    }
    fn InvocationDOM(&self, call: &HostCall<'_>) -> Rc<RefCell<dyn JavaScriptHostBindings>> {
        if self.IsWindowSupplementCall(call) {
            self.window_dom.clone()
        } else {
            self.dom.clone()
        }
    }
    pub fn SetAnimationTick(&mut self, callback: Box<dyn FnMut(f64)>) {
        self.animation_tick = Some(Rc::new(RefCell::new(callback)));
    }
    /// LocalDOMWindow::FrameDestroyed / ExecutionContext destruction stops
    /// this Window's task sources. Keepalive resources live in ResourceFetcher,
    /// independently of these non-keepalive XMLHttpRequest operations.
    pub fn ResetForNewWindow(&mut self) {
        self.timers.Clear();
        self.animation.Reset();
        self.host_tasks.Clear();
        self.xhr.borrow_mut().Clear();
        self.task_registration_flusher = None;
        self.location_navigator = None;
        self.animation_tick = None;
        self.event_timing_callback = None;
    }
    pub fn SetBeginFrameSource(&mut self, source: Option<Arc<dyn BeginFrameSource>>) {
        self.animation.SetBeginFrameSource(source);
    }
    pub fn HasPendingAnimationFrames(&self) -> bool {
        self.animation.HasPendingAnimationFrames()
    }
    /// Earliest owner-thread turn which can advance a Window task source.
    /// The embedding event loop supplies `now`; Window never blocks or owns a
    /// clock-driven message pump.
    pub fn NextTaskDeadline(&self, now: Instant) -> Option<Instant> {
        let mut wake = self.next_timer().map(|(_, due)| due);
        if let Some(due) = self.animation.FallbackDue() {
            wake = Some(wake.map_or(due, |current| current.min(due)));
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
        if let Some(due) = self.host_tasks.NextDeadline(now) {
            wake = Some(wake.map_or(due, |current| current.min(due)));
        }
        wake
    }
    /// The Window's request loader, lent to its wrapper store's native
    /// XMLHttpRequests (their ThreadableLoader).
    pub fn XMLHttpRequestLoader(&self) -> Rc<RefCell<XMLHttpRequestLoader>> {
        self.xhr.clone()
    }
    /// The wrapper store's hand-off of a native request's completion,
    /// run by this Window's networking task.
    pub fn BindXMLHttpRequestCompletion(&mut self, completion: XMLHttpRequestCompletion) {
        self.xhr_completion = Some(completion);
    }
    pub fn SetViewport(&mut self, width: f64, height: f64, scale: f64) {
        self.viewport.SetViewport(width, height, scale);
    }
    /// Inject a host preference; this binding never queries platform APIs.
    pub fn SetPreferredColorScheme(&mut self, preference: style::PreferredColorScheme) {
        self.viewport.preferred_color_scheme = preference;
    }
    pub fn SetPrefersReducedMotion(&mut self, preference: bool) {
        self.viewport.prefers_reduced_motion = preference;
    }
    pub fn SetForcedColors(
        &mut self,
        forced_colors: style::media_queries::forced_colors::ForcedColors,
    ) {
        self.viewport.forced_colors = forced_colors;
    }
    pub fn BootstrapSource() -> String {
        crate::WindowBootstrapSource()
    }
    pub fn EnqueueTask(&mut self, task: Box<dyn FnOnce()>, ready: Option<Rc<dyn Fn() -> bool>>) {
        self.host_tasks.EnqueueTask(task, ready);
    }

    /// Cancellable native task on the same Window task source. EventHandler
    /// timers are task-runner timers, so DOMTimer's nesting clamp does not apply.
    pub fn EnqueueDelayedNativeTask(&mut self, delay: Duration, task: Box<dyn FnOnce()>) -> u64 {
        self.host_tasks.EnqueueDelayedNativeTask(delay, task)
    }
    /// AbortSignal::timeout uses the same Window task source with a
    /// cancellable callback payload, released synchronously on cancellation.
    pub(crate) fn EnqueueAbortTimeout(
        &mut self,
        delay: Duration,
        callback: RuntimeTask,
    ) -> Rc<dyn interaction::default::core::dom::abort_signal::CancellableAbortTask> {
        self.host_tasks.EnqueueAbortTimeout(delay, callback)
    }
    pub fn CancelNativeTask(&mut self, identity: u64) {
        self.host_tasks.CancelNativeTask(identity);
    }

    // cpp: webapi/window_bindings.cc:354-360
    // Same host queue/readiness as EnqueueTask. Explicit runtime reborrowing
    // replaces C++ Page::Impl's retained JavaScriptRuntime pointer.
    pub fn EnqueueTaskWithRuntime(
        &mut self,
        task: RuntimeTask,
        ready: Option<Rc<dyn Fn() -> bool>>,
    ) {
        self.host_tasks.EnqueueTaskWithRuntime(task, ready);
    }

    /// Prepare/poll runtime-owned resources before a task becomes runnable.
    /// Called without a Window borrow. Readiness must not execute page script.
    pub fn EnqueueTaskWithRuntimeReadiness(&mut self, task: RuntimeTask, ready: RuntimeTaskReady) {
        self.host_tasks.EnqueueTaskWithRuntimeReadiness(task, ready);
    }

    pub fn SetTaskRegistrationFlusher(&mut self, flusher: TaskRegistrationFlusher) {
        self.task_registration_flusher = Some(flusher);
    }

    /// A generated member call on a Window-owned platform object (Location,
    /// Navigator, Screen, the plugin arrays: `webapi_window::bindings`):
    /// the generated getter (`__domAttributeGetter`), setter
    /// (`__domAttributeSet`), operation and brand check
    /// (`__domHasInterface`) reach the realm global host with the object as
    /// their receiver argument. `None` for any other call.
    fn DispatchWindowObject(
        &self,
        call: &HostCall<'_>,
    ) -> Option<webapi_window::bindings::WindowOperation> {
        use webapi_bindings::idl::IDLOperation;
        use webapi_window::bindings as generated;
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
        {
            return None;
        }
        fn object(value: Option<&HostValue>) -> Option<HostObjectId> {
            let mut value = value?;
            while let HostValue::Retained(_, inner) = value {
                value = inner;
            }
            match value {
                HostValue::Object(object)
                    if generated::GENERATED_RECEIVERS.contains(&object.id) =>
                {
                    Some(object.id)
                }
                _ => None,
            }
        }
        let arguments = call.arguments;
        let (receiver, operation, member, rest): (_, _, &str, &[HostValue]) = match call.member {
            "__domAttributeGetter" => match arguments {
                [receiver, HostValue::String(_), HostValue::String(member), ..] => {
                    (object(Some(receiver))?, IDLOperation::Get, member, &[])
                }
                _ => return None,
            },
            "__domInvoke" => match arguments {
                [_, HostValue::String(member), candidate, HostValue::String(interface), ..]
                    if member == "__domHasInterface" =>
                {
                    let receiver = object(Some(candidate))?;
                    return Some(generated::WindowOperation {
                        result: value(HostValue::Boolean(generated::Implements(
                            interface, receiver,
                        ))),
                        navigation: None,
                    });
                }
                [receiver, HostValue::String(member), HostValue::String(_), HostValue::String(attribute), value, ..]
                    if member == "__domAttributeSet" =>
                {
                    (
                        object(Some(receiver))?,
                        IDLOperation::Set,
                        attribute,
                        std::slice::from_ref(value),
                    )
                }
                [receiver, HostValue::String(member), rest @ ..] if !member.starts_with("__") => {
                    (object(Some(receiver))?, IDLOperation::Call, member, rest)
                }
                _ => return None,
            },
            _ => return None,
        };
        let objects = generated::WindowObjects {
            location: &self.location,
            user_agent: &self.user_agent,
            screen_width: self.viewport.width,
            screen_height: self.viewport.height,
        };
        Some(
            generated::Dispatch(&objects, receiver, operation, member, rest).unwrap_or_else(|| {
                generated::WindowOperation {
                    result: error("Illegal invocation"),
                    navigation: None,
                }
            }),
        )
    }

    /// A generated member call of the realm global's Window interface
    /// (window.idl is [Global]; `webapi_window::bindings::DispatchWindow`):
    /// a native getter (`__domAttributeGetter` with interface `Window`) or
    /// an operation (`__domInvoke` with a Window member name), whose
    /// receiver is the global object (or undefined / null, which select it).
    fn WindowGlobalCall<'c>(
        call: &'c HostCall<'_>,
    ) -> Option<(webapi_bindings::idl::IDLOperation, &'c str, &'c [HostValue])> {
        use webapi_bindings::idl::IDLOperation;
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
        {
            return None;
        }
        let global = |value: &HostValue| {
            matches!(
                value,
                HostValue::Object(HostObjectRef { id: 0 })
                    | HostValue::Undefined(_)
                    | HostValue::Null(_)
            )
        };
        match (call.member, call.arguments) {
            ("__domAttributeGetter", [receiver, HostValue::String(interface), HostValue::String(member), ..])
                if interface == "Window" && global(receiver) =>
            {
                Some((IDLOperation::Get, member.as_str(), &[]))
            }
            ("__domInvoke", [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(member), rest @ ..])
                if !member.starts_with("__")
                    && webapi_window::bindings::IsWindowGlobalMember(member) =>
            {
                Some((IDLOperation::Call, member.as_str(), rest))
            }
            _ => None,
        }
    }

    /// Run a generated Window member (`WindowGlobalCall`) over this
    /// Window's viewport, timers and animation frame callbacks. `None` when
    /// the member is not bound natively.
    fn DispatchWindowGlobal<'r>(
        &mut self,
        call: &HostCall<'_>,
        runtime: Option<&mut (dyn JavaScriptHostRuntime + 'r)>,
    ) -> Option<HostResult> {
        let (operation, member, arguments) = Self::WindowGlobalCall(call)?;
        // CSSOM View's scroll offsets: the DOM bindings' viewport scroll
        // door (`dom_bindings::viewport_scroll`).
        let dom = self.dom.clone();
        let mut scroll_offset = move |axis_x: bool| -> f64 {
            let arguments = [
                HostValue::Object(HostObjectRef { id: 0 }),
                HostValue::String("viewportScrollOffset".into()),
                HostValue::String(if axis_x { "x" } else { "y" }.into()),
            ];
            match dom
                .borrow_mut()
                .Invoke(&HostCall {
                    receiver: 0,
                    operation: HostOperation::kCall,
                    member: "__domInvoke",
                    symbol: HostSymbol::kNone,
                    arguments: &arguments,
                })
                .value
            {
                HostValue::Number(offset) => offset,
                _ => 0.0,
            }
        };
        let runtime = runtime.filter(|_| {
            self.bound_realm
                .as_ref()
                .is_some_and(|realm| realm.IsValid())
        });
        let mut binding = webapi_window::bindings::WindowGlobalBinding {
            viewport: &self.viewport,
            timers: &mut self.timers,
            animation: &mut self.animation,
            next_id: &mut self.next_timer,
            scroll_offset: &mut scroll_offset,
            runtime,
        };
        webapi_window::bindings::DispatchWindow(&mut binding, operation, member, arguments)
    }

    /// The Window-owned object a generated getter, setter or operation call
    /// names as its receiver (`DispatchWindowObject`'s calls).
    fn DispatchWindowObjectReceiver(&self, call: &HostCall<'_>) -> Option<HostObjectId> {
        if call.operation != HostOperation::kCall
            || !matches!(call.member, "__domAttributeGetter" | "__domInvoke")
        {
            return None;
        }
        let mut value = call.arguments.first()?;
        while let HostValue::Retained(_, inner) = value {
            value = inner;
        }
        match value {
            HostValue::Object(object)
                if webapi_window::bindings::GENERATED_RECEIVERS.contains(&object.id) =>
            {
                Some(object.id)
            }
            _ => None,
        }
    }

    pub fn SetLocationNavigator(&mut self, navigator: LocationNavigator) {
        self.location_navigator = Some(navigator);
    }

    pub fn SetURL(&mut self, input: String) {
        self.location.SetURL(input);
    }

    /// WindowPerformance's ready Event Timing entries are delivered to the
    /// bound `__bindEventTiming` callback as tasks on this Window's task
    /// source; other effects are traced by the Window area.
    pub(crate) fn BindPerformanceEffects(window: &Rc<RefCell<Self>>) {
        let timing = window.borrow().performance_timing.clone();
        let window = Rc::downgrade(window);
        webapi_window::performance::BindEventTimingEffects(
            &timing,
            Rc::new(move |record| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let (callback, errors) = {
                    let window = window.borrow();
                    (
                        window.event_timing_callback.clone(),
                        window.posted_message_errors.clone(),
                    )
                };
                let Some(callback) = callback else {
                    return;
                };
                window.borrow_mut().EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        let result =
                            runtime.Call(realm, &callback, &HostValue::default(), &[record]);
                        if let Some(error) = result.exception {
                            errors.borrow_mut().push(error);
                        }
                    }),
                    None,
                );
            }),
        );
    }

    // cpp: webapi/window_bindings.cc:102-359
    fn invoke(
        &mut self,
        call: &HostCall<'_>,
        mut runtime: Option<&mut dyn JavaScriptHostRuntime>,
    ) -> HostResult {
        // A generated member of a Window-owned platform object without a
        // prepared continuation (a direct host call): navigate in place.
        if let Some(operation) = self.DispatchWindowObject(call) {
            if let (Some(navigation), Some(navigator)) =
                (operation.navigation, self.location_navigator.clone())
            {
                navigator(navigation);
            }
            return operation.result;
        }
        if Self::WindowGlobalCall(call).is_some() {
            if let Some(result) = self.DispatchWindowGlobal(call, runtime.as_deref_mut()) {
                return result;
            }
        }
        let receiver = call.receiver;
        let name = call.member;
        let args = call.arguments;
        if receiver == 0 && name == "__mediaQueryMatches" {
            return match call.operation {
                HostOperation::kGet => method(0, name),
                HostOperation::kCall => value(HostValue::Boolean(
                    self.viewport
                        .MediaQueryMatches(text_arg(args, 0).unwrap_or("")),
                )),
                _ => unhandled(),
            };
        }
        if let Some(record) = self.url_records.get(&receiver) {
            return if call.operation == HostOperation::kGet {
                record.get(name).cloned().map_or_else(unhandled, value)
            } else {
                unhandled()
            };
        }
        if receiver == 0 && name == "__bindEventTiming" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(callback) = function_arg(args, 0) else {
                    return error("Event Timing requires a callback");
                };
                self.event_timing_callback = Some(callback);
                return HostResult::default();
            }
        }
        if receiver == 0 && name == "__queueScrollCompletion" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(HostValue::JavaScriptFunction(resolve)) = args.first() else {
                    return error("Scroll completion requires a resolver");
                };
                let resolve = resolve.clone();
                // ScrollPromiseResolver posts instant completion after the
                // synchronous native offset write, using the host task source.
                self.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        let _ = runtime.Call(
                            realm,
                            &resolve,
                            &HostValue::default(),
                            &[HostValue::Record(vec![(
                                "interrupted".into(),
                                HostValue::Boolean(false),
                            )])],
                        );
                    }),
                    None,
                );
                return HostResult::default();
            }
        }
        // URLSearchParams::DecodeString (core/url/url_search_params.cc:136):
        // replace '+' before percent decoding, then UTF-8 decode without BOM
        // handling. The bootstrap supplies string slices, not author codecs.
        if receiver == 0 && name == "__urlDecodeForm" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(input) = text_arg(args, 0) else {
                    return error("Form decoding requires a string");
                };
                let input = if input.as_bytes().contains(&b'+') {
                    std::borrow::Cow::Owned(input.replace('+', " "))
                } else {
                    std::borrow::Cow::Borrowed(input)
                };
                return value(HostValue::String(
                    percent_encoding::percent_decode_str(&input)
                        .decode_utf8_lossy()
                        .into_owned(),
                ));
            }
        }
        if receiver == 0 && name == "__urlParts" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(input) = text_arg(args, 0) else {
                    return error("URL requires a string");
                };
                let base = text_arg(args, 1).unwrap_or(self.location.Href());
                let mut url = URLRecord::new();
                url.set(base);
                if !url.set(input) {
                    return error("Invalid URL");
                }
                let href = url.part(URL);
                let protocol = url.part(SCHEME) + ":";
                let hostname = url.part(HOST);
                let mut port = url.part(PORT);
                if (protocol == "https:" && port == "443") || (protocol == "http:" && port == "80")
                {
                    port.clear();
                }
                let authority = hostname.clone()
                    + &if port.is_empty() {
                        String::new()
                    } else {
                        format!(":{port}")
                    };
                let origin = url.origin();
                let query = url.part(QUERY);
                let fragment = url.part(FRAGMENT);
                let id = self.next_url_record;
                self.next_url_record -= 1;
                self.url_records.insert(
                    id,
                    [
                        ("href", href),
                        ("protocol", protocol),
                        ("host", authority),
                        ("hostname", hostname),
                        ("port", port),
                        ("origin", origin),
                        ("pathname", url.part(PATH)),
                        ("username", url.part(USER)),
                        ("password", url.part(PASSWORD)),
                        (
                            "search",
                            if query.is_empty() {
                                String::new()
                            } else {
                                "?".to_owned() + &query
                            },
                        ),
                        (
                            "hash",
                            if fragment.is_empty() {
                                String::new()
                            } else {
                                "#".to_owned() + &fragment
                            },
                        ),
                    ]
                    .into_iter()
                    .map(|(k, v)| (k.into(), HostValue::String(v)))
                    .collect(),
                );
                return object(id);
            }
        }
        if receiver == 0 && name == "__randomHex" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall && args.len() == 1 {
                let Some(HostValue::Number(count)) = args.first() else {
                    return error("invalid random byte count");
                };
                if !count.is_finite() || *count < 0.0 || *count > 65536.0 || count.floor() != *count
                {
                    return error("invalid random byte count");
                }
                let mut bytes = vec![0; *count as usize];
                if let Err(e) = getrandom::fill(&mut bytes) {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kRuntimeError,
                        e.to_string(),
                    );
                }
                let mut result = String::with_capacity(bytes.len() * 2);
                const HEX: &[u8] = b"0123456789abcdef";
                for byte in bytes {
                    result.push(HEX[(byte >> 4) as usize] as char);
                    result.push(HEX[(byte & 15) as usize] as char);
                }
                return string(result);
            }
            return error("random byte count is required");
        }
        if receiver == 0 && name == "__cancelRequest" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall && !args.is_empty() {
                if let HostValue::Number(id) = args[0] {
                    self.xhr.borrow_mut().Cancel(id);
                }
                return HostResult::default();
            }
        }
        if receiver == 0 && matches!(name, "structuredClone" | "__request" | "__requestSync") {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                if name == "structuredClone" {
                    if args.is_empty()
                        || self
                            .bound_realm
                            .as_ref()
                            .is_none_or(|realm| !realm.IsValid())
                        || runtime.is_none()
                    {
                        return error("structuredClone requires a value");
                    }
                    return runtime.as_mut().unwrap().Clone(&args[0]);
                }
                let synchronous = name == "__requestSync";
                let expected = if synchronous { 4 } else { 6 };
                if args.len() != expected {
                    return error("invalid request arguments");
                }
                let (Some(method), Some(url), Some(body), Some(headers)) = (
                    text_arg(args, 0),
                    text_arg(args, 1),
                    text_arg(args, 2),
                    text_arg(args, 3),
                ) else {
                    return error("invalid request arguments");
                };
                let mut resolved = url.to_owned();
                if url.find(':').is_none()
                    || url.find(['/', '?', '#']).unwrap_or(usize::MAX)
                        < url.find(':').unwrap_or(usize::MAX)
                {
                    let mut address = URLRecord::new();
                    if address.set(self.location.Href()) && address.set(url) {
                        resolved = address.part(URL);
                    }
                }
                let id = self.xhr.borrow_mut().AllocateRequestId();
                let request = XMLHttpRequestLoader::Request(
                    method,
                    resolved,
                    self.location.Href().to_owned(),
                    body,
                    headers,
                );
                if synchronous {
                    return self.xhr.borrow_mut().SendSynchronous(&request);
                }
                let (Some(success), Some(failure)) = (function_arg(args, 4), function_arg(args, 5))
                else {
                    return error("invalid request arguments");
                };
                self.xhr.borrow_mut().Send(id, &request, success, failure);
                return number(id as f64);
            }
        }
        if receiver == 0 && name == "reportError" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(reported) = args.first() else {
                    return error("reportError requires a value");
                };
                let Some(runtime) = runtime.as_mut() else {
                    return error("reportError requires an active script context");
                };
                return runtime.ReportException(reported);
            }
        }
        if receiver == 0 && name == "__queueTask" {
            if call.operation == HostOperation::kGet {
                return method(0, name);
            }
            if call.operation == HostOperation::kCall {
                let Some(callback) = function_arg(args, 0) else {
                    return error("Task queue requires a function");
                };
                let callback = callback.clone();
                let errors = self.posted_message_errors.clone();
                // MessagePort dispatch belongs to the posted-message task
                // source. It is a macrotask, but unlike a nested DOM timer it
                // does not acquire timer nesting or the 4 ms timer clamp.
                self.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        if let Some(error) = runtime
                            .Call(realm, &callback, &HostValue::default(), &[])
                            .exception
                        {
                            errors.borrow_mut().push(error);
                        }
                    }),
                    None,
                );
                return HostResult::default();
            }
        }
        if call.operation == HostOperation::kGet {
            if receiver == 0 {
                match name {
                    "navigator" => return object(NAVIGATOR),
                    "screen" => return object(SCREEN),
                    "performance" => return object(PERFORMANCE),
                    // Native operations of the ordinary Performance wrapper,
                    // read once by the Window bootstrap (performance.idl).
                    "__performanceNow" => return method(PERFORMANCE, "now"),
                    "__performanceTimeOrigin" => return method(PERFORMANCE, "timeOrigin"),
                    "__performanceTiming" => return method(PERFORMANCE, "timing"),
                    _ => {}
                }
            }
            if (receiver == 0 || receiver == self.document_id) && name == "location" {
                return object(LOCATION);
            }
            if receiver == self.document_id {
                match name {
                    "URL" | "documentURI" => return string(self.location.Href().to_owned()),
                    "cookie" => return string(""),
                    "domain" => {
                        return self.dom.borrow_mut().Invoke(&HostCall {
                            receiver: 0,
                            operation: HostOperation::kCall,
                            member: "__documentDomainGet",
                            symbol: HostSymbol::kNone,
                            arguments: &[],
                        });
                    }
                    _ => {}
                }
            }
            if receiver == PERFORMANCE {
                return match name {
                    "now" => method(receiver, name),
                    "timeOrigin" => number(self.performance_timing.TimeOrigin()),
                    "timing" => object(PERFORMANCE_TIMING),
                    _ => unhandled(),
                };
            }
            if receiver == PERFORMANCE_TIMING {
                return number(self.performance_timing.TimeOrigin());
            }
        }
        if call.operation == HostOperation::kSet && receiver == self.document_id {
            if name == "cookie" {
                return HostResult::default();
            }
            if name == "domain" {
                let Some(domain) = text_arg(args, 0) else {
                    return error("Invalid document.domain");
                };
                if self.location.Hostname() != domain
                    && !self.location.Hostname().ends_with(&format!(".{domain}"))
                {
                    return error("Invalid document.domain");
                }
                return self.dom.borrow_mut().Invoke(&HostCall {
                    receiver: 0,
                    operation: HostOperation::kCall,
                    member: "__documentDomainSet",
                    symbol: HostSymbol::kNone,
                    arguments: args,
                });
            }
        }
        if call.operation == HostOperation::kCall {
            if receiver == PERFORMANCE && name == "now" {
                return number(self.performance_timing.Now());
            }
            if receiver == PERFORMANCE && name == "timeOrigin" {
                return number(self.performance_timing.TimeOrigin());
            }
            if receiver == PERFORMANCE && name == "timing" {
                return object(PERFORMANCE_TIMING);
            }
        }
        if webapi_window::window_objects::ALL.contains(&receiver) {
            return unhandled();
        }
        match runtime {
            Some(runtime) => self
                .InvocationDOM(call)
                .borrow_mut()
                .InvokeWithRuntime(call, runtime),
            None => self.InvocationDOM(call).borrow_mut().Invoke(call),
        }
    }
}

impl JavaScriptHostBindings for WindowJavaScriptBindings {
    fn DocumentHostObjectId(&self) -> Option<HostObjectId> {
        Some(self.document_id)
    }
    fn IsWindowHost(&self) -> bool {
        true
    }
    fn ArgumentNamespace(&self, call: &HostCall<'_>) -> Option<JavaScriptHostObjectNamespace> {
        // A generated member of a Window-owned object answers with the
        // Window's own objects (navigator.plugins): its result stays in the
        // global namespace.
        if call.receiver == 0
            && !WINDOW_GLOBAL_NAMES.contains(&call.member)
            && self.DispatchWindowObjectReceiver(call).is_none()
            && Self::WindowGlobalCall(call).is_none()
        {
            if self.IsWindowSupplementCall(call) {
                self.window_namespace.Upgrade()
            } else {
                self.dom_namespace.Upgrade()
            }
        } else {
            None
        }
    }
    fn BindTaskAttributionTracker(
        &mut self,
        tracker: Rc<foundation::task_attribution::TaskAttributionTracker>,
    ) {
        self.dom.borrow_mut().BindTaskAttributionTracker(tracker);
    }

    fn OwnsGlobalHostObject(&self, id: HostObjectId) -> bool {
        webapi_window::window_objects::ALL.contains(&id) || self.url_records.contains_key(&id)
    }
    fn ArgumentPolicy(
        &self,
        receiver: HostObjectId,
        member: &str,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        self.dom.borrow().ArgumentPolicy(receiver, member)
    }
    fn ObjectTraceSource(
        &self,
    ) -> Option<Rc<dyn javascript::javascript_runtime::HostObjectTraceSource>> {
        self.dom.borrow().ObjectTraceSource()
    }

    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        // The generated members of Location, Navigator, Screen and the
        // plugin arrays run here; Location::SetLocation's navigation request
        // leaves through the door once Window's borrow is released.
        if let Some(operation) = self.DispatchWindowObject(call) {
            let navigator = self.location_navigator.clone();
            return Some(Box::new(move |_| {
                if let (Some(navigation), Some(navigator)) = (operation.navigation, navigator) {
                    navigator(navigation);
                }
                operation.result
            }));
        }
        // window.location / document.location [PutForwards=href]: the
        // assignment is Location's href setter.
        let href_set = call.operation == HostOperation::kSet
            && (call.receiver == 0 || call.receiver == self.document_id)
            && call.member == "location";
        if call.symbol == HostSymbol::kNone && href_set {
            let argument = call.arguments.first().cloned();
            // Location::SetLocation (webapi_window): coercion may execute
            // user JS, so it runs outside Window's borrow.
            return Some(self.location.SetLocationContinuation(
                argument,
                false,
                false,
                self.location_navigator.clone(),
            ));
        }
        // Window-owned operations (performance.now() and the generated
        // [Global] Window members: window_performance.cc, dom_timer.cc,
        // LocalDOMWindow::requestAnimationFrame, queueMicrotask) run inside
        // invoke() itself; no DOM operation prepares a continuation for them.
        if call.symbol == HostSymbol::kNone
            && call.operation == HostOperation::kCall
            && (call.receiver == PERFORMANCE || Self::WindowGlobalCall(call).is_some())
        {
            return None;
        }
        self.InvocationDOM(call)
            .borrow_mut()
            .PrepareInvocation(call)
    }
    fn GlobalNames(&self) -> Vec<String> {
        self.globals.clone()
    }
    // universal_global_scope.idl regular operations that invoke() answers
    // with the same Window method for every read (the bound Window members
    // are installed by the generated bootstrap).
    fn IsGlobalOperation(&self, name: &str) -> bool {
        matches!(name, "reportError" | "structuredClone")
    }
    // window.idl `[Replaceable] readonly attribute Navigator navigator`,
    // `Screen screen` and window_performance.idl `Performance performance`:
    // each getter returns the LocalDOMWindow's one member object
    // (navigator_, screen_, DOMWindowPerformance::performance_), answered
    // by invoke() as the fixed NAVIGATOR/SCREEN/PERFORMANCE objects.
    fn IsGlobalSameObjectAttribute(&self, name: &str) -> bool {
        matches!(name, "performance" | "navigator" | "screen")
    }
    // Performance.prototype.now (window_webidl.js) is this native function:
    // V8Performance::NowOperationCallback -> Performance::now()
    // (third_party/blink/renderer/core/timing/performance.cc at 6c1d401f)
    // reads the time origin and the monotonic clock and returns a double,
    // with no host dispatch or wrapper work. The timing owner is fixed for
    // this Window's lifetime.
    fn GlobalNativeNumberOperation(
        &self,
        name: &str,
    ) -> Option<(&'static str, Rc<dyn Fn() -> f64>)> {
        if name != "__performanceNow" {
            return None;
        }
        let timing = self.performance_timing.clone();
        let now: Rc<dyn Fn() -> f64> = Rc::new(move || {
            let _trace = browser_tracing::span("javascript", "Performance.now");
            timing.Now()
        });
        Some(("now", now))
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        self.invoke(call, None)
    }
    fn InvokeWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        self.invoke(call, Some(runtime))
    }
    fn UsesOrdinaryProperties(&self, id: u64) -> bool {
        // Window still supplies Document's location/URL/cookie/domain access
        // through property interception. Its other DOM wrappers use the
        // already installed ordinary IDL descriptors supplied by DOM.
        // Performance (performance.idl) is an ordinary platform object:
        // its members live on Performance.prototype, installed by the Window
        // bootstrap, so reading performance.now is a property load.
        // Location, Navigator, Screen and the plugin arrays are ordinary
        // platform objects of the generated Window-area interfaces.
        id == PERFORMANCE
            || webapi_window::bindings::GENERATED_RECEIVERS.contains(&id)
            || (id != self.document_id && self.dom.borrow().UsesOrdinaryProperties(id))
    }
    fn PrototypeFor(&mut self, id: u64) -> HostResult {
        // The Window bootstrap gives Performance and the generated
        // Window-area objects their prototypes; no DOM interface owns these
        // ids.
        if id == PERFORMANCE || webapi_window::bindings::GENERATED_RECEIVERS.contains(&id) {
            return unhandled();
        }
        self.dom.borrow_mut().PrototypeFor(id)
    }
}

enum Task {
    Network(NetworkJob),
    /// A native XMLHttpRequest's loader completion.
    NativeNetwork(NativeCompletion),
    Host(HostTaskCallback),
    Timer(Timer),
    AnimationFrame(Instant),
}
impl WindowJavaScriptBindings {
    fn take_network(&mut self) -> Option<Task> {
        let mut xhr = self.xhr.borrow_mut();
        xhr.TakeCompleted()
            .map(Task::Network)
            .or_else(|| xhr.TakeCompletedNative().map(Task::NativeNetwork))
    }
    fn next_timer(&self) -> Option<(u64, Instant)> {
        self.timers.Next()
    }
    fn take_timer(&mut self) -> Option<Task> {
        let now = Instant::now();
        // Headless users without an embedder source retain a natural timed
        // frame fallback. Attached sources exclusively drive animation frames.
        if self
            .animation
            .TakeFallbackFrame(now, self.next_timer().map(|(_, due)| due))
        {
            return Some(Task::AnimationFrame(now));
        }
        self.timers.TakeDue(now).map(Task::Timer)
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
            if !w.animation.BeginFrame(frame_time) {
                return;
            }
            (
                w.performance_timing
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
                window.borrow_mut().animation.TakeCallbackToInvoke(index);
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
        // call per callback; tasks the callbacks registered (image/stylesheet
        // events, prepared scripts) only run after this rendering step, so
        // they are queued once for the whole collection, in the same order.
        let flusher = window.borrow().task_registration_flusher.clone();
        if let Some(flusher) = flusher {
            let _flush = browser_tracing::span("task", "Window.FlushTaskRegistrations");
            flusher();
        }
        window.borrow_mut().animation.FinishFrame();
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
            let flusher = window.borrow().task_registration_flusher.clone();
            if let Some(flusher) = flusher {
                flusher();
            }
            if duration_ms > 0.0 && Instant::now() >= deadline {
                break;
            }
            let next_source = window.borrow().next_task_source;
            let mut selected = None;
            for attempt in 0..3 {
                let source = (next_source + attempt) % 3;
                selected = match source {
                    0 => window.borrow_mut().take_network(),
                    1 => {
                        let mut index = 0;
                        let mut task = None;
                        loop {
                            let readiness = window.borrow().host_tasks.ReadinessAt(index);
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
                                    window.borrow_mut().host_tasks.TakeAt(index),
                                ));
                                break;
                            }
                            index += 1;
                        }
                        task
                    }
                    _ => window.borrow_mut().take_timer(),
                };
                if selected.is_some() {
                    window.borrow_mut().next_task_source = (source + 1) % 3;
                    break;
                }
            }
            if let Some(task) = selected {
                // Profile the one selected macrotask, without interrupting its
                // callback or splitting the mandatory microtask checkpoint.
                // Callback time includes checkpoints performed by a host task.
                let task_started = browser_tracing::profile_input()
                    .then(Instant::now);
                let task_kind = match &task {
                    Task::Network(_) | Task::NativeNetwork(_) => "network",
                    Task::Host(HostTaskCallback::Plain(_)) => "host-plain",
                    Task::Host(HostTaskCallback::WithRuntime(_)) => "host-runtime",
                    Task::AnimationFrame(_) => "animation-frame",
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
                    Task::Network(job) => {
                        if let Some(response) = job.response {
                            runtime.Call(
                                realm,
                                &job.success,
                                &HostValue::Object(HostObjectRef { id: 0 }),
                                &[
                                    HostValue::Number(response.status as f64),
                                    HostValue::Bytes(response.body.into()),
                                    HostValue::String(response.final_url),
                                    HostValue::String(response.mime_type),
                                ],
                            )
                        } else {
                            runtime.Call(
                                realm,
                                &job.failure,
                                &HostValue::Object(HostObjectRef { id: 0 }),
                                &[HostValue::String(job.error)],
                            )
                        }
                    }
                    Task::NativeNetwork(completion) => {
                        // ThreadableLoaderClient callbacks of the request;
                        // its listeners run in the Window's wrapper store.
                        let (handler, timing) = {
                            let w = window.borrow();
                            (w.xhr_completion.clone(), w.performance_timing.clone())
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
                    Task::Timer(timer) => {
                        // Timer callbacks install descendants at this timer's
                        // inherited level. Reset after the callback's required
                        // microtask checkpoint, matching DOMTimer::Fired.
                        window.borrow_mut().timers.SetNestingLevel(timer.nesting_level);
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
                    window.borrow_mut().timers.SetNestingLevel(0);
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
            if now >= deadline
                || (w.timers.IsEmpty()
                    && w.animation.FallbackDue().is_none()
                    && !w.xhr.borrow().HasPending()
                    && w.host_tasks.IsEmpty())
            {
                break;
            }
            let mut wake = w
                .next_timer()
                .map_or(deadline, |(_, due)| due.min(deadline));
            if let Some(due) = w.animation.FallbackDue() {
                wake = wake.min(due);
            }
            if w.xhr.borrow().HasPending() || !w.host_tasks.IsEmpty() {
                wake = wake.min(now + Duration::from_millis(1));
            }
            drop(w);
            std::thread::sleep(wake.saturating_duration_since(Instant::now()));
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom_bindings::DOMJavaScriptBindings;
    use javascript::quickjs_javascript_runtime::JsValue;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    use std::io;

    struct ImmediateOperation(Option<XMLHttpResponseData>);
    impl XMLHttpRequestOperation for ImmediateOperation {
        fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
            Ok(self.0.take())
        }
    }
    struct MockTransport(Rc<RefCell<Vec<XMLHttpRequestData>>>);
    impl XMLHttpRequestTransport for MockTransport {
        fn Start(
            &mut self,
            request: &XMLHttpRequestData,
        ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
            self.0.borrow_mut().push(request.clone());
            if request.url.ends_with("fail") {
                return Err(io::Error::other("network failure"));
            }
            Ok(Box::new(ImmediateOperation(Some(XMLHttpResponseData {
                status: 201,
                final_url: request.url.clone(),
                mime_type: "text/plain".into(),
                body: b"reply".to_vec(),
                ..Default::default()
            }))))
        }
    }
    fn assert_script(
        runtime: &mut QuickJsJavaScriptRuntime,
        realm: &JavaScriptRealm,
        script: &str,
    ) {
        let result = runtime.Evaluate(realm, script, "window-test.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
    }
    #[test]
    fn timer_deadline_index_preserves_ties_cancellation_and_interval_reentry() {
        let owner = Rc::new(RefCell::new(dom::DOM::new()));
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let mut window = WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
            "test".into(),
            None,
        );
        fn register(window: &mut WindowJavaScriptBindings, member: &str, delay: f64) -> u64 {
            // The generated wrapper's call: the global receiver, the
            // selected overload (1: a source string handler), the converted
            // arguments.
            let args = [
                HostValue::Object(HostObjectRef { id: 0 }),
                HostValue::String(member.into()),
                HostValue::Number(1.0),
                HostValue::String(member.into()),
                HostValue::Number(delay),
            ];
            let result = window.Invoke(&HostCall {
                receiver: 0,
                operation: HostOperation::kCall,
                member: "__domInvoke",
                symbol: HostSymbol::kNone,
                arguments: &args,
            });
            if let HostValue::Number(id) = result.value {
                id as u64
            } else {
                panic!("timer id")
            }
        }
        fn cancel(window: &mut WindowJavaScriptBindings, member: &str, id: u64) {
            window.Invoke(&HostCall {
                receiver: 0,
                operation: HostOperation::kCall,
                member: "__domInvoke",
                symbol: HostSymbol::kNone,
                arguments: &[
                    HostValue::Object(HostObjectRef { id: 0 }),
                    HostValue::String(member.into()),
                    HostValue::Number(id as f64),
                ],
            });
        }
        let first = register(&mut window, "setTimeout", 1000.0);
        let interval = register(&mut window, "setInterval", 1000.0);
        let later = register(&mut window, "setTimeout", 1000.0);
        // Equal due times are deterministic here; the public registration path
        // normally calls Instant::now separately for each timer.
        let due = Instant::now() - Duration::from_millis(10);
        for (id, deadline) in [
            (first, due),
            (interval, due),
            (later, due + Duration::from_millis(1)),
        ] {
            window.timers.SetDueForTesting(id, deadline);
        }
        assert_eq!(window.next_timer(), Some((first, due)));
        cancel(&mut window, "clearTimeout", first);
        cancel(&mut window, "cancelAnimationFrame", 999999);
        assert_eq!(window.next_timer(), Some((interval, due)));
        assert!(matches!(window.take_timer(), Some(Task::Timer(timer)) if timer.repeating));
        assert!(window.timers.Get(interval).unwrap().due > due);
        assert_eq!(window.timers.DeadlineCount(), window.timers.Len());
        // A selected interval is already rescheduled before its callback can
        // cancel itself or register another timer.
        cancel(&mut window, "clearInterval", interval);
        let nested = register(&mut window, "setTimeout", 0.0);
        assert_eq!(window.next_timer().unwrap().0, later);
        assert!(matches!(window.take_timer(), Some(Task::Timer(timer)) if !timer.repeating));
        assert_eq!(window.next_timer().unwrap().0, nested);
        assert!(window.take_timer().is_some());
        assert!(window.timers.IsEmpty());
        assert_eq!(window.timers.DeadlineCount(), 0);
        assert_eq!(window.next_timer(), None);

        // Blink DOMTimer clamps deeply nested one-shot timers, and raises a
        // fast interval to the same floor after repeated fires cross the
        // nesting threshold.
        window.timers.SetNestingLevel(MAX_TIMER_NESTING_LEVEL);
        let clamped = register(&mut window, "setTimeout", 0.0);
        assert_eq!(window.timers.Get(clamped).unwrap().nesting_level, 7);
        assert_eq!(
            window.timers.Get(clamped).unwrap().interval_ms,
            MINIMUM_NESTED_TIMER_INTERVAL_MS
        );
        cancel(&mut window, "clearTimeout", clamped);

        window.timers.SetNestingLevel(0);
        let fast_interval = register(&mut window, "setInterval", 0.0);
        assert_eq!(window.timers.Get(fast_interval).unwrap().interval_ms, 1.0);
        for _ in 0..6 {
            window.timers.SetDueForTesting(fast_interval, due);
            assert!(window.take_timer().is_some());
        }
        assert_eq!(
            window.timers.Get(fast_interval).unwrap().interval_ms,
            MINIMUM_NESTED_TIMER_INTERVAL_MS
        );
    }

    #[test]
    fn nonblocking_task_turn_yields_to_host_after_checkpoint() {
        let owner = Rc::new(RefCell::new(dom::DOM::new()));
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
            "test".into(),
            None,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(window.clone());
        assert!(runtime
            .Evaluate(&realm, "var taskCount=0, microtaskCount=0", "test:setup")
            .Succeeded());
        fn enqueue(window: &Rc<RefCell<WindowJavaScriptBindings>>, remaining: usize) {
            let next = Rc::downgrade(window);
            window.borrow_mut().EnqueueTaskWithRuntime(
                Box::new(move |runtime, realm| {
                    let result = runtime.Evaluate(
                        realm,
                        "taskCount++;Promise.resolve().then(()=>microtaskCount++)",
                        "test:self-posting",
                    );
                    assert!(result.Succeeded());
                    if remaining > 1 {
                        enqueue(&next.upgrade().unwrap(), remaining - 1);
                    }
                }),
                None,
            );
        }
        // A finite reproduction of scripts posting more ready tasks. The host
        // must regain control between tasks; their Promise jobs finish first.
        enqueue(&window, 32);
        for expected in 1..=32 {
            WindowJavaScriptBindings::RunTaskTurn(
                &window,
                &mut runtime,
                &realm,
                0.0,
                &mut |error| panic!("unexpected script error: {error:?}"),
            );
            assert_script(
                &mut runtime,
                &realm,
                &format!("taskCount==={expected} && microtaskCount==={expected}"),
            );
        }
    }

    #[test]
    fn bound_window_does_not_own_the_runtime_realm() {
        let owner = Rc::new(RefCell::new(dom::DOM::new()));
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
            "test".into(),
            None,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(window.clone());
        window.borrow_mut().BindRuntime(&realm);
        assert!(window.borrow().bound_realm.as_ref().unwrap().IsValid());
        assert_eq!(Rc::strong_count(&window), 2);
        drop(realm);
        assert!(
            window.borrow().bound_realm.as_ref().unwrap().IsValid(),
            "engine still owns its realm"
        );
        drop(runtime);
        assert!(!window.borrow().bound_realm.as_ref().unwrap().IsValid());
        assert_eq!(
            Rc::strong_count(&window),
            1,
            "runtime destruction must release its host and Page-owned state"
        );
    }
    #[test]
    fn composed_window_bootstrap_url_globals_tasks_and_network() {
        let owner = Rc::new(RefCell::new(html::html_parser::ParseHTML(
            "<!doctype html><div></div>",
        )));
        // The loader's canonical origin admission precedes Window bindings;
        // SetURL only changes URL state and cannot manufacture an origin.
        owner
            .borrow_mut()
            .GetDocumentMut()
            .InitializeSecurityContextForNavigation(
                dom::persistent_document::SecurityOrigin::CreateForNavigation(
                    "https://www.example.test:443/a/b?old=1#fragment",
                    None,
                    Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
                ),
                false,
            );

        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let ticks = Rc::new(RefCell::new(Vec::new()));
        let tick_values = ticks.clone();
        let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(requests.clone())),
            "Mozilla/5.0 TEST".into(),
            Some(Box::new(move |time| tick_values.borrow_mut().push(time))),
        )));
        window
            .borrow_mut()
            .SetURL("https://www.example.test:443/a/b?old=1#fragment".into());
        window.borrow_mut().SetViewport(1024.0, 768.0, 2.0);
        window.borrow_mut().SetPrefersReducedMotion(true);
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(window.clone());
        window.borrow_mut().BindRuntime(&realm);
        let result = runtime.Evaluate(&realm, crate::DOMBootstrapSource(), "dom-webidl");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let result = runtime.Evaluate(
            &realm,
            &WindowJavaScriptBindings::BootstrapSource(),
            "window-webidl",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
        realm
            .WithImplementation::<javascript::quickjs_javascript_runtime::QuickJsRealm, _>(
                |realm| {
                    let element = realm
                        .context
                        .eval("document.querySelector('div')")
                        .unwrap_or_else(|error| {
                            panic!("{}", realm.context.format_exception(&error))
                        });
                    assert!(
                        !realm.context.is_proxy(&element),
                        "composed host must preserve ordinary Node wrapping"
                    );
                    let collection = realm.context.eval("document.childNodes").unwrap();
                    assert!(
                        realm.context.is_proxy(&collection),
                        "indexed collection still needs interception"
                    );
                    let document = realm.context.eval("document").unwrap();
                    assert!(
                        realm.context.is_proxy(&document),
                        "Window owns additional Document accessors"
                    );
                },
            )
            .unwrap();
        assert_script(
            &mut runtime,
            &realm,
            r#"
            if (document.location !== location || location.href !== document.URL || document.documentURI !== location.href) throw Error('document location identity');
            if (location.origin !== 'https://www.example.test' || location.host !== 'www.example.test' || location.port !== '') throw Error('default port');
            if (navigator.userAgent !== 'Mozilla/5.0 TEST' || navigator.appVersion !== '5.0 TEST' || navigator.platform !== 'MacIntel' || navigator.language !== 'en-US' || navigator.vendor !== 'Google Inc.' || !navigator.onLine || navigator.maxTouchPoints !== 0) throw Error('navigator');
            if (navigator.cookieEnabled || document.cookie !== '' || navigator.plugins.length !== 0 || navigator.mimeTypes.item(0) !== null) throw Error('cookie-disabled source');
            if (innerWidth !== 1024 || outerHeight !== 768 || devicePixelRatio !== 2 || screen.width !== 1024 || screen.colorDepth !== 24) throw Error('viewport');
            if (!matchMedia('(1000px < width <= 1024px) and (resolution: 192dpi)').matches) throw Error('typed media range/resolution');
            if (!matchMedia('(min-width: 64em)').matches || matchMedia('(max-width: 63em)').matches) throw Error('typed media font lengths');
            if (!matchMedia('(prefers-color-scheme: light)').matches || matchMedia('not (unknown: x)').matches) throw Error('typed media preference/unknown');
            if (!matchMedia('(prefers-reduced-motion: reduce)').matches || matchMedia('(prefers-reduced-motion: no-preference)').matches) throw Error('typed reduced motion preference');
            if (!matchMedia('(scripting: enabled)').matches) throw Error('typed media scripting');

            document.cookie='ignored=1';
            document.domain='example.test';
            var rejected=false; try {document.domain='ample.test'} catch(e) {rejected=e instanceof TypeError}
            if (!rejected || document.domain !== 'example.test') throw Error('domain');
            var parts=__urlParts('../next?q=2#h');
            if (parts.href !== 'https://www.example.test/next?q=2#h' || parts.pathname !== '/next' || parts.search !== '?q=2' || parts.hash !== '#h') throw Error('relative URL');
            if(!URL.canParse('https://example.test/a')||!URL.canParse('../next','https://example.test/a/')||URL.canParse('../next')||URL.canParse('/next','not a base'))throw Error('URL.canParse');
            if(URL.parse('../next')!==null||URL.parse('/next','not a base')!==null||URL.parse('../next','https://example.test/a/').href!=='https://example.test/next')throw Error('URL.parse');
            const form=new URLSearchParams('plain=a+b&plus=%2B&eq=a=b&bad=%FF%C0%AF&bom=%EF%BB%BF&emoji=%F0%9F%98%80&bare=%zz&nil=%00&dup=first&dup=last');
            if(form.get('plain')!=='a b'||form.get('plus')!=='+'||form.get('eq')!=='a=b'||form.get('bad')!=='\ufffd\ufffd\ufffd'||form.get('bom')!=='\ufeff'||form.get('emoji')!=='😀'||form.get('bare')!=='%zz'||form.get('nil')!=='\0'||form.getAll('dup').join(',')!=='first,last')throw Error('form decoding');
            if(new URLSearchParams('q=\ud800').get('q')!=='\ufffd'||new URLSearchParams('q=%ED%A0%80').get('q')!=='\ufffd\ufffd\ufffd')throw Error('form scalar conversion');
            const encoder=globalThis.TextEncoder,decoder=globalThis.TextDecoder;
            globalThis.TextEncoder=globalThis.TextDecoder=function(){throw Error('author codec called')};
            try{if(new URLSearchParams('q=plain+%E4%B8%AD').get('q')!=='plain 中')throw Error('native form decoder')}
            finally{globalThis.TextEncoder=encoder;globalThis.TextDecoder=decoder;}
            if(__randomHex(16).length !== 32 || !/^[0-9a-f]*$/.test(__randomHex(4))) throw Error('random');
            rejected=false; try {__randomHex(0.5)} catch(e) {rejected=e instanceof TypeError}
            if(!rejected) throw Error('random count');
            var log=[];
            var objectURL = URL.createObjectURL(new Blob(['hello',new Uint8Array([0,255])],{type:'application/octet-stream'}));
            if(!objectURL.startsWith('blob:https://www.example.test/'))throw Error('blob origin');
            var otherObjectURL = URL.createObjectURL(new Blob(['other']));
            if(objectURL===otherObjectURL)throw Error('blob URL identity');
            var blobPassed=false, revokePassed=false, blobMethodPassed=false;
            fetch(objectURL).then(response=>{if(response.status!==200||response.headers.get('content-length')!=='7'||response.headers.get('content-type')!=='application/octet-stream')throw Error('blob headers');return response.arrayBuffer()}).then(buffer=>{var bytes=new Uint8Array(buffer);blobPassed=bytes.length===7&&bytes[0]===104&&bytes[5]===0&&bytes[6]===255;});
            fetch(otherObjectURL,{method:'POST'}).catch(error=>{blobMethodPassed=error instanceof TypeError;});
            URL.revokeObjectURL(objectURL);
            fetch(objectURL).catch(error=>{revokePassed=error instanceof TypeError;});
            URL.revokeObjectURL(objectURL);
            rejected=false;try{URL.createObjectURL('invalid')}catch(error){rejected=error instanceof TypeError}
            if(!rejected)throw Error('blob validation');
            queueMicrotask(()=>log.push('queued'));
            Promise.resolve().then(()=>log.push('promise'));
            __request('POST','../endpoint','payload','X-One: one\nX-Two:two', (s,b,u,m)=>{if(s!==201||new TextDecoder().decode(b)!=='reply'||m!=='text/plain')throw Error('response');log.push('network');queueMicrotask(()=>log.push('network-job'));}, e=>{throw Error(e)});
            var canceled=__request('GET','cancel','','',()=>{throw Error('canceled callback ran')},()=>{throw Error('canceled failure ran')});
            __cancelRequest(canceled);
            __request('GET','fail','','',()=>{throw Error('unexpected success')},e=>{if(e!=='network failure')throw Error('failure');log.push('failure')});
            setTimeout((a,b)=>{if(a!==7||b!==8)throw Error('arguments');log.push('timer');queueMicrotask(()=>log.push('timer-job'));},0,7,8);
            var dropped=setTimeout(()=>{throw Error('cleared timer ran')},0);clearTimeout(dropped);
            var channelLog=[];
            var channel=new MessageChannel();
            channel.port1.onmessage=event=>channelLog.push(event.data.value);
            channel.port2.postMessage({value:9});
            var failingChannel=new MessageChannel();
            failingChannel.port1.onmessage=()=>{throw Error('reported message failure')};
            failingChannel.port2.postMessage(null);
            true
        "#,
        );
        let host_window = window.clone();
        let host_realm = realm.clone();
        // Host callbacks may enqueue another task without a Window borrow panic.
        window.borrow_mut().EnqueueTask(
            Box::new(move || {
                host_window.borrow_mut().EnqueueTask(
                    Box::new(move || {
                        assert!(host_realm.IsValid());
                    }),
                    None,
                );
            }),
            None,
        );
        runtime.PerformMicrotaskCheckpoint();
        assert_script(
            &mut runtime,
            &realm,
            "blobPassed && revokePassed && blobMethodPassed",
        );
        let mut errors = Vec::new();
        // Explicitly pump separate host turns to complete this finite fixture.
        for _ in 0..8 {
            WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |e| {
                errors.push(e.clone())
            });
        }
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].message.contains("reported message failure"));
        errors.clear();
        assert_script(&mut runtime, &realm, "JSON.stringify(channelLog) === '[9]'");
        assert_script(
            &mut runtime,
            &realm,
            "JSON.stringify(log) === JSON.stringify(['queued','promise','network','network-job','timer','timer-job','failure'])",
        );
        assert_eq!(
            requests.borrow()[0].url,
            "https://www.example.test/endpoint"
        );
        assert_eq!(requests.borrow()[0].body, b"payload");
        assert_eq!(
            requests.borrow()[0].headers,
            vec![
                ("X-One".into(), " one".into()),
                ("X-Two".into(), "two".into())
            ]
        );
        assert_script(
            &mut runtime,
            &realm,
            r#"
            var intervalCount=0, animationCount=0;
            var interval=setInterval(()=>{intervalCount++;clearInterval(interval);throw new Error('reported timer failure')},0);
            requestAnimationFrame(t=>{if(!(t>=16))throw Error('animation timestamp');animationCount++});
            setTimeout('log.push("source-text")',0);
            true
        "#,
        );
        WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 30.0, &mut |e| {
            errors.push(e.clone())
        });
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].message.contains("reported timer failure"));
        assert_script(
            &mut runtime,
            &realm,
            "intervalCount === 1 && animationCount === 1 && log.at(-1) === 'source-text'",
        );
        assert_eq!(ticks.borrow().len(), 1);
    }

    #[test]
    fn begin_frame_raf_snapshot_timestamp_cancellation_and_checkpoints() {
        struct Source(std::sync::atomic::AtomicUsize);
        impl BeginFrameSource for Source {
            fn request_begin_frame(&self) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let owner = Rc::new(RefCell::new(dom::DOM::new()));
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let ticks = Rc::new(RefCell::new(Vec::new()));
        let observed = ticks.clone();
        let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
            "test".into(),
            Some(Box::new(move |timestamp| {
                observed.borrow_mut().push(timestamp)
            })),
        )));
        let source = Arc::new(Source(std::sync::atomic::AtomicUsize::new(0)));
        window
            .borrow_mut()
            .SetBeginFrameSource(Some(source.clone()));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(window.clone());
        window.borrow_mut().BindRuntime(&realm);
        assert_script(
            &mut runtime,
            &realm,
            r#"(()=>{
            globalThis.frameLog=[];globalThis.frameTimes=[];globalThis.jobFinished=false;
            const timer=setTimeout(()=>frameLog.push('timer'),0);
            cancelAnimationFrame(timer); // RAF cancellation never cancels a timer.
            const first=requestAnimationFrame(t=>{
                frameLog.push('A');frameTimes.push(t);
                queueMicrotask(()=>{jobFinished=true;frameLog.push('microtask');cancelAnimationFrame(second)});
                requestAnimationFrame(t=>{frameLog.push('D');frameTimes.push(t)});
                throw Error('frame callback failure');
            });
            clearTimeout(first); // Timer cancellation never cancels a RAF.
            const second=requestAnimationFrame(()=>{throw Error('cancelled callback ran')});
            requestAnimationFrame(t=>{
                if(!jobFinished)throw Error('missing callback checkpoint');
                frameLog.push('C');frameTimes.push(t);
            });
            let rejected=false;try{requestAnimationFrame('frameLog.push("text")')}catch(e){rejected=e instanceof TypeError}
            return rejected;
        })()"#,
        );
        assert!(source.0.load(std::sync::atomic::Ordering::Relaxed) > 0);
        let mut errors = Vec::new();
        WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |error| {
            errors.push(error.clone())
        });
        assert_script(
            &mut runtime,
            &realm,
            "JSON.stringify(frameLog)==='[\"timer\"]'",
        );
        assert!(ticks.borrow().is_empty());
        let first_time = window.borrow().start + Duration::from_millis(40);
        WindowJavaScriptBindings::RunAnimationFrameCallbacks(
            &window,
            &mut runtime,
            &realm,
            first_time,
            &mut |error| errors.push(error.clone()),
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].message.contains("frame callback failure"));
        assert_script(
            &mut runtime,
            &realm,
            "JSON.stringify(frameLog)===JSON.stringify(['timer','A','microtask','C']) && frameTimes.every(t=>t===40)",
        );
        assert!(window.borrow().HasPendingAnimationFrames());
        // An already serviced frame must not execute registrations made in it.
        WindowJavaScriptBindings::RunAnimationFrameCallbacks(
            &window,
            &mut runtime,
            &realm,
            first_time,
            &mut |error| errors.push(error.clone()),
        );
        WindowJavaScriptBindings::RunTaskTurn(&window, &mut runtime, &realm, 0.0, &mut |error| {
            errors.push(error.clone())
        });
        assert_script(&mut runtime, &realm, "frameLog.length===4");
        WindowJavaScriptBindings::RunAnimationFrameCallbacks(
            &window,
            &mut runtime,
            &realm,
            first_time + Duration::from_millis(40),
            &mut |error| errors.push(error.clone()),
        );
        assert_script(
            &mut runtime,
            &realm,
            "JSON.stringify(frameLog)===JSON.stringify(['timer','A','microtask','C','D']) && frameTimes.at(-1)===80",
        );
        assert_eq!(&*ticks.borrow(), &[40.0, 80.0]);
        assert!(!window.borrow().HasPendingAnimationFrames());
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn structured_clone_cache_preserves_public_freshness_globals_and_current_transfer_contract() {
        let owner = Rc::new(RefCell::new(dom::DOM::new()));
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            owner,
            Box::new(|_| {}),
        )));
        let window = Rc::new(RefCell::new(WindowJavaScriptBindings::new(
            dom,
            Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
            "test".into(),
            None,
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(window.clone());
        window.borrow_mut().BindRuntime(&realm);
        assert_script(
            &mut runtime,
            &realm,
            r#"(()=>{
          function check(condition, label){if(!condition)throw Error(label)}
          const names=Object.getOwnPropertyNames(globalThis).join('|');
          const a={v:{x:7}};a.self=a;const first=structuredClone(a),second=structuredClone(a);
          first.v.x=9;check(first!==second&&second.v.x===7&&a.v.x===7,'fresh graphs');
          check(first.self===first&&second.self===second,'cycles');
          check(Object.getPrototypeOf(first)===Object.prototype,'prototype');
          let reads=0;const buffer=new ArrayBuffer(4);new Uint8Array(buffer)[2]=42;
          const copy=structuredClone(buffer,{get transfer(){reads++;throw Error('read transfer')}});
          check(reads===0&&buffer.byteLength===4&&copy.byteLength===4&&new Uint8Array(copy)[2]===42,'current ignored transfer');
          check(structuredClone(buffer,{transfer:[buffer,buffer]}).byteLength===4,'current ignored duplicate transfer');
          check(structuredClone(buffer,{transfer:[{}]}).byteLength===4,'current ignored invalid transfer');
          check(structuredClone(undefined,{transfer:[buffer]})===undefined,'undefined value');
          let missing=false;try{structuredClone()}catch(e){missing=true}check(missing,'missing value');
          let caught=false;try{structuredClone({bad:()=>{}})}catch(e){caught=true}
          check(caught&&structuredClone({ok:8}).ok===8,'failure recovery');
          const OriginalMap=Map;let calls=0;
          globalThis.Map=function(){calls++;return new OriginalMap()};
          try {check(structuredClone({ok:9}).ok===9&&calls===0,'native clone ignores author Map')}finally{globalThis.Map=OriginalMap}
          const token={};let originalThrown=false;
          try{structuredClone({get x(){throw token}})}catch(e){originalThrown=e===token}
          check(originalThrown,'original thrown identity');
          check(names===Object.getOwnPropertyNames(globalThis).join('|'),'no helper globals');
          return true;
        })()"#,
        );
    }
}
