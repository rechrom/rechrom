//! WindowProxy access to another frame's Window (core/frame/dom_window.cc,
//! RemoteDOMWindow / LocalDOMWindow cross-origin access): the proxy forwards
//! each property get and set to the frame's current Window, checking the
//! caller Document's origin there (BindingSecurity::ShouldAllowAccessTo).
//! Cross-origin, only window.idl's [CrossOrigin] members answer, and the
//! Location the proxy hands out allows only location.idl's cross-origin
//! `href` setter and `replace()`.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/frame/window.idl (the [CrossOrigin] members), core/frame/location.idl
//! ([CrossOrigin=Setter] href, [CrossOrigin] replace),
//! core/frame/dom_window.cc (closed 305-309, length 311-315, self / window /
//! frames 317-345, opener 347-362, parent 408-417, top 419-427,
//! AnonymousIndexedGetter 462-472, SanitizedCrossDomainAccessErrorMessage
//! 486-512), core/frame/location.cc (setHref 157-163, replace 253-260,
//! SetLocation 274-343), bindings/core/v8/binding_security.cc
//! (ShouldAllowAccessTo 172-214).
#![allow(non_snake_case)]

use document_contracts::IDocumentEngine;
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
    JavaScriptNativeFunction, JavaScriptRealm,
};
use std::rc::{Rc, Weak};

/// The browsing contexts window.idl's [CrossOrigin] Window attributes name:
/// DOMWindow::parent, top, opener and AnonymousIndexedGetter(index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelatedWindow {
    SelfWindow,
    Parent,
    Top,
    Opener,
    Child(u32),
}

/// The frame a WindowProxy names: its current Window's Document and realm,
/// and the frame-tree facts its [CrossOrigin] members read.
// Kept: Frame's WindowProxy facet, impl in browser (LocalFrame lives in the
// assembly).
pub trait WindowProxyTarget {
    /// The current Window, or the failure message a detached proxy or a
    /// frame without a Window reports.
    fn CurrentWindow(&self) -> Result<(Rc<dyn IDocumentEngine>, JavaScriptRealm), &'static str>;
    /// `relation`'s Window (dom_window.cc:347-362, 408-427, 462-472) as the
    /// Window whose Document is `observer` sees it: its own global when it
    /// may access it, else that frame's WindowProxy; null when the frame
    /// has none (no opener; for `Child`, undefined past the last child).
    fn RelatedWindow(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        observer: &Rc<dyn IDocumentEngine>,
        relation: RelatedWindow,
    ) -> HostResult;
    /// DOMWindow::length (dom_window.cc:311-315): Tree().ScopedChildCount().
    fn ChildCount(&self) -> u32;
    /// LocalFrame::CanNavigate(target = this frame, `url`) of the frame whose
    /// Document is `observer` (location.cc:293-302).
    fn CanBeNavigatedBy(&self, observer: &Rc<dyn IDocumentEngine>, url: &str) -> bool;
}

/// SecurityOrigin::CanAccess between two Documents.
pub fn CanAccess(observer: &Rc<dyn IDocumentEngine>, target: &Rc<dyn IDocumentEngine>) -> bool {
    observer
        .borrow()
        .GetDocument()
        .SecurityContext()
        .Origin()
        .CanAccess(target.borrow().GetDocument().SecurityContext().Origin().as_ref())
}

/// A native-function argument as a string: arguments arrive as runtime
/// values, converted with the Web IDL string conversion.
fn ArgumentString(host: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Option<String> {
    let converted;
    let value = match value {
        HostValue::String(_) | HostValue::String16(_) => value,
        _ => {
            converted = host.ToString(value);
            if !converted.Succeeded() {
                return None;
            }
            &converted.value
        }
    };
    match value {
        HostValue::String(value) => Some(value.clone()),
        HostValue::String16(value) => Some(String::from_utf16_lossy(value)),
        _ => None,
    }
}

/// An array index property name (V8's indexed interceptor key): a
/// canonical decimal below 2^32 - 1.
fn ArrayIndex(key: &str) -> Option<u32> {
    if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if key.len() > 1 && key.starts_with('0') {
        return None;
    }
    key.parse::<u32>().ok().filter(|index| *index != u32::MAX)
}

fn Undefined() -> HostResult {
    HostResult::default()
}

/// ExceptionState::ThrowSecurityError in the calling realm: a SecurityError
/// DOMException (V8ThrowDOMException, binding_security.cc:267).
fn SecurityError(host: &mut dyn JavaScriptHostRuntime, message: &str) -> HostResult {
    let global = host.GlobalObject();
    let constructor = host.GetProperty(&global, "DOMException");
    if constructor.Succeeded()
        && constructor.thrown.is_none()
        && host.IsConstructor(&constructor.value)
    {
        let created = host.Construct(
            &constructor.value,
            &[
                HostValue::String(message.into()),
                HostValue::String("SecurityError".into()),
            ],
            &constructor.value,
        );
        if !created.Succeeded() || created.thrown.is_some() {
            return created;
        }
        return HostResult {
            thrown: Some(created.value),
            ..Default::default()
        };
    }
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
}

/// DOMWindow::SanitizedCrossDomainAccessErrorMessage (dom_window.cc:486-512)
/// for the Window whose Document is `observer`.
fn CrossOriginAccessMessage(observer: &Rc<dyn IDocumentEngine>) -> String {
    let origin = observer
        .borrow()
        .GetDocument()
        .SecurityContext()
        .Origin()
        .ToString();
    format!("Blocked a frame with origin \"{origin}\" from accessing a cross-origin frame.")
}

/// Runs `run` in the target Window's realm on its global object.
fn WithTargetGlobal(
    host: &mut dyn JavaScriptHostRuntime,
    realm: &JavaScriptRealm,
    run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime, HostValue) -> HostResult,
) -> HostResult {
    let mut result = HostResult::default();
    if let Err(error) = host.WithRealm(realm, &mut |target| {
        let global = target.GlobalObject();
        result = run(target, global);
    }) {
        return HostResult {
            exception: Some(error),
            ..Default::default()
        };
    }
    result
}

fn Failed(result: &HostResult) -> bool {
    !result.Succeeded() || result.thrown.is_some()
}

/// The native read/write function behind one WindowProxy, for the
/// `observer` Document that created it. Its operations:
/// `get` / `set` (the proxy's [[Get]] / [[Set]]), `call` (a [CrossOrigin]
/// Window operation: postMessage, focus, blur, close) and `location-get`,
/// `location-set`, `location-replace` (the proxy's Location).
pub struct WindowProxyAccess {
    // The frame owns the proxy cache. A script can keep a proxy after
    // WindowProxy::ClearForClose (window_proxy.cc:64-70), but the native
    // function behind that proxy must not keep the frame alive.
    target: Weak<dyn WindowProxyTarget>,
    pub observer: Weak<dyn IDocumentEngine>,
}

impl WindowProxyAccess {
    /// The [CrossOrigin] attributes the access-checked Window answers for
    /// any caller, from the frame tree: the realm global does not carry
    /// them (closed, length, opener, the indexed getter), or answers them
    /// for its own Document instead of `observer`'s (parent, top). None
    /// for every other member.
    fn CrossOriginAttribute(
        target: &dyn WindowProxyTarget,
        host: &mut dyn JavaScriptHostRuntime,
        observer: &Rc<dyn IDocumentEngine>,
        key: &str,
    ) -> Option<HostResult> {
        let relation = match key {
            // DOMWindow::closed (dom_window.cc:305-309): a frame with a
            // current Window is not closed.
            "closed" => {
                return Some(HostResult {
                    value: HostValue::Boolean(false),
                    ..Default::default()
                })
            }
            "length" => {
                return Some(HostResult {
                    value: HostValue::Number(f64::from(target.ChildCount())),
                    ..Default::default()
                })
            }
            "opener" => RelatedWindow::Opener,
            "parent" => RelatedWindow::Parent,
            "top" => RelatedWindow::Top,
            key => RelatedWindow::Child(ArrayIndex(key)?),
        };
        Some(target.RelatedWindow(host, observer, relation))
    }

    /// Location::setHref / replace (location.cc:157-163, 253-260) on the
    /// target frame's Location, entered from `observer`'s Window, and
    /// Location::SetLocation (location.cc:274-343): the URL completes
    /// against the entered Document, the caller's frame must be allowed to
    /// navigate the target (SecurityError otherwise), an invalid URL throws
    /// SyntaxError, then the target's own Location requests the navigation
    /// through its navigation door (the same LocalFrame::Navigate a
    /// same-origin `location.href` set takes).
    fn SetLocation(
        target: &dyn WindowProxyTarget,
        host: &mut dyn JavaScriptHostRuntime,
        observer: &Rc<dyn IDocumentEngine>,
        realm: &JavaScriptRealm,
        value: &HostValue,
        replace: bool,
    ) -> HostResult {
        // The USVString conversion of the href setter's / replace()'s
        // argument (location.idl).
        let converted = host.ToString(value);
        if Failed(&converted) {
            return converted;
        }
        let text = match &converted.value {
            HostValue::String(text) => text.clone(),
            HostValue::String16(units) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        let completed = observer.borrow().GetDocument().CompleteURLValue(&text);
        let Some(url) = completed.ParsedURL().cloned() else {
            return SyntaxError(host, &format!("'{}' is not a valid URL.", completed.AsStr()));
        };
        if !target.CanBeNavigatedBy(observer, url.as_str()) {
            return SecurityError(
                host,
                &format!(
                    "The current window does not have permission to navigate the target frame to '{url}'."
                ),
            );
        }
        let url = HostValue::String(url.into());
        WithTargetGlobal(host, realm, &mut |target, global| {
            let location = target.GetProperty(&global, "location");
            if Failed(&location) {
                return location;
            }
            if replace {
                let operation = target.GetProperty(&location.value, "replace");
                if Failed(&operation) {
                    return operation;
                }
                target.CallValue(&operation.value, &location.value, std::slice::from_ref(&url))
            } else {
                target.SetProperty(&location.value, "href", &url)
            }
        })
    }
}

/// ExceptionState::ThrowDOMException(kSyntaxError) in the calling realm.
fn SyntaxError(host: &mut dyn JavaScriptHostRuntime, message: &str) -> HostResult {
    let global = host.GlobalObject();
    let constructor = host.GetProperty(&global, "DOMException");
    if constructor.Succeeded()
        && constructor.thrown.is_none()
        && host.IsConstructor(&constructor.value)
    {
        let created = host.Construct(
            &constructor.value,
            &[
                HostValue::String(message.into()),
                HostValue::String("SyntaxError".into()),
            ],
            &constructor.value,
        );
        if Failed(&created) {
            return created;
        }
        return HostResult {
            thrown: Some(created.value),
            ..Default::default()
        };
    }
    HostResult::Failure(JavaScriptExceptionKind::kSyntaxError, message)
}

impl JavaScriptNativeFunction for WindowProxyAccess {
    fn Call(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        _: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult {
        let Some(operation) = arguments.first().and_then(|value| ArgumentString(host, value)) else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "invalid WindowProxy operation",
            );
        };
        let Some(key) = arguments.get(1).and_then(|value| ArgumentString(host, value)) else {
            return Undefined();
        };
        let target = self.target.upgrade();
        let current = target.as_deref().ok_or("WindowProxy target detached").and_then(|target| {
            target.CurrentWindow().map(|window| (target, window))
        });
        let (target, (document, realm)) = match current {
            Ok(current) => current,
            // DOMWindow::closed (dom_window.cc:305-309): a WindowProxy whose
            // frame is gone reports closed.
            Err(_) if operation == "get" && key == "closed" => {
                return HostResult {
                    value: HostValue::Boolean(true),
                    ..Default::default()
                };
            }
            Err(message) => return HostResult::Failure(JavaScriptExceptionKind::kTypeError, message),
        };
        let Some(observer) = self.observer.upgrade() else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "WindowProxy caller Document detached",
            );
        };
        // BindingSecurity::ShouldAllowAccessTo (binding_security.cc:172-188).
        let same_origin = CanAccess(&observer, &document);
        let value = arguments.get(2).cloned().unwrap_or_default();
        match operation.as_str() {
            // LocalWindowProxy::SetupWindowPrototypeChain
            // (local_window_proxy.cc:409-433). WindowProxy.[[GetPrototypeOf]]
            // hides the new realm's prototype on cross-origin navigation.
            "prototype" if same_origin => WithTargetGlobal(host, &realm, &mut |target, _| {
                HostResult { value: target.GlobalPrototype(), ..Default::default() }
            }),
            "prototype" => HostResult { value: HostValue::Null(Default::default()), ..Default::default() },
            "get" => {
                if let Some(result) = Self::CrossOriginAttribute(target, host, &observer, &key) {
                    return result;
                }
                if same_origin {
                    // The backing global must not escape through globalThis
                    // or an alias of window. Return the observer's proxy.
                    let mut is_global = false;
                    let result = WithTargetGlobal(host, &realm, &mut |target, global| {
                        let result = target.GetProperty(&global, &key);
                        is_global = !Failed(&result) && target.IsSameObject(&result.value, &global);
                        result
                    });
                    if is_global {
                        return target.RelatedWindow(host, &observer, RelatedWindow::SelfWindow);
                    }
                    return result;
                }
                match key.as_str() {
                    // [CrossOrigin=(Getter,Setter)] location (window.idl):
                    // undefined asks the proxy for its cross-origin
                    // Location.
                    "location" => Undefined(),
                    // html.spec CrossOriginPropertyFallback.
                    "then" => Undefined(),
                    _ => SecurityError(host, &CrossOriginAccessMessage(&observer)),
                }
            }
            "set" => {
                if same_origin {
                    return WithTargetGlobal(host, &realm, &mut |target, global| {
                        target.SetProperty(&global, &key, &value)
                    });
                }
                // [PutForwards=href, CrossOrigin=(Getter,Setter)] location.
                if key == "location" {
                    return Self::SetLocation(target, host, &observer, &realm, &value, false);
                }
                SecurityError(host, &CrossOriginAccessMessage(&observer))
            }
            // The [CrossOrigin] operations of window.idl (postMessage,
            // focus, blur, close): the target Window's own operation on its
            // global. The caller's script stays the incumbent realm
            // (DOMWindow::postMessage's IncumbentDOMWindow).
            "call" => {
                if !matches!(key.as_str(), "postMessage" | "focus" | "blur" | "close") {
                    return SecurityError(host, &CrossOriginAccessMessage(&observer));
                }
                let rest = arguments.get(2..).unwrap_or_default().to_vec();
                WithTargetGlobal(host, &realm, &mut |target, global| {
                    let function = target.GetProperty(&global, &key);
                    if Failed(&function) {
                        return function;
                    }
                    target.CallValue(&function.value, &global, &rest)
                })
            }
            // location.idl: href's setter and replace() are the only
            // cross-origin Location members.
            "location-get" | "location-set" if same_origin => {
                WithTargetGlobal(host, &realm, &mut |target, global| {
                    let location = target.GetProperty(&global, "location");
                    if Failed(&location) {
                        return location;
                    }
                    if operation == "location-get" {
                        target.GetProperty(&location.value, &key)
                    } else {
                        target.SetProperty(&location.value, &key, &value)
                    }
                })
            }
            "location-set" if key == "href" => {
                Self::SetLocation(target, host, &observer, &realm, &value, false)
            }
            "location-replace" => Self::SetLocation(target, host, &observer, &realm, &value, true),
            "location-get" | "location-set" => {
                SecurityError(host, &CrossOriginAccessMessage(&observer))
            }
            _ => HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "invalid WindowProxy operation",
            ),
        }
    }
}

/// The WindowProxy object over `read` (the native `WindowProxyAccess`):
/// `window`, `self` and `frames` answer the proxy itself (dom_window.cc:
/// 317-345); the [CrossOrigin] operations are functions of the calling
/// realm, one per name (V8's cross-origin function cache); `location`
/// cross-origin is a Location whose only members are the `href` setter and
/// `replace()` (location.idl). Symbol keys answer undefined.
const WINDOW_PROXY_FACTORY: &str = "(read => {
  const operations = Object.create(null);
  for (const name of ['postMessage', 'focus', 'blur', 'close']) {
    operations[name] = { [name](...args) { return read('call', name, ...args); } }[name];
  }
  const replace = { replace(url) { return read('location-replace', 'replace', url); } }.replace;
  const location = new Proxy({}, {
    get(_, key) {
      if (key === 'replace') return replace;
      if (typeof key === 'symbol' || key === 'then') return undefined;
      return read('location-get', key);
    },
    set(_, key, value) { read('location-set', key, value); return true; }
  });
  let proxy;
  proxy = new Proxy({}, {
    getPrototypeOf() { return read('prototype', ''); },
    get(_, key) {
      if (key === 'window' || key === 'self' || key === 'frames') return proxy;
      if (typeof key === 'symbol') return undefined;
      if (key in operations) return operations[key];
      if (key === 'location') {
        const value = read('get', key);
        return value === undefined ? location : value;
      }
      return read('get', key);
    },
    set(_, key, value) { read('set', key, value); return true; }
  });
  return proxy;
})";

/// WindowProxy creation for a frame (script_controller.cc WindowProxy,
/// local_window_proxy.cc): a Proxy over the native access function, with
/// stable Frame identity across Document commits. Its traps forward to the
/// frame's current Window (`target`), where `observer`'s origin is checked.
/// The proxy and its functions belong to the realm `host` runs, which is
/// `observer`'s Window's.
pub fn CreateWindowProxy(
    host: &mut dyn JavaScriptHostRuntime,
    target: Rc<dyn WindowProxyTarget>,
    observer: Weak<dyn IDocumentEngine>,
) -> HostResult {
    let native = host.CreateNativeFunction(Rc::new(WindowProxyAccess {
        target: Rc::downgrade(&target),
        observer,
    }));
    if !native.Succeeded() {
        return native;
    }
    let factory = host.EvaluateClassicScript(
        &WINDOW_PROXY_FACTORY.encode_utf16().collect::<Vec<_>>(),
        "browser:window-proxy",
    );
    if !factory.Succeeded() {
        return factory;
    }
    host.CallValue(&factory.value, &HostValue::default(), &[native.value])
}

/// A frame's WindowProxyManager (core/frame/window_proxy_manager.h): the
/// frame's WindowProxy, created lazily on first access and kept across
/// Document commits (LocalWindowProxy survives navigation;
/// script_controller.cc WindowProxy(world)). V8 has one global proxy per
/// frame and checks the accessing context on every access; a Rechrom proxy
/// is script of the realm that created it and checks the Document it was
/// created for, so the manager keeps one proxy per accessing Document. The
/// frame owns it; each of its Windows holds it so the Agent can recognise
/// a proxy as the Window's view (DOMWindow::Wrap).
#[derive(Default)]
pub struct WindowProxyManager {
    proxies: std::cell::RefCell<Vec<(Weak<dyn IDocumentEngine>, HostValue)>>,
}

impl WindowProxyManager {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// The frame's first live WindowProxy, once created.
    pub fn Proxy(&self) -> Option<HostValue> {
        self.proxies
            .borrow()
            .iter()
            .find(|(observer, _)| observer.strong_count() > 0)
            .map(|(_, proxy)| proxy.clone())
    }

    /// Every live WindowProxy of the frame (one per accessing Document).
    pub fn Proxies(&self) -> Vec<HostValue> {
        self.proxies
            .borrow()
            .iter()
            .filter(|(observer, _)| observer.strong_count() > 0)
            .map(|(_, proxy)| proxy.clone())
            .collect()
    }

    /// WindowProxyManager::GetWindowProxy: the proxy `observer` already
    /// has, or a new one over `target` (the frame's current Window) in the
    /// realm `host` runs.
    pub fn GetWindowProxy(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        target: Rc<dyn WindowProxyTarget>,
        observer: Weak<dyn IDocumentEngine>,
    ) -> HostResult {
        let existing = {
            let mut proxies = self.proxies.borrow_mut();
            proxies.retain(|(known, _)| known.strong_count() > 0);
            proxies
                .iter()
                .find(|(known, _)| known.ptr_eq(&observer))
                .map(|(_, proxy)| proxy.clone())
        };
        if let Some(proxy) = existing {
            return HostResult {
                value: proxy,
                ..Default::default()
            };
        }
        let result = CreateWindowProxy(host, target, observer.clone());
        if result.Succeeded() {
            self.proxies
                .borrow_mut()
                .push((observer, result.value.clone()));
        }
        result
    }

    /// WindowProxyManager::ClearForClose: the frame was detached.
    pub fn Clear(&self) {
        self.proxies.borrow_mut().clear();
    }
}

/// HTMLFrameOwnerElement::contentDocument (html_frame_owner_element.cc
/// getContentDocument): the frame's current Document when `observer` may
/// access it (SecurityOrigin::CanAccess), read from the Window's realm;
/// null otherwise.
pub fn ContentDocument(
    host: &mut dyn JavaScriptHostRuntime,
    observer: &Rc<dyn IDocumentEngine>,
    document: &Rc<dyn IDocumentEngine>,
    realm: &JavaScriptRealm,
) -> HostResult {
    if !CanAccess(observer, document) {
        return HostResult {
            value: HostValue::Null(Default::default()),
            ..Default::default()
        };
    }
    let mut result = HostResult::default();
    if let Err(error) = host.WithRealm(realm, &mut |host| {
        let global = host.GlobalObject();
        result = host.GetProperty(&global, "document");
    }) {
        return HostResult {
            exception: Some(error),
            ..Default::default()
        };
    }
    result
}
