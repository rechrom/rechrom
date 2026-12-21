//! URLPattern ([Exposed=(Window,Worker)], Blink core/url_pattern at
//! 6c1d401f) in the worker realm: the natives under the bootstrap part
//! `worker_url_pattern.js`, over the same [`crate::url_pattern::URLPattern`]
//! the Window binds.
//!
//! The part converts the arguments (Web IDL overload resolution, the
//! URLPatternInput union and the dictionaries) and calls
//! `__workerURLPattern(operation, ...)`:
//!
//! - `create, withBaseURL, baseURL, ignoreCase, ...input`: the
//!   constructor; returns `[id, protocol, username, password, hostname,
//!   port, pathname, search, hash, hasRegExpGroups]`.
//! - `test, id, hasBaseURL, baseURL, ...input` / `exec, ...`: a boolean, or
//!   the URLPatternResult dictionary (null without a match).
//! - `release, id`: the script object was collected.
//!
//! An input is `0, string` or `1, protocol, username, password, hostname,
//! port, pathname, search, hash, baseURL` (each a string or undefined for
//! an absent member). The component expressions run on the worker realm's
//! intrinsic RegExp, which the part registers as the `urlpatternregexp`
//! entry point.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull,
};

use crate::url_pattern::binding::ResultValue;
use crate::url_pattern::component::URLPatternOptions;
use crate::url_pattern::script_regexp::ScriptRegexpRunner;
use crate::url_pattern::{URLPattern, URLPatternInit, URLPatternInput};

/// The worker's URLPatterns by id (their script objects hold the ids).
#[derive(Default)]
pub struct WorkerURLPatterns {
    patterns: RefCell<HashMap<u64, URLPattern>>,
    next_id: Cell<u64>,
}

fn Value(value: HostValue) -> HostResult {
    HostResult {
        value,
        ..Default::default()
    }
}

fn TypeError(prefix: &str, message: &str) -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, format!("{prefix}: {message}"))
}

// A string argument, or `None` for undefined (an absent member).
fn OptionalText(value: Option<&HostValue>) -> Option<String> {
    match value? {
        HostValue::String(text) => Some(text.clone()),
        HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
        _ => None,
    }
}

fn Flag(value: Option<&HostValue>) -> bool {
    matches!(value, Some(HostValue::Boolean(true)))
}

fn Id(value: Option<&HostValue>) -> Option<u64> {
    match value? {
        HostValue::Number(number) if number.is_finite() && *number >= 0.0 => Some(*number as u64),
        _ => None,
    }
}

// The encoded URLPatternInput at the start of `args`.
fn Input(args: &[HostValue]) -> URLPatternInput {
    match args.first() {
        Some(HostValue::Number(kind)) if *kind == 1.0 => {
            let member = |index: usize| OptionalText(args.get(1 + index));
            URLPatternInput::Init(URLPatternInit {
                protocol: member(0),
                username: member(1),
                password: member(2),
                hostname: member(3),
                port: member(4),
                pathname: member(5),
                search: member(6),
                hash: member(7),
                baseURL: member(8),
            })
        }
        _ => URLPatternInput::String(OptionalText(args.get(1)).unwrap_or_default()),
    }
}

impl WorkerURLPatterns {
    /// One `__workerURLPattern` call; `regexp` is the realm's registered
    /// `urlpatternregexp` entry point.
    pub fn Invoke(
        &self,
        regexp: Option<JavaScriptFunction>,
        runtime: &mut dyn JavaScriptHostRuntime,
        args: &[HostValue],
    ) -> HostResult {
        let operation = OptionalText(args.first()).unwrap_or_default();
        let mut regexp = ScriptRegexpRunner::new(regexp, runtime);
        match operation.as_str() {
            // url_pattern.cc:372-465 the constructors.
            "create" => {
                const PREFIX: &str = "Failed to construct 'URLPattern'";
                let with_base_url = Flag(args.get(1));
                let base_url = OptionalText(args.get(2)).unwrap_or_default();
                let options = URLPatternOptions {
                    ignore_case: Flag(args.get(3)),
                };
                let input = Input(args.get(4..).unwrap_or(&[]));
                let created = if with_base_url {
                    URLPattern::CreateWithBaseURL(&input, Some(&base_url), &options, &mut regexp)
                } else {
                    URLPattern::Create(&input, &options, &mut regexp)
                };
                let pattern = match created {
                    Ok(pattern) => pattern,
                    Err(message) => return TypeError(PREFIX, &message),
                };
                let id = self.next_id.get() + 1;
                self.next_id.set(id);
                let mut values = vec![HostValue::Number(id as f64)];
                values.extend(
                    [
                        pattern.protocol(),
                        pattern.username(),
                        pattern.password(),
                        pattern.hostname(),
                        pattern.port(),
                        pattern.pathname(),
                        pattern.search(),
                        pattern.hash(),
                    ]
                    .into_iter()
                    .map(HostValue::String),
                );
                values.push(HostValue::Boolean(pattern.hasRegExpGroups()));
                self.patterns.borrow_mut().insert(id, pattern);
                Value(HostValue::Array(values))
            }
            // url_pattern.cc:579-607 test / exec.
            "test" | "exec" => {
                let prefix = format!("Failed to execute '{operation}' on 'URLPattern'");
                let patterns = self.patterns.borrow();
                let Some(pattern) = Id(args.get(1)).and_then(|id| patterns.get(&id)) else {
                    return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
                };
                let base_url = if Flag(args.get(2)) {
                    Some(OptionalText(args.get(3)).unwrap_or_default())
                } else {
                    None
                };
                let input = Input(args.get(4..).unwrap_or(&[]));
                if operation == "test" {
                    match pattern.test(&input, base_url.as_deref(), &mut regexp) {
                        Ok(matched) => Value(HostValue::Boolean(matched)),
                        Err(message) => TypeError(&prefix, &message),
                    }
                } else {
                    match pattern.exec(&input, base_url.as_deref(), &mut regexp) {
                        Ok(Some(result)) => Value(ResultValue(&result)),
                        Ok(None) => Value(HostValue::Null(JavaScriptNull)),
                        Err(message) => TypeError(&prefix, &message),
                    }
                }
            }
            // The URLPattern object was collected.
            "release" => {
                if let Some(id) = Id(args.get(1)) {
                    self.patterns.borrow_mut().remove(&id);
                }
                HostResult::default()
            }
            _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
        }
    }

    /// WorkerGlobalScope::Dispose: the patterns go with the realm.
    pub fn Clear(&self) {
        self.patterns.borrow_mut().clear();
    }
}
