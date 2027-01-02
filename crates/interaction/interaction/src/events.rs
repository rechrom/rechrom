//! WebAPI topic: Blink core/dom/events and core/events, the Event and
//! EventTarget classes the bindings construct, dispatch through and attach
//! listeners to (crate `interaction_event_dispatch`), plus the listener
//! invocation values of the facade's EventDispatchUnit and the frame's
//! EventHandlerRegistry targets (core/frame/event_handler_registry.h).
//!
//! Each item is listed by name; this topic never re-exports a whole crate.

// core/dom/events/event.h
pub use interaction_event_dispatch::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit,
    EventInterface, EventRef, EventTargetKind, EventTargetRef, EventTimeStampContext, PassiveMode,
    PhaseType,
};
// core/dom/events/event_target.h
pub use interaction_event_dispatch::core::dom::events::event_target::{
    EventTarget, EventTargetHost, ExceptionState, ScopedEventListenerInvoker, ScriptForbiddenScope,
    TaskAttributionState,
};
// core/dom/events/event_target_impl.h
pub use interaction_event_dispatch::core::dom::events::event_target_impl::EventTargetImpl;
// core/dom/events/event_listener.h
pub use interaction_event_dispatch::core::dom::events::event_listener::{
    EventListener, EventListenerRef, ExecutionContext,
};
// core/dom/events/registered_event_listener.h
pub use interaction_event_dispatch::core::dom::events::registered_event_listener::RegisteredEventListener;
// core/dom/events/add_event_listener_options_resolved.h
pub use interaction_event_dispatch::core::dom::events::add_event_listener_options_resolved::{
    AddEventListenerOptionsResolved,
};
// core/dom/events/event_modifier_init.idl
pub use interaction_event_dispatch::core::dom::events::event_modifier_init::EventModifierInit;

// core/events/*
pub use interaction_event_dispatch::core::events::animation_event::AnimationEvent;
pub use interaction_event_dispatch::core::events::animation_playback_event::AnimationPlaybackEvent;
pub use interaction_event_dispatch::core::events::transition_event::TransitionEvent;
pub use interaction_event_dispatch::core::events::error_event::ErrorEvent;
pub use interaction_event_dispatch::core::events::focus_event::{FocusEvent, FocusEventInit};
pub use interaction_event_dispatch::core::events::form_data_event::FormDataEvent;
pub use interaction_event_dispatch::core::events::hash_change_event::HashChangeEvent;
pub use interaction_event_dispatch::core::events::input_event::{
    DataTransferRef, InputEvent, InputEventInit, RangeExceptionState,
};
pub use interaction_event_dispatch::core::events::keyboard_event::{KeyboardEvent, KeyboardEventRef};
pub use interaction_event_dispatch::core::events::media_query_list_event::MediaQueryListEvent;
pub use interaction_event_dispatch::core::events::message_event::MessageEvent;
pub use interaction_event_dispatch::core::events::mouse_event::{
    MenuSourceType, MouseCoordinateContext, MouseEvent, SyntheticEventType,
};
pub use interaction_event_dispatch::core::events::mouse_event_init::MouseEventInit;
pub use interaction_event_dispatch::core::events::page_transition_event::PageTransitionEvent;
pub use interaction_event_dispatch::core::events::pointer_event::{PointerEvent, PointerEventRef};
pub use interaction_event_dispatch::core::events::pointer_event_init::PointerEventInit;
pub use interaction_event_dispatch::core::events::pop_state_event::PopStateEvent;
pub use interaction_event_dispatch::core::events::promise_rejection_event::PromiseRejectionEvent;
pub use interaction_event_dispatch::core::events::progress_event::{
    ProgressEvent, ProgressEventInit,
};
pub use interaction_event_dispatch::core::events::toggle_event::ToggleEvent;
pub use interaction_event_dispatch::core::events::ui_event::{
    AbstractViewRef, InputDeviceCapabilitiesRef, UIEvent,
};
pub use interaction_event_dispatch::core::events::ui_event_init::UIEventInit;
pub use interaction_event_dispatch::core::events::ui_event_with_key_state::UIEventWithKeyState;
// The UI Events, clipboard, form and lifecycle Event subclasses the
// bindings construct and read (webapi_events `ui_event_interfaces`).
pub use interaction_event_dispatch::core::events::before_unload_event::BeforeUnloadEvent;
pub use interaction_event_dispatch::core::events::clipboard_event::ClipboardEvent;
pub use interaction_event_dispatch::core::events::close_event::CloseEvent;
pub use interaction_event_dispatch::core::events::command_event::CommandEvent;
pub use interaction_event_dispatch::core::events::composition_event::{
    CompositionEvent, CompositionEventInit,
};
pub use interaction_event_dispatch::core::events::content_visibility_auto_state_change_event::ContentVisibilityAutoStateChangeEvent;
pub use interaction_event_dispatch::core::events::drag_event::DragEvent;
pub use interaction_event_dispatch::core::events::keyboard_event_init::KeyboardEventInit;
pub use interaction_event_dispatch::core::events::page_reveal_event::{
    PageRevealEvent, PageSwapEvent,
};
pub use interaction_event_dispatch::core::events::security_policy_violation_event::{
    SecurityPolicyViolationEvent, SecurityPolicyViolationEventData,
};
pub use interaction_event_dispatch::core::events::snap_event::SnapEvent;
pub use interaction_event_dispatch::core::events::storage_event::StorageEvent;
pub use interaction_event_dispatch::core::events::submit_event::{SubmitEvent, SubmitEventInit};
pub use interaction_event_dispatch::core::events::text_event::{TextEvent, TextEventInputType};
pub use interaction_event_dispatch::core::events::touch_event::{Touch, TouchEvent, TouchListValues};
pub use interaction_event_dispatch::core::events::wheel_event::{WheelEvent, WheelEventInit};
pub use interaction_event_dispatch::core::dom::events::event_path::{TouchListRef, TouchRef};

// core/input/input_device_capabilities.h
pub use interaction_event_dispatch::core::input::input_device_capabilities::InputDeviceCapabilities;

// base/time/time.h (the Event clock's time base)
pub use interaction_input::base::time::time::TimeTicks;

// The EventDispatchUnit's listener invocation values and DOM event targets.
pub use crate::event_dispatch_unit::dom_event::DomEventTargets;
pub use crate::event_dispatch_unit::event::{
    EventListenerInterest, EventListenerInvocation, EventListenerResult, EventPhase,
    StaticRangeForInputEvent,
};

// core/frame/event_handler_registry.h
pub use interaction_event_handling::core::frame::event_handler_registry::{
    EventHandlerRegistryTarget, EventHandlerRegistryTargets, EventListenerProperties,
};
