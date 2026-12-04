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
