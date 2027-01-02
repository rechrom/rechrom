//! IntersectionObserver / IntersectionObserverEntry and ResizeObserver /
//! ResizeObserverEntry / ResizeObserverSize behind their generated traits
//! (idl/intersection_observer*.idl, resize_observer*.idl; Chromium
//! core/intersection_observer and core/resize_observer at 6c1d401f), over
//! the native value roots `intersection_observer` and `resize_observer`.
//!
//! The observers, entries and sizes are wrappers of the Window's store
//! (their Element arguments are node wrappers, whose ids are node ids),
//! which the facade lends as [`ObserverHost`] with this area's per-Window
//! state, [`WindowObservers`]: the Page's observer targets door
//! (`doors::ObserverTargets`: the canonical layout-backed target of an
//! Element and the Document's IntersectionObserverController environment),
//! the Window's ResizeObserverController (ResizeObserverController::From
//! the window supplement, created by the first ResizeObserver) and the
//! runtime of the rendering step that is delivering.
//!
//! Delivery follows Blink:
//! - IntersectionObserver (V8IntersectionObserverDelegate::
//!   GetDeliveryBehavior is kPostTaskToDeliver, bindings/core/v8/
//!   v8_intersection_observer_delegate.h:33-35): the Document's controller
//!   computes after the lifecycle (LocalFrameView::RunPostLifecycleSteps,
//!   the Page's `UpdateIntersections`) and posts
//!   IntersectionObserverController::DeliverNotifications
//!   (intersection_observer_controller.cc:93-127), which invokes each
//!   observer's callback with (entries, observer).
//! - ResizeObserver: LocalFrameView::NotifyResizeObservers
//!   (local_frame_view.cc:2242-2280) in the rendering steps
//!   ([`NotifyResizeObservers`], called by the Page with its runtime), with
//!   the depth limit and the loop-limit error.
//!
//! A callback runs with the runtime of the delivering step when the Page
//! lent one ([`WindowObservers::WithRuntime`]); otherwise (a child frame's
//! intersection task) it runs in a task of the Window's host task queue.

use crate::doors::ObserverTargets;
use crate::geometry::DOMRectNative;
use crate::idl::{
    self, IntersectionObserverEntryImpl, IntersectionObserverImpl, ResizeObserverEntryImpl,
    ResizeObserverImpl, ResizeObserverSizeImpl,
};
use foundation::{Length};
use gfx::RectF;
use intersection_observer::{
    DeliveryBehavior, IntersectionObserver as NativeIntersectionObserver,
    IntersectionObserverDelegate, IntersectionObserverEntry as NativeIntersectionEntry,
    IntersectionObserverParams, IntersectionObserverTarget, MarginTarget, ObserverOptionsError,
};
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
    WeakJavaScriptHostObjectNamespace,
};
use resize_observer::{
    ResizeObserver as NativeResizeObserver, ResizeObserverBoxOptions as NativeBox,
    ResizeObserverController, ResizeObserverDelegate, ResizeObserverEntry as NativeResizeEntry,
    ResizeObserverTarget,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::HashMap,
    ptr::NonNull,
    rc::{Rc, Weak},
    time::Duration,
};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// V8Element::ToWrappable for an element in another same-origin Document.
/// A node id is meaningful only with the store that owns it.
pub struct ForeignObserverElement {
    pub owner: Rc<dyn ObserverHost>,
    pub namespace: WeakJavaScriptHostObjectNamespace,
    pub wrapper: HostObjectRef,
}

/// The Window's wrapper store as the observer bindings borrow it.
pub trait ObserverHost {
    /// This area's state of the Window.
    fn ObserverState(&self) -> &WindowObservers;
    fn ForeignElement(&self, value: &HostValue) -> Option<ForeignObserverElement>;
    /// The wrapper of `object` as an `interface` object (one per native
    /// identity).
    fn Wrap(&self, interface: &'static str, object: Rc<dyn Any>) -> u64;
    /// The native object of wrapper `id`.
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>>;
    /// The DOMRectReadOnly wrapper of `rect` (one per native).
    fn WrapRect(&self, rect: Rc<DOMRectNative>) -> u64;
    /// Root (or release) observer wrapper `observer` while it observes: the
    /// observed Elements' observation data trace their observer
    /// (ElementIntersectionObserverData / ResizeObserverData).
    fn SetObserving(&self, observer: u64, observing: bool);
    /// `value` (holding wrapper references) in the Window's namespace.
    fn ScriptValue(&self, value: HostValue) -> HostValue;
    /// One task with the realm runtime on the Window's host task queue.
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool;
    /// ExecutionContext::IsContextDestroyed.
    fn IsContextDestroyed(&self) -> bool;
    /// The Window's Document owner (LocalDOMWindow::document()).
    fn Document(&self) -> Option<Rc<RefCell<dom::DOM>>>;
}

/// V8Node::ToWrappable: the native node of wrapper `wrapper`, a
/// `dom::Node` of the Window's Document arena (a node wrapper's identity is
/// its node's id there).
fn NativeNode(host: &dyn ObserverHost, wrapper: u64) -> Option<dom::Node> {
    let document = host.Document()?;
    let owner = document.borrow();
    let document = owner.GetDocument();
    document.FindNodeById(wrapper).map(|index| document.NodeHandle(index))
}

/// V8Element::ToWrappable: the native Element of wrapper `wrapper`.
fn NativeElement(host: &dyn ObserverHost, wrapper: u64) -> Option<dom::Element> {
    let document = host.Document()?;
    let owner = document.borrow();
    let document = owner.GetDocument();
    document.FindNodeById(wrapper).and_then(|index| document.ElementHandle(index))
}

/// This area's per-Window observer state in the Window's store.
#[derive(Default)]
pub struct WindowObservers {
    targets: RefCell<Option<Rc<dyn ObserverTargets>>>,
    /// ResizeObserverController::From(window): created by the first
    /// ResizeObserver (ResizeObserver::Create, resize_observer.cc:24-34).
    resize: RefCell<Option<Rc<ResizeObserverController>>>,
    /// The runtime lent by the rendering step that is delivering
    /// ([`Self::WithRuntime`]); taken while a callback uses it.
    runtime: Cell<Option<NonNull<dyn JavaScriptHostRuntime>>>,
}

impl WindowObservers {
    /// Bind the Page's observer targets door.
    pub fn BindTargets(&self, targets: Option<Rc<dyn ObserverTargets>>) {
        *self.targets.borrow_mut() = targets;
    }
    fn Targets(&self) -> IDLResult<Rc<dyn ObserverTargets>> {
        self.targets.borrow().clone().ok_or(IDLException::NotImplemented)
    }
    /// ResizeObserverController::FromIfExists.
    pub fn ResizeControllerIfExists(&self) -> Option<Rc<ResizeObserverController>> {
        self.resize.borrow().clone()
    }
    fn EnsureResizeController(&self) -> Rc<ResizeObserverController> {
        self.resize
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(ResizeObserverController::default()))
            .clone()
    }
    /// Run `deliver` (a rendering step's observer delivery) with `runtime`
    /// lent to the callbacks it invokes.
    pub fn WithRuntime<R>(&self, runtime: &mut dyn JavaScriptHostRuntime, deliver: impl FnOnce() -> R) -> R {
        struct Restore<'a> {
            slot: &'a Cell<Option<NonNull<dyn JavaScriptHostRuntime>>>,
            previous: Option<NonNull<dyn JavaScriptHostRuntime>>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.slot.set(self.previous);
            }
        }
        let lent: NonNull<dyn JavaScriptHostRuntime + '_> = NonNull::from(runtime);
        // SAFETY: the pointer is only dereferenced by `TryRun` while this
        // call's `deliver` runs (the guard below restores the slot before
        // `runtime`'s borrow ends), and `TryRun` takes it out of the slot
        // while using it, so no two `&mut` exist at once.
        let lent: NonNull<dyn JavaScriptHostRuntime> = unsafe { std::mem::transmute(lent) };
        let _restore = Restore {
            slot: &self.runtime,
            previous: self.runtime.replace(Some(lent)),
        };
        deliver()
    }
    /// Run `callback` with the lent runtime; it is handed back when no
    /// runtime is lent (or the lent one is in use).
    fn TryRun<F: FnOnce(&mut dyn JavaScriptHostRuntime)>(&self, callback: F) -> Option<F> {
        let Some(mut lent) = self.runtime.take() else {
            return Some(callback);
        };
        struct Return<'a> {
            slot: &'a Cell<Option<NonNull<dyn JavaScriptHostRuntime>>>,
            lent: NonNull<dyn JavaScriptHostRuntime>,
        }
        impl Drop for Return<'_> {
            fn drop(&mut self) {
                self.slot.set(Some(self.lent));
            }
        }
        let _return = Return {
            slot: &self.runtime,
            lent,
        };
        // SAFETY: see `WithRuntime`; the slot is empty while it is used.
        callback(unsafe { lent.as_mut() });
        None
    }
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

fn NativeOf<T: Any>(host: &dyn ObserverHost, id: u64) -> IDLResult<Rc<T>> {
    host.Native(id)
        .ok_or_else(Illegal)?
        .downcast::<T>()
        .map_err(|_| Illegal())
}

/// V8IntersectionObserverCallback / V8ResizeObserverCallback::
/// InvokeAndReportException: `callback` with (entries, observer) and `this`
/// the observer, an exception reported; with the lent runtime, else in a
/// task of the Window.
fn InvokeObserverCallback(
    host: &Rc<dyn ObserverHost>,
    callback: JavaScriptFunction,
    observer: u64,
    entries: Vec<u64>,
) {
    let owner = Rc::downgrade(host);
    let invoke = move |runtime: &mut dyn JavaScriptHostRuntime| {
        let Some(host) = owner.upgrade() else {
            return;
        };
        if host.IsContextDestroyed() {
            return;
        }
        let this = host.ScriptValue(HostValue::Object(HostObjectRef { id: observer }));
        let entries = host.ScriptValue(HostValue::Array(
            entries
                .into_iter()
                .map(|id| HostValue::Object(HostObjectRef { id }))
                .collect(),
        ));
        let result = runtime.CallValue(&HostValue::JavaScriptFunction(callback), &this, &[entries, this.clone()]);
        if let Some(thrown) = result.thrown {
            runtime.ReportException(&thrown);
        } else if let Some(exception) = result.exception {
            let error = runtime.NewError(exception.kind, &exception.message);
            runtime.ReportException(&error);
        }
    };
    if let Some(invoke) = host.ObserverState().TryRun(invoke) {
        host.PostTask(Box::new(invoke));
    }
}

// ------------------------------------------------------------ Intersection

/// ParseMargin (intersection_observer.cc:79-111): space-separated CSS
/// percentage or px dimension tokens, at most four. The tokens are split on
/// CSS whitespace (CSSParserTokenStream::ConsumeWhitespace); a token that is
/// not exactly a number followed by `%` or `px` (ASCII case-insensitive) is
/// the "must be specified in pixels or percent" SyntaxError.
pub fn ParseMargin(margin: &str, name: &str) -> IDLResult<Vec<Length>> {
    let mut lengths = Vec::new();
    for token in margin
        .split(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'))
        .filter(|token| !token.is_empty())
    {
        if lengths.len() == 4 {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("Extra text found at the end of {name}Margin."),
            ));
        }
        let invalid = || {
            IDLException::DOM(
                "SyntaxError",
                format!("{name}Margin must be specified in pixels or percent."),
            )
        };
        let (number, percent) = if let Some(number) = token.strip_suffix('%') {
            (number, true)
        } else if token.len() > 2 && token[token.len() - 2..].eq_ignore_ascii_case("px") {
            (&token[..token.len() - 2], false)
        } else {
            return Err(invalid());
        };
        if !IsCSSNumber(number) {
            return Err(invalid());
        }
        let value: f64 = number.parse().map_err(|_| invalid())?;
        lengths.push(if percent {
            Length::Percent(value)
        } else {
            Length::Fixed(value.floor() as i32)
        });
    }
    Ok(lengths)
}

/// A CSS <number-token> (css-syntax-3 4.3.12): an optional sign, digits
/// with an optional fraction (or a fraction alone) and an optional
/// exponent.
fn IsCSSNumber(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let integer = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    i += integer;
    let mut fraction = 0;
    if bytes.get(i) == Some(&b'.') {
        fraction = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if fraction == 0 {
            return false;
        }
        i += 1 + fraction;
    }
    if integer == 0 && fraction == 0 {
        return false;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exponent = bytes[j.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
        if exponent > 0 {
            i = j + exponent;
        }
    }
    i == bytes.len()
}

/// ParseThresholds (intersection_observer.cc:112-136) over the converted
/// `(double or sequence<double>)` value: clamped to float, [0] when empty,
/// each in [0, 1] (RangeError), sorted.
pub fn ParseThresholds(threshold: &HostValue) -> IDLResult<Vec<f32>> {
    let clamp = |value: f64| value.clamp(f32::MIN as f64, f32::MAX as f64) as f32;
    let mut thresholds: Vec<f32> = match threshold {
        HostValue::Number(value) => vec![clamp(*value)],
        HostValue::Array(values) => values
            .iter()
            .map(|value| match value {
                HostValue::Number(value) => clamp(*value),
                _ => f32::NAN,
            })
            .collect(),
        _ => vec![0.0],
    };
    if thresholds.is_empty() {
        thresholds.push(0.0);
    }
    if thresholds.iter().any(|t| t.is_nan() || *t < 0.0 || *t > 1.0) {
        return Err(IDLException::RangeError(
            "Threshold values must be numbers between 0 and 1".into(),
        ));
    }
    thresholds.sort_by(f32::total_cmp);
    Ok(thresholds)
}

/// StringifyMargin (intersection_observer.cc:166-188).
pub fn StringifyMargin(margin: &[Length]) -> String {
    if margin.is_empty() {
        return "0px 0px 0px 0px".into();
    }
    margin
        .iter()
        .map(|length| {
            if length.IsPercent() {
                format!("{}%", length.PercentValue())
            } else {
                format!("{}px", length.Pixels() as i32)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// V8IntersectionObserverDelegate (bindings/core/v8/
/// v8_intersection_observer_delegate.h): hands the delivered entries to
/// the callback.
struct ScriptIntersectionObserverDelegate {
    callback: JavaScriptFunction,
    host: Weak<dyn ObserverHost>,
    /// The observer's wrapper id, set once wrapped.
    wrapper: Cell<u64>,
}

impl IntersectionObserverDelegate for ScriptIntersectionObserverDelegate {
    fn Deliver(&self, entries: &[NativeIntersectionEntry], _observer: &Rc<NativeIntersectionObserver>) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        let entries = entries
            .iter()
            .map(|entry| {
                host.Wrap(
                    "IntersectionObserverEntry",
                    Rc::new(ScriptIntersectionObserverEntry(entry.clone())) as Rc<dyn Any>,
                )
            })
            .collect();
        InvokeObserverCallback(&host, self.callback.clone(), self.wrapper.get(), entries);
    }
}

/// The script IntersectionObserver: the native observer and its delegate.
pub struct ScriptIntersectionObserver {
    native: Rc<NativeIntersectionObserver>,
    delegate: Rc<ScriptIntersectionObserverDelegate>,
}

impl ScriptIntersectionObserver {
    pub fn Native(&self) -> &Rc<NativeIntersectionObserver> {
        &self.native
    }
    /// The retained callback.
    pub fn Callback(&self) -> &JavaScriptFunction {
        &self.delegate.callback
    }
}

/// IntersectionObserverEntry (intersection_observer_entry.h).
pub struct ScriptIntersectionObserverEntry(pub NativeIntersectionEntry);

impl ScriptIntersectionObserverEntry {
    /// boundingClientRect (intersection_observer_entry.cc:18-20).
    pub fn BoundingClientRect(&self) -> RectF {
        self.0.geometry.target_rect
    }
    /// rootBounds (:22-26): only when the geometry reports it.
    pub fn RootBounds(&self) -> Option<RectF> {
        self.0
            .geometry
            .should_report_root_bounds
            .then_some(self.0.geometry.root_rect)
    }
    /// intersectionRect (:28-30).
    pub fn IntersectionRect(&self) -> RectF {
        self.0.geometry.intersection_rect
    }
}

/// DOMRectReadOnly::FromRectF: a new DOMRectReadOnly per call.
fn NewRect(host: &dyn ObserverHost, rect: RectF) -> HostObjectRef {
    HostObjectRef {
        id: host.WrapRect(Rc::new(DOMRectNative::new(
            rect.x() as f64,
            rect.y() as f64,
            rect.width() as f64,
            rect.height() as f64,
            false,
        ))),
    }
}

/// The receiver of one generated IntersectionObserver(Entry) member.
pub struct IntersectionObserverBinding<'a> {
    pub host: &'a Rc<dyn ObserverHost>,
    /// The wrapper (0 for the constructor).
    pub receiver: u64,
}

impl IntersectionObserverBinding<'_> {
    fn Observer(&self) -> IDLResult<Rc<ScriptIntersectionObserver>> {
        NativeOf(self.host.as_ref(), self.receiver)
    }
    fn Entry(&self) -> IDLResult<Rc<ScriptIntersectionObserverEntry>> {
        NativeOf(self.host.as_ref(), self.receiver)
    }
    fn Target(&self, target: HostObjectRef, operation: &str) -> IDLResult<Rc<dyn IntersectionObserverTarget>> {
        let targets = self.host.ObserverState().Targets()?;
        NativeNode(self.host.as_ref(), target.id)
            .and_then(|node| targets.IntersectionTarget(node))
            .ok_or_else(|| {
                IDLException::TypeError(format!(
                    "Failed to execute '{operation}' on 'IntersectionObserver': parameter 1 is not of type 'Element'."
                ))
            })
    }
    /// The observing root of the wrapper follows the native observations.
    fn UpdateObserving(&self, observer: &ScriptIntersectionObserver) {
        self.host
            .SetObserving(self.receiver, observer.native.HasObservations());
    }
}

// cpp: third_party/blink/renderer/core/intersection_observer/
//      intersection_observer.cc
impl IntersectionObserverImpl for IntersectionObserverBinding<'_> {
    /// IntersectionObserver::Create (intersection_observer.cc:194-258):
    /// trackVisibility needs a delay of at least 100 ms, then the root and
    /// scroll margins and the thresholds are parsed.
    fn Constructor(
        &mut self,
        callback: JavaScriptFunction,
        options: idl::IntersectionObserverInit,
    ) -> IDLResult<HostObjectRef> {
        let delay = Duration::from_secs_f64(options.delay.max(0.0) / 1000.0);
        if options.trackVisibility && delay < Duration::from_millis(100) {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "To enable the 'trackVisibility' option, you must also use a 'delay' option with a value of at least 100. Visibility is more expensive to compute than the basic intersection; enabling this option may negatively affect your page's performance. Please make sure you *really* need visibility tracking before enabling the 'trackVisibility' option.",
            ));
        }
        let margin = ParseMargin(&options.rootMargin.ToText(), "root")?;
        let scroll_margin = ParseMargin(&options.scrollMargin.ToText(), "scroll")?;
        let thresholds = ParseThresholds(&options.threshold)?;
        let targets = self.host.ObserverState().Targets()?;
        let root = match &options.root {
            HostValue::Object(root) => Some(
                NativeNode(self.host.as_ref(), root.id)
                    .and_then(|root| targets.IntersectionTarget(root))
                    .ok_or(IDLException::NotImplemented)?,
            ),
            _ => None,
        };
        let environment = targets
            .IntersectionEnvironment()
            .ok_or(IDLException::NotImplemented)?;
        let delegate = Rc::new(ScriptIntersectionObserverDelegate {
            callback,
            host: Rc::downgrade(self.host),
            wrapper: Cell::new(0),
        });
        let params = IntersectionObserverParams {
            margin,
            margin_target: MarginTarget::Root,
            scroll_margin,
            thresholds,
            // V8IntersectionObserverDelegate::GetDeliveryBehavior
            // (v8_intersection_observer_delegate.h:33-35).
            behavior: DeliveryBehavior::PostTask,
            delay,
            track_visibility: options.trackVisibility,
            internal: false,
            ..IntersectionObserverParams::default()
        };
        let native = NativeIntersectionObserver::Create(
            environment,
            delegate.clone() as Rc<dyn IntersectionObserverDelegate>,
            root,
            params,
        )
        .map_err(|error| match error {
            ObserverOptionsError::ThresholdRange => IDLException::RangeError(
                "Threshold values must be numbers between 0 and 1".into(),
            ),
            ObserverOptionsError::VisibilityDelay => {
                IDLException::DOM("NotSupportedError", "trackVisibility requires a delay of at least 100.")
            }
            ObserverOptionsError::MarginArity => IDLException::DOM(
                "SyntaxError",
                "Extra text found at the end of rootMargin.",
            ),
        })?;
        let observer = Rc::new(ScriptIntersectionObserver {
            native,
            delegate: delegate.clone(),
        });
        let id = self.host.Wrap("IntersectionObserver", observer as Rc<dyn Any>);
        delegate.wrapper.set(id);
        Ok(HostObjectRef { id })
    }
    fn root(&self) -> IDLResult<Option<HostObjectRef>> {
        let observer = self.Observer()?;
        Ok(observer
            .native
            .Root()
            .map(|root| HostObjectRef { id: root.NodeId() }))
    }
    fn rootMargin(&self) -> IDLResult<DOMString> {
        let observer = self.Observer()?;
        Ok(DOMString::Text(StringifyMargin(observer.native.params.RootMargin())))
    }
    fn scrollMargin(&self) -> IDLResult<DOMString> {
        let observer = self.Observer()?;
        Ok(DOMString::Text(StringifyMargin(&observer.native.params.scroll_margin)))
    }
    fn thresholds(&self) -> IDLResult<Vec<f64>> {
        let observer = self.Observer()?;
        Ok(observer.native.params.thresholds.iter().map(|t| *t as f64).collect())
    }
    fn delay(&self) -> IDLResult<f64> {
        let observer = self.Observer()?;
        Ok(observer.native.params.delay.as_secs_f64() * 1000.0)
    }
    fn trackVisibility(&self) -> IDLResult<bool> {
        Ok(self.Observer()?.native.params.track_visibility)
    }
    /// IntersectionObserver::observe (intersection_observer.cc:366-389).
    fn observe(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target, "observe")?;
        observer.native.Observe(target);
        self.UpdateObserving(&observer);
        Ok(())
    }
    /// IntersectionObserver::unobserve (:391-409).
    fn unobserve(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target, "unobserve")?;
        observer.native.Unobserve(target.as_ref());
        self.UpdateObserving(&observer);
        Ok(())
    }
    /// IntersectionObserver::disconnect (:411-422).
    fn disconnect(&mut self) -> IDLResult<()> {
        let observer = self.Observer()?;
        observer.native.Disconnect();
        self.UpdateObserving(&observer);
        Ok(())
    }
    /// IntersectionObserver::takeRecords (:424-431).
    fn takeRecords(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let observer = self.Observer()?;
        Ok(observer
            .native
            .TakeRecords()
            .into_iter()
            .map(|entry| HostObjectRef {
                id: self.host.Wrap(
                    "IntersectionObserverEntry",
                    Rc::new(ScriptIntersectionObserverEntry(entry)) as Rc<dyn Any>,
                ),
            })
            .collect())
    }
}

// cpp: third_party/blink/renderer/core/intersection_observer/
//      intersection_observer_entry.{h,cc}
impl IntersectionObserverEntryImpl for IntersectionObserverBinding<'_> {
    fn time(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.0.timestamp)
    }
    /// rootBounds (intersection_observer_entry.cc:22-26).
    fn rootBounds(&self) -> IDLResult<Option<HostObjectRef>> {
        let entry = self.Entry()?;
        Ok(entry.RootBounds().map(|rect| NewRect(self.host.as_ref(), rect)))
    }
    /// boundingClientRect (intersection_observer_entry.cc:18-20).
    fn boundingClientRect(&self) -> IDLResult<HostObjectRef> {
        Ok(NewRect(self.host.as_ref(), self.Entry()?.BoundingClientRect()))
    }
    /// intersectionRect (intersection_observer_entry.cc:28-30).
    fn intersectionRect(&self) -> IDLResult<HostObjectRef> {
        Ok(NewRect(self.host.as_ref(), self.Entry()?.IntersectionRect()))
    }
    fn isIntersecting(&self) -> IDLResult<bool> {
        Ok(self.Entry()?.0.geometry.IsIntersecting())
    }
    fn isVisible(&self) -> IDLResult<bool> {
        Ok(self.Entry()?.0.geometry.is_visible)
    }
    fn intersectionRatio(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.0.geometry.intersection_ratio)
    }
    fn target(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Entry()?.0.target.NodeId(),
        })
    }
}

// ------------------------------------------------------------------ Resize

/// The V8 ResizeObserver delegate (resize_observer.cc: the
/// V8ResizeObserverCallback invoked from ResizeObserver::
/// DeliverObservations).
struct ScriptResizeObserverDelegate {
    callback: JavaScriptFunction,
    host: Weak<dyn ObserverHost>,
    wrapper: Cell<u64>,
    // ResizeObserverEntry::target (resize_observer_entry.cc:20-37). Remember
    // the wrapper namespace of foreign elements by native identity, never by
    // a document-local node id. Neither the frame nor its elements are rooted.
    foreign: RefCell<HashMap<usize, (Weak<dyn ResizeObserverTarget>, WeakJavaScriptHostObjectNamespace)>>,
}

impl ScriptResizeObserverDelegate {
    fn Key(target: &Rc<dyn ResizeObserverTarget>) -> usize {
        Rc::as_ptr(target) as *const () as usize
    }
}

impl ResizeObserverDelegate for ScriptResizeObserverDelegate {
    fn OnResize(&self, entries: &[NativeResizeEntry]) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        self.foreign.borrow_mut().retain(|_, (target, _)| target.strong_count() != 0);
        let entries = entries
            .iter()
            .map(|entry| {
                host.Wrap(
                    "ResizeObserverEntry",
                    ScriptResizeObserverEntry::new(
                        entry.clone(),
                        self.foreign.borrow().get(&Self::Key(&entry.target)).map(|(_, ns)| ns.clone()),
                    ) as Rc<dyn Any>,
                )
            })
            .collect();
        InvokeObserverCallback(&host, self.callback.clone(), self.wrapper.get(), entries);
    }
}

/// The script ResizeObserver.
pub struct ScriptResizeObserver {
    native: Rc<NativeResizeObserver>,
    delegate: Rc<ScriptResizeObserverDelegate>,
}

impl ScriptResizeObserver {
    pub fn Native(&self) -> &Rc<NativeResizeObserver> {
        &self.native
    }
    pub fn Callback(&self) -> &JavaScriptFunction {
        &self.delegate.callback
    }
}

/// ResizeObserverSize (resize_observer_size.h).
pub struct ScriptResizeObserverSize(pub resize_observer::ResizeObserverSize);

/// ResizeObserverEntry (resize_observer_entry.cc:20-115): the target, its
/// content rect (one DOMRectReadOnly, `content_rect_`) and the three box
/// sizes, each a one-element frozen array of one ResizeObserverSize per
/// entry.
pub struct ScriptResizeObserverEntry {
    pub native: NativeResizeEntry,
    target_namespace: Option<WeakJavaScriptHostObjectNamespace>,
    content_rect: Rc<DOMRectNative>,
    content_box_size: Rc<ScriptResizeObserverSize>,
    border_box_size: Rc<ScriptResizeObserverSize>,
    device_pixel_content_box_size: Rc<ScriptResizeObserverSize>,
}

impl ScriptResizeObserverEntry {
    fn new(
        native: NativeResizeEntry,
        target_namespace: Option<WeakJavaScriptHostObjectNamespace>,
    ) -> Rc<Self> {
        let geometry = native.geometry;
        let [x, y, width, height] = geometry.content_rect;
        Rc::new(Self {
            native,
            target_namespace,
            content_rect: Rc::new(DOMRectNative::new(x, y, width, height, false)),
            content_box_size: Rc::new(ScriptResizeObserverSize(geometry.content_box)),
            border_box_size: Rc::new(ScriptResizeObserverSize(geometry.border_box)),
            device_pixel_content_box_size: Rc::new(ScriptResizeObserverSize(
                geometry.device_pixel_content_box,
            )),
        })
    }
    /// ResizeObserverEntry::Trace (resize_observer_entry.cc:110-116): the
    /// content rect and the three sizes its wrapper keeps alive.
    pub fn TracedChildren(&self) -> (Rc<DOMRectNative>, [Rc<ScriptResizeObserverSize>; 3]) {
        (
            self.content_rect.clone(),
            [
                self.content_box_size.clone(),
                self.border_box_size.clone(),
                self.device_pixel_content_box_size.clone(),
            ],
        )
    }
}

/// The receiver of one generated ResizeObserver(Entry / Size) member.
pub struct ResizeObserverBinding<'a> {
    foreign: Option<ForeignObserverElement>,
    pub host: &'a Rc<dyn ObserverHost>,
    pub receiver: u64,
}

impl ResizeObserverBinding<'_> {
    fn Observer(&self) -> IDLResult<Rc<ScriptResizeObserver>> {
        NativeOf(self.host.as_ref(), self.receiver)
    }
    fn Entry(&self) -> IDLResult<Rc<ScriptResizeObserverEntry>> {
        NativeOf(self.host.as_ref(), self.receiver)
    }
    fn Size(&self) -> IDLResult<Rc<ScriptResizeObserverSize>> {
        NativeOf(self.host.as_ref(), self.receiver)
    }
    fn Target(&self, target: HostObjectRef, operation: &str) -> IDLResult<Rc<dyn ResizeObserverTarget>> {
        // resize_observer.cc:69-97. Get the target's own frame view and
        // Element::ResizeObserverData, even when its Window is different.
        let owner = self.foreign.as_ref().map_or(self.host, |e| &e.owner);
        let targets = owner.ObserverState().Targets()?;
        NativeElement(owner.as_ref(), target.id)
            .and_then(|element| targets.ResizeTarget(element))
            .ok_or_else(|| {
                IDLException::TypeError(format!(
                    "Failed to execute '{operation}' on 'ResizeObserver': parameter 1 is not of type 'Element'."
                ))
            })
    }
    fn WrapSize(&self, size: &Rc<ScriptResizeObserverSize>) -> Vec<HostObjectRef> {
        vec![HostObjectRef {
            id: self.host.Wrap("ResizeObserverSize", size.clone() as Rc<dyn Any>),
        }]
    }
    fn Observe(&self, target: HostObjectRef, observed_box: NativeBox) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target, "observe")?;
        if let Some(element) = &self.foreign {
            observer.delegate.foreign.borrow_mut().insert(
                ScriptResizeObserverDelegate::Key(&target),
                (Rc::downgrade(&target), element.namespace.clone()),
            );
        }
        observer.native.Observe(target, observed_box);
        self.host
            .SetObserving(self.receiver, observer.native.HasObservations());
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/resize_observer/resize_observer.cc
impl ResizeObserverImpl for ResizeObserverBinding<'_> {
    /// ResizeObserver::Create (resize_observer.cc:24-34): the Window's
    /// ResizeObserverController (created on first use).
    fn Constructor(&mut self, callback: JavaScriptFunction) -> IDLResult<HostObjectRef> {
        let controller = self.host.ObserverState().EnsureResizeController();
        let delegate = Rc::new(ScriptResizeObserverDelegate {
            foreign: RefCell::default(),
            callback,
            host: Rc::downgrade(self.host),
            wrapper: Cell::new(0),
        });
        let native =
            NativeResizeObserver::Create(&controller, delegate.clone() as Rc<dyn ResizeObserverDelegate>);
        let observer = Rc::new(ScriptResizeObserver {
            native,
            delegate: delegate.clone(),
        });
        let id = self.host.Wrap("ResizeObserver", observer as Rc<dyn Any>);
        delegate.wrapper.set(id);
        Ok(HostObjectRef { id })
    }
    /// observe(target, options) (resize_observer.cc:72-84).
    fn observe(&mut self, target: HostObjectRef, options: idl::ResizeObserverOptions) -> IDLResult<()> {
        let observed_box = match options.r#box {
            idl::ResizeObserverBoxOptions::BorderBox => NativeBox::BorderBox,
            idl::ResizeObserverBoxOptions::ContentBox => NativeBox::ContentBox,
            idl::ResizeObserverBoxOptions::DevicePixelContentBox => NativeBox::DevicePixelContentBox,
        };
        self.Observe(target, observed_box)
    }
    /// observe(target) (resize_observer.cc:86-88): the content box.
    fn observe_1(&mut self, target: HostObjectRef) -> IDLResult<()> {
        self.Observe(target, NativeBox::ContentBox)
    }
    fn unobserve(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target, "unobserve")?;
        observer.native.Unobserve(target.as_ref());
        if self.foreign.is_some() {
            observer.delegate.foreign.borrow_mut().remove(&ScriptResizeObserverDelegate::Key(&target));
        }
        self.host
            .SetObserving(self.receiver, observer.native.HasObservations());
        Ok(())
    }
    fn disconnect(&mut self) -> IDLResult<()> {
        let observer = self.Observer()?;
        observer.native.Disconnect();
        observer.delegate.foreign.borrow_mut().clear();
        self.host.SetObserving(self.receiver, false);
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/resize_observer/resize_observer_entry.cc
impl ResizeObserverEntryImpl for ResizeObserverBinding<'_> {
    fn target(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Entry()?.native.target.NodeId(),
        })
    }
    /// contentRect: the entry's one `content_rect_`.
    fn contentRect(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.host.WrapRect(self.Entry()?.content_rect.clone()),
        })
    }
    fn contentBoxSize(&self) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.WrapSize(&self.Entry()?.content_box_size))
    }
    fn borderBoxSize(&self) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.WrapSize(&self.Entry()?.border_box_size))
    }
    fn devicePixelContentBoxSize(&self) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.WrapSize(&self.Entry()?.device_pixel_content_box_size))
    }
}

// cpp: third_party/blink/renderer/core/resize_observer/resize_observer_size.cc
impl ResizeObserverSizeImpl for ResizeObserverBinding<'_> {
    fn inlineSize(&self) -> IDLResult<f64> {
        Ok(self.Size()?.0.inline_size)
    }
    fn blockSize(&self) -> IDLResult<f64> {
        Ok(self.Size()?.0.block_size)
    }
}

/// What [`NotifyResizeObservers`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeObserverSteps {
    /// No controller or nothing to deliver: the lifecycle is done.
    Settled,
    /// Observations were delivered; callbacks may have dirtied style or
    /// layout, so the lifecycle runs again.
    Delivered,
    /// The depth limit left observations undelivered: the loop-limit error
    /// was reported, and the next frame must be scheduled
    /// (LocalFrameView::ScheduleAnimation).
    LoopLimit,
}

/// LocalFrameView::NotifyResizeObservers (local_frame_view.cc:2242-2280)
/// for this Window, after style, layout and pre-paint: gather the
/// observations deeper than the last delivered depth; deliver them with
/// `runtime` lent to the callbacks, or, when only shallower ones changed,
/// report "ResizeObserver loop completed with undelivered notifications."
/// once per lifecycle. The Page calls it until it settles, re-running the
/// lifecycle after each delivery, then [`ClearResizeObserverLimit`]. The
/// error is reported through the realm's error channel (Rechrom has no
/// Window ErrorEvent dispatch for reported script errors).
pub fn NotifyResizeObservers(
    host: &dyn ObserverHost,
    runtime: &mut dyn JavaScriptHostRuntime,
) -> ResizeObserverSteps {
    let state = host.ObserverState();
    let Some(controller) = state.ResizeControllerIfExists() else {
        return ResizeObserverSteps::Settled;
    };
    if host.IsContextDestroyed() {
        return ResizeObserverSteps::Settled;
    }
    let min_depth = controller.GatherObservations();
    if min_depth != ResizeObserverController::DEPTH_BOTTOM {
        state.WithRuntime(runtime, || controller.DeliverObservations());
        return ResizeObserverSteps::Delivered;
    }
    if controller.SkippedObservations() && !controller.IsLoopLimitErrorDispatched() {
        controller.ClearObservations();
        let error = HostValue::String(
            "ResizeObserver loop completed with undelivered notifications.".into(),
        );
        runtime.ReportException(&error);
        controller.SetLoopLimitErrorDispatched(true);
        return ResizeObserverSteps::LoopLimit;
    }
    // The lifecycle is past kPrePaintClean here: nothing to re-run.
    ResizeObserverSteps::Settled
}

/// LocalFrameView::ClearResizeObserverLimit (local_frame_view.cc:
/// 2765-2772): once the lifecycle loop exits, the next lifecycle may
/// deliver at any depth again.
pub fn ClearResizeObserverLimit(host: &dyn ObserverHost) {
    if let Some(controller) = host.ObserverState().ResizeControllerIfExists() {
        controller.ClearMinDepth();
        controller.SetLoopLimitErrorDispatched(false);
    }
}

/// The generated observer interfaces of this module.
pub const OBSERVER_INTERFACES: &[&str] = &[
    "IntersectionObserver",
    "IntersectionObserverEntry",
    "ResizeObserver",
    "ResizeObserverEntry",
    "ResizeObserverSize",
];

/// Dispatch `member` of the observer `interface` on wrapper `receiver` (0
/// for a constructor).
pub fn DispatchObserver(
    host: &Rc<dyn ObserverHost>,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "IntersectionObserver" => idl::DispatchIntersectionObserver(
            &mut IntersectionObserverBinding { host, receiver },
            operation,
            member,
            arguments,
        ),
        "IntersectionObserverEntry" => idl::DispatchIntersectionObserverEntry(
            &mut IntersectionObserverBinding { host, receiver },
            operation,
            member,
            arguments,
        ),
        "ResizeObserver" => {
            // The generated observe overloads include a discriminator before
            // the Element. Keep generated arity, option and brand checks.
            // Only this binding can pair the foreign id with its own store.
            let mut converted;
            let mut binding = ResizeObserverBinding { host, receiver, foreign: None };
            let mut args = arguments;
            if operation == IDLOperation::Call && matches!(member, "observe" | "unobserve") {
                if let Some((slot, element)) = arguments.iter().enumerate().find_map(|(slot, value)| {
                    if !matches!(value, HostValue::Retained(..)) {
                        return None;
                    }
                    host.ForeignElement(value).map(|e| (slot, e))
                }) {
                    converted = arguments.to_vec();
                    converted[slot] = HostValue::Object(element.wrapper);
                    binding.foreign = Some(element);
                    args = &converted;
                }
            }
            idl::DispatchResizeObserver(&mut binding, operation, member, args)
        }
        "ResizeObserverEntry" => {
            let mut binding = ResizeObserverBinding { host, receiver, foreign: None };
            let mut result = idl::DispatchResizeObserverEntry(&mut binding, operation, member, arguments)?;
            // The entry keeps the original target even after unobserve or
            // disconnect (resize_observer_entry.cc:110-116).
            if member == "target" && matches!(result.value, HostValue::Object(_)) {
                if let Some(ns) = binding.Entry().ok()?.target_namespace.clone() {
                    result.value = HostValue::Retained(Rc::new(ns), Box::new(result.value));
                }
            }
            Some(result)
        }
        "ResizeObserverSize" => idl::DispatchResizeObserverSize(
            &mut ResizeObserverBinding { host, receiver, foreign: None },
            operation,
            member,
            arguments,
        ),
        _ => None,
    }
}
