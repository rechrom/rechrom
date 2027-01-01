//! Document mutation callbacks of LocalFrame's EventHandler
//! (event_handler.h:92-95, event_handler.cc:1642-1648). A Page registers
//! listeners once. Each notification lends the affected frame's live state.
use crate::core::input::{
    mouse_event_manager::{MouseEventManagerState, MouseRemovalNodeRelations},
    pointer_event_manager::PointerEventManagerState,
};
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

/// The document is mutably borrowed. Read the still-linked tree only through
/// these relations. Looking up a pointer must never create a new manager.
pub struct NodeRemoval<'a> {
    pub target: &'a EventTargetRef,
    pub relations: &'a dyn MouseRemovalNodeRelations,
    track_boundary_events: bool,
    mouse: &'a MouseEventManagerState,
    pointer: Option<&'a PointerEventManagerState>,
}

impl<'a> NodeRemoval<'a> {
    pub fn new(
        target: &'a EventTargetRef,
        relations: &'a dyn MouseRemovalNodeRelations,
        mouse: &'a MouseEventManagerState,
        pointer: Option<&'a PointerEventManagerState>,
    ) -> Self {
        Self {
            target,
            relations,
            track_boundary_events:
                foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled(),
            mouse,
            pointer,
        }
    }

    pub fn UpdateMouseTargets(&self) {
        self.mouse.NodeWillBeRemovedWithRelations(
            self.relations,
            self.track_boundary_events,
            self.target,
        );
    }

    pub fn UpdatePointerTargets(&self) {
        if let Some(pointer) = self.pointer {
            pointer.NodeWillBeRemovedWithRelations(
                self.relations,
                self.track_boundary_events,
                self.target,
            );
        }
    }
}

pub struct ElementRemoval<'a> {
    pub target: &'a EventTargetRef,
    pointer: &'a PointerEventManagerState,
}

impl<'a> ElementRemoval<'a> {
    pub fn new(target: &'a EventTargetRef, pointer: &'a PointerEventManagerState) -> Self {
        Self { target, pointer }
    }

    pub fn RemovePendingPointerCapture(&self) {
        self.pointer.ElementRemoved(self.target);
    }
}

pub trait INodeRemovalListener {
    fn NodeWillBeRemoved(&self, node: &NodeRemoval<'_>);
    fn ElementRemoved(&self, _element: &ElementRemoval<'_>) {}
}

struct Listener {
    observer: Box<dyn INodeRemovalListener>,
    active: Cell<bool>,
}

/// Dropping the registration cancels even a listener currently on the stack.
/// Its ongoing call can finish, but nested notifications must skip it.
#[must_use = "keep this registration as long as the listener is installed"]
pub struct NodeRemovalRegistration(Rc<Listener>);

impl Drop for NodeRemovalRegistration {
    fn drop(&mut self) {
        self.0.active.set(false);
    }
}

/// Registration is confined to widget assembly. Cancellation never mutates
/// the list, so a nested dispatch sees the same order without a snapshot.
#[derive(Default)]
pub struct NodeRemovalRegistry {
    before_unlink: Vec<Weak<Listener>>,
    removed_elements: Vec<Weak<Listener>>,
}

impl NodeRemovalRegistry {
    pub fn RegisterBeforeUnlink(
        &mut self,
        observer: Box<dyn INodeRemovalListener>,
    ) -> NodeRemovalRegistration {
        let listener = Rc::new(Listener {
            observer,
            active: Cell::new(true),
        });
        self.before_unlink.push(Rc::downgrade(&listener));
        NodeRemovalRegistration(listener)
    }

    /// Element::RemovedFrom is sent for each element in a removed subtree.
    /// Only listeners that need this second phase participate.
    pub fn Register(&mut self, observer: Box<dyn INodeRemovalListener>) -> NodeRemovalRegistration {
        let registration = self.RegisterBeforeUnlink(observer);
        self.removed_elements.push(Rc::downgrade(&registration.0));
        registration
    }

    fn Active(list: &[Weak<Listener>]) -> impl Iterator<Item = Rc<Listener>> + '_ {
        list.iter()
            .filter_map(Weak::upgrade)
            .filter(|listener| listener.active.get())
    }

    pub fn NodeWillBeRemoved(&self, node: &NodeRemoval<'_>) {
        for listener in Self::Active(&self.before_unlink) {
            listener.observer.NodeWillBeRemoved(node);
        }
    }

    pub fn ElementRemoved(&self, element: &ElementRemoval<'_>) {
        for listener in Self::Active(&self.removed_elements) {
            listener.observer.ElementRemoved(element);
        }
    }
}
