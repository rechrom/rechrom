//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver check (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each Window-owned object's
//! native implementation.
//!
//! The receivers are the Window's one Location, Navigator, Screen and
//! plugin / MIME type arrays (`window_objects`), ordinary platform objects
//! of the realm global host whose prototypes are the generated interface
//! objects. The facade's Window bindings recognise a generated member call
//! on one of them (`__domAttributeGetter`, a setter or operation member
//! function's typed call, the `__domHasInterface` brand check) and call
//! `Dispatch` with the Window state the members read
//! ([`WindowObjects`]).

use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use javascript::javascript_runtime::JavaScriptFunction;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::doors::LocationNavigation;
use crate::history::{HistoryBinding, HistoryScriptValues};
use crate::location::{Location, LocationBinding};
use interaction::navigation::History;
use interaction::script::ScriptInvocation;
use crate::navigator::{EmptyPluginArray, NavigatorBinding, ScreenBinding};
use crate::window_objects::{
    BAR_PROPS, CLIPBOARD, CRYPTO, EXTERNAL, LOCATION, LOCATIONBAR, MENUBAR, MIME_TYPES, NAVIGATOR,
    NAVIGATOR_UA_DATA, PERFORMANCE_NAVIGATION, PERFORMANCE_TIMING, PERSONALBAR, PLUGINS, SCREEN,
    SCROLLBARS, STATUSBAR, TOOLBAR,
};

pub use crate::idl::{BOOTSTRAP_SOURCE, IMAGE_BITMAP_FACTORY_BOOTSTRAP_SOURCE, INTERFACES};

/// The Window-owned objects that are receivers of generated interfaces.
pub const GENERATED_RECEIVERS: [HostObjectId; 17] = [
    LOCATIONBAR,
    MENUBAR,
    PERSONALBAR,
    SCROLLBARS,
    STATUSBAR,
    TOOLBAR,
    EXTERNAL,
    LOCATION,
    NAVIGATOR,
    NAVIGATOR_UA_DATA,
    CLIPBOARD,
    SCREEN,
    PLUGINS,
    MIME_TYPES,
    CRYPTO,
    PERFORMANCE_TIMING,
    PERFORMANCE_NAVIGATION,
];

/// The interface of Window-owned object `receiver` (its prototype's).
pub fn InterfaceOf(receiver: HostObjectId) -> Option<&'static str> {
    Some(match receiver {
        LOCATION => "Location",
        NAVIGATOR => "Navigator",
        NAVIGATOR_UA_DATA => "NavigatorUAData",
        CLIPBOARD => "Clipboard",
        SCREEN => "Screen",
        PLUGINS => "PluginArray",
        MIME_TYPES => "MimeTypeArray",
        CRYPTO => "Crypto",
        PERFORMANCE_TIMING => "PerformanceTiming",
        PERFORMANCE_NAVIGATION => "PerformanceNavigation",
        id if BAR_PROPS.contains(&id) => "BarProp",
        EXTERNAL => "External",
        _ => return None,
    })
}

/// Whether Window-owned object `receiver` implements `interface` (Screen
/// also implements its parent EventTarget, which the events area answers
/// for listener records; the Window's Screen has none).
pub fn Implements(interface: &str, receiver: HostObjectId) -> bool {
    InterfaceOf(receiver) == Some(interface)
}

/// The Window state the generated members read.
pub struct WindowObjects<'a> {
    pub crypto: Option<&'a dyn webapi_bindings::webcrypto::CryptoProvider>,
    pub location: &'a Location,
    pub user_agent: &'a str,
    pub navigator_platform: &'a str,
    pub screen: display_values::ScreenInfo,
    /// The Window's time origin in milliseconds since the epoch
    /// (Performance's), which PerformanceTiming's attributes read.
    pub time_origin: f64,
    /// PerformanceNavigation's type and redirectCount (the Window's
    /// committed navigation: `WindowPerformanceTiming`).
    pub navigation_type: u16,
    pub redirect_count: u16,
    /// The Window's current Document (NavigatorCookies::cookieEnabled asks
    /// its CookieJar).
    pub document: Option<&'a dyn crate::doors::WindowDocument>,
    /// The frame's Settings::GetMaxTouchPoints (NavigatorEvents::
    /// maxTouchPoints).
    pub max_touch_points: i32,
    /// The embedder's User-Agent Client Hints metadata
    /// (NavigatorUA::userAgentData).
    pub user_agent_metadata: &'a weborigin::user_agent_metadata::UserAgentMetadata,
}

/// One generated member's answer: its result, and the navigation
/// Location::SetLocation requested (for the `LocationNavigator` door).
pub struct WindowOperation {
    pub result: HostResult,
    pub navigation: Option<LocationNavigation>,
}

/// Dispatch `member` of Window-owned object `receiver`. `None` when its
/// interface binds no such member for `operation`.
pub fn Dispatch(
    objects: &WindowObjects<'_>,
    receiver: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<WindowOperation> {
    use crate::idl;
    let done = |result: Option<HostResult>| {
        result.map(|result| WindowOperation {
            result,
            navigation: None,
        })
    };
    match receiver {
        LOCATION => {
            let mut binding = LocationBinding {
                location: objects.location,
                navigation: None,
            };
            let result = idl::DispatchLocation(&mut binding, operation, member, arguments)?;
            Some(WindowOperation {
                result,
                navigation: binding.navigation,
            })
        }
        NAVIGATOR => done(idl::DispatchNavigator(
            &mut NavigatorBinding {
                user_agent: objects.user_agent,
                navigator_platform: objects.navigator_platform,
                document: objects.document,
                max_touch_points: objects.max_touch_points,
            },
            operation,
            member,
            arguments,
        )),
        // A NavigatorUAData member outside a script invocation (no runtime:
        // getHighEntropyValues throws; `window_global` prepares it with one).
        NAVIGATOR_UA_DATA => done(crate::navigator_ua::DispatchNavigatorUAData(
            &mut crate::navigator_ua::NavigatorUAData {
                metadata: objects.user_agent_metadata,
                runtime: None,
                tasks: None,
            },
            operation,
            member,
            arguments,
        )),
        SCREEN => done(idl::DispatchScreen(
            &mut ScreenBinding {
                screen: objects.screen,
            },
            operation,
            member,
            arguments,
        )),
        PLUGINS => done(idl::DispatchPluginArray(
            &mut EmptyPluginArray,
            operation,
            member,
            arguments,
        )),
        MIME_TYPES => done(idl::DispatchMimeTypeArray(
            &mut EmptyPluginArray,
            operation,
            member,
            arguments,
        )),
        // The Window's Crypto holds no state of its own (crypto.cc); a
        // getRandomValues call runs in the facade's script invocation
        // (`crypto::Crypto` with the runtime).
        CRYPTO => done(crate::crypto::DispatchCrypto(
            &mut crate::crypto::Crypto { provider: objects.crypto, runtime: None },
            operation,
            member,
            arguments,
        )),
        PERFORMANCE_TIMING => done(idl::DispatchPerformanceTiming(
            &mut PerformanceTimingBinding {
                time_origin: objects.time_origin,
            },
            operation,
            member,
            arguments,
        )),
        PERFORMANCE_NAVIGATION => done(idl::DispatchPerformanceNavigation(
            &mut PerformanceNavigationBinding {
                navigation_type: objects.navigation_type,
                redirect_count: objects.redirect_count,
            },
            operation,
            member,
            arguments,
        )),
        // LocalDOMWindow's BarProps and External (bar_prop).
        id if BAR_PROPS.contains(&id) => done(idl::DispatchBarProp(
            &mut crate::bar_prop::BarPropBinding { is_popup: false },
            operation,
            member,
            arguments,
        )),
        EXTERNAL => done(idl::DispatchExternal(
            &mut crate::bar_prop::ExternalBinding,
            operation,
            member,
            arguments,
        )),
        _ => None,
    }
}

/// Performance.navigation (performance_navigation.idl; Blink
/// core/timing/performance_navigation.cc at 6c1d401f), the legacy
/// Navigation Timing 1 interface over the Window's committed navigation.
struct PerformanceNavigationBinding {
    navigation_type: u16,
    redirect_count: u16,
}

impl crate::idl::PerformanceNavigationImpl for PerformanceNavigationBinding {
    /// PerformanceNavigation::type (performance_navigation.cc:45-59).
    fn r#type(&self) -> IDLResult<u16> {
        Ok(self.navigation_type)
    }
    /// PerformanceNavigation::redirectCount (performance_navigation.cc:
    /// 61-71).
    fn redirectCount(&self) -> IDLResult<u16> {
        Ok(self.redirect_count)
    }
    /// PerformanceNavigation::toJSONForBinding (performance_navigation.cc:
    /// 73-79).
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        Ok(HostValue::Record(vec![
            ("type".into(), HostValue::Number(self.navigation_type as f64)),
            ("redirectCount".into(), HostValue::Number(self.redirect_count as f64)),
        ]))
    }
}

/// Performance.timing (performance_timing.idl; Blink
/// core/timing/performance_timing.cc at 6c1d401f): the Window records no
/// navigation timing, so every timestamp reads the time origin
/// (navigationStart, performance_timing.cc:45-51), as the Performance
/// timeline's named-attribute reads do (`window_members`
/// WindowTimingAttributes).
struct PerformanceTimingBinding {
    time_origin: f64,
}

impl PerformanceTimingBinding {
    fn Time(&self) -> webapi_bindings::idl::IDLResult<u64> {
        Ok(self.time_origin.max(0.0) as u64)
    }
}

macro_rules! performance_timing_attributes {
    ($($name:ident),*) => {
        impl crate::idl::PerformanceTimingImpl for PerformanceTimingBinding {
            $(fn $name(&self) -> webapi_bindings::idl::IDLResult<u64> { self.Time() })*
            /// PerformanceTiming::toJSONForBinding (performance_timing.cc:
            /// 330-338): every attribute.
            fn toJSONForBinding(&mut self) -> webapi_bindings::idl::IDLResult<HostValue> {
                Ok(HostValue::Record(vec![
                    $((stringify!($name).into(), HostValue::Number(self.Time()? as f64))),*
                ]))
            }
        }
    };
}
performance_timing_attributes!(
    navigationStart, unloadEventStart, unloadEventEnd, redirectStart, redirectEnd, fetchStart,
    domainLookupStart, domainLookupEnd, connectStart, connectEnd, secureConnectionStart,
    requestStart, responseStart, responseEnd, domLoading, domInteractive,
    domContentLoadedEventStart, domContentLoadedEventEnd, domComplete, loadEventStart,
    loadEventEnd
);

/// The realm global's generated Window members (window.idl is [Global]:
/// window_or_worker_global_scope_timers.idl, universal_global_scope.idl's
/// queueMicrotask, requestAnimationFrame and the viewport attributes of
/// local_dom_window.cc), over the Window's own state. The facade builds one
/// per call and lends the viewport scroll read door and, when a script is
/// running, the runtime whose microtask queue queueMicrotask posts to.
pub struct WindowGlobalBinding<'a, 'r> {
    pub document: Option<&'a dyn crate::doors::WindowDocument>,
    pub viewport: &'a crate::viewport::WindowViewport,
    pub timers: &'a mut crate::timers::WindowTimers,
    pub animation: &'a mut crate::scripted_animation::ScriptedAnimationController,
    /// One id space for timers and animation frame callbacks.
    pub next_id: &'a mut u64,
    /// LocalDOMWindow::scrollX / scrollY (`true`: the x axis), read after
    /// the Page updated style and layout.
    pub scroll_offset: &'a mut (dyn FnMut(bool) -> f64 + 'a),
    /// LocalDOMWindow::scrollTo / scrollBy's layout viewport write (the
    /// Page's viewport scroll doors, `doors::ViewportScrollState`):
    /// (relative, left, top, behavior). `Err` carries the message of a
    /// branch this translation does not perform (NotSupportedError).
    pub scroll_viewport:
        &'a mut (dyn FnMut(bool, Option<f64>, Option<f64>, &str) -> Result<(), String> + 'a),
    /// ScrollPromiseResolver::ResolvePromiseIfIdle (scroll_promise_resolver
    /// .cc:62-87): post the resolution of `resolve` with a ScrollResult
    /// {interrupted: false} on the Window's DOM manipulation task source.
    pub post_scroll_resolution: &'a mut (dyn FnMut(JavaScriptFunction) + 'a),
    pub runtime: Option<&'a mut (dyn javascript::javascript_runtime::JavaScriptHostRuntime + 'r)>,
    /// The Window's ScriptedIdleTaskController (requestIdleCallback /
    /// cancelIdleCallback). `None` until the facade owns one: the members
    /// then decline (window_webidl.js still answers them).
    pub idle: Option<&'a mut crate::scripted_idle_task_controller::ScriptedIdleTaskController>,
}

impl WindowGlobalBinding<'_, '_> {
    fn NextId(&mut self) -> u64 {
        let id = *self.next_id;
        *self.next_id += 1;
        id
    }
    /// DOMTimer::Install (dom_timer.cc): `handler` is the function or the
    /// source string the generated overload selected.
    fn InstallTimer(
        &mut self,
        handler: HostValue,
        timeout: i32,
        arguments: Vec<HostValue>,
        repeating: bool,
    ) -> i32 {
        let id = self.NextId();
        self.timers.Install(
            id,
            handler,
            arguments,
            Some(&HostValue::Number(timeout as f64)),
            repeating,
        );
        id as i32
    }
    fn ClearTimer(&mut self, handle: i32) {
        if handle > 0 {
            self.timers.Remove(handle as u64);
        }
    }
    /// LocalDOMWindow::scrollTo / scrollBy (local_dom_window.cc:1951-2084):
    /// a ScrollPromiseResolver's promise, the layout viewport's
    /// programmatic scroll (absolute, or relative for scrollBy; an absent
    /// left / top keeps the current offset, scrollBy adds 0) and the
    /// resolver's settlement once no scroll is active (the instant write
    /// completes synchronously).
    fn ScrollViewport(
        &mut self,
        relative: bool,
        left: Option<f64>,
        top: Option<f64>,
        behavior: crate::idl::ScrollBehavior,
    ) -> IDLResult<HostValue> {
        use crate::idl::ScrollBehavior;
        let Some(runtime) = self.runtime.as_mut() else {
            return Err(IDLException::TypeError(
                "The script context is unavailable.".into(),
            ));
        };
        let capability = runtime.NewPromiseCapability().map_err(|exception| {
            IDLException::Script(webapi_bindings::idl::ScriptException {
                thrown: None,
                exception: Some(exception),
            })
        })?;
        let behavior = match behavior {
            ScrollBehavior::Auto => "auto",
            ScrollBehavior::Instant => "instant",
            ScrollBehavior::Smooth => "smooth",
        };
        (self.scroll_viewport)(relative, left, top, behavior).map_err(|message| {
            IDLException::DOMException {
                name: "NotSupportedError".into(),
                message,
            }
        })?;
        (self.post_scroll_resolution)(capability.resolve);
        Ok(capability.promise)
    }
}

impl crate::idl::WindowImpl for WindowGlobalBinding<'_, '_> {
    // UniversalGlobalScope::isSecureContextForBindings (universal_global_scope.cc:121-124)
    // reads the execution context of the getter's ScriptState. The Window's
    // document handle follows replacement of the initial empty document.
    fn isSecureContextForBindings(&self) -> IDLResult<bool> {
        Ok(self.document.is_some_and(|document| document.IsSecureContext()))
    }

    // LocalDOMWindow::origin (local_dom_window.cc:1913-1915).
    fn origin(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.document.map_or_else(
            || "null".into(),
            |document| document.Origin(),
        )))
    }

    fn innerWidth(&self) -> IDLResult<i32> {
        Ok(self.document.and_then(|doc| doc.ViewportSize())
            .map_or(self.viewport.width as i32, |size| size.0))
    }
    fn innerHeight(&self) -> IDLResult<i32> {
        Ok(self.document.and_then(|doc| doc.ViewportSize())
            .map_or(self.viewport.height as i32, |size| size.1))
    }
    // Page scale does not resize the outer window.
    fn outerWidth(&self) -> IDLResult<i32> {
        Ok(self.viewport.width as i32)
    }
    fn outerHeight(&self) -> IDLResult<i32> {
        Ok(self.viewport.height as i32)
    }
    fn devicePixelRatio(&self) -> IDLResult<f64> {
        Ok(self.viewport.scale)
    }
    // LocalDOMWindow::locationbar ... toolbar (local_dom_window.cc): the
    // Window's BarProp of each, created once ([Replaceable]; `bar_prop`).
    fn locationbar(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: LOCATIONBAR })
    }
    fn menubar(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: MENUBAR })
    }
    fn personalbar(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: PERSONALBAR })
    }
    fn scrollbars(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: SCROLLBARS })
    }
    fn statusbar(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: STATUSBAR })
    }
    fn toolbar(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: TOOLBAR })
    }
    // LocalDOMWindow::external ([SameObject]): the Window's External.
    fn external(&self) -> IDLResult<javascript::javascript_runtime::HostObjectRef> {
        Ok(javascript::javascript_runtime::HostObjectRef { id: EXTERNAL })
    }
    // The scroll offsets read through the scroll door (`DispatchWindow`),
    // which the `&self` getters cannot call.
    fn scrollX(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn scrollY(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn pageXOffset(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn pageYOffset(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    /// LocalDOMWindow::scrollTo(ScrollToOptions) (scroll() is
    /// [ImplementedAs=scrollTo]; local_dom_window.cc:2018-2084).
    fn scrollTo(&mut self, options: crate::idl::ScrollToOptions) -> IDLResult<HostValue> {
        self.ScrollViewport(false, options.left, options.top, options.behavior)
    }
    /// LocalDOMWindow::scrollTo(x, y) (local_dom_window.cc:2009-2016).
    fn scrollTo_1(&mut self, x: f64, y: f64) -> IDLResult<HostValue> {
        self.ScrollViewport(false, Some(x), Some(y), crate::idl::ScrollBehavior::Auto)
    }
    /// LocalDOMWindow::scrollBy(ScrollToOptions) (local_dom_window.cc:
    /// 1951-2007): an absent left / top adds 0.
    fn scrollBy(&mut self, options: crate::idl::ScrollToOptions) -> IDLResult<HostValue> {
        self.ScrollViewport(
            true,
            Some(options.left.unwrap_or(0.0)),
            Some(options.top.unwrap_or(0.0)),
            options.behavior,
        )
    }
    /// LocalDOMWindow::scrollBy(x, y) (local_dom_window.cc:1942-1949).
    fn scrollBy_1(&mut self, x: f64, y: f64) -> IDLResult<HostValue> {
        self.ScrollViewport(true, Some(x), Some(y), crate::idl::ScrollBehavior::Auto)
    }
    /// LocalDOMWindow::requestAnimationFrame ->
    /// ScriptedAnimationController::RegisterFrameCallback.
    fn requestAnimationFrame(&mut self, callback: JavaScriptFunction) -> IDLResult<i32> {
        let _trace = browser_tracing::span("javascript", "Window.RequestAnimationFrame");
        let id = self.NextId();
        self.animation.RegisterFrameCallback(id, callback);
        Ok(id as i32)
    }
    fn cancelAnimationFrame(&mut self, handle: i32) -> IDLResult<()> {
        if handle > 0 {
            self.animation.CancelFrameCallback(handle as u64);
        }
        Ok(())
    }
    fn setTimeout(
        &mut self,
        handler: JavaScriptFunction,
        timeout: i32,
        arguments: Vec<HostValue>,
    ) -> IDLResult<i32> {
        Ok(self.InstallTimer(HostValue::JavaScriptFunction(handler), timeout, arguments, false))
    }
    fn setTimeout_1(
        &mut self,
        handler: HostValue,
        timeout: i32,
        arguments: Vec<HostValue>,
    ) -> IDLResult<i32> {
        Ok(self.InstallTimer(handler, timeout, arguments, false))
    }
    fn clearTimeout(&mut self, handle: i32) -> IDLResult<()> {
        self.ClearTimer(handle);
        Ok(())
    }
    fn setInterval(
        &mut self,
        handler: JavaScriptFunction,
        timeout: i32,
        arguments: Vec<HostValue>,
    ) -> IDLResult<i32> {
        Ok(self.InstallTimer(HostValue::JavaScriptFunction(handler), timeout, arguments, true))
    }
    fn setInterval_1(
        &mut self,
        handler: HostValue,
        timeout: i32,
        arguments: Vec<HostValue>,
    ) -> IDLResult<i32> {
        Ok(self.InstallTimer(handler, timeout, arguments, true))
    }
    fn clearInterval(&mut self, handle: i32) -> IDLResult<()> {
        self.ClearTimer(handle);
        Ok(())
    }
    /// UniversalGlobalScope::btoa (universal_global_scope.cc:23-38).
    fn btoa(&mut self, value: DOMString) -> IDLResult<DOMString> {
        crate::base64::Btoa(&value)
    }
    /// UniversalGlobalScope::atob (universal_global_scope.cc:40-62).
    fn atob(&mut self, value: DOMString) -> IDLResult<DOMString> {
        crate::base64::Atob(&value)
    }
    /// WindowIdleTasks::requestIdleCallback ->
    /// ScriptedIdleTaskController::RegisterCallback
    /// (scripted_idle_task_controller.cc:150-171).
    fn requestIdleCallback(
        &mut self,
        callback: JavaScriptFunction,
        options: crate::idl::IdleRequestOptions,
    ) -> IDLResult<i32> {
        let Some(idle) = self.idle.as_mut() else {
            return Err(IDLException::NotImplemented);
        };
        Ok(idle.RegisterCallback(callback, options.timeout, std::time::Instant::now()))
    }
    /// WindowIdleTasks::cancelIdleCallback ->
    /// ScriptedIdleTaskController::CancelCallback (:225-241).
    fn cancelIdleCallback(&mut self, handle: i32) -> IDLResult<()> {
        let Some(idle) = self.idle.as_mut() else {
            return Err(IDLException::NotImplemented);
        };
        idle.CancelCallback(handle);
        Ok(())
    }
    /// UniversalGlobalScope::queueMicrotask (Microtask::EnqueueMicrotask
    /// on the current script state).
    fn queueMicrotask(&mut self, callback: JavaScriptFunction) -> IDLResult<()> {
        let Some(runtime) = self.runtime.as_mut() else {
            return Err(IDLException::TypeError(
                "Failed to execute 'queueMicrotask' on 'Window': the script context is unavailable."
                    .into(),
            ));
        };
        let result = runtime.EnqueueMicrotask(&callback);
        if result.exception.is_some() || result.thrown.is_some() {
            return Err(IDLException::Script(webapi_bindings::idl::ScriptException {
                thrown: result.thrown,
                exception: result.exception,
            }));
        }
        Ok(())
    }
}

/// Dispatch one generated member of the realm global's Window interface.
/// `None` when Window binds no such member natively for `operation`.
pub fn DispatchWindow(
    binding: &mut WindowGlobalBinding<'_, '_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    if operation == IDLOperation::Get {
        let axis_x = match member {
            "scrollX" | "pageXOffset" => Some(true),
            "scrollY" | "pageYOffset" => Some(false),
            _ => None,
        };
        if let Some(axis_x) = axis_x {
            return Some(HostResult {
                value: HostValue::Number((binding.scroll_offset)(axis_x)),
                ..Default::default()
            });
        }
    }
    crate::idl::DispatchWindow(binding, operation, member, arguments)
}

/// Whether the realm global's Window interface declares `member` (a
/// generated call with the global as receiver).
pub fn IsWindowGlobalMember(member: &str) -> bool {
    crate::idl::Window_INTERFACE.Member(member).is_some()
}

/// The host members of the generated Window (build.rs `host`) whose
/// objects live in the Window's native wrapper store or the Document's
/// bindings and are created or run with the script invocation: fetch()
/// (GlobalFetch), matchMedia (MediaQueryMatcher), localStorage /
/// sessionStorage (DOMWindowStorage), getComputedStyle, history,
/// navigation, customElements, trustedTypes and postMessage (DOMWindow::
/// postMessage: serialization runs author getters, the MessageEvent is
/// scheduled on the Window's posted-message task source), and closed /
/// length / opener (DOMWindow::closed / length / openerForBindings: the
/// Window's frame in the Page's Frame tree, read through the Document
/// bindings' frame door; the opener is another realm's Window value).
/// getSelection, the other host member, is answered by the realm global
/// itself (`window_global::WindowGlobalScope::Invoke`).
pub fn IsWindowStoreMember(member: &str) -> bool {
    matches!(
        member,
        "fetch"
            | "matchMedia"
            | "localStorage"
            | "sessionStorage"
            | "getComputedStyle"
            | "history"
            | "navigation"
            | "customElements"
            | "trustedTypes"
            | "postMessage"
            | "stop"
            | "closed"
            | "length"
            | "opener"
            | "name"
            // ImageBitmapFactories::createImageBitmap: the canvas area's
            // factory in the store (its promise is settled with the
            // script invocation's runtime).
            | "createImageBitmap"
    )
}

/// Dispatch `member` of the Window's History (history.idl). History is not
/// a Window-owned object id: its receiver is the History wrapper of the
/// Window's native wrapper store, which the facade resolves to the native
/// owner, and its members run in the facade's current script invocation
/// ([CallWith=ScriptState]: state deserialization, pushState
/// serialization, the navigate event). The facade traces the History after
/// the call (its per-world state cache retains script values). `None` when
/// History binds no such member for `operation`.
pub fn DispatchHistory(
    history: &History,
    invocation: &dyn ScriptInvocation,
    values: &dyn HistoryScriptValues,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = HistoryBinding {
        history,
        invocation,
        values,
    };
    crate::idl::DispatchHistory(&mut binding, operation, member, arguments)
}
