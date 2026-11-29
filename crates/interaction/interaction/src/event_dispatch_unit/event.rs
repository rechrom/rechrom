//! Rechrom Adapter: event names and the listener-invocation boundary.
//!
//! Every event is the translated Blink `Event` (`interaction_event_dispatch`),
//! created where Blink creates it and dispatched as that same object.
//! EventDispatcher, EventPath and EventTarget retain propagation, retargeting,
//! passive cancellation and listener ordering ownership. This module contains
//! no dispatch traversal, DOM tree representation or copy of an Event.
#![allow(non_snake_case, non_camel_case_types)]

pub use crate::event_dispatch_unit::dispatcher::editor_target_ranges::StaticRangeForInputEvent;

use interaction_event_dispatch::core::dom::events::{
    event::{EventRef, EventTargetRef},
    event_dispatcher::EventDispatchHook,
};
use interaction_event_dispatch::core::events::mouse_event::MouseNestedDispatch;
use std::sync::atomic::{AtomicU64, Ordering};

// cpp: interaction/event.h:21-56
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventType {
    kMouseMove,
    kMouseDown,
    kMouseUp,
    kClick,
    kDoubleClick,
    kContextMenu,
    kMouseEnter,
    kMouseLeave,
    kPointerMove,
    kPointerRawUpdate,
    kPointerDown,
    kPointerUp,
    kPointerCancel,
    kPointerEnter,
    kPointerLeave,
    kWheel,
    kKeyDown,
    kKeyPress,
    kKeyUp,
    kCompositionStart,
    kCompositionUpdate,
    kCompositionEnd,
    kTextInput,
    kBeforeInput,
    kInput,
    kChange,
    kFocus,
    kFocusIn,
    kBlur,
    kFocusOut,
    kSubmit,
    kReset,
    kDOMContentLoaded,
    kReadyStateChange,
    kLoad,
    kCustom,
    kMouseOver,
    kMouseOut,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventPhase {
    #[default]
    kNone,
    kCapturing,
    kAtTarget,
    kBubbling,
}
// cpp: interaction/event.cc:10-13
pub fn NextEventIdentity() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// cpp: interaction/event.cc:125-163
pub fn EventTypeName(r#type: EventType) -> &'static str {
    match r#type {
        EventType::kMouseMove => "mousemove",
        EventType::kMouseDown => "mousedown",
        EventType::kMouseUp => "mouseup",
        EventType::kClick => "click",
        EventType::kDoubleClick => "dblclick",
        EventType::kContextMenu => "contextmenu",
        EventType::kMouseEnter => "mouseenter",
        EventType::kMouseLeave => "mouseleave",
        EventType::kMouseOver => "mouseover",
        EventType::kMouseOut => "mouseout",
        EventType::kPointerMove => "pointermove",
        EventType::kPointerRawUpdate => "pointerrawupdate",
        EventType::kPointerDown => "pointerdown",
        EventType::kPointerUp => "pointerup",
        EventType::kPointerCancel => "pointercancel",
        EventType::kPointerEnter => "pointerenter",
        EventType::kPointerLeave => "pointerleave",
        EventType::kWheel => "wheel",
        EventType::kKeyDown => "keydown",
        EventType::kKeyPress => "keypress",
        EventType::kKeyUp => "keyup",
        EventType::kCompositionStart => "compositionstart",
        EventType::kCompositionUpdate => "compositionupdate",
        EventType::kCompositionEnd => "compositionend",
        EventType::kTextInput => "textInput",
        EventType::kBeforeInput => "beforeinput",
        EventType::kInput => "input",
        EventType::kChange => "change",
        EventType::kFocus => "focus",
        EventType::kFocusIn => "focusin",
        EventType::kBlur => "blur",
        EventType::kFocusOut => "focusout",
        EventType::kSubmit => "submit",
        EventType::kReset => "reset",
        EventType::kDOMContentLoaded => "DOMContentLoaded",
        EventType::kReadyStateChange => "readystatechange",
        EventType::kLoad => "load",
        EventType::kCustom => "",
    }
}
// cpp: interaction/event.h:92-108
/// One listener-invocation step of a dispatch: the dispatched Blink Event
/// itself (its identity is `EventRef::Identity`) and the target, current
/// target and phase that step runs at.
pub struct EventListenerInvocation<'a> {
    pub event: &'a EventRef,
    pub target_node_id: u64,
    pub current_target_node_id: u64,
    pub phase: EventPhase,
    pub capture_listeners: bool,
    pub focused_node_id: Option<u64>,
}
impl<'a> EventListenerInvocation<'a> {
    pub fn new(event: &'a EventRef) -> Self {
        Self {
            event,
            target_node_id: 0,
            current_target_node_id: 0,
            phase: EventPhase::kAtTarget,
            capture_listeners: false,
            focused_node_id: None,
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct EventListenerResult {
    pub prevent_default: bool,
    pub stop_propagation: bool,
    pub stop_immediate_propagation: bool,
}
// C++ const-callable std::function can reenter dispatch. Rc<Fn> keeps that
// behavior. The retained DOM handle permits callback DOM mutation
// without a borrowed Document or arena node address surviving the call.
pub type GenericEventListenerDispatcher<'a, Document, MutationEmitter> = std::rc::Rc<
    dyn Fn(&EventListenerInvocation<'_>, &Document, &MutationEmitter) -> EventListenerResult + 'a,
>;

pub type EventListenerDispatcher<'a> = GenericEventListenerDispatcher<
    'a,
    crate::interaction_contract::InteractionDocument,
    crate::interaction_contract::InteractionDOMMutationEmitter,
>;

/// Read-only projection of EventTarget's original listener map. The owner is
/// retained independently of the JavaScript bindings borrow, so synchronous
/// listener mutation is visible to later phases in the same dispatch.
///
/// Chromium: core/dom/events/event_target.h:414-438;
/// core/dom/events/event_listener_map.cc:56-76.
pub trait EventListenerInterest {
    fn HasPointerEventHandlers(&self) -> bool;
    fn HasPointerRawUpdateEventHandlers(&self) -> bool;
    fn HasTouchEventHandlers(&self) -> bool;
    fn HasBlockingTouchHandler(
        &self,
        document: dom::persistent_document::DOMOwnerHandle,
        target_node_id: u64,
    ) -> bool;
    fn HasAttributeEventListener(
        &self,
        document: dom::persistent_document::DOMOwnerHandle,
        target_node_id: u64,
        event_type: &str,
    ) -> bool;
    fn HasEventListeners(
        &self,
        document: dom::persistent_document::DOMOwnerHandle,
        target_node_id: u64,
        event_type: &str,
    ) -> bool;
    fn HasCapturingEventListeners(
        &self,
        document: dom::persistent_document::DOMOwnerHandle,
        target_node_id: u64,
        event_type: &str,
    ) -> bool;
}

pub type EventListenerInterestRef = std::rc::Rc<dyn EventListenerInterest>;

// Rechrom Adapter port. IDs are WebAPI identities (0 denotes Window), not
// indices into another tree. ResolveTarget must return the DOM owner's stable
// handle for every repeated lookup, including detached retained nodes.
pub trait EventTargetResolver {
    fn ResolveTarget(&self, node_id: u64) -> Option<EventTargetRef>;
    fn NodeId(&self, target: &EventTargetRef) -> Option<u64>;
    fn DocumentOwnerIdentity(&self) -> Option<u128> {
        None
    }
}

/// The dispatch-time view of one Blink Event: its source virtual dispatch
/// hook and the listener requests applied to it. It holds the EventRef
/// itself; nothing of the Event is copied.
pub struct EventProjection {
    event: EventRef,
}

impl EventProjection {
    pub fn FromCanonical(event: EventRef) -> Self {
        Self { event }
    }

    pub fn EventRef(&self) -> EventRef {
        self.event.clone()
    }

    /// Prepare the source virtual dispatch hook without holding an event
    /// RefCell borrow across synchronous JavaScript/listener reentry.
    pub fn DispatchHook<'a>(
        &self,
        nested: &'a dyn MouseNestedDispatch,
    ) -> Box<dyn EventDispatchHook + 'a> {
        self.event.borrow().PrepareDispatchHook(nested)
    }

    /// Apply listener requests on the Event while its translated
    /// passive-listener mode is active. Event::preventDefault owns cancelability
    /// and passive checks; the adapter must never set defaultPrevented directly.
    pub fn ApplyListenerResult(&self, result: EventListenerResult) {
        let mut owner = self.event.borrow_mut();
        if result.prevent_default {
            owner.preventDefault();
        }
        let base = owner.BaseEventMut();
        if result.stop_propagation {
            base.stopPropagation();
        }
        if result.stop_immediate_propagation {
            base.stopImmediatePropagation();
        }
    }
}
