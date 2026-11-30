//! Facade wiring of the events area's listener records
//! (`webapi_events::event_listeners`): the realm's listener-target table
//! and the host graph's listener edges. The records, EventTarget hosts and
//! JSBasedEventListener invocation live in `webapi_events`.

use super::*;
use interaction::dispatch::core::dom::events::{
    add_event_listener_options_resolved::AbortAlgorithmHandle, event_listener::EventListenerRef,
    event_target::EventTarget,
};
pub(super) use webapi_events::event_listeners::{
    CreateAbortTarget, CreateGenericTarget, HasBlockingListener, Listener, ListenerCallback,
    ListenerTargets, NativeEventContext,
};
use webapi_bindings::idl::{IDLException, IDLResult};
use webapi_events::bindings::{EventTargetBindingHost, ListenerOptions};
use webapi_events::event_listeners::{CreateListenerTarget, ListenerBindingGraph};

impl ListenerBindingGraph for DOMHostGraph {
    fn KeepListenerCallbackCells(self: Rc<Self>, cells: Vec<u64>) -> Box<dyn std::any::Any> {
        Box::new(DOMHostGraph::KeepListenerCells(&self, cells))
    }
    fn ClearListenerCallbackReferences(&self, owner: HostObjectId) {
        DOMHostGraph::ClearListenerReferences(self, owner);
    }
    fn ReleaseListenerCallbackReference(&self, owner: HostObjectId, slot: u64) {
        DOMHostGraph::ListenerReference(self, owner, slot, None);
    }
    fn RegisterListenerAbortAlgorithm(
        &self,
        listener: &EventListenerRef,
        handle: Rc<dyn AbortAlgorithmHandle>,
    ) {
        self.abort_bindings
            .get()
            .expect("native abort binding owner")
            .RegisterAbortAlgorithm(listener, handle);
    }
}

// The generated EventTarget members' port (`webapi_events::bindings`): the
// realm's listener-target table, listener callback references and
// AbortSignal owners.
impl EventTargetBindingHost for DOMJavaScriptBindings {
    fn IsEventTarget(&self, receiver: HostObjectId) -> bool {
        self.IsEventTargetReceiver(receiver)
    }
    // EventTarget::Create (event_target.cc): a generic EventTargetImpl.
    fn CreateEventTarget(&mut self) -> IDLResult<HostObjectRef> {
        self.native_abort
            .CreateGenericEventTarget()
            .map(|id| HostObjectRef { id })
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to construct 'EventTarget': the execution context is destroyed."
                        .into(),
                )
            })
    }
    // event_target.cc:575-600 AddEventListenerInternal over the resolved
    // options; a listener already registered is not added again.
    fn AddEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        callback: JavaScriptFunction,
        options: ListenerOptions,
    ) -> IDLResult<()> {
        use interaction::dispatch::core::dom::events::add_event_listener_options_resolved::AddEventListenerOptionsResolved;
        let mut resolved = AddEventListenerOptionsResolved::new();
        resolved.setCapture(options.capture);
        if let Some(once) = options.once {
            resolved.setOnce(once);
        }
        if let Some(passive) = options.passive {
            resolved.setPassive(passive);
        }
        // AddEventListenerOptions.signal (add_event_listener_options.idl):
        // an AbortSignal, possibly lent from another host namespace.
        if let Some(signal) = options
            .signal
            .filter(|signal| !matches!(signal, HostValue::Undefined(_) | HostValue::Null(_)))
        {
            let Some(signal) = self.native_abort.SignalFromValue(&signal) else {
                return Err(IDLException::TypeError(
                    "Failed to execute 'addEventListener' on 'EventTarget': Failed to read the 'signal' property from 'AddEventListenerOptions': Failed to convert value to 'AbortSignal'.".into(),
                ));
            };
            resolved.setSignal(signal);
        }
        let target = self.ListenerTarget(receiver);
        let slot = self.NewListenerSlot();
        let listener = Rc::new(Listener::new(
            receiver,
            self.StoreListenerCallback(receiver, slot, &callback),
            slot,
            false,
            self.callback_context.borrow().clone(),
            self.callback_context.clone(),
            {
                let weak = Rc::downgrade(&self.native_abort);
                let weak: std::rc::Weak<dyn std::any::Any> = weak;
                weak
            },
        ));
        if !target.addEventListenerWithOptions(event_type, Some(listener.clone()), resolved) {
            self.RemoveListenerReference(&listener);
        }
        Ok(())
    }
    // event_target.cc:760-772: the registration with an equal callback and
    // capture flag.
    fn RemoveEventListener(
        &mut self,
        receiver: HostObjectId,
        event_type: &str,
        callback: JavaScriptFunction,
        capture: bool,
    ) -> IDLResult<()> {
        let target = self.ListenerTarget(receiver);
        let listener = Listener::new(
            receiver,
            ListenerCallback::Rooted(callback),
            self.NewListenerSlot(),
            false,
            self.callback_context.borrow().clone(),
            self.callback_context.clone(),
            {
                let weak = Rc::downgrade(&self.native_abort);
                let weak: std::rc::Weak<dyn std::any::Any> = weak;
                weak
            },
        );
        target.removeEventListener(event_type, Some(&listener), capture);
        Ok(())
    }
}

impl DOMJavaScriptBindings {
    pub(super) fn ListenerTarget(&self, id: HostObjectId) -> Rc<EventTarget> {
        self.listeners
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                CreateListenerTarget(
                    id,
                    &self.document,
                    (id == 0).then(|| self.window_native_bindings.NativeContext()),
                    Rc::downgrade(&self.host_graph) as std::rc::Weak<dyn ListenerBindingGraph>,
                    &self.event_handler_registry,
                )
            })
            .clone()
    }
}
