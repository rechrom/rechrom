//! Mapped output for the Viz software renderer.
use super::{
    FrameLease, FrameRequest, Lease, OutputDevice, OutputFrame, OutputSize, Presentation, Rect,
    SwapAck,
};
pub use render_contracts::{HostPixelStorage, PixelFormat};
use memory_allocator::MemoryAllocator;
use std::io;

impl FrameRequest {
    /// Erase just the platform storage type for the shared software renderer.
    /// The submit operation still receives its original concrete allocation.
    pub fn bind_software<B: PixelBuffer + 'static>(
        self,
        target: B,
        repair: Rect,
        submit: impl FnOnce(B, &[Rect], SwapAck, Presentation) -> io::Result<()> + 'static,
    ) -> SoftwareFrame {
        self.frame(Box::new(Lease { target, submit }), repair)
    }
}

/// CPU mapping for Viz software output. Stride is measured in pixels.
/// SoftwareOutputDevice::BeginPaint/EndPaint (software_output_device.h:51-62).
pub trait PixelBuffer {
    fn pixels(&self) -> &[u32];
    fn pixels_mut(&mut self) -> &mut [u32];
    fn row_stride(&self) -> usize;
    fn format(&self) -> PixelFormat;
}

pub type SoftwareFrame = OutputFrame<dyn PixelBuffer>;
pub type SoftwareOutputDevice = dyn OutputDevice<Target = dyn PixelBuffer>;

impl<B: PixelBuffer + 'static, F> FrameLease<dyn PixelBuffer> for Lease<B, F>
where
    F: FnOnce(B, &[Rect], SwapAck, Presentation) -> io::Result<()>,
{
    fn target(&self) -> &(dyn PixelBuffer + 'static) {
        &self.target
    }
    fn target_mut(&mut self) -> &mut (dyn PixelBuffer + 'static) {
        &mut self.target
    }
    fn submit(
        self: Box<Self>,
        damage: &[Rect],
        swap: SwapAck,
        feedback: Presentation,
    ) -> io::Result<()> {
        (self.submit)(self.target, damage, swap, feedback)
    }
}

impl HostPixelStorage for SoftwareFrame {
    fn pixels(&self) -> &[u32] {
        self.target().pixels()
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        self.target_mut().pixels_mut()
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

/// A single software backing owned by an embedder. Only return successfully
/// submitted buffers to acquire(). A dropped frame breaks the sequence, so
/// storage can still be reused but its previous contents cannot be trusted.
pub struct SoftwareBuffer {
    pixels: Vec<u32, MemoryAllocator>,
    size: OutputSize,
    sequence: u64,
    format: PixelFormat,
}

impl SoftwareBuffer {
    pub fn acquire(
        previous: Option<Self>,
        request: &FrameRequest,
        format: PixelFormat,
    ) -> io::Result<(Self, Rect)> {
        Self::acquire_in(previous, request, format, Default::default())
    }

    /// The buffer retains its original allocator across presentation and reuse.
    pub fn acquire_in(
        previous: Option<Self>,
        request: &FrameRequest,
        format: PixelFormat,
        allocator: MemoryAllocator,
    ) -> io::Result<(Self, Rect)> {
        let FrameRequest { size, sequence, .. } = *request;
        let count = (size.width as usize)
            .checked_mul(size.height as usize)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut repair = request.bounds();
        let mut pixels = Vec::new_in(allocator);
        if let Some(last) = previous {
            if last.size.width == size.width
                && last.size.height == size.height
                && last.size.scale == size.scale
                && last.format == format
                && last.sequence.checked_add(1) == Some(sequence)
            {
                repair = Rect::default();
            }
            pixels = last.pixels;
        }
        if count > pixels.len() {
            pixels
                .try_reserve_exact(count - pixels.len())
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        pixels.resize(count, 0);
        Ok((
            Self {
                pixels,
                size,
                sequence,
                format,
            },
            repair,
        ))
    }
}
impl PixelBuffer for SoftwareBuffer {
    fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }
    fn row_stride(&self) -> usize {
        self.size.width as usize
    }
    fn format(&self) -> PixelFormat {
        self.format
    }
}
