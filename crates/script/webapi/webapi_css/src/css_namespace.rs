//! The CSS namespace (Blink core/css/css.idl, dom_window_css.cc at
//! 6c1d401f) behind the generated `CSSImpl`: `CSS.supports(property,
//! value)`, `CSS.supports(conditionText)` and `CSS.escape(ident)`. The
//! generated bootstrap installs the namespace object; its operations cross
//! as `__idlStatic` calls the facade dispatches with [`DispatchCSS`].

use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult};

/// DOMWindowCSS: the namespace's operations hold no state.
pub struct DOMWindowCSS;

// cpp: third_party/blink/renderer/core/css/dom_window_css.cc
impl crate::idl::CSSImpl for DOMWindowCSS {
    /// dom_window_css.cc:43-74 DOMWindowCSS::supports(property, value).
    fn supports(&mut self, property: DOMString, value: DOMString) -> IDLResult<bool> {
        Ok(style::CSSSupportsPropertyValue(&property.ToText(), &value.ToText()))
    }
    /// dom_window_css.cc:76-79 DOMWindowCSS::supports(condition_text).
    fn supports_1(&mut self, condition_text: DOMString) -> IDLResult<bool> {
        Ok(style::CSSSupportsCondition(&condition_text.ToText()))
    }
    /// dom_window_css.cc:81-85 DOMWindowCSS::escape: SerializeIdentifier.
    fn escape(&mut self, ident: DOMString) -> IDLResult<DOMString> {
        let ident = foundation::String::from_utf16(&ident.ToUnits());
        let escaped = style::css_markup::SerializeIdentifier(&ident, false);
        Ok(DOMString::FromUnits(escaped.Span16().unwrap_or_default()))
    }
}

/// Dispatch one generated CSS namespace operation (`__idlStatic`).
pub fn DispatchCSS(member: &str, arguments: &[HostValue]) -> Option<HostResult> {
    crate::idl::DispatchCSS(&mut DOMWindowCSS, IDLOperation::Call, member, arguments)
}
