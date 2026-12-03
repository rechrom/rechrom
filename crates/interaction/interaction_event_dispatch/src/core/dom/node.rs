//! Node's event dispatch members (core/dom/node.{h,cc}): Node::DispatchScopedEvent
//! and Node::DispatchDOMActivateEvent over EventDispatcher. The Node's own
//! default handlers stay with their elements (`interaction_default`).

use super::events::{
    event::{EventClock, EventInterface, EventRef, EventTargetRef},
    event_dispatch_result::DispatchEventResult,
    event_dispatcher::{EventDispatcher, ScopedEventQueue},
    node_event_targets::DomEventPaths,
    event_target::EventTarget,
};
use crate::core::events::ui_event::{AbstractViewRef, UIEvent};

/// The dispatch half of Blink's `Node` for an EventTarget node.
pub struct Node;

impl Node {
    // Source: node.cc:3364-3367 (Node::DispatchScopedEvent): the event is
    // trusted, then EventDispatcher::DispatchScopedEvent queues it on the
    // frame's ScopedEventQueue.
    pub fn DispatchScopedEvent(
        node: &EventTargetRef,
        event: EventRef,
        paths: &DomEventPaths,
        queue: &dyn ScopedEventQueue,
    ) {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        EventDispatcher::DispatchScopedEventWithQueue(node, event, paths, queue);
    }

    // Source: node.cc:3373-3396 (Node::DispatchDOMActivateEvent's event):
    // a DOMActivate UIEvent with the Document's window as view, the
    // underlying event and its composed flag; a disconnected node copies the
    // underlying event's path.
    pub fn CreateDOMActivateEvent(
        underlying: &EventRef,
        view: Option<AbstractViewRef>,
        detail: i32,
        clock: &dyn EventClock,
        is_connected: bool,
        bubbles_inheritance: bool,
    ) -> EventRef {
        let (bubbles, composed) = {
            let event = underlying.borrow();
            (event.BaseEvent().bubbles(), event.BaseEvent().composed())
        };
        let mut event = UIEvent::Create(clock);
        event.initUIEvent(
            "DOMActivate",
            !bubbles_inheritance || bubbles,
            true,
            view,
            detail,
        );
        event
            .BaseEventMut()
            .SetUnderlyingEvent(Some(underlying.clone()));
        event.BaseEventMut().SetComposed(composed);
        if !is_connected {
            event.BaseEventMut().SetCopyEventPathFromUnderlyingEvent();
        }
        EventRef::new(event)
    }

    // Source: node.cc:3373-3396,3391 (Node::DispatchDOMActivateEvent): the
    // event goes through Node::DispatchScopedEvent and its result is read
    // from the event. The detail is the underlying UIEventWithKeyState's.
    pub fn DispatchDOMActivateEvent(
        node: &EventTargetRef,
        underlying: &EventRef,
        view: Option<AbstractViewRef>,
        clock: &dyn EventClock,
        paths: &DomEventPaths,
        queue: &dyn ScopedEventQueue,
    ) -> DispatchEventResult {
        let detail = underlying
            .borrow()
            .AsUIEventWithKeyState()
            .map_or(0, |event| event.detail());
        let event = Self::CreateDOMActivateEvent(
            underlying,
            view,
            detail,
            clock,
            node.IsConnected(),
            foundation::RuntimeEnabledFeatures::DOMActivateBubblesInheritanceEnabled(),
        );
        Self::DispatchScopedEvent(node, event.clone(), paths, queue);
        let result = EventTarget::GetDispatchEventResult(event.borrow().BaseEvent());
        result
    }
}
