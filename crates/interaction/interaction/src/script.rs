//! WebAPI topic: the bindings-side script values Interaction's Events and
//! EventTargets carry (Blink bindings/core/v8 ScriptValue, ScriptPromise,
//! SerializedScriptValue and the JSBasedEventListener invocation; crate
//! `interaction_event_dispatch`, `bindings`).
//!
//! Each item is listed by name; this topic never re-exports a whole crate.

pub use interaction_event_dispatch::bindings::script_invocation::{
    NativeMicrotask, PendingActivityEpoch, PendingActivityMayHaveChanged, PromiseReaction,
    ScriptExceptionMessage, ScriptInvocation, ScriptNativeObject, ScriptPromise,
    ScriptPromiseCapability, ScriptSourceLocation, ScriptValue, SerializedScriptValue, Value,
};
// bindings/core/v8/js_based_event_listener.h: its free `Invoke` is named
// through the module (one Blink file).
pub use interaction_event_dispatch::bindings::js_based_event_listener;
pub use interaction_event_dispatch::bindings::js_based_event_listener::{
    CurrentEventScope, JSListenerInvocation, ScriptState,
};
