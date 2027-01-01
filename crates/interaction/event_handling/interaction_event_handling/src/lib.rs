//! Widget assembly. Devices borrow the attached frame for one synchronous turn.
#![allow(non_snake_case)]

mod widget_event_handler;
pub use interaction_scroll_controls::{
    FrameScrollControls, IFrameScrollbars, IScrollControlsClient, IScrollControlsEngine,
    ScrollControlsEngine,
};
pub use interaction_autoscroll as autoscroll;
pub use interaction_autoscroll::{AutoscrollEngine, IAutoscrollEngine};
pub use interaction_cursor::{
    Cursor, CursorEngine, CursorInput, CursorRefresh, CursorSelection, CursorType,
    CursorUpdateRegistration, CursorUpdateRegistry, ICursorEngine,
};
pub use interaction_drag::{
    DragTargetEngine, DragTargetInput, DragTargetPhase, DragTargetTurn, IDragTargetEngine,
    IDragTargetFrame,
};
pub use interaction_drag_source::{
    DragAndDropToolType, DragHandlingResult, DragSourceEnd, DragSourceEngine, DragSourceInput,
    IDragSourceEngine, IDragSourceFrame,
};
pub use interaction_gesture_input::{GestureInput, GestureInputEngine, IGestureInputEngine};
pub use interaction_hover::{
    HoverEngine, HoverInput, HoverRegistration, HoverRegistry, IHoverEngine, IHoverTimerFrame,
    IHoverView,
};
pub use interaction_input_frame::node_removal::{
    ElementRemoval, INodeRemovalListener, NodeRemoval, NodeRemovalRegistration, NodeRemovalRegistry,
};
pub use interaction_input_frame::{core, event_handling_unit, InputFrame};
pub use interaction_keyboard_input::{
    FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputEngine, KeyboardInputEngine,
    WidgetKeyboardState,
};
pub use interaction_mouse_input::{IMouseInputEngine, MouseInput, MouseInputEngine};
pub use interaction_pointer_input::{
    IPointerInputEngine, PointerInput, PointerInputEngine, PointerPacket,
};
pub use interaction_wheel_input::{IWheelInputEngine, WheelInput, WheelInputEngine};
pub use widget_event_handler::EventHandlingEngine;
