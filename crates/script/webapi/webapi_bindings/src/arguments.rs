//! Host-call argument readers (moved from
//! crates/script/webapi/webapi/src/window_bindings.rs).

use javascript::javascript_runtime::{HostValue, JavaScriptFunction};
use std::time::Duration;

pub fn text_arg(args: &[HostValue], i: usize) -> Option<&str> {
    if let Some(HostValue::String(s)) = args.get(i) {
        Some(s)
    } else {
        None
    }
}
pub fn function_arg(args: &[HostValue], i: usize) -> Option<JavaScriptFunction> {
    if let Some(HostValue::JavaScriptFunction(f)) = args.get(i) {
        Some(f.clone())
    } else {
        None
    }
}
pub fn milliseconds(n: f64) -> Duration {
    Duration::from_millis(n.max(0.0) as u64)
}

/// Web IDL observable array writes (observable_array_exotic_object_handler.h:
/// 405-433, 449-528). The generated setter passes null for a converted
/// sequence or an index for a single change, then the CEReactions flag.
/// A length change and deleting the last item both truncate the list.
pub enum ObservableArrayMutation<'a> {
    Replace(&'a [HostValue]),
    Set(usize, &'a HostValue),
    Truncate(usize),
}

impl<'a> ObservableArrayMutation<'a> {
    pub fn FromArguments(args: &'a [HostValue]) -> Option<Self> {
        match args {
            [HostValue::Null(_), _, items @ ..] => Some(Self::Replace(items)),
            [HostValue::Number(i), _, value] => Some(Self::Set(*i as usize, value)),
            [HostValue::Number(n), _] => Some(Self::Truncate(*n as usize)),
            _ => None,
        }
    }
}
