// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: bindings/core/v8/script_promise{,_resolver,_property}.{h,cc}.
// VM-neutral stack invocation belongs to the shared bindings root; navigation
// adds only its native class projection, never a stored runtime service.
use crate::core::navigation_api::navigation_history_entry::NavigationHistoryEntryOwner;
pub use interaction_event_dispatch::bindings::script_invocation::*;
use std::rc::Rc;
/// The NavigationHistoryEntry wrapper value (or null) a navigation promise
/// resolves with.
pub fn HistoryEntryValue(
    invocation: &dyn ScriptInvocation,
    entry: Option<Rc<NavigationHistoryEntryOwner>>,
) -> Value {
    entry.map_or_else(|| invocation.Null(), |entry| invocation.NativeObjectValue(entry))
}
