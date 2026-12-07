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
        if !CanAccess(&observer, &document) {
            if operation.as_str() == "get" && key == "closed" {
                return HostResult {
                    value: HostValue::Boolean(false),
                    ..Default::default()
                };
            }
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "blocked cross-origin Window access",
            );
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
