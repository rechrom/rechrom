//! Native Web IDL projection of AbortController / AbortSignal.
//! Chromium core/dom/abort_controller.cc:16-56; abort_signal.cc:45-443.
//! All abort state and algorithms stay in `interaction`'s AbortSignal; this
//! module only binds wrappers and converts arguments.

use crate::script_value::value;
use crate::wrapper_store::FetchBindingsHost;
use interaction::default::core::dom::{
    abort_controller::AbortController,
    abort_signal::{AbortSignal, AbortSignalInvocation},
};
#[allow(unused_imports)]
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind,
};
use std::{any::Any, rc::Rc};

/// The AbortSignal bound to the wrapper `id`.
pub fn Signal(host: &dyn FetchBindingsHost, id: u64) -> Option<Rc<AbortSignal>> {
    let object: Rc<dyn Any> = host.ScriptObject(id)?;
    object.downcast().ok()
}

/// Run one `__abort*` host operation. The facade checked the execution
/// context and lends the current invocation.
pub fn Invoke(
    host: &dyn FetchBindingsHost,
    invoker: &dyn AbortSignalInvocation,
    receiver: u64,
    member: &str,
    args: &[HostValue],
) -> HostResult {
    let error = || {
        HostResult::Failure(
            JavaScriptExceptionKind::kTypeError,
            "Illegal AbortSignal invocation",
        )
    };
    match member {
        "__abortControllerCreate" if receiver == 0 => {
            let signal_id = host.Allocate();
            let controller = AbortController::new(host.AbortSignalContext(signal_id));
            let id = host.Allocate();
            host.StoreAt(signal_id, controller.Signal().clone());
            host.StoreAt(id, controller.clone());
            host.Trace(controller);
            HostResult {
                value: HostValue::Object(HostObjectRef { id }),
                ..Default::default()
            }
        }
        "__abortControllerSignal" | "__abortControllerAbort" => {
            let Some(object) = host.ScriptObject(receiver) else {
                return error();
            };
            let Some(controller) = object.AsAny().downcast_ref::<AbortController>() else {
                return error();
            };
            if member == "__abortControllerSignal" {
                let id = host.EnsureObject(controller.Signal().clone());
                HostResult {
                    value: HostValue::Object(HostObjectRef { id }),
                    ..Default::default()
                }
            } else {
                controller
                    .Signal()
                    .SignalAbort(invoker, value(args.first().cloned().unwrap_or_default()));
                HostResult::default()
            }
        }
        "__abortStatic" | "__abortTimeout" | "__abortAny" if receiver == 0 => {
            let id = host.Allocate();
            let signal = if member == "__abortStatic" {
                let reason = value(args.first().cloned().unwrap_or_default());
                if invoker.IsUndefined(&reason) {
                    AbortSignal::StaticAbortWithoutReason(host.AbortSignalContext(id), invoker)
                } else {
                    AbortSignal::StaticAbort(host.AbortSignalContext(id), reason)
                }
            } else if member == "__abortTimeout" {
                if !host.HasTimeoutScheduler() {
                    return HostResult::Failure(
                        JavaScriptExceptionKind::kRuntimeError,
                        "native AbortSignal timer runner is unavailable",
                    );
                }
                let Some(HostValue::Number(milliseconds)) = args.first() else {
                    return error();
                };
                AbortSignal::Timeout(host.AbortSignalContext(id), *milliseconds as u64)
            } else {
                let sources = args
                    .iter()
                    .map(|arg| host.SignalFromValue(arg))
                    .collect::<Option<Vec<_>>>();
                let Some(sources) = sources else {
                    return error();
                };
                AbortSignal::Composite(host.AbortSignalContext(id), &sources)
            };
            host.StoreAt(id, signal.clone());
            host.Trace(signal);
            HostResult {
                value: HostValue::Object(HostObjectRef { id }),
                ..Default::default()
            }
        }
        "__abortSignalBrand"
        | "__abortSignalAborted"
        | "__abortSignalReason"
        | "__abortSignalThrow" => {
            let Some(signal) = Signal(host, receiver) else {
                return error();
            };
            match member {
                "__abortSignalBrand" => HostResult {
                    value: HostValue::Boolean(true),
                    ..Default::default()
                },
                "__abortSignalAborted" => HostResult {
                    value: HostValue::Boolean(signal.Aborted()),
                    ..Default::default()
                },
                "__abortSignalReason" => HostResult {
                    value: crate::script_value::host(&signal.Reason(invoker)),
                    ..Default::default()
                },
                _ => match signal.ThrowIfAborted() {
                    Ok(()) => HostResult::default(),
                    Err(reason) => HostResult {
                        thrown: Some(crate::script_value::host(&reason)),
                        ..Default::default()
                    },
                },
            }
        }
        _ => error(),
    }
}
