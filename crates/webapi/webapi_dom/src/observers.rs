//! IntersectionObserver / IntersectionObserverEntry and ResizeObserver /
//! ResizeObserverEntry / ResizeObserverSize behind their generated traits
//! (idl/intersection_observer*.idl, resize_observer*.idl; Chromium
//! core/intersection_observer and core/resize_observer at 6c1d401f), over
//! the native value roots `intersection_observer` and `resize_observer`.
//!
//! Prepared, not routed: window_webidl.js still answers both observers in
//! script (`__browserUpdateIntersectionObservations` /
//! `__browserUpdateResizeObservations`).
//!
//! The observers are wrappers of the Document's store (their arguments are
//! Element wrappers, whose ids are node ids). Everything that needs the
//! Page crosses [`ObserverHost`]: an Element's canonical observer target
//! (Element::EnsureIntersectionObserverData / ResizeObserverData through
//! the Page's layout-backed adapter, like `browser::page::
//! local_frame_intersection`), the Document's controllers and environment,
//! the wrapper store, and the callback invocation (V8IntersectionObserver
//! Callback / V8ResizeObserverCallback::InvokeAndReportException), which
//! the facade runs when the native controllers deliver.
//! DOMRectReadOnly is a bootstrap script class, so the rect attributes are
//! host members: the facade builds them from the entry's native rects.

use crate::idl::{
    self, IntersectionObserverEntryImpl, IntersectionObserverImpl, ResizeObserverEntryImpl,
    ResizeObserverImpl, ResizeObserverSizeImpl,
};
use foundation::{gfx::RectF, Length};
use intersection_observer::{
    DeliveryBehavior, IntersectionObserver as NativeIntersectionObserver,
    IntersectionObserverDelegate, IntersectionObserverEntry as NativeIntersectionEntry,
    IntersectionObserverEnvironment, IntersectionObserverParams, IntersectionObserverTarget,
    MarginTarget, ObserverOptionsError,
};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptFunction};
use resize_observer::{
    ResizeObserver as NativeResizeObserver, ResizeObserverBoxOptions as NativeBox,
    ResizeObserverController, ResizeObserverDelegate, ResizeObserverEntry as NativeResizeEntry,
    ResizeObserverTarget,
};
use std::{
    any::Any,
    cell::Cell,
    rc::{Rc, Weak},
    time::Duration,
};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// What the observer bindings need from the facade and the Page.
pub trait ObserverHost {
    /// The canonical IntersectionObserver target of Element (or Document,
    /// for an explicit root) wrapper `node`; `None` when it is not one.
    fn IntersectionTarget(&self, node: u64) -> Option<Rc<dyn IntersectionObserverTarget>>;
    /// The Document's IntersectionObserver environment (controller, clock,
    /// task posting).
    fn IntersectionEnvironment(&self) -> Option<Rc<dyn IntersectionObserverEnvironment>>;
    /// The canonical ResizeObserver target of Element wrapper `node`.
    fn ResizeTarget(&self, node: u64) -> Option<Rc<dyn ResizeObserverTarget>>;
    /// The Document's ResizeObserverController.
    fn ResizeController(&self) -> Option<Rc<ResizeObserverController>>;
    /// The wrapper of `object` in the Document's store (one per identity).
    fn Wrap(&self, object: Rc<dyn Any>) -> u64;
    /// The native object of wrapper `id`.
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>>;
    /// Invoke an observer callback with `(entries, observer)` and `this` =
    /// the observer, reporting its exception (the entries are wrapped by the
    /// host).
    fn InvokeObserverCallback(&self, callback: &JavaScriptFunction, observer: u64, entries: Vec<Rc<dyn Any>>);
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

/// V8IntersectionObserverDelegate (intersection_observer.cc:39-76): hands
/// the delivered entries to the facade's callback invocation.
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
            .map(|entry| Rc::new(ScriptIntersectionObserverEntry(entry.clone())) as Rc<dyn Any>)
            .collect();
        host.InvokeObserverCallback(&self.callback, self.wrapper.get(), entries);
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
    /// The retained callback (the wrapper traces it).
    pub fn Callback(&self) -> &JavaScriptFunction {
        &self.delegate.callback
    }
}

/// IntersectionObserverEntry (intersection_observer_entry.h).
pub struct ScriptIntersectionObserverEntry(pub NativeIntersectionEntry);

impl ScriptIntersectionObserverEntry {
    /// boundingClientRect (intersection_observer_entry.cc:19-21).
    pub fn BoundingClientRect(&self) -> RectF {
        self.0.geometry.target_rect
    }
    /// rootBounds (:23-27): only when the geometry reports it.
    pub fn RootBounds(&self) -> Option<RectF> {
        self.0
            .geometry
            .should_report_root_bounds
            .then_some(self.0.geometry.root_rect)
    }
    /// intersectionRect (:29-31).
    pub fn IntersectionRect(&self) -> RectF {
        self.0.geometry.intersection_rect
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
    fn Target(&self, target: HostObjectRef) -> IDLResult<Rc<dyn IntersectionObserverTarget>> {
        self.host.IntersectionTarget(target.id).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to execute 'observe' on 'IntersectionObserver': parameter 1 is not of type 'Element'.".into(),
            )
        })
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
        let root = match &options.root {
            HostValue::Object(root) => Some(
                self.host
                    .IntersectionTarget(root.id)
                    .ok_or(IDLException::NotImplemented)?,
            ),
            _ => None,
        };
        let environment = self
            .host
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
            // V8IntersectionObserverDelegate::GetDeliveryBehavior.
            behavior: DeliveryBehavior::PostLifecycle,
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
        let id = self.host.Wrap(observer as Rc<dyn Any>);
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
        let target = self.Target(target)?;
        observer.native.Observe(target);
        Ok(())
    }
    /// IntersectionObserver::unobserve (:391-409).
    fn unobserve(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target)?;
        observer.native.Unobserve(target.as_ref());
        Ok(())
    }
    /// IntersectionObserver::disconnect (:411-422).
    fn disconnect(&mut self) -> IDLResult<()> {
        self.Observer()?.native.Disconnect();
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
                id: self
                    .host
                    .Wrap(Rc::new(ScriptIntersectionObserverEntry(entry)) as Rc<dyn Any>),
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

/// V8 ResizeObserver delegate (resize_observer.cc: V8ResizeObserverCallback
/// invoked from ResizeObserver::DeliverObservations).
struct ScriptResizeObserverDelegate {
    callback: JavaScriptFunction,
    host: Weak<dyn ObserverHost>,
    wrapper: Cell<u64>,
}

impl ResizeObserverDelegate for ScriptResizeObserverDelegate {
    fn OnResize(&self, entries: &[NativeResizeEntry]) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        let entries = entries
            .iter()
            .map(|entry| ScriptResizeObserverEntry::new(entry.clone()) as Rc<dyn Any>)
            .collect();
        host.InvokeObserverCallback(&self.callback, self.wrapper.get(), entries);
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

/// ResizeObserverEntry (resize_observer_entry.cc:20-90): the target, its
/// content rect and the three box sizes, each a one-element frozen array of
/// one ResizeObserverSize object per entry.
pub struct ScriptResizeObserverEntry {
    pub native: NativeResizeEntry,
    content_box_size: Rc<ScriptResizeObserverSize>,
    border_box_size: Rc<ScriptResizeObserverSize>,
    device_pixel_content_box_size: Rc<ScriptResizeObserverSize>,
}

impl ScriptResizeObserverEntry {
    pub fn new(native: NativeResizeEntry) -> Rc<Self> {
        let geometry = native.geometry;
        Rc::new(Self {
            native,
            content_box_size: Rc::new(ScriptResizeObserverSize(geometry.content_box)),
            border_box_size: Rc::new(ScriptResizeObserverSize(geometry.border_box)),
            device_pixel_content_box_size: Rc::new(ScriptResizeObserverSize(
                geometry.device_pixel_content_box,
            )),
        })
    }
    /// contentRect: x, y, width, height (the facade's DOMRectReadOnly).
    pub fn ContentRect(&self) -> [f64; 4] {
        self.native.geometry.content_rect
    }
}

/// The receiver of one generated ResizeObserver(Entry / Size) member.
pub struct ResizeObserverBinding<'a> {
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
    fn Target(&self, target: HostObjectRef) -> IDLResult<Rc<dyn ResizeObserverTarget>> {
        self.host.ResizeTarget(target.id).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to execute 'observe' on 'ResizeObserver': parameter 1 is not of type 'Element'.".into(),
            )
        })
    }
    fn WrapSize(&self, size: &Rc<ScriptResizeObserverSize>) -> Vec<HostObjectRef> {
        vec![HostObjectRef {
            id: self.host.Wrap(size.clone() as Rc<dyn Any>),
        }]
    }
}

// cpp: third_party/blink/renderer/core/resize_observer/resize_observer.cc
impl ResizeObserverImpl for ResizeObserverBinding<'_> {
    /// ResizeObserver::Create (resize_observer.cc:24-34).
    fn Constructor(&mut self, callback: JavaScriptFunction) -> IDLResult<HostObjectRef> {
        let controller = self
            .host
            .ResizeController()
            .ok_or(IDLException::NotImplemented)?;
        let delegate = Rc::new(ScriptResizeObserverDelegate {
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
        let id = self.host.Wrap(observer as Rc<dyn Any>);
        delegate.wrapper.set(id);
        Ok(HostObjectRef { id })
    }
    /// observe(target, options) (resize_observer.cc:72-84).
    fn observe(&mut self, target: HostObjectRef, options: idl::ResizeObserverOptions) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target)?;
        let observed_box = match options.r#box {
            idl::ResizeObserverBoxOptions::BorderBox => NativeBox::BorderBox,
            idl::ResizeObserverBoxOptions::ContentBox => NativeBox::ContentBox,
            idl::ResizeObserverBoxOptions::DevicePixelContentBox => NativeBox::DevicePixelContentBox,
        };
        observer.native.Observe(target, observed_box);
        Ok(())
    }
    /// observe(target) (resize_observer.cc:86-88): the content box.
    fn observe_1(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target)?;
        observer.native.Observe(target, NativeBox::ContentBox);
        Ok(())
    }
    fn unobserve(&mut self, target: HostObjectRef) -> IDLResult<()> {
        let observer = self.Observer()?;
        let target = self.Target(target)?;
        observer.native.Unobserve(target.as_ref());
        Ok(())
    }
    fn disconnect(&mut self) -> IDLResult<()> {
        self.Observer()?.native.Disconnect();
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

/// The generated observer interfaces of this module.
pub fn IsObserverInterface(interface: &str) -> bool {
    matches!(
        interface,
        "IntersectionObserver"
            | "IntersectionObserverEntry"
            | "ResizeObserver"
            | "ResizeObserverEntry"
            | "ResizeObserverSize"
    )
}

/// Whether wrapper `object`'s native implements `interface`.
pub fn ObserverImplements(object: &Rc<dyn Any>, interface: &str) -> bool {
    match interface {
        "IntersectionObserver" => object.is::<ScriptIntersectionObserver>(),
        "IntersectionObserverEntry" => object.is::<ScriptIntersectionObserverEntry>(),
        "ResizeObserver" => object.is::<ScriptResizeObserver>(),
        "ResizeObserverEntry" => object.is::<ScriptResizeObserverEntry>(),
        "ResizeObserverSize" => object.is::<ScriptResizeObserverSize>(),
        _ => false,
    }
}

/// Dispatch `member` of the observer `interface` on wrapper `receiver` (0
/// for a constructor). `None` when the interface binds no such member
/// natively (the rect attributes are host members).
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
        "ResizeObserver" => idl::DispatchResizeObserver(
            &mut ResizeObserverBinding { host, receiver },
            operation,
            member,
            arguments,
        ),
        "ResizeObserverEntry" => idl::DispatchResizeObserverEntry(
            &mut ResizeObserverBinding { host, receiver },
            operation,
            member,
            arguments,
        ),
        "ResizeObserverSize" => idl::DispatchResizeObserverSize(
            &mut ResizeObserverBinding { host, receiver },
            operation,
            member,
            arguments,
        ),
        _ => None,
    }
}
