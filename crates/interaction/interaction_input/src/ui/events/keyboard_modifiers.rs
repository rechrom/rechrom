//! The host's current keyboard modifier state.
//! Source: keyboard_event_manager.cc:665-666,681-692. The host converts
//! Carbon's native flag values without letting a platform API or OS
//! dependency enter Interaction.

#[derive(Clone, Copy, Debug, Default)]
pub struct NativeKeyboardModifiers {
    pub alpha_lock: bool,
    pub shift: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
}
