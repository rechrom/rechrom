//! InputEvent IDL projection (moved from
//! crates/webapi/webapi/src/dom_bindings/input_event.rs; DataTransfer's
//! `setDragImage` stays with the facade's DataTransfer bindings). DOM owns
//! live/static boundaries; this binding projects them through the existing
//! realm's canonical node wrappers.
//! Chromium core/events/input_event_init.idl:8-17, input_event.cc:121-142,
//! ui_event_init.idl:7-11, ui_event.cc:49-55,68-84; input_event.h:111-115.
//! Window conversion: native_value_traits_impl.h:1417-1437; projection:
//! core/frame/dom_window.cc:248-260, core/events/ui_event.idl:26,31-35.
use interaction::dispatch::core::{
    dom::events::event::EventRef,
    events::{
        input_event::{InputEvent, InputEventInit, RangeExceptionState},
        ui_event_init::UIEventInit,
    },
};
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostObjectTraceChange, HostResult, HostValue, JavaScriptNull,
};
use webapi_bindings::host_result::{type_error, value};

use crate::event_clock::StandaloneEventClock;
use crate::script_event::{ProjectEventView, ScriptEventHost};

/// `__inputEventCreate`, `__inputEventInitUIEvent`, `__inputEventAttribute`
/// and `__inputEventTargetRanges`. None: not an InputEvent service.
pub fn CallInputEventService<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    if member == "__inputEventCreate" {
        return Some(CreateInputEvent(host, arguments));
    }
    if member == "__inputEventInitUIEvent" {
        return Some(InitInputUIEvent(host, receiver, arguments));
    }
    if member != "__inputEventAttribute" && member != "__inputEventTargetRanges" {
        return None;
    }
    let Some(native) = host.NativeEvent(receiver) else {
        return Some(type_error("Illegal InputEvent invocation"));
    };
    let owner = native.borrow();
    let Some(input) = owner.AsInputEvent() else {
        return Some(type_error("Illegal InputEvent invocation"));
    };
    if member == "__inputEventAttribute" {
        if matches!(arguments.first(), Some(HostValue::String(name)) if name == "view") {
            return Some(ProjectEventView(&*host, receiver, input.view()));
        }
        let result = match arguments.first() {
            Some(HostValue::String(name)) if name == "data" => input
                .dataUTF16()
                .map_or(HostValue::Null(JavaScriptNull), HostValue::String16),
            Some(HostValue::String(name)) if name == "inputType" => {
                HostValue::String(input.inputType().into())
            }
            Some(HostValue::String(name)) if name == "isComposing" => {
                HostValue::Boolean(input.isComposing())
            }
            Some(HostValue::String(name)) if name == "detail" => {
                HostValue::Number(input.detail() as f64)
            }
            Some(HostValue::String(name)) if name == "sourceCapabilities" => input
                .sourceCapabilities()
                .map_or(HostValue::Null(JavaScriptNull), |capabilities| {
                    host.EventCapabilitiesValue(receiver, capabilities)
                }),
            Some(HostValue::String(name)) if name == "dataTransfer" => input
                .dataTransfer()
                .map_or(HostValue::Null(JavaScriptNull), |transfer| {
                    host.EventDataTransferValue(receiver, transfer)
                }),
            _ => return Some(type_error("Invalid InputEvent attribute")),
        };
        return Some(value(result));
    }
    let ranges = input.getTargetRanges();
    let identity = host.Document().borrow().GetDocument().RootHandle().Identity();
    let mut values = vec![("length".into(), HostValue::Number(ranges.len() as f64))];
    for (index, range) in ranges.iter().enumerate() {
        let Some(range) = range.Snapshot().filter(|range| range.document == identity) else {
            return Some(type_error("InputEvent range document is no longer accessible"));
        };
        values.push((
            index.to_string(),
            HostValue::Record(vec![
                (
                    "startContainer".into(),
                    HostValue::Object(HostObjectRef {
                        id: range.start_container,
                    }),
                ),
                (
                    "startOffset".into(),
                    HostValue::Number(range.start_offset as f64),
                ),
                (
                    "endContainer".into(),
                    HostValue::Object(HostObjectRef {
                        id: range.end_container,
                    }),
                ),
                (
                    "endOffset".into(),
                    HostValue::Number(range.end_offset as f64),
                ),
            ]),
        ));
    }
    Some(value(HostValue::Record(values)))
}

fn CreateInputEvent<H: ScriptEventHost + ?Sized>(host: &mut H, arguments: &[HostValue]) -> HostResult {
    let [HostValue::String(kind), HostValue::Boolean(bubbles), HostValue::Boolean(cancelable), HostValue::Boolean(composed), view, HostValue::Number(detail), capabilities, HostValue::String(input_type), data, transfer, HostValue::Boolean(is_composing), ranges @ ..] =
        arguments
    else {
        return type_error("Invalid InputEvent initializer");
    };
    let data = match data {
        HostValue::Null(_) => None,
        HostValue::String(value) => Some(value.encode_utf16().collect::<Vec<_>>().into()),
        HostValue::String16(value) => Some(value.clone()),
        _ => return type_error("InputEvent data requires a nullable DOMString"),
    };
    let view = match view {
        HostValue::Null(_) => None,
        value => match host.ViewFromValue(value) {
            Some(view) => Some(view),
            None => return type_error("InputEvent view requires a nullable Window"),
        },
    };
    let data_transfer = match transfer {
        HostValue::Null(_) => None,
        value => match host.DataTransferFromValue(value) {
            Some(transfer) => Some(transfer),
            None => return type_error("InputEvent dataTransfer requires a DataTransfer"),
        },
    };
    let source_capabilities = match capabilities {
        HostValue::Null(_) => None,
        value => match host.CapabilitiesFromValue(value) {
            Some(capabilities) => Some(capabilities),
            None => {
                return type_error(
                    "InputEvent sourceCapabilities requires InputDeviceCapabilities",
                )
            }
        },
    };
    if ranges.len() % 4 != 0 {
        return type_error("Invalid InputEvent target ranges");
    }
    let mut target_ranges = Vec::with_capacity(ranges.len() / 4);
    for range in ranges.chunks_exact(4) {
        let [HostValue::Object(start), HostValue::Number(start_offset), HostValue::Object(end), HostValue::Number(end_offset)] =
            range
        else {
            return type_error("InputEvent target range requires DOM boundaries");
        };
        let snapshot = dom::DOMStaticRange {
            start: dom::DOMBoundaryPoint {
                node_id: start.id,
                offset: *start_offset as usize,
            },
            end: dom::DOMBoundaryPoint {
                node_id: end.id,
                offset: *end_offset as usize,
            },
        };
        let range = match interaction::event_dispatch_unit::event::StaticRangeForInputEvent(
            host.Document().clone(),
            snapshot,
        ) {
            Ok(range) => range,
            Err(error) => return type_error(&dom::error::DOMException::from(error).message),
        };
        target_ranges.push(range);
    }
    let mut ui = UIEventInit::default();
    ui.event_init.bubbles = *bubbles;
    ui.event_init.cancelable = *cancelable;
    ui.event_init.composed = *composed;
    ui.view = view.clone();
    ui.detail = *detail as i32;
    ui.source_capabilities = source_capabilities.clone();
    let init = InputEventInit {
        ui_event_init: ui,
        input_type: Some(input_type.clone()),
        data_utf16: Some(data),
        data_transfer: Some(data_transfer.clone()),
        is_composing: Some(*is_composing),
        target_ranges: Some(target_ranges),
        ..Default::default()
    };
    let fallback = StandaloneEventClock::new();
    let event = {
        let clock = host.EventClock().unwrap_or(&fallback);
        let mut exceptions = RangeExceptionState::default();
        let Some(event) = InputEvent::Create(kind, &init, &mut exceptions, clock) else {
            return type_error(
                &exceptions
                    .TakeException()
                    .expect("InputEvent conversion exception")
                    .message,
            );
        };
        event
    };
    let id = host.BindEvent(EventRef::new(event));
    if let Some(view) = view {
        host.EventViewValue(id, &view);
    }
    if let Some(transfer) = data_transfer {
        host.EventDataTransferValue(id, transfer);
    }
    if let Some(capabilities) = source_capabilities {
        host.EventCapabilitiesValue(id, capabilities);
    }
    value(HostValue::Object(HostObjectRef { id }))
}

fn InitInputUIEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    arguments: &[HostValue],
) -> HostResult {
    let [HostValue::String(kind), HostValue::Boolean(bubbles), HostValue::Boolean(cancelable), view, HostValue::Number(detail)] =
        arguments
    else {
        return type_error("Invalid UIEvent initializer");
    };
    let view = match view {
        HostValue::Null(_) => None,
        value => match host.ViewFromValue(value) {
            Some(view) => Some(view),
            None => return type_error("UIEvent view requires a nullable Window"),
        },
    };
    let Some(native) = host.NativeEvent(receiver) else {
        return type_error("Illegal UIEvent invocation");
    };
    let mut owner = native.borrow_mut();
    let Some(input) = owner.AsInputEventMut() else {
        return type_error("Illegal UIEvent invocation");
    };
    // ui_event.cc:68-84 guards dispatch and resets only the native base;
    // InputEvent's payload and live Range owners remain untouched.
    input.initUIEvent(kind, *bubbles, *cancelable, view.clone(), *detail as i32);
    if !input.IsBeingDispatched() {
        if let Some(view) = view {
            host.EventViewValue(receiver, &view);
        } else {
            host.PublishTraceChanges(vec![HostObjectTraceChange::Reference {
                owner: receiver,
                slot: u64::MAX - 10,
                target: None,
            }]);
        }
        host.PublishTraceChanges(vec![
            HostObjectTraceChange::Reference {
                owner: receiver,
                slot: u64::MAX - 8,
                target: None,
            },
            HostObjectTraceChange::ValueReference {
                owner: receiver,
                slot: u64::MAX - 8,
                value: None,
            },
        ]);
    }
    HostResult::default()
}
