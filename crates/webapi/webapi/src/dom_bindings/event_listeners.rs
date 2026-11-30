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
