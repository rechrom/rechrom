//! WebAPI events area: the Web IDL side of Blink core/dom/events and
//! core/events (Event, UIEvent, MouseEvent, InputEvent, ... wrappers over the
//! translated Blink Events; EventTarget listener records and their
//! JSBasedEventListener invocation). The Events and EventTargets themselves
//! are Interaction's (`interaction::events`, over the translated
//! interaction_event_dispatch); this package binds script values to them.
//!
//! An area package (crates/script/webapi/README.md): it names `webapi_bindings`,
//! its upstream engines (`dom`, `interaction`) and value roots, never the
//! `webapi` facade or another webapi_* area. Needs that belong to other
//! areas (the Window view projection, DataTransfer and
//! InputDeviceCapabilities wrappers, the binding host graph) arrive through
//! the facade-implemented ports `script_event::ScriptEventHost` and
//! `event_listeners::ListenerBindingGraph`.
#![allow(non_snake_case)]

pub mod bindings;
pub mod bound_events;
pub mod data_transfer;
pub mod event_clock;
pub mod event_handler_attributes;
pub mod event_listener_invocation;
pub mod event_listeners;
pub mod event_target_binding;
pub mod idl;
pub mod input_event;
pub mod lifecycle_event;
pub mod realm_events;
pub mod script_event;
pub mod script_event_binding;
pub mod touch;
pub mod window_invocation;
