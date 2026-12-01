//! InputEvent IDL projection (moved from
//! crates/webapi/webapi/src/dom_bindings/input_event.rs; DataTransfer's
//! `setDragImage` stays with the facade's DataTransfer bindings). DOM owns
//! live/static boundaries; this binding projects them through the existing
//! realm's canonical node wrappers.
//! Chromium core/events/input_event_init.idl:8-17, input_event.cc:121-142,
//! ui_event_init.idl:7-11, ui_event.cc:49-55,68-84; input_event.h:111-115.
//! Window conversion: native_value_traits_impl.h:1417-1437; projection:
//! core/frame/dom_window.cc:248-260, core/events/ui_event.idl:26,31-35.
use std::rc::Rc;

use interaction::dispatch::core::{
    dom::events::event::EventRef,
    events::{
        input_event::{DataTransferRef, InputEvent, InputEventInit, RangeExceptionState},
        ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
        ui_event_init::UIEventInit,
    },
};
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostObjectTraceChange,
};

use crate::script_event::{ScriptEventHost, WithEventClock};

/// The converted InputEventInit of `new InputEvent()`
/// (input_event_init.idl:8-17, ui_event_init.idl:7-11), its wrapper values
/// already resolved to their native owners.
pub(crate) struct ScriptInputEventInit {
    pub bubbles: bool,
    pub cancelable: bool,
    pub composed: bool,
    pub view: Option<AbstractViewRef>,
    pub detail: i32,
    pub source_capabilities: Option<InputDeviceCapabilitiesRef>,
    pub input_type: String,
    pub data: Option<Rc<[u16]>>,
    pub data_transfer: Option<DataTransferRef>,
    pub is_composing: bool,
    pub target_ranges: Vec<dom::DOMStaticRange>,
}

/// InputEvent::Create (input_event.cc:111-142) for script, binding the new
/// Event and its view, DataTransfer and InputDeviceCapabilities wrappers.
/// `Err` carries the TypeError / DOMException message.
pub(crate) fn ConstructInputEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    kind: String,
    init: ScriptInputEventInit,
) -> Result<HostObjectRef, String> {
    let mut target_ranges = Vec::with_capacity(init.target_ranges.len());
    for snapshot in init.target_ranges {
        let range = interaction::event_dispatch_unit::event::StaticRangeForInputEvent(
            host.Document().clone(),
            snapshot,
        )
        .map_err(|error| dom::error::DOMException::from(error).message)?;
        target_ranges.push(range);
    }
    let mut ui = UIEventInit::default();
    ui.event_init.bubbles = init.bubbles;
    ui.event_init.cancelable = init.cancelable;
    ui.event_init.composed = init.composed;
    ui.view = init.view.clone();
    ui.detail = init.detail;
    ui.source_capabilities = init.source_capabilities.clone();
    let native_init = InputEventInit {
        ui_event_init: ui,
        input_type: Some(init.input_type),
        data_utf16: Some(init.data),
        data_transfer: Some(init.data_transfer.clone()),
        is_composing: Some(init.is_composing),
        target_ranges: Some(target_ranges),
        ..Default::default()
    };
    let event = WithEventClock(&*host, |clock| {
        let mut exceptions = RangeExceptionState::default();
        InputEvent::Create(kind, &native_init, &mut exceptions, clock).ok_or_else(|| {
            exceptions
                .TakeException()
                .expect("InputEvent conversion exception")
                .message
        })
    })?;
    let id = host.BindEvent(EventRef::new(event));
    if let Some(view) = init.view {
        host.EventViewValue(id, &view);
    }
    if let Some(transfer) = init.data_transfer {
        host.EventDataTransferValue(id, transfer);
    }
    if let Some(capabilities) = init.source_capabilities {
        host.EventCapabilitiesValue(id, capabilities);
    }
    Ok(HostObjectRef { id })
}

/// UIEvent::initUIEvent (ui_event.cc:68-84) on the InputEvent of wrapper
/// `receiver`, with the arguments already converted.
pub(crate) fn InitInputEventUIEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    kind: String,
    bubbles: bool,
    cancelable: bool,
    view: Option<AbstractViewRef>,
    detail: i32,
) -> Result<(), &'static str> {
    let Some(native) = host.NativeEvent(receiver) else {
        return Err("Illegal UIEvent invocation");
    };
    let mut owner = native.borrow_mut();
    let Some(input) = owner.AsInputEventMut() else {
        return Err("Illegal UIEvent invocation");
    };
    // ui_event.cc:68-84 guards dispatch and resets only the native base;
    // InputEvent's payload and live Range owners remain untouched.
    input.initUIEvent(kind, bubbles, cancelable, view.clone(), detail);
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
    Ok(())
}
