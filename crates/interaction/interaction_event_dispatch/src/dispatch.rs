//! Node::DispatchEvent and LocalDOMWindow::DispatchEvent on a retained target.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/dom/events/event_dispatcher.cc:72-93,136-152 and
//! core/frame/local_dom_window.cc:2371. A queued event enters at delivery.
use crate::core::{
    dom::events::{
        event::{EventRef, EventTargetKind, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
        event_dispatcher::{BaseEventDispatchHook, EventDispatcher, EventDispatcherContext},
        event_path::LocalEventDispatch,
        event_target::EventTarget,
        node_event_targets::DomEventPaths,
    },
    events::mouse_event::MouseNestedDispatch,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EventDispatchMode {
    Normal,
    /// DispatchSimulatedClick calls Dispatch directly. In particular, it
    /// skips the MouseEvent override that could generate a second click.
    SimulatedClick,
}

/// All references belong to this delivery. The event already has its original
/// target. Its path, listener state and default actions remain live on reentry.
pub struct EventDispatch<'a> {
    pub event: &'a EventRef,
    pub target: &'a EventTargetRef,
    pub mode: EventDispatchMode,
    pub paths: &'a DomEventPaths,
    pub local_events: &'a dyn LocalEventDispatch,
    pub nested: &'a dyn MouseNestedDispatch,
}

pub struct EventDispatchEngine;

impl EventDispatchEngine {
    pub fn DispatchEvent(&self, dispatch: EventDispatch<'_>) -> DispatchEventResult {
        let EventDispatch {
            event,
            target,
            mode,
            paths,
            local_events,
            nested,
        } = dispatch;
        if target.Kind() == EventTargetKind::Window {
            return local_events.DispatchWindowEvent(target, event);
        }
        // Drop the event borrow before any listener or nested dispatch runs.
        let hook = match mode {
            EventDispatchMode::Normal => Some(event.borrow().PrepareDispatchHook(nested)),
            EventDispatchMode::SimulatedClick => None,
        };
        let context = EventDispatcherContext {
            paths,
            local_events,
            event_dispatch: hook.as_deref().unwrap_or(&BaseEventDispatchHook),
        };
        EventDispatcher::DispatchEvent(target.clone(), event.clone(), &context);
        EventTarget::GetDispatchEventResult(event.borrow().BaseEvent())
    }
}
