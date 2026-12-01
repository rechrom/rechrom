//! Facade wiring of the events area's script Event constructors
//! (`webapi_events::script_event`, `webapi_events::input_event`). The
//! constructors, initializers and member reads of the translated Events
//! live there; this realm answers their `ScriptEventHost` needs from its
//! Window view, DataTransfer and InputDeviceCapabilities bindings
//! (`native_store`), the Page's dispatch-target resolver, the Event wrapper
//! table (`services`) and the host graph.
use super::*;
use interaction::dispatch::core::{
    dom::events::event::{EventClock, EventRef, EventTargetRef, EventTimeStampContext},
    events::{
        input_event::DataTransferRef,
        ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
    },
};
use webapi_events::bindings::EventBindingHost;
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
        if let Some(view) = self.native_store.InputViewFromValue(value) {
            return Some(view);
        }
        // This realm's global (`Window? view` as the generated bindings pass
        // it): the Window whose Document this realm binds
        // (native_value_traits_impl.h:1417-1437 ToLocalDOMWindow).
        if self.LocalHostObject(value) == Some(0) {
            return Some(
                self.services
                    .host
                    .resolve_event_target
                    .as_ref()
                    .and_then(|resolve| resolve(0))
                    .and_then(|target| target.AsAbstractView())
                    .unwrap_or_else(|| self.ListenerTarget(0) as _),
            );
        }
        None
    }
    fn EventViewValue(&self, event: HostObjectId, view: &AbstractViewRef) -> Option<HostValue> {
        self.native_store.InputViewValue(event, view)
    }
    fn BindView(&self, view: AbstractViewRef, script: HostValue) -> HostValue {
        self.native_store.BindInputView(view, script)
    }
    fn ProjectWindowView(&self, view: &AbstractViewRef) -> Option<HostValue> {
        self.services
            .host
            .project_window_view
            .as_ref()
            .and_then(|project| project(view))
    }
    fn DataTransferFromValue(&self, value: &HostValue) -> Option<DataTransferRef> {
        self.native_store.InputDataTransferFromValue(value)
    }
    fn EventDataTransferValue(&self, event: HostObjectId, transfer: DataTransferRef) -> HostValue {
        self.native_store.InputDataTransferValue(event, transfer)
    }
    fn CapabilitiesFromValue(&self, value: &HostValue) -> Option<InputDeviceCapabilitiesRef> {
        self.native_store.InputCapabilitiesFromValue(value)
    }
    fn EventCapabilitiesValue(
        &self,
        event: HostObjectId,
        capabilities: InputDeviceCapabilitiesRef,
    ) -> HostValue {
        self.native_store.InputCapabilitiesValue(event, capabilities)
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

// The generated Event-family interfaces' port (`webapi_events::bindings`).
impl EventBindingHost for DOMJavaScriptBindings {
    fn BoundEvents(&self) -> &RefCell<webapi_events::bound_events::BoundEvents> {
        &self.services.events
    }
    fn CustomEventDetail(&self, event: HostObjectId) -> Option<HostValue> {
        self.services.events.borrow().CustomEventDetail(event)
    }
    fn SetCustomEventDetail(&mut self, event: HostObjectId, detail: HostValue) {
        // The wrapper table queues the detail_ trace edge with its other
        // Event::Trace changes (drained by the host graph).
        self.services
            .events
            .borrow_mut()
            .SetCustomEventDetail(event, detail);
    }
    fn TimeStampContext(&self) -> Option<Rc<dyn EventTimeStampContext>> {
        self.EventTimeStampContext()
    }
    fn StaticRangeValue(&self, range: dom::DOMStaticRange) -> HostObjectRef {
        webapi_dom::static_range::CreateStaticRange(&*self.native_store, range)
    }
    fn StaticRangeBoundaries(&self, range: HostObjectRef) -> Option<dom::DOMStaticRange> {
        webapi_dom::wrappers::NativeOf::<webapi_dom::static_range::StaticRangeOwner>(
            &*self.native_store,
            range.id,
        )
        .ok()
        .map(|owner| owner.range.clone())
    }
    fn DataTransferInterface(&self, receiver: HostObjectId) -> Option<&'static str> {
        webapi_events::data_transfer::DataTransferInterfaceOf(&*self.native_store, receiver)
    }
}

impl DOMJavaScriptBindings {
    /// `__eventCreate(interface, type, bubbles, cancelable, composed, ...)`.
    pub(super) fn CreateScriptEvent(&mut self, arguments: &[HostValue]) -> HostResult {
        script_event::CreateScriptEvent(self, arguments)
    }

    /// One member of the generated events-area interfaces on wrapper
    /// `receiver`: the most derived registered interface declaring `member`
    /// that the receiver implements (Blink installs a member once, on its
    /// declaring interface) answers it. `None` when no events-area
    /// interface binds it for this receiver, or its native implementation
    /// declined; the hand-written Event members then answer.
    pub(super) fn DispatchEventsMember(
        &mut self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let table = GeneratedBindings();
        let registry = &table.registry;
        let mut selected: Option<&IDLInterfaceEntry> = None;
        for &entry in registry.Declaring(member) {
            if table.Area(entry.name) != Some(IDLArea::Events)
                || !webapi_events::bindings::Implements(entry.name, &*self, receiver)
            {
                continue;
            }
            if selected.map_or(true, |current| registry.Inherits(entry.name, current.name)) {
                selected = Some(entry);
            }
        }
        let interface = selected?.name;
        webapi_events::bindings::Dispatch(interface, self, receiver, operation, member, arguments)
            .filter(|result| result.handled)
    }

    /// The local wrapper id of an interface-typed argument: a wrapper of
    /// this realm's host namespace, as it crossed or still lent with its
    /// native owner.
    pub(super) fn LocalHostObject(&self, value: &HostValue) -> Option<HostObjectId> {
        match value {
            HostValue::Object(object) => Some(object.id),
            HostValue::Retained(_, inner) => {
                let namespace = webapi_bindings::native_reference::RetainedNamespace(value)?;
                let local = self.HostObjectNamespace()?.Downgrade();
                if namespace.Is(&local) {
                    self.LocalHostObject(inner)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}
