//! WindowProxy access to another frame's Window (core/frame/dom_window.cc,
//! RemoteDOMWindow / LocalDOMWindow cross-origin access): the proxy forwards
//! each property get and set to the frame's current Window, checking the
//! caller Document's origin there.
#![allow(non_snake_case)]

use document::DocumentEngine;
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
    JavaScriptNativeFunction, JavaScriptRealm,
};
use std::rc::{Rc, Weak};

/// The frame a WindowProxy names: its current Window's Document and realm.
pub trait WindowProxyTarget {
    /// The current Window, or the failure message a detached proxy or a
    /// frame without a Window reports.
    fn CurrentWindow(&self) -> Result<(Rc<DocumentEngine>, JavaScriptRealm), &'static str>;
}

/// SecurityOrigin::CanAccess between two Documents.
pub fn CanAccess(observer: &DocumentEngine, target: &DocumentEngine) -> bool {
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

/// Window operation `name` of the Window whose realm is `realm`, bound to
/// that Window's global (the operation a WindowProxy's [[Get]] returns).
fn BoundWindowOperation(
    host: &mut dyn JavaScriptHostRuntime,
    realm: &JavaScriptRealm,
    name: &str,
) -> HostResult {
    let mut result = HostResult::default();
    if let Err(error) = host.WithRealm(realm, &mut |target| {
        let global = target.GlobalObject();
        let operation = target.GetProperty(&global, name);
        if !operation.Succeeded() || operation.thrown.is_some() {
            result = operation;
            return;
        }
        let bind = target.GetProperty(&operation.value, "bind");
        if !bind.Succeeded() || bind.thrown.is_some() {
            result = bind;
            return;
        }
        result = target.CallValue(&bind.value, &operation.value, &[global]);
    }) {
        return HostResult {
            exception: Some(error),
            ..Default::default()
        };
    }
    result
}

/// The native read/write function behind one WindowProxy, for the
/// `observer` Document that created it.
pub struct WindowProxyAccess {
    pub target: Rc<dyn WindowProxyTarget>,
    pub observer: Weak<DocumentEngine>,
}

impl JavaScriptNativeFunction for WindowProxyAccess {
    fn Call(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        _: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult {
        let (document, realm) = match self.target.CurrentWindow() {
            Ok(window) => window,
            Err(message) => return HostResult::Failure(JavaScriptExceptionKind::kTypeError, message),
        };
        let Some(operation) = arguments.first().and_then(|value| ArgumentString(host, value)) else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "invalid WindowProxy operation",
            );
        };
        let Some(key) = arguments.get(1).and_then(|value| ArgumentString(host, value)) else {
            return HostResult::default();
        };
        let Some(observer) = self.observer.upgrade() else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "WindowProxy caller Document detached",
            );
        };
        // The cross-origin operations of window.idl ([CrossOrigin]
        // postMessage, focus, blur, close; html.spec CrossOriginProperties):
        // the Window's own operation, bound to its global so the generated
        // receiver check (idlGlobalReceiver) accepts the call made through
        // this proxy. The operation sees the caller as its incumbent realm
        // (DOMWindow::postMessage's IncumbentDOMWindow).
        if operation.as_str() == "get"
            && matches!(key.as_str(), "postMessage" | "focus" | "blur" | "close")
        {
            return BoundWindowOperation(host, &realm, &key);
        }
        if !CanAccess(&observer, &document) {
            if operation.as_str() == "get" && key == "closed" {
                return HostResult {
                    value: HostValue::Boolean(false),
                    ..Default::default()
                };
            }
            // DOMWindow::length ([CrossOrigin], dom_window.cc:311-315): the
            // frame's child count, readable cross-origin.
            if operation.as_str() != "get" || key != "length" {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "blocked cross-origin Window access",
                );
            }
        }
        let mut result = HostResult::default();
        if let Err(error) = host.WithRealm(&realm, &mut |host| {
            let global = host.GlobalObject();
            result = if operation.as_str() == "set" {
                host.SetProperty(&global, &key, arguments.get(2).unwrap_or(&HostValue::default()))
            } else {
                host.GetProperty(&global, &key)
            };
        }) {
            return HostResult {
                exception: Some(error),
                ..Default::default()
            };
        }
        result
    }
}

/// WindowProxy creation for a frame (script_controller.cc WindowProxy,
/// local_window_proxy.cc): a Proxy over the native access function, with
/// stable Frame identity across Document commits. Its traps forward to the
/// frame's current Window (`target`), where `observer`'s origin is checked;
/// `window`, `self` and `frames` answer the proxy itself.
pub fn CreateWindowProxy(
    host: &mut dyn JavaScriptHostRuntime,
    target: Rc<dyn WindowProxyTarget>,
    observer: Weak<DocumentEngine>,
) -> HostResult {
    let native = host.CreateNativeFunction(Rc::new(WindowProxyAccess { target, observer }));
    if !native.Succeeded() {
        return native;
    }
    let factory = host.EvaluateClassicScript(&"(read => { let proxy; proxy = new Proxy({}, { get(_, key) { if (key === 'window' || key === 'self' || key === 'frames') return proxy; return read('get', key); }, set(_, key, value) { return read('set', key, value); } }); return proxy; })".encode_utf16().collect::<Vec<_>>(), "browser:window-proxy");
    if !factory.Succeeded() {
        return factory;
    }
    host.CallValue(&factory.value, &HostValue::default(), &[native.value])
}

/// A frame's WindowProxyManager (core/frame/window_proxy_manager.h): the one
/// WindowProxy of the frame's main world, created lazily on first access
/// and kept across Document commits (LocalWindowProxy survives
/// navigation; script_controller.cc WindowProxy(world)). The frame owns it;
/// each of its Windows holds it so the Agent can recognise the proxy as the
/// Window's view (DOMWindow::Wrap).
#[derive(Default)]
pub struct WindowProxyManager {
    proxy: std::cell::RefCell<Option<HostValue>>,
}

impl WindowProxyManager {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// The frame's WindowProxy, once created.
    pub fn Proxy(&self) -> Option<HostValue> {
        self.proxy.borrow().clone()
    }

    /// WindowProxyManager::GetWindowProxy: the existing proxy, or a new one
    /// over `target` (the frame's current Window) for `observer`.
    pub fn GetWindowProxy(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        target: Rc<dyn WindowProxyTarget>,
        observer: Weak<DocumentEngine>,
    ) -> HostResult {
        if let Some(proxy) = self.Proxy() {
            return HostResult {
                value: proxy,
                ..Default::default()
            };
        }
        let result = CreateWindowProxy(host, target, observer);
        if result.Succeeded() {
            *self.proxy.borrow_mut() = Some(result.value.clone());
        }
        result
    }

    /// WindowProxyManager::ClearForClose: the frame was detached.
    pub fn Clear(&self) {
        self.proxy.borrow_mut().take();
    }
}

/// HTMLFrameOwnerElement::contentDocument (html_frame_owner_element.cc
/// getContentDocument): the frame's current Document when `observer` may
/// access it (SecurityOrigin::CanAccess), read from the Window's realm;
/// null otherwise.
pub fn ContentDocument(
    host: &mut dyn JavaScriptHostRuntime,
    observer: &DocumentEngine,
    document: &DocumentEngine,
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
