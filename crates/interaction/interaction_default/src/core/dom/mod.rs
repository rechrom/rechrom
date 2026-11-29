pub mod element;
pub mod node;

pub mod native_mutation_observer;

pub mod abort_controller;
pub mod abort_signal;
pub mod abort_signal_registry;
pub mod element_interest;

// FocusParams is FocusUnit's value (interaction_focus); the element default
// actions in this crate name it at its Blink path core/dom/focus_params.h.
pub use interaction_focus::core::dom::focus_params;
