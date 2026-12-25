//! iOS OutputDevice. Renderer borrows the shared buffer until submission.
//! Metal owns reuse and the limit on outstanding drawables. Viz gets two
//! independent notifications: permission to submit again and display time.
use super::View;
use platform::host::output::*;
use std::{
    any::Any,
    ffi::c_void,
    io,
    time::{Duration, Instant},
};

extern "C" {
    fn rc_metal_retain(view: View) -> *const c_void;
    fn rc_metal_release(object: *const c_void);
    fn rc_metal_invalidate(output: *const c_void);
    fn rc_metal_acquire(output: *const c_void, frame: &mut Frame) -> bool;
    fn rc_metal_present(
        output: *const c_void,
        frame: &Frame,
        sequence: u64,
        swap: *mut c_void,
        feedback: *mut c_void,
    ) -> bool;
}

// RCMetalFrame in RCMetal.h. Only the Display worker accesses these pixels.
// The retained buffer keeps the mapping alive until Renderer gives it back.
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
        if !unsafe { rc_metal_acquire(output.0, &mut frame) } {
            return Err(io::Error::other("Metal shared buffer allocation failed"));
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
            unsafe { rc_metal_release(self.buffer) }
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

// Only attach resolves a UIKit view. The retained RCMetal can be used
// by the Display worker independently of the lifetime of that view.
pub(super) struct Surface(*const c_void);
unsafe impl Send for Surface {}

impl Surface {
    pub(super) fn new(view: View) -> Self {
        Self(unsafe { rc_metal_retain(view) })
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.invalidate_pending_presentations();
        unsafe { rc_metal_release(self.0) }
    }
}

impl OutputDevice for Surface {
    fn invalidate_pending_presentations(&mut self) {
        unsafe { rc_metal_invalidate(self.0) }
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
        // A successful commit transfers both callbacks. A rejected frame
        // has no Metal handlers, so settle both notifications here.
        let swap = Box::into_raw(Box::new(Swap {
            started: Instant::now(),
            callback: swap,
        }))
        .cast();
        let feedback = Box::into_raw(Box::new(feedback)).cast();
        unsafe {
            if !rc_metal_present(self.0, &frame, sequence, swap, feedback) {
                rc_metal_swap(swap);
                rc_metal_feedback(feedback, -1., 0.);
            }
        }
        Ok(())
    }
}

struct Swap {
    started: Instant,
    callback: SwapAck,
}

#[no_mangle]
unsafe extern "C" fn rc_metal_swap(owner: *mut c_void) {
    let Swap { started, callback } = *Box::from_raw(owner.cast::<Swap>());
    callback(started, Instant::now());
}

// MTLDrawable.presentedTime and CACurrentMediaTime use the same host clock.
// Subtract their difference at callback entry, never GPU or submit latency.
fn presentation_outcome(now: Instant, age: f64, interval: f64) -> PresentationOutcome {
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
unsafe extern "C" fn rc_metal_feedback(owner: *mut c_void, age: f64, interval: f64) {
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
        for age in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                presentation_outcome(now, age, 0.0),
                PresentationOutcome::Unavailable(
                    PresentationUnavailableReason::DiscardedBeforePresentation
                )
            ));
        }
    }
}
