//! Shared iOS software output. The native backend owns allocation and
//! presentation. An accepted handoff and a displayed frame are independent.
use super::{display::FrameSignal, View};
use platform::host::output::*;
use std::{
    any::Any,
    ffi::c_void,
    io,
    sync::Arc,
    time::{Duration, Instant},
};

extern "C" {
    fn rc_output_retain(view: View) -> *const c_void;
    fn rc_output_release(object: *const c_void);
    fn rc_output_invalidate(output: *const c_void);
    fn rc_output_acquire(output: *const c_void, frame: &mut Frame) -> bool;
    fn rc_output_present(
        output: *const c_void,
        frame: &Frame,
        sequence: u64,
        feedback: *mut c_void,
    ) -> bool;
}

// RCOutputFrame in RCOutput.h. Only the Display worker accesses these pixels.
// The retained lease keeps the mapping alive until Renderer gives it back.
#[repr(C)]
struct Frame {
    width: u32,
    height: u32,
    scale: f64,
    row_bytes: usize,
    generation: u64,
    pixels: *mut u32,
    buffer: *const c_void,
}

impl Frame {
    fn pitch(width: u32, height: u32) -> io::Result<usize> {
        // Conservative 256-byte pitch for both simulator and Apple GPUs.
        // Check the full padded mapping before exposing it as a Rust slice.
        let row_bytes = (width as usize * size_of::<u32>()).next_multiple_of(256);
        let bytes = row_bytes.checked_mul(height as usize);
        if !matches!(bytes, Some(n) if n > 0 && n <= isize::MAX as usize) {
            return Err(io::Error::other("invalid iOS render target size"));
        }
        Ok(row_bytes)
    }

    fn acquire(output: &Surface, size: OutputSize) -> io::Result<Box<Self>> {
        let mut frame = Box::new(Self {
            width: size.width,
            height: size.height,
            scale: size.scale,
            row_bytes: Self::pitch(size.width, size.height)?,
            generation: 0,
            pixels: std::ptr::null_mut(),
            buffer: std::ptr::null(),
        });
        if !unsafe { rc_output_acquire(output.0, &mut frame) } {
            return Err(io::Error::other("iOS output allocation failed"));
        }
        // IOSurface can impose additional alignment on the requested pitch.
        // Validate before creating a Rust slice, including row padding.
        if frame.pixels.is_null()
            || !frame.pixels.is_aligned()
            || frame.buffer.is_null()
            || frame.row_bytes < size.width as usize * size_of::<u32>()
            || frame.row_bytes % size_of::<u32>() != 0
            || frame.row_bytes > isize::MAX as usize / size.height as usize
        {
            return Err(io::Error::other("invalid iOS pixel mapping"));
        }
        Ok(frame)
    }

    fn len(&self) -> usize {
        self.row_stride() * self.height as usize
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if !self.buffer.is_null() {
            unsafe { rc_output_release(self.buffer) }
        }
    }
}

impl HostPixelStorage for Frame {
    fn pixels(&self) -> &[u32] {
        // Acquired storage is initialized and mapped for the lifetime of Frame.
        unsafe { std::slice::from_raw_parts(self.pixels, self.len()) }
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.pixels, self.len()) }
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
impl OutputBuffer for Frame {
    fn row_stride(&self) -> usize {
        self.row_bytes / size_of::<u32>()
    }
    fn format(&self) -> PixelFormat {
        PixelFormat::Bgra8888
    }
    fn retained(&self) -> bool {
        // A recycled buffer may be several frames old. Require full damage.
        false
    }
}

// Only attach resolves a UIKit view. The retained output can be used
// by the Display worker independently of the lifetime of that view.
pub(super) struct Surface(*const c_void, Arc<FrameSignal>);
unsafe impl Send for Surface {}

impl Surface {
    pub(super) fn new(view: View, frame: Arc<FrameSignal>) -> Self {
        Self(unsafe { rc_output_retain(view) }, frame)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.invalidate_pending_presentations();
        unsafe { rc_output_release(self.0) }
    }
}

impl OutputDevice for Surface {
    fn frame_completion(&self) -> Option<FrameCompletion> {
        let frame = self.1.clone();
        Some(Arc::new(move |tick| frame.finish(tick)))
    }

    fn invalidate_pending_presentations(&mut self) {
        unsafe { rc_output_invalidate(self.0) }
        self.1.cancel();
    }

    fn prepare_render_target(
        &mut self,
        size: OutputSize,
        _: u64,
        _: &[Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
        Ok(Frame::acquire(self, size)?)
    }

    fn present_prepared(
        &mut self,
        buffer: Box<dyn OutputBuffer>,
        sequence: u64,
        swap: SwapAck,
        feedback: Presentation,
    ) -> io::Result<()> {
        let frame = buffer
            .into_any()
            .downcast::<Frame>()
            .map_err(|_| io::Error::other("foreign iOS buffer"))?;
        // components/viz/service/display/software_output_device.cc:59-67.
        // The swap ACK posts back to Viz once Display has handed off the
        // buffer. Neither reuse nor presentation feedback gates the next
        // BeginFrame.
        let started = Instant::now();
        let feedback = Box::into_raw(Box::new(feedback)).cast();
        let accepted = unsafe { rc_output_present(self.0, &frame, sequence, feedback) };
        swap(started, Instant::now());
        if !accepted {
            // No native callback took ownership on rejection.
            unsafe { rc_output_feedback(feedback, -1., 0.) }
        }
        Ok(())
    }
}

// MTLDrawable.presentedTime and CACurrentMediaTime use the same host clock.
// Subtract their difference at callback entry, never GPU or submit latency.
fn presentation_outcome(now: Instant, age: f64, interval: f64) -> PresentationOutcome {
    if age.is_nan() {
        return PresentationOutcome::Unavailable(PresentationUnavailableReason::BackendHasNoTimestamp);
    }
    let timestamp = Duration::try_from_secs_f64(age)
        .ok()
        .and_then(|delta| now.checked_sub(delta));
    match timestamp {
        Some(timestamp) => PresentationOutcome::Presented {
            timestamp,
            interval: Duration::try_from_secs_f64(interval).unwrap_or_default(),
            // ui/gfx/presentation_feedback.h:22-38,64-68. Synchronized to
            // refresh. Metal makes no promise of direct hardware scan-out.
            flags: 1, // kVSync
        },
        None => PresentationOutcome::Unavailable(
            PresentationUnavailableReason::DiscardedBeforePresentation,
        ),
    }
}

#[no_mangle]
unsafe extern "C" fn rc_output_feedback(owner: *mut c_void, age: f64, interval: f64) {
    let outcome = presentation_outcome(Instant::now(), age, interval);
    let callback = *Box::from_raw(owner.cast::<Presentation>());
    callback(outcome);
}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    #[test]
    fn validates_the_padded_mapping_before_allocation() {
        assert_eq!(Frame::pitch(64, 3).unwrap(), 256);
        assert_eq!(Frame::pitch(65, 3).unwrap(), 512);
        for (width, height) in [(0, 1), (1, 0), (u32::MAX, u32::MAX)] {
            assert!(Frame::pitch(width, height).is_err());
        }
    }

    #[test]
    fn late_handler_maps_the_drawable_time_and_rejects_skips() {
        let now = Instant::now();
        let PresentationOutcome::Presented {
            timestamp,
            interval,
            ..
        } = presentation_outcome(now, 0.013, 1.0 / 120.0)
        else {
            panic!("expected drawable feedback");
        };
        assert_eq!(now - timestamp, Duration::from_millis(13));
        assert_eq!(interval, Duration::from_nanos(8_333_333));
        assert!(matches!(
            presentation_outcome(now, f64::NAN, 0.0),
            PresentationOutcome::Unavailable(PresentationUnavailableReason::BackendHasNoTimestamp)
        ));
        for age in [-1.0, f64::INFINITY] {
            assert!(matches!(
                presentation_outcome(now, age, 0.0),
                PresentationOutcome::Unavailable(
                    PresentationUnavailableReason::DiscardedBeforePresentation
                )
            ));
        }
    }
}
