//! Page topic: the host input values the embedding hands the Interaction
//! door (`InteractionMutation::Input`): the widget's InputEvent family, the
//! MainThreadEventQueue packets and frame-aligned queue
//! (main_thread_event_queue.{h,cc}), and the embedding's input clock
//! (crate `interaction_input`, `host` and `platform::widget::input`).
//!
//! Each item is listed by name; this topic never re-exports a whole crate.

pub use interaction_input::host::frame::{
    FrameSubscription, FrameWait, GestureRoute, HostPanFrame, PendingInput, TouchAdmission,
    AckTouch, AdmitTouch, BeginGesture, ExpireDebounce, FlingInput, GestureDisposition,
    GestureFeedback, QueueGesture, RouteGesture, WidgetInputRouter, WidgetUpdate,
};
pub use interaction_input::host::generated_fling_input::WheelHostSidecar;
pub use interaction_input::host::host_event_clock::{HostEventClock, HostInputClock};
pub use interaction_input::host::input_event::{
    CompositionEvent, CompositionEventType, ConvertedWebInputEvent, DomCodeForKey, EventModifiers,
    FocusEvent, FocusEventType, HostOnlyInputKind, InputDispatchType, InputEvent, KeyEvent,
    KeyEventType, LegacyKeyCode, MouseButton, MouseEvent, MouseEventType, Offset, PointerEvent,
    PointerEventType, PointerType, ScrollGranularity, TextInputEvent, TextInputRange, TouchArbitration,
    TouchArbitrationChange, TouchDelivery, TouchEvent,
    TouchEventType, TouchPoint, TouchPointState, WebGestureEvent, WebInputConversionError, WheelEvent,
    WheelMetadata, WheelPhase, WheelRailsMode,
};
pub use interaction_input::platform::widget::input::frame_aligned_input_queue::{
    BorrowedInputPacket, DispatchedFrameInput, FrameAlignedInputQueue, MainThreadEventAck,
    OwnedInputPacket, QueuedFrameInput, TouchDisposition, TouchInputRouter, WidgetInput,
};

pub use interaction_input::ui::base::ime::ime_text_span::{
    ImeTextSpan, Thickness as ImeTextSpanThickness, UnderlineStyle as ImeTextSpanUnderlineStyle,
};

/// Blink's public WebInputEvent family and the ui / mojom input values the
/// embedding converts to and from (third_party/blink/public/common/input,
/// ui/events, ui/base/mojom, blink/public/mojom/input).
pub mod web {
    pub use interaction_input::platform::widget::input::cursor_control_handler::{
        CursorControlDisposition, CursorControlHandler,
    };
    pub use interaction_input::public::common::frame::user_activation_state::UserActivationNotificationType;
    pub use interaction_input::public::common::input::web_gesture_event::{
        GestureDevice, InertialPhaseState, WebGestureEvent,
    };
    pub use interaction_input::public::common::input::web_input_event::{
        Type, WebInputEvent, WebInputEventPayload,
    };
    pub use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
    pub use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
    pub use interaction_input::public::common::input::web_mouse_wheel_event::{
        Phase, WebMouseWheelEvent,
    };
    pub use interaction_input::public::common::input::web_pointer_event::WebPointerEvent;
    pub use interaction_input::public::common::input::web_pointer_properties::{Button, PointF};
    pub use interaction_input::public::common::input::web_touch_event::WebTouchEvent;
    pub use interaction_input::ui::events::event_latency_metadata::EventLatencyMetadata;
    pub use interaction_input::public::mojom::input::input_event_result::{
        InputEventResultSource, InputEventResultState,
    };
    pub use interaction_input::public::mojom::input::input_handler::EditCommand;
    pub use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;
    pub use interaction_input::ui::events::gesture_detection::filtered_gesture_provider::GestureTouchActionFilterHandle;
    pub use interaction_input::ui::events::types::scroll_types::ScrollGranularity;
}

/// The browser-side input router the embedding runs before the widget:
/// FlingController, GestureEventQueue and MiddleClickAutoscroll
/// (components/input).
pub mod router {
    pub use interaction_input::components::input::fling_controller::{
        FlingControllerOutput, GeneratedFlingEvent,
    };
    pub use interaction_input::components::input::gesture_event_queue::{
        DebounceEffect, ForwardedGesture, GestureEventAck, GestureEventQueue,
    };
    pub use interaction_input::components::input::middle_click_autoscroll::MiddleClickAutoscroll;
}
