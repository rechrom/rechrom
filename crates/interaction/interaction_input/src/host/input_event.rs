// Copyright 2014 The Chromium Authors
// Chromium key mapping data is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.

//! Rechrom host input boundary. These values retain the existing embedding API.
//!
//! Adapter: routing hints, native wheel metadata and `Instant` stay on the host
//! value; none is embedded into a Chromium Web event. Conversion borrows its
//! input, so the facade can retain those values alongside the translated event.
//! The embedding supplies `TimeTicks` in its chosen monotonic clock domain;
//! an `Instant` cannot be assigned Chromium's epoch without that clock mapping.

use crate::ui::events::keycodes::dom::keycode_converter::{WebDomCode, WebDomKey};
use crate::base::time::time::TimeTicks;
pub use crate::public::common::input::web_gesture_event::WebGestureEvent;
use crate::public::common::input::web_input_event::DispatchType as WebDispatchType;
use crate::public::common::input::web_input_event::{
    RailsMode, Type as WebEventType, WebInputEvent,
};
use crate::public::common::input::web_keyboard_event::WebKeyboardEvent;
use crate::public::common::input::web_mouse_event::WebMouseEvent;
use crate::public::common::input::web_mouse_wheel_event::{
    Phase, ScrollGranularity as WebScrollGranularity, WebMouseWheelEvent,
};
use crate::public::common::input::web_pointer_event::WebPointerEvent;
use crate::public::common::input::web_pointer_properties::{
    Button, PointerType as WebPointerType,
};
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::public::common::input::web_touch_point::{
    TouchState as WebTouchState, WebTouchPoint,
};

// Adapter: platform-independent host coordinates. The Page adapter converts
// its layout-space value at the boundary; interaction does not depend on
// LayoutNG storage or types.
pub use foundation::LayoutOffset as Offset;

// Adapter: retained Rechrom host API; not a Chromium declaration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventModifiers {
    pub alt: bool,
    pub control: bool,
    pub meta: bool,
    pub shift: bool,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEventType {
    #[default]
    kMove,
    kDown,
    kUp,
    kClick,
    kDoubleClick,
    kContextMenu,
    kEnter,
    kLeave,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseButton {
    #[default]
    kNone,
    kPrimary,
    kMiddle,
    kSecondary,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerEventType {
    #[default]
    kMove,
    kRawUpdate,
    kDown,
    kUp,
    kCancel,
    kEnter,
    kLeave,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerType {
    #[default]
    kMouse,
    kPen,
    kTouch,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyEventType {
    #[default]
    kDown,
    kUp,
    /// The platform's separate committed character event (WebInputEvent::kChar).
    kChar,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositionEventType {
    kStart,
    #[default]
    kUpdate,
    kEnd,
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusEventType {
    #[default]
    kFocus,
    kBlur,
    /// TextControlElement::select's focus (text_control_element.cc:346-354):
    /// FocusParams(SelectionBehaviorOnFocus::kNone, kScript) then
    /// RestoreCachedSelection, which neither reveals the selection nor
    /// scrolls the control into view.
    kSelectFocus,
}
#[derive(Clone, Debug, Default)]
pub struct MouseEvent {
    pub r#type: MouseEventType,
    pub position: Offset,
    /// Host screen coordinates in DIP, independent of viewport offsets and layout zoom.
    pub screen_position: Option<Offset>,
    /// Sample time in the host's monotonic clock, before delivery to the widget.
    pub timestamp: Option<std::time::Instant>,
    pub button: MouseButton,
    /// DOM buttons bit mask sampled by the host, including held buttons on move.
    pub buttons: u16,
    /// Native multi-click count carried by WebMouseEvent. The translated
    /// MouseEventManager owns click dispatch; this value is not a request to
    /// synthesize a DOM click in the host.
    pub click_count: i32,
    pub modifiers: EventModifiers,
    pub target_node_id: Option<u64>,
}
#[derive(Clone, Debug)]
pub struct PointerEvent {
    pub r#type: PointerEventType,
    pub pointer_type: PointerType,
    pub pointer_id: u32,
    pub position: Offset,
    pub button: MouseButton,
    pub buttons: u16,
    pub modifiers: EventModifiers,
    pub pressure: f64,
    pub primary: bool,
    pub target_node_id: Option<u64>,
    /// Device movement is independent of the absolute widget position.
    pub movement_x: i32,
    pub movement_y: i32,
    pub relative_motion: bool,
    pub width: f32,
    pub height: f32,
    pub hovering: bool,
    pub coalesced: Vec<PointerEvent>,
    pub predicted: Vec<PointerEvent>,
}
impl Default for PointerEvent {
    fn default() -> Self {
        Self {
            r#type: PointerEventType::kMove,
            pointer_type: PointerType::kMouse,
            pointer_id: 1,
            position: Offset::default(),
            button: MouseButton::kNone,
            buttons: 0,
            modifiers: EventModifiers::default(),
            pressure: 0.0,
            primary: true,
            target_node_id: None,
            movement_x: 0,
            movement_y: 0,
            relative_motion: false,
            width: 0.0,
            height: 0.0,
            hovering: false,
            coalesced: Vec::new(),
            predicted: Vec::new(),
        }
    }
}

/// Platform-neutral touch packet. Points include stationary contacts so ID
/// matching and sequence boundaries are decided by WebTouchEvent itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchEventType {
    #[default]
    kMove,
    kStart,
    kEnd,
    kCancel,
    kScrollStarted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchPointState {
    #[default]
    kUndefined,
    kReleased,
    kPressed,
    kMoved,
    kStationary,
    kCancelled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputDispatchType {
    #[default]
    kBlocking,
    kNonBlocking,
    kPassive,
    kForcedNonBlockingDueToFling,
}

#[derive(Clone, Debug)]
pub struct TouchPoint {
    pub pointer_id: u32,
    pub device_id: i32,
    pub pointer_type: PointerType,
    pub state: TouchPointState,
    pub position: Offset,
    pub movement_x: i32,
    pub movement_y: i32,
    pub pressure: f32,
    pub radius_x: f32,
    pub radius_y: f32,
    pub rotation_angle: f32,
}

impl Default for TouchPoint {
    fn default() -> Self {
        Self {
            pointer_id: 0,
            device_id: -1,
            pointer_type: PointerType::kTouch,
            state: TouchPointState::kUndefined,
            position: Offset::default(),
            movement_x: 0,
            movement_y: 0,
            pressure: f32::NAN,
            radius_x: 0.0,
            radius_y: 0.0,
            rotation_angle: 0.0,
        }
    }
}

/// Permission for a mobile pan to start. Platforms without arbitration
/// never send a change. System takeover uses the normal touch cancellation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchArbitration {
    Pending,
    /// Optional queue notification. Only requests made before this
    /// event remain blocked until the matching Granted event.
    GrantQueued,
    #[default]
    Granted,
}

/// Ordered with raw contacts, including changes between two deliveries.
/// The ID is the nonzero unique_touch_event_id of the first contact down,
/// not a pointer ID. A pending decision can precede that contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchArbitrationChange {
    pub start_id: u32,
    pub state: TouchArbitration,
    /// Host delivery time, on the same clock as the raw contact.
    pub time: std::time::Instant,
}

/// One system delivery for the current sample. Historical samples have
/// their own hardware timestamps but never start another display update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchDelivery {
    pub time: std::time::Instant,
    pub refresh_rate: f64,
}

#[derive(Clone, Debug, Default)]
pub struct TouchEvent {
    /// Optional native input-session request for this contact. This is a
    /// host correlation token, never a DOM pointer id or a focus decision.
    pub text_input_request: Option<u32>,
    pub delivery: Option<TouchDelivery>,
    pub sample_time: Option<f64>,
    pub timestamp: Option<std::time::Instant>,
    pub r#type: TouchEventType,
    pub points: Vec<TouchPoint>,
    pub modifiers: EventModifiers,
    pub dispatch_type: InputDispatchType,
    pub compositor_nonblocking: bool,
    pub compositor_nonblocking_due_to_fling: bool,
    pub moved_beyond_slop_region: bool,
    pub hovering: bool,
    pub touch_start_or_first_touch_move: bool,
    pub unique_touch_event_id: u32,
    pub coalesced: Vec<TouchEvent>,
    pub predicted: Vec<TouchEvent>,
}
/// Native wheel gesture boundary retained for safe host input coalescing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelPhase {
    #[default]
    kNone,
    kBegan,
    kChanged,
    kEnded,
    kCancelled,
}
/// WebInputEvent::RailsMode. On macOS Chromium derives this once at the
/// native event boundary and keeps the original wheel deltas for DOM event
/// dispatch; default scrolling consumes only the selected axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WheelRailsMode {
    #[default]
    kFree,
    kHorizontal,
    kVertical,
}
/// Original independent NSEvent phases (public NSEventPhase bits), plus the
/// boot-relative event timestamp. The effective WheelEvent.phase still drives
/// host dispatch; momentum identity must also survive coalescing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelMetadata {
    pub timestamp_seconds: f64,
    pub phase: u64,
    pub momentum_phase: u64,
}
#[derive(Clone, Debug, Default)]
pub struct WheelEvent {
    /// InputHandler disposition supplied by the compositor. DOM dispatch still
    /// runs; its default scroll is synchronized through main-frame deltas.
    pub compositor_owned: bool,
    /// Original impl-owned wheel callbacks. A coalesced DOM wheel acknowledges
    /// every original sample with the same canonical cancellation result.
    pub compositor_ack: Vec<u64>,
    /// Source raw wheel disposition. This is independent of whether a scroll
    /// begin is currently waiting for a main-thread hit-test callback.
    pub compositor_nonblocking: bool,
    pub phase: WheelPhase,
    /// WebMouseWheelEvent::has_synthetic_phase. The host phase handler sets
    /// this when it adds Begin/Changed/End around a phase-less wheel stream.
    pub has_synthetic_phase: bool,
    pub rails_mode: WheelRailsMode,
    pub native: Option<WheelMetadata>,
    /// Monotonic event time captured at the platform input boundary. Keeping
    /// this with the sample prevents queueing and impl-thread batching from
    /// changing the velocity seen by Chromium's elastic scroll controller.
    pub timestamp: Option<std::time::Instant>,
    pub delta_units: ScrollGranularity,
    pub position: Offset,
    pub delta: Offset,
    pub modifiers: EventModifiers,
    pub target_node_id: Option<u64>,
}

// ui/events/types/scroll_types.h. Native wheel deltas are already expressed
// in pixels; precise pixels retain the device distinction for input coalescing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ScrollGranularity {
    kScrollByPrecisePixel,
    #[default]
    kScrollByPixel,
    kScrollByLine,
    kScrollByPage,
    kScrollByDocument,
}

impl WheelEvent {
    /// MouseWheelEventQueue.cc:141-229. Host deltas already use scroll-offset
    /// sign; source wheel-to-gesture conversion preserves that sign roundtrip.
    pub fn GestureScrollDelta(&self, native_shift_wheel: bool) -> (Offset, Offset) {
        let mut delta = self.delta;
        if !native_shift_wheel && self.modifiers.shift && delta.x == 0.0 {
            std::mem::swap(&mut delta.x, &mut delta.y);
        }
        if self.delta_units == ScrollGranularity::kScrollByPage {
            let sign = |value: f64| {
                if value > 0.0 {
                    1.0
                } else if value < 0.0 {
                    -1.0
                } else {
                    0.0
                }
            };
            delta = Offset {
                x: sign(delta.x),
                y: sign(delta.y),
            };
            return (delta, delta);
        }
        let unconstrained = delta;
        match self.rails_mode {
            WheelRailsMode::kFree => {}
            WheelRailsMode::kHorizontal => delta.y = 0.,
            WheelRailsMode::kVertical => delta.x = 0.,
        }
        (delta, unconstrained)
    }
}

impl WheelEvent {
    /// WebMouseWheelEvent::CanCoalesce / HaveConsistentPhase: compare both
    /// original native phases, but not timestamps; reversal is not a boundary.
    pub fn CanCoalesce(&self, next: &Self) -> bool {
        self.compositor_owned == next.compositor_owned
            && self.modifiers == next.modifiers
            && self.delta_units == next.delta_units
            && self.phase == next.phase
            && self.has_synthetic_phase == next.has_synthetic_phase
            && self.rails_mode == next.rails_mode
            && match (self.native, next.native) {
                (Some(a), Some(b)) => a.phase == b.phase && a.momentum_phase == b.momentum_phase,
                (None, None) => true,
                _ => false,
            }
    }

    /// Merge adjacent samples only while the hit target and scroll phase
    /// are unchanged. A phase boundary always needs its own dispatch.
    pub fn CoalesceForCompositor(&mut self, next: &Self) -> bool {
        if !matches!(self.phase, WheelPhase::kNone | WheelPhase::kChanged)
            || !self.CanCoalesce(next)
            || self.position != next.position
            || self.target_node_id != next.target_node_id
        {
            return false;
        }
        let x = self.delta.x + next.delta.x;
        let y = self.delta.y + next.delta.y;
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        self.delta.x = x;
        self.delta.y = y;
        self.native = next.native;
        self.timestamp = next.timestamp;
        true
    }

    /// Platform-specific default scroll action after macOS wheel railing.
    /// Keep `delta` untouched so JavaScript observes the native event.
    pub fn DefaultScrollDelta(&self) -> Offset {
        match self.rails_mode {
            WheelRailsMode::kFree => self.delta,
            WheelRailsMode::kHorizontal => Offset {
                x: self.delta.x,
                y: 0.0,
            },
            WheelRailsMode::kVertical => Offset {
                x: 0.0,
                y: self.delta.y,
            },
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct KeyEvent {
    /// WebKeyboardEvent.h:58-79. False also covers unknown input devices.
    pub is_confirmed_physical_keyboard_input: bool,
    /// Explicit protocol Char input may target the current widget without a
    /// matching native RawKeyDown. Native paired Char events leave this false.
    pub is_standalone_char: bool,
    /// RawKeyDown and its Char retain the same native ingress timestamp.
    pub timestamp: Option<std::time::Instant>,
    /// The browser's edit commands for this key (`blink.mojom.EditCommand`,
    /// WidgetInputHandler::SetEditCommandsForNextKeyEvent), in delivery
    /// order. WebFrameWidgetImpl executes them by name in
    /// HandleCurrentKeyboardEvent.
    pub edit_commands: Vec<crate::public::mojom::input::input_handler::EditCommand>,
    pub r#type: KeyEventType,
    pub key: String,
    /// UI Events `code`, derived from the physical key rather than the active
    /// keyboard layout (Blink's WebKeyboardEvent::dom_code).
    pub code: String,
    pub text: String,
    /// Native layout text before command/control/option modifiers. Access-key
    /// lookup uses this source field independently of the committed character.
    pub unmodified_text: String,
    pub native_key_code: i32,
    pub is_system_key: bool,
    pub is_browser_shortcut: bool,
    /// The platform IME consumed this physical key. Preserve RawKeyDown with
    /// VKEY_PROCESSKEY while composition/commit travels its own source path.
    pub ime_processed: bool,
    pub caps_lock: Option<bool>,
    /// Blink exposes WebKeyboardEvent::windows_key_code as KeyboardEvent.keyCode
    /// for keydown/keyup. Keypress derives its character code at dispatch.
    pub key_code: u32,
    /// DOM_KEY_LOCATION_STANDARD/LEFT/RIGHT/NUMPAD.
    pub location: u32,
    pub is_composing: bool,
    pub modifiers: EventModifiers,
    pub repeat: bool,
    pub target_node_id: Option<u64>,
}

/// Chromium retains the legacy Windows virtual-key value even on non-Windows
/// platforms because web content still consumes KeyboardEvent.keyCode/which.
pub fn LegacyKeyCode(key: &str) -> u32 {
    if key.len() == 1 {
        let byte = key.as_bytes()[0];
        return match byte {
            b'a'..=b'z' => u32::from(byte.to_ascii_uppercase()),
            b'A'..=b'Z' | b'0'..=b'9' => u32::from(byte),
            b';' | b':' => 186,
            b'=' | b'+' => 187,
            b',' | b'<' => 188,
            b'-' | b'_' => 189,
            b'.' | b'>' => 190,
            b'/' | b'?' => 191,
            b'`' | b'~' => 192,
            b'[' | b'{' => 219,
            b'\\' | b'|' => 220,
            b']' | b'}' => 221,
            b'\'' | b'"' => 222,
            _ => 0,
        };
    }
    match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "CapsLock" => 20,
        "Escape" => 27,
        " " | "Spacebar" => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "Meta" => 91,
        "ContextMenu" => 93,
        "NumLock" => 144,
        "ScrollLock" => 145,
        _ if key.starts_with('F') => key[1..]
            .parse::<u32>()
            .ok()
            .filter(|number| (1..=24).contains(number))
            .map_or(0, |number| 111 + number),
        _ => 0,
    }
}

/// Best-effort DOM `code` for protocol input that did not supply a physical
/// code. Native input always supplies the real winit physical key.
pub fn DomCodeForKey(key: &str) -> String {
    if key.len() == 1 {
        let byte = key.as_bytes()[0];
        return match byte {
            b'a'..=b'z' | b'A'..=b'Z' => format!("Key{}", (byte as char).to_ascii_uppercase()),
            b'0'..=b'9' => format!("Digit{}", byte as char),
            b' ' => "Space".into(),
            _ => String::new(),
        };
    }
    match key {
        "Control" => "ControlLeft",
        "Shift" => "ShiftLeft",
        "Alt" => "AltLeft",
        "Meta" => "MetaLeft",
        value
            if matches!(
                value,
                "Backspace"
                    | "Tab"
                    | "Enter"
                    | "Escape"
                    | "PageUp"
                    | "PageDown"
                    | "End"
                    | "Home"
                    | "ArrowLeft"
                    | "ArrowUp"
                    | "ArrowRight"
                    | "ArrowDown"
                    | "Insert"
                    | "Delete"
                    | "ContextMenu"
                    | "CapsLock"
                    | "NumLock"
                    | "ScrollLock"
            ) || value.starts_with('F') =>
        {
            value
        }
        _ => "",
    }
    .into()
}
#[derive(Clone, Debug, Default)]
pub struct CompositionEvent {
    /// Nonzero when the IME needs an acknowledgement in TextInputState.
    pub ime_sequence: u64,
    pub spans: Vec<crate::ui::base::ime::ime_text_span::ImeTextSpan>,
    /// UTF-16 code-unit offsets within preedit, matching Blink's input contract.
    pub selection: Option<(usize, usize)>,
    pub r#type: CompositionEventType,
    pub data: String,
    pub target_node_id: Option<u64>,
}
/// Absolute UTF-16 offsets in the focused editable, unlike the relative
/// selection in a composition update. A selection alone must not insert text.
#[derive(Clone, Debug)]
pub enum TextInputRange {
    Select(std::ops::Range<usize>),
    Replace(std::ops::Range<usize>),
}

#[derive(Clone, Debug, Default)]
pub struct TextInputEvent {
    pub ime_sequence: u64,
    pub range: Option<TextInputRange>,
    pub spans: Vec<crate::ui::base::ime::ime_text_span::ImeTextSpan>,
    pub text: String,
    pub target_node_id: Option<u64>,
}
#[derive(Clone, Debug, Default)]
pub struct FocusEvent {
    pub r#type: FocusEventType,
    pub target_node_id: u64,
    pub related_target_node_id: Option<u64>,
}
#[derive(Clone, Debug)]
pub enum InputEvent {
    Mouse(MouseEvent),
    Pointer(PointerEvent),
    Touch(TouchEvent),
    /// The recognizer already owns Chromium's platform-neutral gesture value,
    /// including its monotonic timestamp, contact area and touch sequence ID.
    Gesture(WebGestureEvent),
    Wheel(WheelEvent),
    Key(KeyEvent),
    Composition(CompositionEvent),
    TextInput(TextInputEvent),
    Focus(FocusEvent),
}

/// Adapter: a typed raw event, without the host's target-routing hints.
#[derive(Clone, Debug)]
pub enum ConvertedWebInputEvent {
    Mouse(WebMouseEvent),
    Pointer(WebPointerEvent),
    Touch(WebTouchEvent),
    Gesture(WebGestureEvent),
    Wheel(WebMouseWheelEvent),
    Keyboard(WebKeyboardEvent),
}

/// Adapter: IME, committed text and explicit focus use their own source paths,
/// rather than masquerading as raw keyboard or pointer events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOnlyInputKind {
    Composition,
    TextInput,
    Focus,
}

/// Adapter: host information that cannot be represented by a raw Web event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebInputConversionError {
    SyntheticMouseEvent(MouseEventType),
    PointerBoundaryEvent(PointerEventType),
    PointerIdOutOfRange(u32),
    TouchPointLimitExceeded(usize),
    KeyboardTextTooLong,
    NativeWheelPhaseOutOfRange,
    HostOnly(HostOnlyInputKind),
}

impl EventModifiers {
    // Source: third_party/blink/public/common/input/web_input_event.h:87-103.
    // Adapter: this host API exposes only these four modifier bits.
    pub fn ToWebModifiers(self) -> i32 {
        (if self.alt { WebInputEvent::kAltKey } else { 0 })
            | (if self.control {
                WebInputEvent::kControlKey
            } else {
                0
            })
            | (if self.meta {
                WebInputEvent::kMetaKey
            } else {
                0
            })
            | (if self.shift {
                WebInputEvent::kShiftKey
            } else {
                0
            })
    }
}

impl MouseButton {
    pub fn ButtonsMask(self) -> u16 {
        match self {
            Self::kNone => 0,
            Self::kPrimary => 1,
            Self::kSecondary => 2,
            Self::kMiddle => 4,
        }
    }
    // Source: third_party/blink/public/mojom/input/input_event.mojom:7-17.
    // Adapter: explicit mapping avoids relying on the host enum's discriminants.
    pub fn ToWebButton(self) -> Button {
        match self {
            Self::kNone => Button::kNoButton,
            Self::kPrimary => Button::kLeft,
            Self::kMiddle => Button::kMiddle,
            Self::kSecondary => Button::kRight,
        }
    }

    // Adapter: only a down sample proves this button is held. The host API has
    // no complete buttons mask; up/move cannot reconstruct other held buttons.
    fn DownModifier(self) -> i32 {
        match self {
            Self::kNone => 0,
            Self::kPrimary => WebInputEvent::kLeftButtonDown,
            Self::kMiddle => WebInputEvent::kMiddleButtonDown,
            Self::kSecondary => WebInputEvent::kRightButtonDown,
        }
    }
}

fn ButtonsModifiers(buttons: u16) -> i32 {
    (if buttons & 1 != 0 {
        WebInputEvent::kLeftButtonDown
    } else {
        0
    }) | (if buttons & 2 != 0 {
        WebInputEvent::kRightButtonDown
    } else {
        0
    }) | (if buttons & 4 != 0 {
        WebInputEvent::kMiddleButtonDown
    } else {
        0
    }) | (if buttons & 8 != 0 {
        WebInputEvent::kBackButtonDown
    } else {
        0
    }) | (if buttons & 16 != 0 {
        WebInputEvent::kForwardButtonDown
    } else {
        0
    })
}

// Source: ui/events/blink/web_input_event.cc:411-438. Mouse move/drag UI
// events carry the currently pressed buttons in their flags. Chromium derives
// WebMouseEvent::button from those flags even though no button changed on the
// move itself. EventHandler uses that field to distinguish a real drag from a
// move delivered after a lost native release.
fn ButtonFromButtons(buttons: u16) -> Button {
    let mut button = Button::kNoButton;
    if buttons & 1 != 0 {
        button = Button::kLeft;
    }
    if buttons & 4 != 0 {
        button = Button::kMiddle;
    }
    if buttons & 2 != 0 {
        button = Button::kRight;
    }
    button
}

impl MouseEvent {
    /// The sampled keyboard and button state, also used for local drag updates.
    pub fn ToWebModifiers(&self) -> i32 {
        self.modifiers.ToWebModifiers() | ButtonsModifiers(self.buttons)
    }


    pub(crate) fn WebType(&self) -> Result<WebEventType, WebInputConversionError> {
        let event_type = match self.r#type {
            MouseEventType::kMove => WebEventType::kMouseMove,
            MouseEventType::kDown => WebEventType::kMouseDown,
            MouseEventType::kUp => WebEventType::kMouseUp,
            MouseEventType::kContextMenu => WebEventType::kContextMenu,
            MouseEventType::kEnter => WebEventType::kMouseEnter,
            MouseEventType::kLeave => WebEventType::kMouseLeave,
            MouseEventType::kClick | MouseEventType::kDoubleClick => {
                return Err(WebInputConversionError::SyntheticMouseEvent(self.r#type));
            }
        };
        Ok(event_type)
    }

    // Source: third_party/blink/public/common/input/web_mouse_event.h:30-51.
    // Adapter: click/dblclick are DOM synthesis requests, not raw Web event
    // types. MouseEventManager and PointerEventFactory compute movement from
    // successive screen positions. Routing target_node_id stays on the host.
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<WebMouseEvent, WebInputConversionError> {
        self.ToWebEventWithWidgetScale(time_stamp, 1.0)
    }

    /// The Page host contract carries CSS viewport coordinates, while Blink's
    /// WebMouseEvent carries root-widget coordinates. Apply the current layout
    /// zoom exactly once at this adapter boundary; MouseEvent construction
    /// converts the root-frame point back to CSS client coordinates.
    pub fn ToWebEventWithWidgetScale(
        &self,
        time_stamp: TimeTicks,
        widget_scale: f32,
    ) -> Result<WebMouseEvent, WebInputConversionError> {
        let event_type = self.WebType()?;
        let mut modifiers = self.ToWebModifiers();
        if self.r#type == MouseEventType::kDown {
            modifiers |= self.button.DownModifier();
        }
        let mut event = WebMouseEvent::WithType(
            event_type,
            modifiers,
            time_stamp,
            WebMouseEvent::kMousePointerId,
        );
        event.pointer_properties.SetPositionInWidgetXY(
            self.position.x as f32 * widget_scale,
            self.position.y as f32 * widget_scale,
        );
        if let Some(screen) = self.screen_position {
            event.pointer_properties.SetPositionInScreenXY(screen.x as f32, screen.y as f32);
        }
        event.pointer_properties.button = if matches!(
            self.r#type,
            MouseEventType::kMove | MouseEventType::kEnter | MouseEventType::kLeave
        ) && self.button == MouseButton::kNone
        {
            ButtonFromButtons(self.buttons)
        } else {
            self.button.ToWebButton()
        };
        event.click_count = self.click_count;
        Ok(event)
    }
}

impl PointerType {
    // Source: ui/events/event_constants.h:211-219.
    pub fn ToWebPointerType(self) -> WebPointerType {
        match self {
            Self::kMouse => WebPointerType::kMouse,
            Self::kPen => WebPointerType::kPen,
            Self::kTouch => WebPointerType::kTouch,
        }
    }
}

impl PointerEvent {
    pub(crate) fn WebTypeAndId(&self) -> Result<(WebEventType, i32), WebInputConversionError> {
        let event_type = match self.r#type {
            PointerEventType::kMove => WebEventType::kPointerMove,
            PointerEventType::kRawUpdate => WebEventType::kPointerRawUpdate,
            PointerEventType::kDown => WebEventType::kPointerDown,
            PointerEventType::kUp => WebEventType::kPointerUp,
            PointerEventType::kCancel => WebEventType::kPointerCancel,
            PointerEventType::kEnter | PointerEventType::kLeave => {
                return Err(WebInputConversionError::PointerBoundaryEvent(self.r#type));
            }
        };
        let id = i32::try_from(self.pointer_id)
            .map_err(|_| WebInputConversionError::PointerIdOutOfRange(self.pointer_id))?;
        Ok((event_type, id))
    }

    /// Adapter projection after source queue coalescing. Host-only routing and
    /// primary-pointer hints remain on this value; source owns pointer identity.
    pub(crate) fn ProjectWebEvent(&mut self, event: &WebPointerEvent) {
        let modifiers = event.GetModifiers();
        self.buttons = (if modifiers & WebInputEvent::kLeftButtonDown != 0 {
            1
        } else {
            0
        }) | (if modifiers & WebInputEvent::kRightButtonDown != 0 {
            2
        } else {
            0
        }) | (if modifiers & WebInputEvent::kMiddleButtonDown != 0 {
            4
        } else {
            0
        }) | (if modifiers & WebInputEvent::kBackButtonDown != 0 {
            8
        } else {
            0
        }) | (if modifiers & WebInputEvent::kForwardButtonDown != 0 {
            16
        } else {
            0
        });
        self.r#type = match event.GetType() {
            WebEventType::kPointerDown => PointerEventType::kDown,
            WebEventType::kPointerUp => PointerEventType::kUp,
            WebEventType::kPointerCancel => PointerEventType::kCancel,
            WebEventType::kPointerRawUpdate => PointerEventType::kRawUpdate,
            WebEventType::kPointerMove => PointerEventType::kMove,
            _ => unreachable!("host pointer packet type"),
        };
        let position = event.pointer_properties.PositionInWidget();
        self.position = Offset {
            x: f64::from(position.x()),
            y: f64::from(position.y()),
        };
        self.movement_x = event.pointer_properties.movement_x;
        self.movement_y = event.pointer_properties.movement_y;
        self.pressure = f64::from(event.pointer_properties.force);
        self.width = event.width;
        self.height = event.height;
        self.hovering = event.hovering;
        self.relative_motion = event.GetModifiers() & WebInputEvent::kRelativeMotionEvent != 0;
        self.button = match event.pointer_properties.button {
            Button::kLeft => MouseButton::kPrimary,
            Button::kMiddle => MouseButton::kMiddle,
            Button::kRight => MouseButton::kSecondary,
            Button::kNoButton => MouseButton::kNone,
            _ => unreachable!("host-supported pointer button"),
        };
    }
    // Source: third_party/blink/public/common/input/web_pointer_event.h:24-40.
    // Adapter: primary is a DOM pointer-manager fact, not a raw Web property.
    // It remains on this borrowed host value, along with target_node_id.
    // Enter/leave likewise go through source boundary dispatch, not pointermove.
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<WebPointerEvent, WebInputConversionError> {
        self.ToWebEventWithWidgetScale(time_stamp, 1.0)
    }

    pub fn ToWebEventWithWidgetScale(
        &self,
        time_stamp: TimeTicks,
        widget_scale: f32,
    ) -> Result<WebPointerEvent, WebInputConversionError> {
        let (event_type, id) = self.WebTypeAndId()?;
        let mut event = WebPointerEvent::default();
        event.SetType(event_type);
        event.SetTimeStamp(time_stamp);
        let mut modifiers = self.modifiers.ToWebModifiers() | ButtonsModifiers(self.buttons);
        if self.r#type == PointerEventType::kDown {
            modifiers |= self.button.DownModifier();
        }
        event.SetModifiers(modifiers);
        if self.relative_motion {
            event.SetModifiers(modifiers | WebInputEvent::kRelativeMotionEvent);
        }
        event.pointer_properties.id = id;
        event.pointer_properties.pointer_type = self.pointer_type.ToWebPointerType();
        event.pointer_properties.button = self.button.ToWebButton();
        event.pointer_properties.force = self.pressure as f32;
        event.pointer_properties.movement_x = self.movement_x;
        event.pointer_properties.movement_y = self.movement_y;
        event.width = self.width * widget_scale;
        event.height = self.height * widget_scale;
        event.hovering = self.hovering;
        event.pointer_properties.SetPositionInWidgetXY(
            self.position.x as f32 * widget_scale,
            self.position.y as f32 * widget_scale,
        );
        // Adapter: contact geometry, hover state, screen position, movement,
        // twist and tilt are unavailable; retain source defaults.
        Ok(event)
    }
}

impl InputDispatchType {
    pub fn ToWebDispatchType(self) -> WebDispatchType {
        match self {
            Self::kBlocking => WebDispatchType::kBlocking,
            Self::kNonBlocking => WebDispatchType::kEventNonBlocking,
            Self::kPassive => WebDispatchType::kListenersNonBlockingPassive,
            Self::kForcedNonBlockingDueToFling => {
                WebDispatchType::kListenersForcedNonBlockingDueToFling
            }
        }
    }
    pub fn FromWebDispatchType(value: WebDispatchType) -> Self {
        match value {
            WebDispatchType::kBlocking => Self::kBlocking,
            WebDispatchType::kEventNonBlocking => Self::kNonBlocking,
            WebDispatchType::kListenersNonBlockingPassive => Self::kPassive,
            WebDispatchType::kListenersForcedNonBlockingDueToFling => {
                Self::kForcedNonBlockingDueToFling
            }
        }
    }
}

impl TouchPointState {
    pub fn ToWebState(self) -> WebTouchState {
        match self {
            Self::kUndefined => WebTouchState::kStateUndefined,
            Self::kReleased => WebTouchState::kStateReleased,
            Self::kPressed => WebTouchState::kStatePressed,
            Self::kMoved => WebTouchState::kStateMoved,
            Self::kStationary => WebTouchState::kStateStationary,
            Self::kCancelled => WebTouchState::kStateCancelled,
        }
    }
    pub fn FromWebState(value: WebTouchState) -> Self {
        match value {
            WebTouchState::kStateUndefined => Self::kUndefined,
            WebTouchState::kStateReleased => Self::kReleased,
            WebTouchState::kStatePressed => Self::kPressed,
            WebTouchState::kStateMoved => Self::kMoved,
            WebTouchState::kStateStationary => Self::kStationary,
            WebTouchState::kStateCancelled => Self::kCancelled,
        }
    }
}

impl TouchEvent {
    // ui::GetNextTouchEventId (passthrough_touch_event_queue.cc:136).
    // Host contacts count from 1. Protocol and browser-generated touches
    // share the upper half of the id space and never reuse a contact's id.
    pub fn NextSyntheticId() -> u32 {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT_ID: AtomicU32 = AtomicU32::new(0x8000_0000);
        NEXT_ID.fetch_add(1, Ordering::Relaxed) | 0x8000_0000
    }

    pub(crate) fn WebType(&self) -> Result<WebEventType, WebInputConversionError> {
        if self.points.len() > WebTouchEvent::kTouchesLengthCap {
            return Err(WebInputConversionError::TouchPointLimitExceeded(
                self.points.len(),
            ));
        }
        let event_type = match self.r#type {
            TouchEventType::kMove => WebEventType::kTouchMove,
            TouchEventType::kStart => WebEventType::kTouchStart,
            TouchEventType::kEnd => WebEventType::kTouchEnd,
            TouchEventType::kCancel => WebEventType::kTouchCancel,
            TouchEventType::kScrollStarted => WebEventType::kTouchScrollStarted,
        };
        Ok(event_type)
    }

    pub(crate) fn ProjectWebEvent(&mut self, event: &WebTouchEvent) {
        self.dispatch_type = InputDispatchType::FromWebDispatchType(event.dispatch_type);
        self.moved_beyond_slop_region = event.moved_beyond_slop_region;
        self.hovering = event.hovering;
        self.touch_start_or_first_touch_move = event.touch_start_or_first_touch_move;
        self.unique_touch_event_id = event.unique_touch_event_id;
        self.delivery = event.delivery;
        self.sample_time = event.sample_time;
        // Source coalescing replaces the array with the newer host packet.
        // Match by ID because its source algorithm permits reordered contacts.
        for point in &mut self.points {
            let source = event.touches[..event.touches_length]
                .iter()
                .find(|source| {
                    u32::try_from(source.pointer_properties.id).ok() == Some(point.pointer_id)
                })
                .expect("source touch retains its host contact IDs");
            point.state = TouchPointState::FromWebState(source.state);
            let position = source.pointer_properties.PositionInWidget();
            point.position = Offset {
                x: f64::from(position.x()),
                y: f64::from(position.y()),
            };
            point.movement_x = source.pointer_properties.movement_x;
            point.movement_y = source.pointer_properties.movement_y;
            point.pressure = source.pointer_properties.force;
            point.radius_x = source.radius_x;
            point.radius_y = source.radius_y;
            point.rotation_angle = source.rotation_angle;
        }
    }
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<WebTouchEvent, WebInputConversionError> {
        self.ToWebEventWithWidgetScale(time_stamp, 1.0)
    }

    pub fn ToWebEventWithWidgetScale(
        &self,
        time_stamp: TimeTicks,
        widget_scale: f32,
    ) -> Result<WebTouchEvent, WebInputConversionError> {
        let event_type = self.WebType()?;
        let mut event = WebTouchEvent::new(event_type, self.modifiers.ToWebModifiers(), time_stamp);
        event.touches_length = self.points.len();
        for (index, point) in self.points.iter().enumerate() {
            let id = i32::try_from(point.pointer_id)
                .map_err(|_| WebInputConversionError::PointerIdOutOfRange(point.pointer_id))?;
            let mut pointer = crate::public::common::input::web_pointer_properties::WebPointerProperties::WithId(id);
            pointer.pointer_type = point.pointer_type.ToWebPointerType();
            pointer.device_id = point.device_id;
            pointer.SetPositionInWidgetXY(
                point.position.x as f32 * widget_scale,
                point.position.y as f32 * widget_scale,
            );
            pointer.movement_x = point.movement_x;
            pointer.movement_y = point.movement_y;
            pointer.force = point.pressure;
            let mut touch = WebTouchPoint::new(pointer);
            touch.state = point.state.ToWebState();
            touch.radius_x = point.radius_x * widget_scale;
            touch.radius_y = point.radius_y * widget_scale;
            touch.rotation_angle = point.rotation_angle;
            if self.sample_time.is_some() && point.state != TouchPointState::kStationary {
                event.sample_position = Some((id, [point.position.x, point.position.y]));
            }
            event.touches[index] = touch;
        }
        event.dispatch_type = self.dispatch_type.ToWebDispatchType();
        event.moved_beyond_slop_region = self.moved_beyond_slop_region;
        event.hovering = self.hovering;
        event.touch_start_or_first_touch_move = self.touch_start_or_first_touch_move;
        event.unique_touch_event_id = self.unique_touch_event_id;
        event.delivery = self.delivery;
        event.sample_time = self.sample_time;
        Ok(event)
    }
}

impl ScrollGranularity {
    // Source: ui/events/types/scroll_types.h:12-20.
    pub fn ToWebGranularity(self) -> WebScrollGranularity {
        match self {
            Self::kScrollByPrecisePixel => WebScrollGranularity::kScrollByPrecisePixel,
            Self::kScrollByPixel => WebScrollGranularity::kScrollByPixel,
            Self::kScrollByLine => WebScrollGranularity::kScrollByLine,
            Self::kScrollByPage => WebScrollGranularity::kScrollByPage,
            Self::kScrollByDocument => WebScrollGranularity::kScrollByDocument,
        }
    }
}

impl WheelPhase {
    // Source: third_party/blink/public/common/input/web_mouse_wheel_event.h:17-40.
    pub fn ToWebPhase(self) -> Phase {
        match self {
            Self::kNone => Phase::kPhaseNone,
            Self::kBegan => Phase::kPhaseBegan,
            Self::kChanged => Phase::kPhaseChanged,
            Self::kEnded => Phase::kPhaseEnded,
            Self::kCancelled => Phase::kPhaseCancelled,
        }
    }
}

impl WheelRailsMode {
    // Source: third_party/blink/public/mojom/input/input_event.mojom:153-160.
    pub fn ToWebRailsMode(self) -> RailsMode {
        match self {
            Self::kFree => RailsMode::kRailsModeFree,
            Self::kHorizontal => RailsMode::kRailsModeHorizontal,
            Self::kVertical => RailsMode::kRailsModeVertical,
        }
    }
}

impl WheelEvent {
    pub(crate) fn WebPhases(&self) -> Result<(Phase, Phase), WebInputConversionError> {
        let Some(native) = self.native else {
            return Ok((self.phase.ToWebPhase(), Phase::kPhaseNone));
        };
        let phase = u32::try_from(native.phase)
            .map_err(|_| WebInputConversionError::NativeWheelPhaseOutOfRange)?;
        let momentum = u32::try_from(native.momentum_phase)
            .map_err(|_| WebInputConversionError::NativeWheelPhaseOutOfRange)?;
        let phase = if self.has_synthetic_phase { self.phase.ToWebPhase() } else { Phase(phase) };
        Ok((phase, Phase(momentum)))
    }

    // Source: third_party/blink/public/common/input/web_mouse_wheel_event.h:17-85.
    // Adapter: Rechrom host deltas use scroll-offset/DOM sign; raw Web wheel
    // deltas use the opposite sign. Preserve both native NSEvent phase masks,
    // whose public bits match WebMouseWheelEvent::Phase, instead of folding
    // momentum into the effective host phase. Synthetic phase-less streams use
    // the phase assigned at the host boundary.
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<WebMouseWheelEvent, WebInputConversionError> {
        self.ToWebEventWithWidgetScale(time_stamp, 1.0)
    }

    /// Rechrom's host wheel position is expressed in CSS viewport pixels;
    /// Blink's WebMouseWheelEvent carries root-widget coordinates. Preserve
    /// the same one-time CSS-to-widget conversion used by native mouse input.
    pub fn ToWebEventWithWidgetScale(
        &self,
        time_stamp: TimeTicks,
        widget_scale: f32,
    ) -> Result<WebMouseWheelEvent, WebInputConversionError> {
        let mut event = WebMouseWheelEvent::new(
            WebEventType::kMouseWheel,
            self.modifiers.ToWebModifiers(),
            time_stamp,
        );
        event.pointer_properties.SetPositionInWidgetXY(
            self.position.x as f32 * widget_scale,
            self.position.y as f32 * widget_scale,
        );
        if self.compositor_nonblocking {
            event.dispatch_type = crate::public::common::input::web_input_event::DispatchType::kEventNonBlocking;
        }
        event.delta_x = -self.delta.x as f32;
        event.delta_y = -self.delta.y as f32;
        event.delta_units = self.delta_units.ToWebGranularity();
        event.rails_mode = self.rails_mode.ToWebRailsMode();
        event.has_synthetic_phase = self.has_synthetic_phase;
        (event.phase, event.momentum_phase) = self.WebPhases()?;
        // Adapter: compositor_owned is a routing/acknowledgement fact, not
        // WebMouseWheelEvent::DispatchType (which expresses cancelability).
        // Wheel ticks, unaccelerated deltas, and screen position are absent.
        // event_action is filled by the source wheel pipeline, not this adapter.
        Ok(event)
    }
}

impl KeyEvent {
    // Source: third_party/blink/public/common/input/web_keyboard_event.h:19-95.
    // Native ingress preserves RawKeyDown/Char/KeyUp as separate transactions.
    // IME commitment never becomes a synthetic keyboard character event.
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<WebKeyboardEvent, WebInputConversionError> {
        let mut modifiers = self.modifiers.ToWebModifiers();
        modifiers |= match self.location {
            1 => WebInputEvent::kIsLeft,
            2 => WebInputEvent::kIsRight,
            3 => WebInputEvent::kIsKeyPad,
            _ => 0,
        };
        if self.repeat {
            modifiers |= WebInputEvent::kIsAutoRepeat;
        }
        if self.is_composing || self.ime_processed {
            modifiers |= WebInputEvent::kIsComposing;
        }
        if self.caps_lock == Some(true) {
            modifiers |= WebInputEvent::kCapsLockOn;
        }
        let mut event = WebKeyboardEvent::new(
            match self.r#type {
                KeyEventType::kDown => WebEventType::kRawKeyDown,
                KeyEventType::kUp => WebEventType::kKeyUp,
                KeyEventType::kChar => WebEventType::kChar,
            },
            modifiers,
            time_stamp,
        );
        event.windows_key_code = if self.ime_processed && self.r#type == KeyEventType::kDown {
            229
        } else {
            self.key_code as i32
        };
        event.native_key_code = self.native_key_code;
        event.is_confirmed_physical_keyboard_input = self.is_confirmed_physical_keyboard_input;
        event.is_system_key = self.is_system_key;
        event.is_browser_shortcut = self.is_browser_shortcut;
        event.dom_code = WebDomCode(&self.code);
        event.dom_key = WebDomKey(&self.key);
        for (index, unit) in self.text.encode_utf16().enumerate() {
            if index >= WebKeyboardEvent::kTextLengthCap {
                return Err(WebInputConversionError::KeyboardTextTooLong);
            }
            event.text[index] = unit;
        }
        for (index, unit) in self.unmodified_text.encode_utf16().enumerate() {
            if index >= WebKeyboardEvent::kTextLengthCap {
                return Err(WebInputConversionError::KeyboardTextTooLong);
            }
            event.unmodified_text[index] = unit;
        }
        Ok(event)
    }
}

impl InputEvent {
    // Adapter: the single facade entry point preserves separate raw-Web and
    // host-only source paths. It does not dispatch events or run default actions.
    pub fn ToWebEvent(
        &self,
        time_stamp: TimeTicks,
    ) -> Result<ConvertedWebInputEvent, WebInputConversionError> {
        self.ToWebEventWithWidgetScale(time_stamp, 1.0)
    }

    pub fn ToWebEventWithWidgetScale(
        &self,
        time_stamp: TimeTicks,
        widget_scale: f32,
    ) -> Result<ConvertedWebInputEvent, WebInputConversionError> {
        match self {
            Self::Mouse(event) => event
                .ToWebEventWithWidgetScale(time_stamp, widget_scale)
                .map(ConvertedWebInputEvent::Mouse),
            Self::Pointer(event) => event
                .ToWebEventWithWidgetScale(time_stamp, widget_scale)
                .map(ConvertedWebInputEvent::Pointer),
            Self::Touch(event) => event
                .ToWebEventWithWidgetScale(time_stamp, widget_scale)
                .map(ConvertedWebInputEvent::Touch),
            // A recognized gesture carries the same source timestamp and
            // FrameScale/FrameTranslate as its originating touch sequence.
            // WidgetEventHandler transforms that value, not a host projection.
            Self::Gesture(event) => Ok(ConvertedWebInputEvent::Gesture(event.clone())),
            Self::Wheel(event) => event
                .ToWebEventWithWidgetScale(time_stamp, widget_scale)
                .map(ConvertedWebInputEvent::Wheel),
            Self::Key(event) => event
                .ToWebEvent(time_stamp)
                .map(ConvertedWebInputEvent::Keyboard),
            Self::Composition(_) => Err(WebInputConversionError::HostOnly(
                HostOnlyInputKind::Composition,
            )),
            Self::TextInput(_) => Err(WebInputConversionError::HostOnly(
                HostOnlyInputKind::TextInput,
            )),
            Self::Focus(_) => Err(WebInputConversionError::HostOnly(HostOnlyInputKind::Focus)),
        }
    }
}

#[test]
fn compositor_wheels_keep_target_phase_and_finite_deltas() {
    let mut wheel = WheelEvent::default();
    wheel.delta.y = 4.;
    let mut next = wheel.clone();
    next.delta.y = -3.;
    next.timestamp = Some(std::time::Instant::now());
    assert!(wheel.CoalesceForCompositor(&next));
    assert_eq!(wheel.delta.y, 1.);
    assert_eq!(wheel.timestamp, next.timestamp);
    next.target_node_id = Some(7);
    assert!(!wheel.CoalesceForCompositor(&next));
    next.target_node_id = None;
    next.delta.x = f64::INFINITY;
    assert!(!wheel.CoalesceForCompositor(&next));
    assert_eq!(wheel.delta.y, 1.);
    next.delta.x = 0.;
    next.phase = WheelPhase::kBegan;
    wheel.phase = WheelPhase::kBegan;
    assert!(!wheel.CoalesceForCompositor(&next));
}
