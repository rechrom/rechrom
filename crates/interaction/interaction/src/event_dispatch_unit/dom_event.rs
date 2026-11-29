//! Node and Window EventTargets over the live DOM owner live in
//! `interaction_event_dispatch` (`core::dom::events::node_event_targets`);
//! the facade adds only its node-id resolver and the PointerEventManager view.

pub use interaction_event_dispatch::core::dom::events::node_event_targets::*;

use std::rc::Rc;

use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};

use crate::event_dispatch_unit::event::EventTargetResolver;

impl EventTargetResolver for DomEventTargets {
    fn DocumentOwnerIdentity(&self) -> Option<u128> {
        Some(self.DocumentOwner().borrow().GetDocument().RootHandle().Identity())
    }
    fn ResolveTarget(&self, node_id: u64) -> Option<EventTargetRef> {
        DomEventTargets::ResolveTarget(self, node_id)
    }

    fn NodeId(&self, target: &EventTargetRef) -> Option<u64> {
        // No DOM borrow is needed when a listener reads target/currentTarget.
        self.TargetNodeId(target)
    }
}

/// Project the resident dispatch path for PointerEventManager's removal checks
/// (pointer_event_manager.cc:1090-1096). The path itself owns the contexts; no
/// second node list or path is published.
pub fn PointerNodeEventContexts(
    event: &EventRef,
) -> Rc<dyn crate::core::input::pointer_event_manager::PointerNodeEventContexts> {
    use interaction_event_dispatch::core::dom::events::event_dispatcher::DispatchPathRef;
    struct Contexts(DispatchPathRef);
    impl crate::core::input::pointer_event_manager::PointerNodeEventContexts for Contexts {
        fn Len(&self) -> usize {
            self.0.borrow().NodeEventContexts().len()
        }
        fn GetNode(&self, index: usize) -> EventTargetRef {
            self.0.borrow().at(index).GetNode()
        }
    }
    Rc::new(Contexts(event.borrow().BaseEvent().GetEventPath()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::persistent_document::DOMNamespace;
    use interaction_event_dispatch::core::dom::events::{
        event::{Event, EventPathRef},
        event_dispatcher::DispatchPathAccess,
    };
    use std::cell::RefCell;
    use dom::DOM;
    use interaction_event_dispatch::core::dom::events::event::EventInit;
    use interaction_input::base::time::time::TimeTicks;

    #[test]
    fn target_handles_preserve_owner_node_and_window_identity() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let targets = DomEventTargets::new(document.clone());
        let id = {
            let mut owner = document.borrow_mut();
            let document = owner.GetDocumentMut();
            let node = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            document.Node(node).Id()
        };
        let first = targets.ResolveTarget(id).unwrap();
        let second = targets.ResolveTarget(id).unwrap();
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(targets.NodeId(&first), Some(id));
        let window = targets.ResolveTarget(0).unwrap();
        assert!(Rc::ptr_eq(&window, &targets.ResolveTarget(0).unwrap()));
        assert!(!Rc::ptr_eq(&window, &first));
        let other = DomEventTargets::new(Rc::new(RefCell::new(DOM::new())));
        assert_eq!(other.NodeId(&first), None);
        assert!(!Rc::ptr_eq(&window, &other.ResolveTarget(0).unwrap()));
    }

    #[test]
    fn event_and_dispatcher_share_the_frozen_path_after_dom_reentry() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let (parent, child, child_index) = {
            let mut owner = document.borrow_mut();
            let document = owner.GetDocumentMut();
            let parent = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            let child = document.CreateElementDefault(DOMNamespace::kHTML, "span".into());
            document.AppendChild(document.Root(), parent);
            document.AppendChild(parent, child);
            (document.Node(parent).Id(), document.Node(child).Id(), child)
        };
        let targets = DomEventTargets::new(document.clone());
        let reentrant_document = document.clone();
        let paths = DomEventPaths::new(
            targets.clone(),
            Rc::new(move |_, _| {
                let mut owner = reentrant_document.borrow_mut();
                let document = owner.GetDocumentMut();
                document.AppendChild(document.Root(), child_index);
                true
            }),
        );
        let event = EventRef::new(Event::WithInitializer(
            "probe",
            &EventInit {
                composed: true,
                ..Default::default()
            },
            TimeTicks::default(),
        ));
        let child = targets.ResolveTarget(child).unwrap();
        let path = paths.InitEventPath(&child, &event);
        let interface = event.borrow().BaseEvent().GetEventPath();
        let concrete_interface: EventPathRef = path.clone();
        assert!(Rc::ptr_eq(&interface, &concrete_interface));
        event
            .borrow_mut()
            .BaseEventMut()
            .SetCurrentTarget(targets.ResolveTarget(parent));
        let composed_ids = || {
            event
                .borrow()
                .BaseEvent()
                .composedPath(true)
                .iter()
                .filter_map(|target| targets.NodeId(target))
                .collect::<Vec<_>>()
        };
        let before = composed_ids();
        // The injected query mutates DOM synchronously, proving snapshot
        // construction kept no arena borrow across host callback entry.
        assert!(path.borrow().HasEventListenersInPath("probe"));
        assert_eq!(composed_ids(), before);
        assert!(before.contains(&parent));
    }
}

