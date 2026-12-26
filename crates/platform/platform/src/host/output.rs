//! SoftwareOutputDevice (components/viz/service/display/software_output_device.h:
//! 51-79). The display owns frame scheduling, the embedder owns the allocation.
//! Swap completion and presentation feedback are distinct, possibly synchronous
//! notifications. Neither callback may reenter the display.
pub use compositor_tree::geometry::Rect;
pub use renderer::{HostPixelStorage, PixelFormat};
use std::{io, time::Instant};

#[derive(Clone, Copy)]
pub struct OutputSize {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationUnavailableReason {
    BackendHasNoTimestamp,
    OffscreenTarget,
    DiscardedBeforePresentation,
}
#[derive(Clone, Copy, Debug)]
pub enum PresentationOutcome {
    Presented {
        timestamp: std::time::Instant,
        interval: std::time::Duration,
        flags: u32,
    },
    Unavailable(PresentationUnavailableReason),
}

pub type SwapAck = Box<dyn FnOnce(Instant, Instant) + Send>;
pub type Presentation = Box<dyn FnOnce(PresentationOutcome) + Send>;

pub type FrameCompletion = std::sync::Arc<dyn Fn(Instant) + Send + Sync>;

/// A host lease moves through Renderer and back without copying pixels.
// Kept: SurfaceOzoneCanvas buffer, impl in platform_desktop.
pub trait OutputBuffer: HostPixelStorage {
    fn row_stride(&self) -> usize;
    fn format(&self) -> PixelFormat;
    fn retained(&self) -> bool;
}

// Kept: SoftwareOutputDevice, impl in platform_desktop.
pub trait OutputDevice: Send {
    /// Optional window-level notification keyed by the source tick timestamp.
    /// The current draw attempt has returned or all producers are idle.
    /// Late damage may still arrive. This is neither an ACK nor a swap time.
    fn frame_completion(&self) -> Option<FrameCompletion> {
        None
    }
    fn invalidate_pending_presentations(&mut self);
    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        sequence: u64,
        damage: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>>;
    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        sequence: u64,
        on_swap: SwapAck,
        on_presentation: Presentation,
    ) -> io::Result<()>;
}
