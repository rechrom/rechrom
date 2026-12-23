//! Window.postMessage (window.idl, a host member of the generated Window):
//! DOMWindow::postMessage and DoPostMessage (core/frame/dom_window.cc:
//! 429-459, 971-1126 at 6c1d401f) on this Window, the target. The message
//! is serialized in the calling invocation (SerializedScriptValue, the
//! realm's structured serialization), the target origin is computed
//! synchronously (PostMessageHelper::GetTargetOrigin's SyntaxError), and the
//! MessageEvent is scheduled on this Window's posted-message task source
//! (`WindowFetch::ScheduleWindowPostMessage`, LocalDOMWindow::
//! SchedulePostMessage). The incumbent Window (the source) comes from the
//! Page's frame door (`DOMBindingsHost::read_post_message_source`).
//!
//! The transfer list moves MessagePorts (their channels are entangled with
//! new ports of the target Window, the event's ports) and ArrayBuffers
//! (detached into the serialized message), as PostMessageHelper::
//! SerializeMessageByMove and MessagePort::DisentanglePorts do.
//!
//! Not supported: includeUserActivation and capability delegation.
use super::*;
use webapi_fetch::window_fetch::WindowFetch;
use webapi_fetch::wrapper_store::FetchExecutionContext;

/// A DOMException the generated wrapper's idlRaise throws.
fn Raise(name: &str, message: String) -> HostResult {
    HostResult {
        value: HostValue::Record(vec![
            ("exceptionName".into(), HostValue::String(name.into())),
            ("message".into(), HostValue::String(message)),
        ]),
        ..Default::default()
    }
}

/// The items of an optional `sequence<object>` on the structured wire
/// (`1, count, 0, item, 0, item, ...`; nothing when the sequence is
/// missing).
fn StructuredSequenceItems(tail: &[HostValue]) -> Vec<HostValue> {
    match tail {
        [HostValue::Number(tag), HostValue::Number(count), items @ ..] if *tag == 1.0 => items
            .chunks(2)
            .take(*count as usize)
            .filter_map(|item| match item {
                [HostValue::Number(converted), item] if *converted == 0.0 => Some(item.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// One generated postMessage call's arguments after the receiver: the
/// overload index, then the overload's wire.
struct PostMessageArguments {
    message: HostValue,
    target_origin: HostValue,
    transfer: Vec<HostValue>,
}

fn ReadArguments(arguments: &[HostValue]) -> Option<PostMessageArguments> {
    match arguments {
        // postMessage(any message, USVString targetOrigin, optional
        // sequence<object> transfer = []).
        [HostValue::Number(index), message, target_origin, tail @ ..] if *index == 0.0 => {
            Some(PostMessageArguments {
                message: message.clone(),
                target_origin: target_origin.clone(),
                transfer: StructuredSequenceItems(tail),
            })
        }
        // postMessage(any message, optional WindowPostMessageOptions
        // options = {}): the dictionary's members in their wire order
        // (transfer's presence, includeUserActivation, delegate,
        // targetOrigin), then transfer's structured items.
        [HostValue::Number(index), message, _transfer, _include_user_activation, _delegate, target_origin, tail @ ..]
            if *index == 1.0 =>
        {
            Some(PostMessageArguments {
                message: message.clone(),
                target_origin: target_origin.clone(),
                transfer: StructuredSequenceItems(tail),
            })
        }
        _ => None,
    }
}

impl DOMJavaScriptBindings {
    /// UniversalGlobalScope::structuredClone (universal_global_scope.cc:74-110).
    /// Serialization and all transfer checks precede disentangling. Use
    /// the same receiving Window store and task runner as a posted message.
    pub(super) fn PrepareStructuredClone(&self, arguments: &[HostValue]) -> HostContinuation {
        use interaction::script::ScriptInvocation;
        use webapi_fetch::messaging::{MessagePort, SerializeMessageByMove};
        use webapi_window::window_global;
        let store = self.window_store.clone();
        let arguments = arguments.to_vec();
        Box::new(move |runtime| {
            let transfer = match window_global::TransferList(runtime, arguments.get(1)) {
                Ok(items) => items,
                Err(error) => return error,
            };
            let serialized = {
                let invocation = store.NavigationInvocation(runtime);
                SerializeMessageByMove(&invocation, arguments[0].clone(), transfer, &|item| {
                    store.NativeFromValue::<MessagePort>(item)
                })
            };
            let moved = serialized.and_then(|(value, ports)| {
                let channels = MessagePort::DisentanglePorts(&ports)?;
                for port in ports {
                    store.UpdateMessagePortActivity(&port);
                }
                Ok((value, channels))
            });
            let (value, channels) = match moved {
                Ok(result) => result,
                Err(webapi_bindings::idl::IDLException::DOMException { name, message })
                    if name == "DataCloneError" =>
                {
                    return window_global::DataCloneError(runtime, &message);
                }
                Err(error) => return error.IntoHostResult(),
            };
            let (entangled, ports) = MessagePort::EntanglePorts(&*store, channels);
            if let Some(runner) = store.MessagePortTaskRunner() {
                for port in &entangled {
                    port.BindTaskRunner(runner.clone());
                }
            }
            let invocation = store.NavigationInvocation(runtime);
            match invocation.DeserializeWithMessagePorts(&value, &ports) {
                Ok(value) => Self::value(webapi_fetch::script_value::host(&value)),
                Err(error) => HostResult {
                    thrown: Some(webapi_fetch::script_value::host(&error)),
                    ..Default::default()
                },
            }
        })
    }

    /// DOMWindow::postMessage(message, options) (dom_window.cc:441-459)
    /// and DoPostMessage (dom_window.cc:971-1126) on this Window, run after
    /// the host and document borrows are released (serialization may run
    /// author getters).
    pub(super) fn PreparePostMessage(&self, arguments: &[HostValue]) -> HostContinuation {
        let Some(arguments) = ReadArguments(arguments) else {
            return Box::new(|_| Self::type_error("Illegal invocation"));
        };
        let store = self.window_store.clone();
        let target = self.ListenerTarget(0);
        let document = self.document.clone();
        let read_source = self.services.host.read_post_message_source.clone();
        Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            // LocalDOMWindow* incumbent_window = IncumbentDOMWindow(isolate).
            let source = read_source.as_ref().and_then(|read| read(&mut *runtime));
            // PostMessageHelper::SerializeMessageByMove: the transfer list
            // splits into MessagePorts and ArrayBuffers, the message is
            // serialized (its DataCloneError, or an author exception from a
            // getter, is thrown to the caller) and the buffers detached.
            let port_of =
                |item: &HostValue| store.NativeFromValue::<webapi_fetch::messaging::MessagePort>(item);
            let serialized = {
                let invocation = store.NavigationInvocation(&mut *runtime);
                webapi_fetch::messaging::SerializeMessageByMove(
                    &invocation,
                    arguments.message.clone(),
                    arguments.transfer.clone(),
                    &port_of,
                )
            };
            let (serialized, ports) = match serialized {
                Ok(serialized) => serialized,
                Err(error) => return error.IntoHostResult(),
            };
            // DoPostMessage: a Window no longer displayed in its frame drops
            // the message (IsCurrentlyDisplayedInFrame, dom_window.cc:474).
            if store.IsContextDestroyed() {
                return HostResult::default();
            }
            let source_origin = match &source {
                Some(source) => source.origin.clone(),
                None => document.borrow().GetDocument().SecurityContext().Origin().clone(),
            };
            // PostMessageHelper::GetTargetOrigin: "*" is any origin, "/" the
            // incumbent Window's, anything else the origin of the URL it
            // parses to; an opaque result is a SyntaxError.
            let target_origin = runtime
                .PrimitiveString(&arguments.target_origin)
                .map(|units| String::from_utf16_lossy(&units))
                .unwrap_or_else(|| "/".into());
            let intended_target_origin = match target_origin.as_str() {
                "*" => None,
                "/" => Some(source_origin.clone()),
                origin => {
                    let parsed = source_origin.CreateFromString(origin);
                    if parsed.IsOpaque() {
                        return Raise(
                            "SyntaxError",
                            format!(
                                "Failed to execute 'postMessage' on 'Window': Invalid target origin '{origin}' in a call to 'postMessage'."
                            ),
                        );
                    }
                    Some(parsed)
                }
            };
            // DoPostMessage (dom_window.cc): MessagePort::DisentanglePorts,
            // after the target origin parsed.
            let channels = match webapi_fetch::messaging::MessagePort::DisentanglePorts(&ports) {
                Ok(channels) => channels,
                Err(error) => return error.IntoHostResult(),
            };
            for port in &ports {
                store.UpdateMessagePortActivity(port);
            }
            // LocalDOMWindow::SchedulePostMessage on this Window.
            store.ScheduleWindowPostMessage(
                target.clone(),
                serialized,
                channels,
                source_origin.ToString(),
                intended_target_origin,
                source.map(|source| source.window),
            );
            HostResult::default()
        })
    }
}
