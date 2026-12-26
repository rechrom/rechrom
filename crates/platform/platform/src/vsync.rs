//! Per-display physical timing, independent of Page and compositor scheduling.
//! CVDisplayLinkMac posts a system pulse to its client. A headless host can
//! supply the same timing from a demand-driven timer without a display.
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// All timestamps use the host's monotonic clock. The estimated display
/// time can differ from the next tick and never acknowledges presentation.
#[derive(Clone, Copy, Debug)]
pub struct VSyncTick {
    pub timestamp: Instant,
    pub interval: Duration,
    pub display_time: Option<Instant>,
    /// Whether the host dispatched a display animation step in this update.
    /// An input-only update can still render and submit a new image.
    pub animation_tick: bool,
    pub timer_fallback: bool,
}

/// A callback may run on a display link thread. Only enqueue work from it.
pub type VSyncCallback = Arc<dyn Fn(VSyncTick) + Send + Sync>;

/// The control handle can cross sequences. A run-loop-backed implementation
/// keeps its native object on its owning sequence. Drop ends the subscription.
// Kept: injected display clocks (CoreVideo, timer and external embedders).
pub trait VSyncProvider: Send + Sync {
    /// Arm one pulse. Continuous display links already deliver idle cycles.
    fn request_vsync(&self);
    /// Timer-backed clocks track the monitor's nominal interval. Hardware
    /// clocks measure the actual interval in their callbacks.
    fn set_interval(&self, _interval: Duration) {}
    /// A successful rebind retires callbacks from the old display before
    /// returning. A failed rebind leaves the previous display usable.
    fn set_display(&self, _display_id: u32) -> io::Result<()> {
        Ok(())
    }
}
