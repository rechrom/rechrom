use platform::host::output::*;
use std::{any::Any, io, time::Instant};
#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn present(ptr: *const u32, width: usize, height: usize);
}
pub struct Canvas;
struct Buffer {
    pixels: Vec<u32>,
    stride: usize,
}
impl HostPixelStorage for Buffer {
    fn pixels(&self) -> &[u32] {
        &self.pixels
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
impl OutputBuffer for Buffer {
    fn row_stride(&self) -> usize {
        self.stride
    }
    fn format(&self) -> PixelFormat {
        PixelFormat::Rgba8888
    }
    fn retained(&self) -> bool {
        false
    }
}
impl OutputDevice for Canvas {
    fn invalidate_pending_presentations(&mut self) {}
    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        _: u64,
        _: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
        let stride = size.width as usize;
        let count = stride
            .checked_mul(size.height as usize)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(count)
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        pixels.resize(count, 0);
        Ok(Box::new(Buffer { pixels, stride }))
    }
    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        _: u64,
        swap: SwapAck,
        feedback: Presentation,
    ) -> io::Result<()> {
        let start = Instant::now();
        let width = buffer.row_stride();
        if width != 0 {
            unsafe {
                present(
                    buffer.pixels().as_ptr(),
                    width,
                    buffer.pixels().len() / width,
                )
            }
        }
        swap(start, Instant::now());
        feedback(PresentationOutcome::Unavailable(
            PresentationUnavailableReason::BackendHasNoTimestamp,
        ));
        Ok(())
    }
}
