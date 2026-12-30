//! Canvas reads an immutable frame in shared WASM memory. The browser's
//! single pending swap keeps it leased until the UI finishes reading it.
use platform::host::output::*;
use std::{
    io,
    sync::{Arc, Mutex},
    time::Instant,
};

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn present_rgba(
        ptr: *const u32,
        width: u32,
        height: u32,
        rects: *const u32,
        count: usize,
        id: u32,
    );
}

const _: () = assert!(skia::src::core::SkColorPriv::SK_PMCOLOR_IS_RGBA);

struct Pending {
    id: u32,
    buffer: SoftwareBuffer,
    start: Instant,
    swap: SwapAck,
    feedback: Presentation,
    discarded: bool,
}

#[derive(Default)]
struct State {
    last: Option<SoftwareBuffer>,
    needs_repaint: bool,
    pending: Option<Pending>,
    generation: u64,
}

#[derive(Default, Clone)]
pub struct Canvas(Arc<Mutex<State>>, memory_allocator::MemoryAllocator);

impl Canvas {
    pub fn new(allocator: memory_allocator::MemoryAllocator) -> Self {
        Self(Default::default(), allocator)
    }

    pub fn presented(&self, id: u32, shown: bool) {
        let mut state = self.0.lock().unwrap();
        if !state.pending.as_ref().is_some_and(|frame| frame.id == id) {
            return;
        }
        let frame = state.pending.take().unwrap();
        // The host has released the lease. Even a discarded frame can
        // supply storage, provided the next acquire repairs every pixel.
        state.last = Some(frame.buffer);
        state.needs_repaint = !shown || frame.discarded;
        let reason = if !state.needs_repaint {
            PresentationUnavailableReason::BackendHasNoTimestamp
        } else {
            PresentationUnavailableReason::DiscardedBeforePresentation
        };
        drop(state);
        (frame.swap)(frame.start, Instant::now());
        (frame.feedback)(PresentationOutcome::Unavailable(reason));
    }
}

impl OutputDevice for Canvas {
    type Target = dyn PixelBuffer;

    fn invalidate_pending_presentations(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.generation = state.generation.wrapping_add(1);
        // A change of embedded surfaces (e.g. the sidebar moving) does
        // not change the canvas size. Retain its single allocation.
        state.needs_repaint = true;
        // The host may still be reading the old frame. Only its ACK can
        // release the underlying allocation, even across a resize or tab swap.
        if let Some(frame) = &mut state.pending {
            frame.discarded = true;
        }
    }

    fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<SoftwareFrame> {
        let (previous, generation, needs_repaint) = {
            let mut state = self.0.lock().unwrap();
            (state.last.take(), state.generation, state.needs_repaint)
        };
        let (buffer, repair) = SoftwareBuffer::acquire_in(
            previous, &request, PixelFormat::Rgba8888, self.1.clone(),
        )?;
        let repair = if needs_repaint { request.bounds() } else { repair };
        let canvas = self.clone();
        let size = request.size;
        let id = request.sequence as u32;
        Ok(
            request.bind_software(buffer, repair, move |buffer, damage, swap, feedback| {
                let start = Instant::now();
                let mut state = canvas.0.lock().unwrap();
                if state.pending.is_some() {
                    return Err(io::Error::other("Canvas still has a pending swap"));
                }
                let discarded = generation != state.generation;
                state.pending = Some(Pending {
                    id,
                    buffer,
                    start,
                    swap,
                    feedback,
                    discarded,
                });
                if discarded || damage.is_empty() {
                    drop(state);
                    canvas.presented(id, !discarded);
                    return Ok(());
                }
                // The worker copies only the clipped rectangles before returning.
                let rects: Vec<_> = damage
                    .iter()
                    .map(|r| {
                        [
                            r.x() as u32,
                            r.y() as u32,
                            r.width() as u32,
                            r.height() as u32,
                        ]
                    })
                    .collect();
                let ptr = state.pending.as_ref().unwrap().buffer.pixels().as_ptr();
                unsafe {
                    present_rgba(
                        ptr,
                        size.width,
                        size.height,
                        rects.as_ptr().cast(),
                        rects.len(),
                        id,
                    );
                }
                Ok(())
            }),
        )
    }
}
