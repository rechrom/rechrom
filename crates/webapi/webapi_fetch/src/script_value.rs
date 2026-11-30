//! Script values a native wrapper retains (abort reasons, navigation state
//! and info, policy callbacks). A value starts rooted and becomes a weak
//! reference once the owning wrapper's trace publishes it to the engine
//! graph (Blink TraceWrapperV8Reference held by a ScriptWrappable).

use interaction::dispatch::bindings::script_invocation::{ScriptValue, Value};
use javascript::javascript_runtime::{HostValue, WeakJavaScriptValue};
use std::{any::Any, cell::RefCell, rc::Rc};

enum StoredValue {
    Rooted(HostValue),
    Traced(WeakJavaScriptValue),
}
struct NativeScriptValue(RefCell<StoredValue>);
impl ScriptValue for NativeScriptValue {}

/// Wrap a host value as a rooted native script value.
pub fn value(host: HostValue) -> Value {
    Rc::new(NativeScriptValue(RefCell::new(StoredValue::Rooted(host))))
}

/// The live host value behind a native script value.
pub fn host(value: &Value) -> HostValue {
    match &*(value.as_ref() as &dyn Any)
        .downcast_ref::<NativeScriptValue>()
        .expect("native abort script value")
        .0
        .borrow()
    {
        StoredValue::Rooted(value) => value.clone(),
        StoredValue::Traced(value) => {
            HostValue::JavaScriptValue(value.Upgrade().expect("traced AbortSignal reason"))
        }
    }
}

/// Replace the root once the owner's trace edge retains the value.
/// `expectation` is the panic message when `value` is not a native script
/// value.
pub fn SetTraced(value: &Value, weak: WeakJavaScriptValue, expectation: &str) {
    *(value.as_ref() as &dyn Any)
        .downcast_ref::<NativeScriptValue>()
        .expect(expectation)
        .0
        .borrow_mut() = StoredValue::Traced(weak);
}
