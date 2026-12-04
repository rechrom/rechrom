//! EventTarget behind the generated `EventTargetImpl`
//! (idl/event_target.idl). The listener options unions are resolved here
//! with the generated AddEventListenerOptions / EventListenerOptions
//! readers (event_target.cc:533-564, 737-758); the listener records
//! themselves are created and removed by the facade, which owns the
//! listener-target table, the callback references and AbortSignal
//! (`bindings::EventTargetBindingHost`).

use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostValue, JavaScriptFunction};
use webapi_bindings::idl::{
    DOMString, FromIDLValue, IDLContext, IDLException, IDLOperation, IDLResult,
};

use crate::bindings::{EventTargetBindingHost, ListenerOptions};
use crate::idl;

/// The receiver of one generated EventTarget member: wrapper `receiver`
/// (0: the Window; also 0 for the constructor) of the realm `host`.
pub struct EventTargetBinding<'a, H: EventTargetBindingHost + ?Sized> {
    host: &'a mut H,
    receiver: HostObjectId,
}

impl<'a, H: EventTargetBindingHost + ?Sized> EventTargetBinding<'a, H> {
    pub fn new(host: &'a mut H, receiver: HostObjectId) -> Self {
        Self { host, receiver }
    }
}

/// Web IDL 3.2.24 union conversion of `(Options or boolean)`: undefined,
/// null and objects are the dictionary, other primitives the boolean. The
/// bootstrap wrapper has already turned an object into a Record.
fn IsBooleanBranch(value: &HostValue) -> bool {
    matches!(
        value,
        HostValue::Boolean(_)
            | HostValue::Number(_)
            | HostValue::String(_)
            | HostValue::String16(_)
    )
}

fn OptionsContext(member: &'static str, type_name: &'static str) -> IDLContext {
    IDLContext {
        interface: "EventTarget",
        member,
        operation: IDLOperation::Call,
        argument: 3,
        type_name,
    }
}

/// event_target.cc:533-564: `(AddEventListenerOptions or boolean)` as the
/// resolved options.
fn AddOptions(options: Option<HostValue>) -> IDLResult<ListenerOptions> {
    let undefined = HostValue::Undefined(javascript::javascript_runtime::JavaScriptUndefined);
    let value = options.unwrap_or(undefined);
    let context = OptionsContext("addEventListener", "AddEventListenerOptions");
    if IsBooleanBranch(&value) {
        return Ok(ListenerOptions {
            capture: bool::FromIDLValue(&value, &context)?,
            ..Default::default()
        });
    }
    let options = idl::AddEventListenerOptions::FromIDLValue(&value, &context)?;
    // The AbortSignal crosses as the raw member value: a retained native
    // reference keeps lending its owner (a signal of another host
    // namespace) to the facade's brand check.
    let signal = options
        .signal
        .and_then(|_| webapi_bindings::idl::DictionaryMember(&value, "signal").cloned());
    Ok(ListenerOptions {
        capture: options.capture,
        once: Some(options.once),
        passive: options.passive,
        signal,
    })
}

/// event_target.cc:737-758: `(EventListenerOptions or boolean)` as the
/// capture flag.
fn RemoveCapture(options: Option<HostValue>) -> IDLResult<bool> {
    let undefined = HostValue::Undefined(javascript::javascript_runtime::JavaScriptUndefined);
    let value = options.unwrap_or(undefined);
    let context = OptionsContext("removeEventListener", "EventListenerOptions");
    if IsBooleanBranch(&value) {
        return bool::FromIDLValue(&value, &context);
    }
    Ok(idl::EventListenerOptions::FromIDLValue(&value, &context)?.capture)
}

// cpp: third_party/blink/renderer/core/dom/events/event_target.{h,cc}
impl<H: EventTargetBindingHost + ?Sized> idl::EventTargetImpl for EventTargetBinding<'_, H> {
    // event_target.cc:533-564. A null listener adds nothing
    // (JSEventListener::CreateOrNull, AddEventListenerInternal).
    fn addEventListener(
        &mut self,
        kind: DOMString,
        listener: Option<JavaScriptFunction>,
        options: Option<HostValue>,
    ) -> IDLResult<()> {
        let options = AddOptions(options)?;
        let Some(listener) = listener else {
            return Ok(());
        };
        self.host
            .AddEventListener(self.receiver, &kind.ToText(), listener, options)
    }
    // event_target.cc:737-758
    fn removeEventListener(
        &mut self,
        kind: DOMString,
        listener: Option<JavaScriptFunction>,
        options: Option<HostValue>,
    ) -> IDLResult<()> {
        let capture = RemoveCapture(options)?;
        let Some(listener) = listener else {
            return Ok(());
        };
        self.host
            .RemoveEventListener(self.receiver, &kind.ToText(), listener, capture)
    }
    // event_target.cc:841 dispatchEventForBindings calls listeners, so it
    // runs as the facade's dispatchEvent continuation once the bindings
    // borrow is released (`DOMJavaScriptBindings::PrepareInvocation`), never
    // as this synchronous host call.
    fn dispatchEventForBindings(&mut self, _event: HostObjectRef) -> IDLResult<bool> {
        Err(IDLException::NotImplemented)
    }
    // event_target.cc EventTarget::Create (a generic EventTargetImpl).
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        self.host.CreateEventTarget()
    }
}
