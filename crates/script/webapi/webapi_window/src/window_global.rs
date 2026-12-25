//! The realm global's own state and members (Blink LocalDOMWindow and the
//! generated V8Window bindings of window.idl, a [Global] interface): the
//! Window's Location, Navigator / Screen / Crypto / PerformanceTiming
//! objects, viewport, DOMTimer, ScriptedAnimationController,
//! ScriptedIdleTaskController and host task source, and the dispatch of a
//! host call on the realm global to them.
//!
//! Moved from the facade's `window_bindings.rs` (group 12b). The facade's
//! realm global host (`webapi::realm_global`) owns one [`WindowGlobalScope`]
//! and asks it first ([`WindowGlobalScope::Invoke`],
//! [`WindowGlobalScope::Prepare`]); a call it does not answer belongs to the
//! current Document's bindings (or the Window's own wrapper store), which
//! hold the realm's generated registry.
//!
//! The selection follows the generated bindings: a native getter
//! (`__domAttributeGetter`) or a generated member function's call whose
//! receiver is a Window-owned platform object runs that object's generated
//! `Dispatch<Name>` (`bindings::Dispatch`), one whose receiver is the global
//! runs the generated `DispatchWindow` (`bindings::DispatchWindow`), and a
//! generated Window EventHandler attribute is the Window's attribute event
//! listener ([`WindowEventHandlerAccess`]). What is left are the realm's
//! fixed global properties the runtime installs before any bootstrap
//! (`JavaScriptHostBindings::GlobalNames`: `navigator`, `screen`, `crypto`,
//! `performance`, `location`, `structuredClone`, `reportError`, the
//! embedder's `chrome`) and the
//! Document members the Window answers from its Location and its typed
//! `WindowDocument` handle (URL, documentURI, cookie, domain, location).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectId, HostOperation, HostResult, HostSymbol, HostValue,
    JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull, WeakJavaScriptRealm,
};
use webapi_bindings::arguments::text_arg;
use webapi_bindings::host_result::{method, object, string, type_error, unhandled, value};
use webapi_bindings::idl::{IDLMemberKind, IDLOperation};

use crate::bindings::{WindowGlobalBinding, WindowObjects, WindowOperation};
use crate::doors::{LocationNavigator, WindowDocument};
use crate::location::Location;
use crate::performance::WindowPerformanceTiming;
use crate::scripted_animation::ScriptedAnimationController;
use crate::scripted_idle_task_controller::{IdleTaskInvocation, ScriptedIdleTaskController};
use crate::task_queue::WindowTaskQueue;
use crate::timers::{Timer, WindowTimers};
use crate::viewport::WindowViewport;
use crate::window_calls;
use crate::window_objects::{
    CRYPTO, LOCATION, NAVIGATOR, PERFORMANCE_NAVIGATION, PERFORMANCE_TIMING, SCREEN,
};

/// The realm global's own fixed properties (`GlobalNames`), besides the
/// Document bindings' globals.
pub const WINDOW_GLOBAL_NAMES: &[&str] = &[
    "performance",
    "location",
    "navigator",
    "screen",
    "crypto",
    "structuredClone",
    "reportError",
    "__performanceNow",
    "__performanceTiming",
    "__performanceNavigation",
    // SubtleCrypto's native (`WEB_CRYPTO_NATIVE`): the Window bootstrap
    // captures and removes it.
    WEB_CRYPTO_NATIVE,
    // Web Audio's native (`WEB_AUDIO_NATIVE`): the Window bootstrap
    // captures and removes it.
    WEB_AUDIO_NATIVE,
    // HTMLMediaElement's native (`MEDIA_NATIVE`): the Window bootstrap
    // captures and removes it.
    MEDIA_NATIVE,
    // The embedder's `window.chrome` (`chrome_object`).
    crate::chrome_object::CHROME_GLOBAL,
];

/// SubtleCrypto's native operation on the realm global (Blink modules/crypto
/// SubtleCrypto -> WebCryptoImpl): the Window bootstrap's SubtleCrypto
/// (`webapi_bindings::web_crypto`) calls it with the completion callback and
/// the operation's parameters; the facade's realm global host starts the
/// operation on the WebCrypto thread and settles it in a Window task.
pub const WEB_CRYPTO_NATIVE: &str = "__webcrypto";

/// Web Audio's native operation on the realm global (Blink modules/webaudio
/// over the `webaudio` engine): the Window bootstrap's AudioContext and
/// AudioNode interfaces (`webapi_webaudio`) call it; the facade's realm
/// global host answers it with the Window's `WindowWebAudio`.
pub const WEB_AUDIO_NATIVE: &str = "__webaudio";

/// HTMLMediaElement's native operation on the realm global (Blink core/html/
/// media over the `media` engine): the Window bootstrap's HTMLMediaElement
/// members (`webapi_html::html_media_element`) call it; the facade's realm
/// global host answers it with the Window's media elements.
pub const MEDIA_NATIVE: &str = "__media";

/// A wrapper of the Window's native wrapper store (the Window store's
/// Performance, its GPU, the document's Selection), `None` until the
/// store's namespace exists.
pub type WrapperSource = Rc<dyn Fn() -> Option<HostValue>>;
/// The realm's interface prototype objects by interface name (the generated
/// registry's), for the Window-owned platform objects.
pub type InterfacePrototypes = Rc<dyn Fn(&str) -> Option<HostValue>>;
/// The Window store's wrapper of one of the Window's supplements
/// (`window_supplements::Wrapper`), None until the store's namespace
/// exists.
pub type SupplementWrapperSource =
    Rc<dyn Fn(crate::window_supplements::WindowSupplement) -> Option<HostValue>>;

/// The Window's own task a turn of its event loop selected from the timer
/// task source (`WindowGlobalScope::TakeTimerTask`).
pub enum WindowTimerTask {
    /// A due DOMTimer.
    Timer(Timer),
    /// The headless animation frame fallback (no embedder BeginFrameSource).
    AnimationFrame(Instant),
}

/// How the realm global host prepares a host call
/// (`JavaScriptHostBindings::PrepareInvocation`).
pub enum WindowPreparation {
    /// Run this continuation outside the Window's borrow (it may run
    /// script).
    Continuation(HostContinuation),
    /// The Window answers the call synchronously in
    /// [`WindowGlobalScope::Invoke`]; nothing to prepare.
    InInvoke,
    /// Not a Window member: the Document's (or the Window store's)
    /// bindings prepare it.
    Document,
}

/// LocalDOMWindow's state of one Window (local_dom_window.h): it outlives
/// its Documents (LocalDOMWindow::ClearForReuse keeps it, local_dom_window
/// .cc:273-300) and reaches the current one only through `document`.
pub struct WindowGlobalScope {
    pub location: Location,
    /// Location::SetLocation's FrameLoader door.
    pub location_navigator: Option<LocationNavigator>,
    pub user_agent: String,
    pub navigator_platform: Rc<str>,
    /// The embedder's User-Agent Client Hints metadata
    /// (NavigatorUA::userAgentData); blank until the Window's creator sets
    /// it (`WebApiMutation::SetUserAgentMetadata`).
    pub user_agent_metadata: Rc<weborigin::user_agent_metadata::UserAgentMetadata>,
    /// The Window's media values, shared with its WebApiEngine so the frame
    /// can resize the viewport while script holds these bindings (Blink's
    /// innerWidth reads the LocalFrameView live).
    pub viewport: Rc<RefCell<WindowViewport>>,
    pub performance_timing: Rc<WindowPerformanceTiming>,
    /// LocalDOMWindow::document() (local_dom_window.cc:1915-1917), typed.
    pub document: Option<Rc<dyn WindowDocument>>,
    /// The current Document's host object id (its bindings' receiver).
    pub document_id: HostObjectId,
    /// `window.performance` (DOMWindowPerformance::performance).
    pub performance_wrapper: Option<WrapperSource>,
    /// `navigator.gpu` (NavigatorGPU::gpu).
    pub gpu_wrapper: Option<WrapperSource>,
    /// `window.getSelection()` (the Document's DOMSelection).
    pub selection_wrapper: Option<WrapperSource>,
    /// `window.visualViewport`, `screen.orientation`, `navigator.connection`
    /// and `navigator.userActivation` (the Window store's supplements).
    pub supplement_wrapper: Option<SupplementWrapperSource>,
    /// `window.scheduler`, `navigator.locks`, `navigator.permissions` and
    /// `navigator.storage` (the fetch area's objects in the Window store),
    /// by interface name (`window_calls::ScriptSupplementGetter`).
    pub script_supplement_wrapper: Option<Rc<dyn Fn(&'static str) -> Option<HostValue>>>,
    pub interface_prototypes: Option<InterfacePrototypes>,
    /// One id space for timers and animation frame callbacks.
    pub next_timer: u64,
    pub timers: WindowTimers,
    pub animation: ScriptedAnimationController,
    pub host_tasks: WindowTaskQueue,
    pub idle: ScriptedIdleTaskController,
    /// The ScriptState the Window's members run in (bound by the engine;
    /// weak: the runtime owns its realm).
    pub bound_realm: Option<WeakJavaScriptRealm>,
}

impl WindowGlobalScope {
    pub fn new(user_agent: String, performance_timing: Rc<WindowPerformanceTiming>) -> Self {
        Self {
            location: Location::new(),
            location_navigator: None,
            user_agent,
            user_agent_metadata: Rc::default(),
            navigator_platform: Rc::default(),
            viewport: Default::default(),
            performance_timing,
            document: None,
            document_id: 0,
            performance_wrapper: None,
            gpu_wrapper: None,
            selection_wrapper: None,
            supplement_wrapper: None,
            script_supplement_wrapper: None,
            interface_prototypes: None,
            next_timer: 1,
            timers: WindowTimers::new(),
            animation: ScriptedAnimationController::new(),
            host_tasks: WindowTaskQueue::new(),
            idle: ScriptedIdleTaskController::default(),
            bound_realm: None,
        }
    }

    fn HasLiveRealm(&self) -> bool {
        self.bound_realm.as_ref().is_some_and(|realm| realm.IsValid())
    }

    /// LocalDOMWindow::FrameDestroyed / ExecutionContext destruction stops
    /// the Window's own task sources.
    pub fn ResetForNewWindow(&mut self) {
        self.timers.Clear();
        self.animation.Reset();
        self.host_tasks.Clear();
        self.location_navigator = None;
        self.idle.ContextDestroyed();
    }

    /// The Window state the generated members of its platform objects read.
    fn Objects(&self) -> WindowObjects<'_> {
        WindowObjects {
            location: &self.location,
            user_agent: &self.user_agent,
            navigator_platform: &self.navigator_platform,
            screen: self.viewport.borrow().ScreenInfo(),
            time_origin: self.performance_timing.TimeOrigin(),
            navigation_type: self.performance_timing.PerformanceNavigationType(),
            redirect_count: self.performance_timing.RedirectCount(),
            document: self.document.as_deref(),
            max_touch_points: self.viewport.borrow().pointer_device.max_touch_points,
            user_agent_metadata: &self.user_agent_metadata,
        }
    }

    /// A call of one of the `window.chrome` object's functions (host
    /// methods of the global, `chrome_object`). app.installState posts its
    /// callback's invocation to the Window's task queue, as the browser's
    /// GetAppInstallState answer arrives in a later task.
    fn InvokeChromeObjectMethod<'r>(
        &mut self,
        member: &str,
        arguments: &[HostValue],
        runtime: Option<&mut (dyn JavaScriptHostRuntime + 'r)>,
    ) -> HostResult {
        match crate::chrome_object::Call(member, &self.performance_timing) {
            crate::chrome_object::ChromeObjectCall::Value(result) => value(result),
            crate::chrome_object::ChromeObjectCall::InstallState(state) => {
                // APISignature::ParseArgumentsToV8: installState(function
                // callback) needs exactly one function.
                let callback = match (runtime, arguments) {
                    (Some(runtime), [argument]) => runtime.CallableFunction(argument),
                    _ => None,
                };
                let Some(callback) = callback else {
                    return type_error(
                        "Error in invocation of app.installState(function callback): No matching signature.",
                    );
                };
                self.host_tasks.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        let _ = runtime.Call(
                            realm,
                            &callback,
                            &HostValue::default(),
                            &[HostValue::String(state.into())],
                        );
                    }),
                    None,
                );
                HostResult::default()
            }
        }
    }

    /// A generated member call on a Window-owned platform object
    /// (`window_calls::DispatchWindowObject`).
    fn DispatchWindowObject(&self, call: &HostCall<'_>) -> Option<WindowOperation> {
        window_calls::DispatchWindowObject(&self.Objects(), call)
    }

    /// Run a generated Window member (`window_calls::WindowGlobalCall`) over
    /// this Window's viewport, timers, animation frame callbacks and idle
    /// callbacks. `None` when the member is not bound natively.
    fn DispatchWindowGlobal<'r>(
        &mut self,
        call: &HostCall<'_>,
        runtime: Option<&mut (dyn JavaScriptHostRuntime + 'r)>,
    ) -> Option<HostResult> {
        let (operation, member, arguments) = window_calls::WindowGlobalCall(call)?;
        // CSSOM View's scroll offsets and LocalDOMWindow::scrollTo /
        // scrollBy's write: the current Document's viewport
        // (`WindowDocument`). A Window without one (a bindings-only fixture)
        // reads 0 and scrolls nothing.
        let document = self.document.clone();
        let mut scroll_offset = move |axis_x: bool| -> f64 {
            document.as_ref().map_or(0.0, |document| document.ViewportScrollOffset(axis_x))
        };
        let document = self.document.clone();
        let mut scroll_viewport = move |relative: bool,
                                        left: Option<f64>,
                                        top: Option<f64>,
                                        behavior: &str|
              -> Result<(), String> {
            document.as_ref().map_or(Ok(()), |document| {
                document.ScrollViewport(relative, left, top, behavior)
            })
        };
        let live = self.HasLiveRealm();
        let runtime = runtime.filter(|_| live);
        // ScrollPromiseResolver::ResolvePromiseIfIdle posts the ScrollResult
        // to the DOM manipulation task source: the Window's host task queue.
        let host_tasks = &mut self.host_tasks;
        let mut post_scroll_resolution = move |resolve: JavaScriptFunction| {
            host_tasks.EnqueueTaskWithRuntime(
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
        };
        let viewport = self.viewport.borrow().clone();
        let mut binding = WindowGlobalBinding {
            document: self.document.as_deref(),
            viewport: &viewport,
            timers: &mut self.timers,
            animation: &mut self.animation,
            next_id: &mut self.next_timer,
            scroll_offset: &mut scroll_offset,
            scroll_viewport: &mut scroll_viewport,
            post_scroll_resolution: &mut post_scroll_resolution,
            runtime,
            idle: Some(&mut self.idle),
        };
        crate::bindings::DispatchWindow(&mut binding, operation, member, arguments)
    }

    /// Answer a host call on the realm global, or `None` when it is not a
    /// Window member (the Document's bindings answer it). `runtime` is the
    /// current script invocation's, when the call runs inside one.
    pub fn Invoke<'r>(
        &mut self,
        call: &HostCall<'_>,
        mut runtime: Option<&mut (dyn JavaScriptHostRuntime + 'r)>,
    ) -> Option<HostResult> {
        // The embedder's `window.chrome` (`chrome_object`): the global's
        // read answers the object's record unhandled, so the realm keeps
        // the plain object it converted at realm creation as the global's
        // value (content::GetOrCreateChromeObject's data property); its
        // functions are host methods of the global.
        if call.receiver == 0 && call.symbol == HostSymbol::kNone && call.binding.is_none() {
            if call.operation == HostOperation::kGet
                && call.member == crate::chrome_object::CHROME_GLOBAL
            {
                return Some(HostResult {
                    value: crate::chrome_object::ChromeObject(),
                    handled: false,
                    ..Default::default()
                });
            }
            if call.operation == HostOperation::kCall
                && crate::chrome_object::IsChromeObjectMethod(call.member)
            {
                return Some(self.InvokeChromeObjectMethod(
                    call.member,
                    call.arguments,
                    runtime.as_deref_mut(),
                ));
            }
        }
        // NavigatorGPU::gpu (navigator_gpu.idl, a host member of the
        // generated Navigator): the Window store's one GPU.
        if window_calls::IsNavigatorGPUGetter(call) {
            return Some(Self::Wrapper(self.gpu_wrapper.as_ref()));
        }
        // DOMVisualViewport (LocalDOMWindow::visualViewport), Screen's
        // ScreenOrientation, NavigatorNetworkInformation::connection and
        // NavigatorUserActivation::userActivation: the Window store's one
        // supplement of each ([SameObject]; `window_supplements`).
        if let Some(kind) = window_calls::SupplementGetter(call) {
            return Some(
                self.supplement_wrapper
                    .as_ref()
                    .and_then(|source| source(kind))
                    .map_or_else(|| value(HostValue::Null(JavaScriptNull)), value),
            );
        }
        // DOMScheduler (WindowOrWorkerScheduler::scheduler), LockManager
        // (NavigatorLocks::locks), Permissions (NavigatorPermissions::
        // permissions) and StorageManager (NavigatorStorageQuota::storage):
        // the Window store's one object of each ([SameObject] supplements).
        if let Some(interface) = window_calls::ScriptSupplementGetter(call) {
            return Some(
                self.script_supplement_wrapper
                    .as_ref()
                    .and_then(|source| source(interface))
                    .map_or_else(|| value(HostValue::Null(JavaScriptNull)), value),
            );
        }
        // A generated member of a Window-owned platform object without a
        // prepared continuation (a direct host call): navigate in place.
        // The Window is borrowed here, so no script runs for the request.
        if let Some(operation) = self.DispatchWindowObject(call) {
            if let (Some(navigation), Some(navigator)) =
                (operation.navigation, self.location_navigator.clone())
            {
                navigator(navigation, None);
            }
            return Some(operation.result);
        }
        if let Some((_, member, _)) = window_calls::WindowGlobalCall(call) {
            // window.getSelection (window.idl, a host member of the
            // generated Window): LocalDOMWindow::getSelection
            // (local_dom_window.cc:1474-1480) answers the document's
            // DOMSelection.
            if member == "getSelection" {
                return Some(Self::Wrapper(self.selection_wrapper.as_ref()));
            }
            if let Some(result) = self.DispatchWindowGlobal(call, runtime.as_deref_mut()) {
                return Some(result);
            }
        }
        let receiver = call.receiver;
        let name = call.member;
        let args = call.arguments;
        // The Window-owned PERFORMANCE_TIMING object (the generated
        // PerformanceTiming), read once as a realm global when the realm is
        // created so its wrapper is the global namespace's;
        // Performance.timing (a host member of the generated Performance)
        // answers the same object.
        if receiver == 0 && name == "__performanceTiming" && call.operation == HostOperation::kGet {
            return Some(object(PERFORMANCE_TIMING));
        }
        // The Window-owned PERFORMANCE_NAVIGATION object (the generated
        // PerformanceNavigation), read the same way; Performance.navigation
        // answers it.
        if receiver == 0
            && name == "__performanceNavigation"
            && call.operation == HostOperation::kGet
        {
            return Some(object(PERFORMANCE_NAVIGATION));
        }
        // UniversalGlobalScope::structuredClone (universal_global_scope.cc:
        // 70-110): the realm's serialize / deserialize of `value`.
        if receiver == 0 && name == "structuredClone" {
            if call.operation == HostOperation::kGet {
                return Some(method(0, name));
            }
            if call.operation == HostOperation::kCall {
                if args.is_empty() || !self.HasLiveRealm() || runtime.is_none() {
                    return Some(type_error("structuredClone requires a value"));
                }
                // The realm global host's PrepareInvocation normally runs
                // this as a continuation (outside the host borrow); this
                // arm answers a host without that preparation.
                return Some(StructuredClone(&mut **runtime.as_mut().unwrap(), args));
            }
        }
        // SubtleCrypto's and Web Audio's natives: read as the global's
        // operations (their calls are the facade's prepared continuations).
        if receiver == 0
            && (name == WEB_CRYPTO_NATIVE || name == WEB_AUDIO_NATIVE || name == MEDIA_NATIVE)
            && call.operation == HostOperation::kGet
        {
            return Some(method(0, name));
        }
        // UniversalGlobalScope::reportError (universal_global_scope.cc:
        // 112-119): V8ScriptRunner::ReportException in the current context.
        if receiver == 0 && name == "reportError" {
            if call.operation == HostOperation::kGet {
                return Some(method(0, name));
            }
            if call.operation == HostOperation::kCall {
                let Some(reported) = args.first() else {
                    return Some(type_error("reportError requires a value"));
                };
                let Some(runtime) = runtime.as_mut() else {
                    return Some(type_error("reportError requires an active script context"));
                };
                return Some(runtime.ReportException(reported));
            }
        }
        if call.operation == HostOperation::kGet {
            if receiver == 0 {
                match name {
                    // LocalDOMWindow::navigator / screen (local_dom_window.cc:
                    // 1211-1283) and GlobalCrypto::crypto: the Window's one
                    // object of each.
                    "navigator" => return Some(object(NAVIGATOR)),
                    "screen" => return Some(object(SCREEN)),
                    "crypto" => return Some(object(CRYPTO)),
                    // DOMWindowPerformance::performance: the Window store's
                    // Performance wrapper (unanswered until the store's
                    // namespace exists, so the realm does not cache it).
                    "performance" => {
                        return Some(
                            self.performance_wrapper
                                .as_ref()
                                .and_then(|wrapper| wrapper())
                                .map_or_else(unhandled, value),
                        );
                    }
                    _ => {}
                }
            }
            // DOMWindow::location (dom_window.cc:297-305) and
            // Document::location (the Window's).
            if (receiver == 0 || receiver == self.document_id) && name == "location" {
                return Some(object(LOCATION));
            }
            if receiver == self.document_id {
                match name {
                    // Document::urlForBinding (document.cc:5004): the
                    // Window's Location href.
                    "URL" | "documentURI" => {
                        return Some(string(self.location.Href().to_owned()))
                    }
                    // Document::cookie (document.cc:6846-6874) through the
                    // current Document's CookieJar.
                    "cookie" => {
                        return Some(
                            self.document
                                .as_ref()
                                .map_or_else(|| string(""), |document| document.Cookie()),
                        );
                    }
                    // Document::domain (document.cc:6928-6932) through the
                    // current Document.
                    "domain" => {
                        return Some(
                            self.document
                                .as_ref()
                                .map_or_else(unhandled, |document| string(document.Domain())),
                        );
                    }
                    _ => {}
                }
            }
        }
        if call.operation == HostOperation::kSet && receiver == self.document_id {
            // Document::setCookie (document.cc:6876-6901) through the current
            // Document's CookieJar. The IDL attribute is a DOMString: a
            // primitive value converts with ToString.
            if name == "cookie" {
                let Some(document) = self.document.as_ref() else {
                    return Some(HostResult::default());
                };
                let value = match args.first() {
                    Some(HostValue::String(text)) => text.clone(),
                    Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
                    Some(HostValue::Number(number)) => {
                        if number.is_infinite() {
                            (if *number > 0.0 { "Infinity" } else { "-Infinity" }).to_owned()
                        } else if number.fract() == 0.0 && number.abs() < 1e21 {
                            format!("{}", *number as i64)
                        } else {
                            number.to_string()
                        }
                    }
                    Some(HostValue::Boolean(flag)) => flag.to_string(),
                    Some(HostValue::Null(_)) => "null".to_owned(),
                    Some(HostValue::Undefined(_)) | None => "undefined".to_owned(),
                    Some(_) => return Some(type_error("Invalid document.cookie value")),
                };
                return Some(document.SetCookie(&value));
            }
            // Document::setDomain (document.cc:6934-...): the new value must
            // be the Location's host or one of its suffixes.
            if name == "domain" {
                let Some(domain) = text_arg(args, 0) else {
                    return Some(type_error("Invalid document.domain"));
                };
                if self.location.Hostname() != domain
                    && !self.location.Hostname().ends_with(&format!(".{domain}"))
                {
                    return Some(type_error("Invalid document.domain"));
                }
                let Some(document) = self.document.as_ref() else {
                    return Some(unhandled());
                };
                document.SetDomain(domain.to_owned());
                return Some(HostResult::default());
            }
        }
        // Another member of a Window-owned object is not bound.
        if crate::window_objects::ALL.contains(&receiver) {
            return Some(unhandled());
        }
        None
    }

    /// Prepare a host call on the realm global
    /// (`JavaScriptHostBindings::PrepareInvocation`).
    pub fn Prepare(&self, call: &HostCall<'_>) -> WindowPreparation {
        // Navigator.gpu and the supplements' getters run in Invoke (no
        // script).
        if window_calls::IsNavigatorGPUGetter(call)
            || window_calls::SupplementGetter(call).is_some()
            || window_calls::ScriptSupplementGetter(call).is_some()
        {
            return WindowPreparation::InInvoke;
        }
        // Crypto.getRandomValues (crypto.idl, [ViewReference]) fills the
        // caller's view in place through the realm runtime.
        if let Some(arguments) = window_calls::CryptoGetRandomValues(call) {
            let arguments = arguments.to_vec();
            return WindowPreparation::Continuation(Box::new(move |runtime| {
                crate::crypto::DispatchCrypto(
                    &mut crate::crypto::Crypto {
                        runtime: Some(runtime),
                    },
                    IDLOperation::Call,
                    "getRandomValues",
                    &arguments,
                )
                .unwrap_or_else(|| type_error("Illegal invocation"))
            }));
        }
        // NavigatorUAData.getHighEntropyValues ([CallWith=ScriptState])
        // creates its promise through the realm runtime and resolves it in
        // a Window task (navigator_ua_data.cc:126-182).
        if let Some(arguments) = window_calls::NavigatorUADataGetHighEntropyValues(call) {
            let arguments = arguments.to_vec();
            let metadata = self.user_agent_metadata.clone();
            let tasks = self.host_tasks.clone();
            return WindowPreparation::Continuation(Box::new(move |runtime| {
                crate::navigator_ua::DispatchNavigatorUAData(
                    &mut crate::navigator_ua::NavigatorUAData {
                        metadata: &metadata,
                        runtime: Some(runtime),
                        tasks: Some(&tasks),
                    },
                    IDLOperation::Call,
                    "getHighEntropyValues",
                    &arguments,
                )
                .unwrap_or_else(|| type_error("Illegal invocation"))
            }));
        }
        // The `window.chrome` global and its functions run in Invoke
        // (`chrome_object`; no script runs before their answer).
        if call.receiver == 0
            && call.symbol == HostSymbol::kNone
            && call.binding.is_none()
            && ((call.operation == HostOperation::kGet
                && call.member == crate::chrome_object::CHROME_GLOBAL)
                || (call.operation == HostOperation::kCall
                    && crate::chrome_object::IsChromeObjectMethod(call.member)))
        {
            return WindowPreparation::InInvoke;
        }
        // Navigator.sendBeacon (a host member of the generated Navigator):
        // the Document's bindings run it over the Window's loader.
        if window_calls::NavigatorSendBeacon(call).is_some() {
            return WindowPreparation::Document;
        }
        // Clipboard.read / readText / write / writeText (host members of
        // the generated Clipboard): the Document's bindings run them over
        // the frame's SystemClipboard (ClipboardPromise), with the
        // ClipboardItems of their wrapper store.
        if window_calls::ClipboardCall(call).is_some() {
            return WindowPreparation::Document;
        }
        // The generated members of Location, Navigator, Screen and the
        // plugin arrays run here; Location::SetLocation's navigation request
        // leaves through the door once the Window's borrow is released.
        if let Some(operation) = self.DispatchWindowObject(call) {
            let navigator = self.location_navigator.clone();
            return WindowPreparation::Continuation(Box::new(move |runtime| {
                if let (Some(navigation), Some(navigator)) = (operation.navigation, navigator) {
                    navigator(navigation, Some(runtime));
                }
                operation.result
            }));
        }
        // window.location / document.location [PutForwards=href]: the
        // assignment is Location's href setter (Location::SetLocation in
        // webapi_window: coercion may execute user JS, so it runs outside
        // the Window's borrow).
        if call.symbol == HostSymbol::kNone
            && call.operation == HostOperation::kSet
            && (call.receiver == 0 || call.receiver == self.document_id)
            && call.member == "location"
        {
            return WindowPreparation::Continuation(self.location.SetLocationContinuation(
                call.arguments.first().cloned(),
                false,
                false,
                self.location_navigator.clone(),
            ));
        }
        // A Window EventHandler attribute before the generated bootstrap
        // replaced the global accessor: Invoke reads or writes the
        // attribute event listener.
        if WindowEventHandlerAccess(call).is_some() {
            return WindowPreparation::InInvoke;
        }
        if let Some((_, member, _)) = window_calls::WindowGlobalCall(call) {
            // The host members of the generated Window that live in the
            // Window's wrapper store or the Document's bindings and need the
            // runtime: fetch() (GlobalFetch over the Window's loader;
            // constructing the Request runs script), matchMedia (the
            // store's MediaQueryMatcher), localStorage / sessionStorage
            // (the first read creates the named-property wrapper),
            // getComputedStyle (the element's CSSComputedStyleDeclaration),
            // history / navigation / customElements / trustedTypes.
            if crate::bindings::IsWindowStoreMember(member) {
                return WindowPreparation::Document;
            }
            // Every other generated Window member (the native ones, and
            // getSelection) runs synchronously in Invoke.
            return WindowPreparation::InInvoke;
        }
        WindowPreparation::Document
    }

    /// A Window store wrapper, or null when the store has none.
    fn Wrapper(source: Option<&WrapperSource>) -> HostResult {
        source
            .and_then(|wrapper| wrapper())
            .map_or_else(|| value(HostValue::Null(JavaScriptNull)), value)
    }

    /// The prototype of Window-owned platform object `id` (Blink's V8
    /// wrappers of LocalDOMWindow's location_, navigator_, screen_, ... take
    /// their interface's per-context prototype). `None` for any other id.
    pub fn PrototypeFor(&self, id: HostObjectId) -> Option<HostResult> {
        if !crate::bindings::GENERATED_RECEIVERS.contains(&id) {
            return None;
        }
        Some(
            crate::bindings::InterfaceOf(id)
                .and_then(|name| self.interface_prototypes.as_ref().and_then(|source| source(name)))
                .map_or_else(unhandled, value),
        )
    }

    /// The earliest time one of the Window's own task sources (timers, the
    /// animation frame fallback, the host task queue, requestIdleCallback)
    /// can advance.
    pub fn NextOwnTaskDeadline(&self, now: Instant) -> Option<Instant> {
        let mut wake = self.timers.Next().map(|(_, due)| due);
        let mut earlier = |due: Instant| {
            wake = Some(wake.map_or(due, |current: Instant| current.min(due)));
        };
        if let Some(due) = self.animation.FallbackDue() {
            earlier(due);
        }
        if let Some(due) = self.host_tasks.NextDeadline(now) {
            earlier(due);
        }
        // requestIdleCallback: the delayed kIdleTask timeout task, and an
        // idle period as soon as the loop is idle.
        if let Some(due) = self.idle.NextTimeoutDue() {
            earlier(due);
        }
        if self.idle.HasPendingSchedulerIdleTask() {
            earlier(now + Duration::from_millis(1));
        }
        wake
    }

    /// The timer task source's next task: the headless animation frame
    /// fallback (users without an embedder source keep a natural timed
    /// frame; an attached source exclusively drives animation frames), or
    /// a due DOMTimer.
    pub fn TakeTimerTask(&mut self, now: Instant) -> Option<WindowTimerTask> {
        if self
            .animation
            .TakeFallbackFrame(now, self.timers.Next().map(|(_, due)| due))
        {
            return Some(WindowTimerTask::AnimationFrame(now));
        }
        self.timers.TakeDue(now).map(WindowTimerTask::Timer)
    }

    /// requestIdleCallback's tasks: a due timeout task
    /// (ScriptedIdleTaskController::SchedulerTimeoutTask, TaskType::kIdleTask)
    /// or, when `idle` (no other task is runnable: an idle period), the next
    /// scheduler idle task with the period's deadline: the next timer or
    /// animation frame, at most 50 ms away (the idle period length of
    /// Blink's IdleHelper, kMaximumIdlePeriodMillis).
    pub fn TakeIdleTask(&mut self, idle: bool) -> Option<IdleTaskInvocation> {
        let now = Instant::now();
        if let Some(task) = self.idle.TakeTimedOutTask(now) {
            return Some(task);
        }
        if !idle {
            return None;
        }
        let mut deadline = now + Duration::from_millis(50);
        if let Some((_, due)) = self.timers.Next() {
            deadline = deadline.min(due);
        }
        if let Some(due) = self.animation.FallbackDue() {
            deadline = deadline.min(due);
        }
        self.idle.TakeSchedulerIdleTask(deadline.max(now))
    }
}

/// A Window EventHandler attribute read or written through the realm's
/// fixed global accessor (before the generated bootstrap replaced it with
/// the generated EventHandler attribute): the attribute event listener
/// member the generated accessor calls (`__eventTargetHandlerGet` /
/// `__eventTargetHandlerSet`, idl_runtime.js `idlEventHandler`) and its
/// arguments. Blink's generated V8Window accessors of the
/// GlobalEventHandlers / WindowEventHandlers attributes call
/// EventTarget::GetAttributeEventListener / SetAttributeEventListener with
/// the name minus `on` (bind_gen attribute.py, event handler attributes).
pub fn WindowEventHandlerAccess(call: &HostCall<'_>) -> Option<(&'static str, Vec<HostValue>)> {
    if call.receiver != 0 || call.symbol != HostSymbol::kNone {
        return None;
    }
    if !IsWindowEventHandler(call.member) {
        return None;
    }
    let event_type = HostValue::String(call.member[2..].into());
    match call.operation {
        HostOperation::kGet => Some(("__eventTargetHandlerGet", vec![event_type])),
        HostOperation::kSet => {
            let mut arguments = vec![event_type];
            arguments.extend(call.arguments.first().cloned());
            Some(("__eventTargetHandlerSet", arguments))
        }
        _ => None,
    }
}

/// Whether `member` is an EventHandler attribute of the generated Window
/// interface (window.idl's own, and the GlobalEventHandlers /
/// WindowEventHandlers mixins merged into it): a writable attribute named
/// `on...` (the generator installs every EventHandler attribute as the
/// attribute listener accessor, `idlEventHandler`).
pub fn IsWindowEventHandler(member: &str) -> bool {
    member.len() > 2
        && member.starts_with("on")
        && matches!(
            crate::idl::Window_INTERFACE.Member(member).map(|entry| entry.kind),
            Some(IDLMemberKind::Attribute { readonly: false, .. })
        )
}

/// Performance::now (performance.cc at 6c1d401f, V8Performance::
/// NowOperationCallback): the realm global's native number operation
/// `__performanceNow`, installed by the runtime as Performance.prototype.now
/// with no host dispatch.
pub fn PerformanceNow(timing: &Rc<WindowPerformanceTiming>) -> Rc<dyn Fn() -> f64> {
    let timing = timing.clone();
    Rc::new(move || {
        let _trace = browser_tracing::span("javascript", "Performance.now");
        timing.Now()
    })
}

/// UniversalGlobalScope::structuredClone (universal_global_scope.cc:70-110):
/// the options' transfer list (StructuredSerializeOptions), then
/// SerializedScriptValue::Serialize with those transferables (the
/// transferred ArrayBuffers are detached, ImageBitmaps neutered) and
/// Unpack / Deserialize in the current realm; a serialization failure is
/// the DataCloneError DOMException the serializer throws. Runs outside the
/// realm global host's borrow (a continuation): reading the options runs
/// author getters and constructing that DOMException calls the generated
/// DOMException constructor, host calls of their own.
pub fn StructuredClone(runtime: &mut (dyn JavaScriptHostRuntime + '_), arguments: &[HostValue]) -> HostResult {
    let Some(value) = arguments.first() else {
        return type_error("Failed to execute 'structuredClone' on 'Window': 1 argument required, but only 0 present.");
    };
    let transfer = match TransferList(runtime, arguments.get(1)) {
        Ok(transfer) => transfer,
        Err(failure) => return failure,
    };
    let cloned = runtime
        .SerializeWithTransfer(value, &transfer)
        .and_then(|serialized| runtime.Deserialize(&serialized));
    match cloned {
        Ok(value) => HostResult {
            value,
            ..Default::default()
        },
        // The serializer's DataCloneError is raised on structuredClone's
        // ExceptionState, so it carries the operation's context
        // (exception_state.cc AddExceptionContext).
        Err(javascript::JavaScriptSerializationError::DataCloneError(message)) => {
            let message = if message.starts_with("Failed to ") {
                message
            } else {
                format!("Failed to execute 'structuredClone' on 'Window': {message}")
            };
            DataCloneError(runtime, &message)
        }
        Err(javascript::JavaScriptSerializationError::Exception { value, exception }) => HostResult {
            thrown: Some(value),
            exception: Some(exception),
            ..Default::default()
        },
    }
}

/// StructuredSerializeOptions' `sequence<object> transfer = []`
/// (structured_serialize_options.idl) as the generated dictionary
/// conversion reads it: undefined / null options are `{}`, a missing
/// member is empty, the member converts through its @@iterator. The
/// failure is the conversion's TypeError or the thrown author exception.
pub fn TransferList(
    runtime: &mut (dyn JavaScriptHostRuntime + '_),
    options: Option<&HostValue>,
) -> Result<Vec<HostValue>, HostResult> {
    const CONTEXT: &str = "Failed to execute 'structuredClone' on 'Window'";
    let thrown = |result: &HostResult| result.thrown.is_some() || result.exception.is_some();
    let options = match options {
        None | Some(HostValue::Undefined(_)) | Some(HostValue::Null(_)) => return Ok(Vec::new()),
        Some(options) => options.clone(),
    };
    if !runtime.IsObject(&options) {
        return Err(type_error(&format!(
            "{CONTEXT}: The provided value is not of type 'StructuredSerializeOptions'."
        )));
    }
    let transfer = runtime.GetProperty(&options, "transfer");
    if thrown(&transfer) {
        return Err(transfer);
    }
    let transfer = transfer.value;
    if runtime.IsUndefined(&transfer) {
        return Ok(Vec::new());
    }
    let not_sequence = || {
        type_error(&format!(
            "{CONTEXT}: Failed to read the 'transfer' property from 'StructuredSerializeOptions': The provided value cannot be converted to a sequence."
        ))
    };
    if !runtime.IsObject(&transfer) {
        return Err(not_sequence());
    }
    let key = runtime.WellKnownSymbol(HostSymbol::kIterator);
    let method = runtime.GetPropertyWithKey(&transfer, &key);
    if thrown(&method) {
        return Err(method);
    }
    if !runtime.IsCallable(&method.value) {
        return Err(not_sequence());
    }
    let items = runtime.IterateSequence(&transfer, &method.value);
    if thrown(&items) {
        return Err(items);
    }
    let HostValue::Array(items) = items.value else {
        return Ok(Vec::new());
    };
    for item in &items {
        if !runtime.IsObject(item) {
            return Err(type_error(&format!(
                "{CONTEXT}: Failed to read the 'transfer' property from 'StructuredSerializeOptions': The provided value is not of type 'object'."
            )));
        }
    }
    Ok(items)
}
/// The DataCloneError DOMException a failed structuredClone throws
/// (V8ScriptValueSerializer::ThrowDataCloneError), constructed through the
/// realm's DOMException interface object.
pub fn DataCloneError(runtime: &mut (dyn JavaScriptHostRuntime + '_), message: &str) -> HostResult {
    let global = runtime.GlobalObject();
    let constructor = runtime.GetProperty(&global, "DOMException");
    if constructor.thrown.is_none() && constructor.exception.is_none() {
        let created = runtime.Construct(
            &constructor.value,
            &[
                HostValue::String(message.into()),
                HostValue::String("DataCloneError".into()),
            ],
            &constructor.value,
        );
        if created.thrown.is_none() && created.exception.is_none() {
            return HostResult {
                thrown: Some(created.value),
                ..Default::default()
            };
        }
        return created;
    }
    type_error(message)
}

/// universal_global_scope.idl regular operations the realm global answers
/// with the same function for every read (the bound Window members are
/// installed by the generated bootstrap).
pub fn IsGlobalOperation(name: &str) -> bool {
    matches!(name, "reportError" | "structuredClone" | WEB_CRYPTO_NATIVE | WEB_AUDIO_NATIVE | MEDIA_NATIVE)
}

/// window.idl `[Replaceable] readonly attribute Navigator navigator`,
/// `Screen screen`, GlobalCrypto `crypto` and window_performance.idl
/// `Performance performance`: each getter returns the LocalDOMWindow's one
/// member object (navigator_, screen_, DOMWindowPerformance::performance_).
pub fn IsGlobalSameObjectAttribute(name: &str) -> bool {
    matches!(name, "performance" | "navigator" | "screen" | "crypto")
}

/// Whether a realm-global call's result stays in the global namespace: the
/// Window's own fixed globals and the generated members of the Window and
/// its platform objects (navigator.plugins answers the Window's own
/// object).
pub fn AnswersInGlobalNamespace(call: &HostCall<'_>) -> bool {
    call.receiver != 0
        || WINDOW_GLOBAL_NAMES.contains(&call.member)
        || crate::chrome_object::IsChromeObjectMethod(call.member)
        || window_calls::WindowObjectReceiver(call).is_some()
        // getComputedStyle returns a CSSComputedStyleDeclaration for
        // the element, allocated in the Document bindings, not a Window
        // singleton (local_dom_window.cc:1926-1934).
        || window_calls::WindowGlobalCall(call)
            .is_some_and(|(_, member, _)| member != "getComputedStyle")
}
