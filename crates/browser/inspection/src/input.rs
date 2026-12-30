use std::sync::Arc;
/// Synthetic wheel input in window CSS coordinates, including the toolbar.
/// Deltas are CSS pixels with the same sign as the dispatched DOM wheel event.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct WheelInjection {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub phase: String,
    pub precise: bool,
    pub timestamp_seconds: Option<f64>,
    pub platform_phase: Option<u64>,
    pub momentum_phase: Option<u64>,
    pub scale_factor: Option<f64>,
}
pub type WheelHandler = Arc<dyn Fn(WheelInjection) -> Result<(), String> + Send + Sync>;

/// CDP-shaped page-coordinate mouse input. The embedding maps it onto the
/// same typed input queue used by the native window.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct MouseInjection {
    pub target_id: u64,
    pub event_type: String,
    pub x: f64,
    pub y: f64,
    pub button: String,
    pub click_count: u32,
}
pub type MouseHandler = Arc<dyn Fn(MouseInjection) -> Result<(), String> + Send + Sync>;

pub type InsertTextHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct ImeCompositionInjection {
    pub text: String,
    /// UTF-16 code-unit offsets, matching CDP Input.imeSetComposition.
    pub selection_start: usize,
    pub selection_end: usize,
}
pub type ImeCompositionHandler =
    Arc<dyn Fn(ImeCompositionInjection) -> Result<(), String> + Send + Sync>;

/// CDP-shaped key input, dispatched to the currently focused host Page.
/// The local transport preserves separate rawKeyDown/char/keyUp delivery.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct KeyInjection {
    /// Input.pdl:139, platform editing commands associated with this key.
    pub commands: Vec<String>,
    pub event_type: String,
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
pub type KeyHandler = Arc<dyn Fn(KeyInjection) -> Result<(), String> + Send + Sync>;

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

pub type TouchHandler = Arc<dyn Fn(TouchInjection) -> Result<(), String> + Send + Sync>;
