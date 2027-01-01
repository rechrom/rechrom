//! Facade wiring of the events area's script Event constructors
//! (`webapi_events::script_event`, `webapi_events::input_event`). The
//! constructors, initializers and member reads of the translated Events
//! live there; this realm answers their `ScriptEventHost` needs from its
//! Window view, DataTransfer and InputDeviceCapabilities bindings
//! (`native_store`), the Page's dispatch-target resolver, the Event wrapper
//! table (`services`) and the host graph.
use super::*;
use interaction::events::{
    AbstractViewRef, DataTransferRef, EventClock, EventRef, EventTargetRef, EventTimeStampContext,
    InputDeviceCapabilitiesRef, MouseCoordinateContext,
};
use webapi_events::bindings::EventBindingHost;
use webapi_events::script_event::ScriptEventHost;

impl ScriptEventHost for DOMJavaScriptBindings {
    fn EventClock(&self) -> Option<&dyn EventClock> {
        self.services.host.event_clock.as_deref()
    }
    fn MouseCoordinateContext(&self) -> MouseCoordinateContext {
        self.native_store
            .FrameForDocument(&self.document)
            .map(|frame| frame.Query().MouseCoordinateContext(&self.document))
            .unwrap_or_default()
    }
    fn ResolveEventTarget(&self, id: HostObjectId) -> Option<EventTargetRef> {
        self.ResolveDOMEventTarget(id)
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
                self.ResolveDOMEventTarget(0)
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
    const WEB_ANIMATIONS: bool = crate::modules::WebAnimations::AVAILABLE;

    fn UsesMetaAccelerator(&self) -> bool {
        self.form_validation_state.MetaAccelerator()
    }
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
    fn TouchValue(&self, touch: interaction::events::TouchRef) -> HostValue {
        self.native_store.InputTouchValue(touch)
    }
    fn TouchFromValue(&self, value: &HostValue) -> Option<interaction::events::TouchRef> {
        self.native_store.InputTouchFromValue(value)
    }
    fn EventTouchListValue(
        &self,
        event: HostObjectId,
        slot: u64,
        list: interaction::events::TouchListRef,
    ) -> HostValue {
        self.native_store.InputTouchListValue(event, slot, list)
    }
}

impl DOMJavaScriptBindings {
    /// A member of the generated events-area interfaces
    /// (`webapi_events::bindings::DispatchMostDerived`).
    pub(super) fn DispatchEventsMember(&mut self, receiver: HostObjectId, operation: IDLOperation, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        webapi_events::bindings::DispatchMostDerived(GeneratedInterfaces(), self, receiver, operation, member, arguments)
    }

    /// The local wrapper id of an interface-typed argument
    /// (`webapi_bindings::native_reference::LocalHostObject`).
    pub(super) fn LocalHostObject(&self, value: &HostValue) -> Option<HostObjectId> {
        webapi_bindings::native_reference::LocalHostObject(value, &|| Some(self.HostObjectNamespace()?.Downgrade()))
    }
}
