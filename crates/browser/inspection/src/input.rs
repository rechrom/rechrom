#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum ScrollPhase {
    Began,
    Changed,
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct WheelTiming {
    pub timestamp_seconds: f64,
    pub phase: u64,
    pub momentum_phase: u64,
}

/// Synthetic wheel input in window CSS coordinates, including the toolbar.
/// Deltas are CSS pixels with the same sign as the dispatched DOM wheel event.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct WheelInjection {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub phase: ScrollPhase,
    pub precise: bool,
    pub native: Option<WheelTiming>,
    pub scale_factor: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum MouseAction {
    Move,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum PointerButton {
    None,
    Left,
    Right,
    Middle,
}

/// Page-local coordinates. Moves carry the pressed button independently
/// of the button that changed.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct MouseInjection {
    pub target_id: u64,
    pub event_type: MouseAction,
    pub x: f64,
    pub y: f64,
    pub button: PointerButton,
    pub click_count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct ImeCompositionInjection {
    pub text: String,
    /// UTF-16 code-unit offsets, matching CDP Input.imeSetComposition.
    pub selection_start: usize,
    pub selection_end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum KeyAction {
    Down,
    DownWithChar,
    Char,
    Up,
}

/// DownWithChar queues both events at the same input timestamp.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct KeyInjection {
    /// Input.pdl:139, platform editing commands associated with this key.
    pub commands: Vec<String>,
    pub event_type: KeyAction,
    pub key: String,
    pub code: String,
    pub text: String,
    pub unmodified_text: String,
    pub native_virtual_key_code: i32,
    pub is_system_key: bool,
    pub windows_virtual_key_code: u32,
    pub location: u32,
    pub modifiers: u8,
    pub repeat: bool,
}

/// One touch point of a CDP `Input.dispatchTouchEvent` packet, in page CSS
/// coordinates. `id` is the protocol's TouchPoint.id.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct TouchPointInjection {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub radius_x: f64,
    pub radius_y: f64,
    pub rotation_angle: f64,
    /// NaN when the protocol leaves `force` unset.
    pub force: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum TouchInjectionType {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum TouchInjectionPointState {
    Pressed,
    Moved,
    Stationary,
    Released,
    Cancelled,
}

/// One synthetic WebTouchEvent: every active point with its state, as
/// SyntheticWebTouchEvent carries them.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct TouchInjection {
    pub target_id: u64,
    pub event_type: TouchInjectionType,
    pub points: Vec<(TouchInjectionPointState, TouchPointInjection)>,
}
