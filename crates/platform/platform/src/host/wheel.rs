use interaction::input_events::{EventModifiers, Offset, WheelMetadata, WheelPhase};
use std::time::Instant;

/// A wheel sample before Chromium's phase handler, rails filter and frame
/// aligned queue. Native input and deterministic replay meet at this boundary.
#[derive(Clone, Debug)]
pub struct WheelSample {
    pub delta: Offset,
    pub precise: bool,
    pub phase: WheelPhase,
    pub native: Option<WheelMetadata>,
    pub position: Offset,
    pub modifiers: EventModifiers,
    pub scale: f64,
    pub observed_at: Instant,
}
