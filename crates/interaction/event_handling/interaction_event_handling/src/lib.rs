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

pub use core::input::widget_event_handler::EventHandlingEngine;
pub use interaction_autoscroll as autoscroll;
pub use interaction_autoscroll::{AutoscrollEngine, IAutoscrollEngine};
pub use interaction_cursor::{Cursor, CursorEngine, CursorInput, CursorSelection, CursorType, ICursorEngine};
pub use interaction_drag::{DragTargetEngine, DragTargetInput, DragTargetPhase, IDragTargetEngine, IDragTargetFrame,};
pub use interaction_drag_source::{
    DragAndDropToolType, DragHandlingResult, DragSourceEngine, DragSourceInput,
    IDragSourceEngine, IDragSourceFrame,
};
pub use interaction_gesture_input::{GestureInputEngine, IGestureInputEngine, IGestureInputTarget};
pub use interaction_hover::{HoverEngine, HoverInput, IHoverEngine, IHoverTimerFrame, IHoverView};
pub use interaction_keyboard_input::{
    FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputEngine, IKeyboardInputFrame,
    KeyboardInputEngine, WidgetKeyboardState,
};
pub use interaction_mouse_input::{
    IMouseInputClient, IMouseInputEngine, MouseContextMenuSettings, MouseInputEngine, MousePacket,
};
pub use interaction_pointer_input::{
    IPointerInputClient, IPointerInputEngine, PointerInputEngine, PointerPacket,
};
pub use interaction_wheel_input::{IWheelInputEngine, WheelInput, WheelInputEngine};
