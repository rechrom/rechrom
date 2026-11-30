//! Facade wiring of the events area's script Event constructors
//! (`webapi_events::script_event`, `webapi_events::input_event`). The
//! constructors, initializers and member reads of the translated Events
//! live there; this realm answers their `ScriptEventHost` needs from its
//! Window view, DataTransfer and InputDeviceCapabilities bindings
//! (`native_abort`), the Page's dispatch-target resolver, the Event wrapper
//! table (`services`) and the host graph.
use super::*;
use interaction::dispatch::core::{
    dom::events::event::{EventClock, EventRef, EventTargetRef},
    events::{
        input_event::DataTransferRef,
        ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
    },
};
use webapi_events::script_event::{self as script_event, ScriptEventHost};

impl ScriptEventHost for DOMJavaScriptBindings {
    fn EventClock(&self) -> Option<&dyn EventClock> {
        self.services.host.event_clock.as_deref()
    }
    fn ResolveEventTarget(&self, id: HostObjectId) -> Option<EventTargetRef> {
        self.services
            .host
            .resolve_event_target
            .as_ref()
            .and_then(|resolve| resolve(id))
    }
    fn NativeEvent(&self, id: HostObjectId) -> Option<EventRef> {
        self.services.events.borrow().NativeEvent(id)
    }
    fn BindEvent(&mut self, event: EventRef) -> HostObjectId {
        self.services.BindInputEvent(event)
    }
    fn ViewFromValue(&self, value: &HostValue) -> Option<AbstractViewRef> {
        self.native_abort.InputViewFromValue(value)
    }
    fn EventViewValue(&self, event: HostObjectId, view: &AbstractViewRef) -> Option<HostValue> {
        self.native_abort.InputViewValue(event, view)
    }
    fn BindView(&self, view: AbstractViewRef, script: HostValue) -> HostValue {
        self.native_abort.BindInputView(view, script)
    }
    fn ProjectWindowView(&self, view: &AbstractViewRef) -> Option<HostValue> {
        self.services
            .host
            .project_window_view
            .as_ref()
            .and_then(|project| project(view))
    }
    fn DataTransferFromValue(&self, value: &HostValue) -> Option<DataTransferRef> {
        self.native_abort.InputDataTransferFromValue(value)
    }
    fn EventDataTransferValue(&self, event: HostObjectId, transfer: DataTransferRef) -> HostValue {
        self.native_abort.InputDataTransferValue(event, transfer)
    }
    fn CapabilitiesFromValue(&self, value: &HostValue) -> Option<InputDeviceCapabilitiesRef> {
        self.native_abort.InputCapabilitiesFromValue(value)
    }
    fn EventCapabilitiesValue(
        &self,
        event: HostObjectId,
        capabilities: InputDeviceCapabilitiesRef,
    ) -> HostValue {
        self.native_abort.InputCapabilitiesValue(event, capabilities)
    }
    fn Document(&self) -> &Rc<RefCell<DOM>> {
        &self.document
    }
    fn PublishTraceChanges(
        &self,
        changes: Vec<javascript::javascript_runtime::HostObjectTraceChange>,
    ) {
        self.host_graph.Publish(changes);
    }
}

impl DOMJavaScriptBindings {
    /// `__eventCreate(interface, type, bubbles, cancelable, composed, ...)`.
    pub(super) fn CreateScriptEvent(&mut self, arguments: &[HostValue]) -> HostResult {
        script_event::CreateScriptEvent(self, arguments)
    }

    /// UIEvent.initUIEvent (ui_event.cc:68-84) on any UIEvent subclass.
    pub(super) fn InitScriptUIEvent(
        &mut self,
        receiver: HostObjectId,
        arguments: &[HostValue],
    ) -> HostResult {
        script_event::InitScriptUIEvent(self, receiver, arguments)
    }

    /// MouseEvent.initMouseEvent (mouse_event.cc:218-247).
    pub(super) fn InitScriptMouseEvent(
        &mut self,
        receiver: HostObjectId,
        arguments: &[HostValue],
    ) -> HostResult {
        script_event::InitScriptMouseEvent(self, receiver, arguments)
    }
}
