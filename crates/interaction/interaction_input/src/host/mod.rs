//! The embedding's host input values: what the browser sends the widget
//! (WebInputEvent IPC, edit commands, IME text spans), the host clock and the
//! generated-fling wheel sidecar. Re-exported by the `interaction` facade as
//! `interaction::{input_event, host_event_clock, generated_fling_input}`.

pub mod frame;
/// The widget's host input values.
pub mod input_event;
pub use input_event::TouchDelivery;
pub mod input_preferences;
/// The embedding's monotonic clock for host input timestamps.
pub mod host_event_clock;
/// The source-generated fling wheel's host routing sidecar.
pub mod generated_fling_input;
