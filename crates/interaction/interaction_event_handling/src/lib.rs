//! EventHandlingUnit's Blink classes (`crates/interaction/README.md`,
//! "Units", step C8b): core/input (EventHandler, MouseEventManager,
//! PointerEventManager, KeyboardEventManager, TouchEventManager,
//! GestureManager, the drag and selection frames), core/frame
//! (WebFrameWidgetImpl, EventHandlerRegistry, the LocalFrameView /
//! LocalFramePage interfaces, context-menu coordinates) and core/events' WebInputEvent conversion.
//!
//! The facade (`interaction`) keeps the unit's frame binding and the
//! dispatcher leaves that still name facade types, and implements the
//! frame interfaces declared here (`LocalFrameEventDispatch`,
//! `LocalFrameView`, `LocalFramePage`, `EventHandlerFrame`, ...); it
//! re-exports this crate as `interaction::core` and
//! `interaction::event_handling_unit::{source_input_managers, mouse_autoscroll}`.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod core;
pub mod event_handling_unit;
