//! ScriptRegexp (platform/bindings/script_regexp.h / .cc at 6c1d401f) as
//! URLPattern uses it: a component's generated regular expression compiled
//! by the realm's ECMAScript RegExp with the `v` (unicodeSets) flag, plus
//! `i` for URLPatternOptions.ignoreCase (url_pattern_component.cc:278-283),
//! and matched from index 0 with its capture values
//! (ScriptRegexp::Match's `group_list`).
//!
//! Blink compiles through V8 directly. Rechrom's realm runs QuickJS, so the
//! bootstrap captures the realm's intrinsic RegExp before author script
//! (`__urlPatternRegExp` in webapi_bindings' idl_runtime.js for a Window,
//! the `urlpatternregexp` entry point of the worker bootstrap) and this
//! runner calls it with the current runtime: `(0, source, ignoreCase)`
//! answers whether the expression compiles, `(1, source, ignoreCase,
//! input)` the capture values (a group that did not participate is
//! undefined) of a match at index 0, or null. The realm function caches
//! the compiled RegExp per source and flags, as Blink keeps one
//! ScriptRegexp per Component.

use javascript::javascript_runtime::{HostValue, JavaScriptFunction, JavaScriptHostRuntime};

/// The realm's RegExp, lent with the runtime of the current host call.
pub struct ScriptRegexpRunner<'a, 'r> {
    function: Option<JavaScriptFunction>,
    runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
}

impl<'a, 'r> ScriptRegexpRunner<'a, 'r> {
    /// `function` is the bootstrap's captured RegExp function; `None` when
    /// the realm never registered it (every expression is then invalid).
    pub fn new(function: Option<JavaScriptFunction>, runtime: &'a mut (dyn JavaScriptHostRuntime + 'r)) -> Self {
        Self { function, runtime }
    }

    fn Call(&mut self, arguments: &[HostValue]) -> Option<HostValue> {
        let function = self.function.clone()?;
        let result = self.runtime.CallValue(
            &HostValue::JavaScriptFunction(function),
            &HostValue::default(),
            arguments,
        );
        if result.thrown.is_some() || result.exception.is_some() {
            return None;
        }
        Some(result.value)
    }

    /// ScriptRegexp::IsValid of `new RegExp(source, ignore_case ? "vi" :
    /// "v")`.
    pub fn IsValid(&mut self, source: &str, ignore_case: bool) -> bool {
        let Some(value) = self.Call(&[
            HostValue::Number(0.0),
            HostValue::String(source.to_owned()),
            HostValue::Boolean(ignore_case),
        ]) else {
            return false;
        };
        match value {
            HostValue::Boolean(valid) => valid,
            other => self.runtime.ToBoolean(&other),
        }
    }

    /// ScriptRegexp::Match(input, 0, nullptr, &group_list) == 0: the
    /// capture values of a match starting at index 0 (`None` for a group
    /// that did not participate), or `None` when there is no such match.
    pub fn Match(&mut self, source: &str, ignore_case: bool, input: &str) -> Option<Vec<Option<String>>> {
        let value = self.Call(&[
            HostValue::Number(1.0),
            HostValue::String(source.to_owned()),
            HostValue::Boolean(ignore_case),
            HostValue::String(input.to_owned()),
        ])?;
        if self.runtime.IsNull(&value) || self.runtime.IsUndefined(&value) {
            return None;
        }
        if let HostValue::Array(items) = &value {
            return Some(items.iter().map(|item| self.Text(item)).collect());
        }
        let length = self.runtime.GetProperty(&value, "length").value;
        let length = match length {
            HostValue::Number(length) => length,
            other => match self.runtime.ToNumber(&other).value {
                HostValue::Number(length) => length,
                _ => 0.0,
            },
        };
        let length = if length.is_finite() && length > 0.0 { length as usize } else { 0 };
        let mut groups = Vec::with_capacity(length);
        for index in 0..length {
            let item = self.runtime.GetProperty(&value, &index.to_string()).value;
            groups.push(self.Text(&item));
        }
        Some(groups)
    }

    // A capture value: its text, or `None` for undefined.
    fn Text(&mut self, value: &HostValue) -> Option<String> {
        match value {
            HostValue::Undefined(_) | HostValue::Null(_) => None,
            HostValue::String(text) => Some(text.clone()),
            HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
            other => {
                if self.runtime.IsUndefined(other) || self.runtime.IsNull(other) {
                    return None;
                }
                self.runtime
                    .PrimitiveString(other)
                    .map(|units| String::from_utf16_lossy(&units))
            }
        }
    }
}
