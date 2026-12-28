//! OutputSurface (components/viz/service/display/output_surface.h:225-237).
//! The display owns scheduling. The device owns the target and its submission.
//! Swap completion and presentation feedback are distinct, possibly synchronous
//! notifications. Neither callback may reenter the display.
pub use compositor_tree::geometry::Rect;
mod software;
pub use software::{
    HostPixelStorage, PixelBuffer, PixelFormat, SoftwareBuffer, SoftwareFrame, SoftwareOutputDevice,
};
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

/// Viz damage in output pixels. The device may need this before drawing
/// (e.g. to restore a rotating IOSurface). Bind it to exactly one swap.
pub struct FrameRequest {
    pub size: OutputSize,
    pub sequence: u64,
    pub damage: Vec<Rect>,
}

impl FrameRequest {
    pub fn bounds(&self) -> Rect {
        Rect::FromXYWH(0, 0, self.size.width as i32, self.size.height as i32)
    }

    /// Bind a device-specific target to its submit operation. A texture lease
    /// can carry its own context and synchronization without CPU mapping.
    /// Dropping a candidate releases the target without acknowledging a swap.
    pub fn bind<T: 'static>(
        self,
        target: T,
        repair: Rect,
        submit: impl FnOnce(T, &[Rect], SwapAck, Presentation) -> io::Result<()> + 'static,
    ) -> OutputFrame<T> {
        self.frame(Box::new(Lease { target, submit }), repair)
    }

    fn frame<T: ?Sized>(
        self,
        lease: Box<dyn FrameLease<T>>,
        mut framebuffer_damage: Rect,
    ) -> OutputFrame<T> {
        let bounds = self.bounds();
        framebuffer_damage.Intersect(bounds);
        let mut damage = self.damage;
        damage.retain_mut(|rect| {
            rect.Intersect(bounds);
            !rect.IsEmpty()
        });
        if framebuffer_damage == bounds {
            damage.clear();
        }
        if !framebuffer_damage.IsEmpty() && !damage.iter().any(|r| r.Contains(framebuffer_damage)) {
            damage.push(framebuffer_damage);
        }
        OutputFrame {
            lease,
            framebuffer_damage,
            damage,
        }
    }
}

// Kept: OutputSurface::SwapBuffers, implemented by platform frame leases.
// The frame exclusively owns the target until it is consumed or dropped.
trait FrameLease<T: ?Sized> {
    fn target(&self) -> &T;
    fn target_mut(&mut self) -> &mut T;
    fn submit(
        self: Box<Self>,
        damage: &[Rect],
        swap: SwapAck,
        feedback: Presentation,
    ) -> io::Result<()>;
}

struct Lease<B, F> {
    target: B,
    submit: F,
}

impl<T, F> FrameLease<T> for Lease<T, F>
where
    F: FnOnce(T, &[Rect], SwapAck, Presentation) -> io::Result<()>,
{
    fn target(&self) -> &T {
        &self.target
    }
    fn target_mut(&mut self) -> &mut T {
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

/// One acquisition, consumed on submission or released on drop.
/// The rendering API and any synchronization primitives belong to T.
#[must_use = "present the frame or drop it to abandon the acquisition"]
pub struct OutputFrame<T: ?Sized> {
    lease: Box<dyn FrameLease<T>>,
    framebuffer_damage: Rect,
    damage: Vec<Rect>,
}

impl<T: ?Sized> OutputFrame<T> {
    pub fn target(&self) -> &T {
        self.lease.target()
    }
    pub fn target_mut(&mut self) -> &mut T {
        self.lease.target_mut()
    }

    /// Extra invalid pixels from the acquired backing, independent of Viz
    /// scene damage. Empty means all previous pixels are valid. A fresh or
    /// untracked target must report the whole surface (output_surface.h:229-237).
    pub fn framebuffer_damage(&self) -> Rect {
        self.framebuffer_damage
    }

    pub fn present(self, swap: SwapAck, feedback: Presentation) -> io::Result<()> {
        self.lease.submit(&self.damage, swap, feedback)
    }
}

// Kept: OutputSurface, impl in platform_desktop.
pub trait OutputDevice: Send {
    /// The writable resource understood by the matching renderer.
    type Target: ?Sized + 'static;

    /// Optional window-level notification keyed by the source tick timestamp.
    /// The current draw attempt has returned or all producers are idle.
    /// Late damage may still arrive. This is neither an ACK nor a swap time.
    fn frame_completion(&self) -> Option<FrameCompletion> {
        None
    }
    fn invalidate_pending_presentations(&mut self);
    fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<OutputFrame<Self::Target>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(sequence: u64, width: u32, height: u32) -> FrameRequest {
        FrameRequest {
            sequence,
            size: OutputSize {
                width,
                height,
                scale: 1.0,
            },
            damage: vec![Rect::FromXYWH(-1, 1, 2, 4), Rect::FromXYWH(20, 20, 1, 1)],
        }
    }

    #[test]
    fn non_mappable_target_is_released_on_submit_or_abandonment() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        struct Texture {
            rendered: bool,
            releases: Arc<AtomicUsize>,
        }
        impl Drop for Texture {
            fn drop(&mut self) {
                self.releases.fetch_add(1, Ordering::Relaxed);
            }
        }
        struct Device(Arc<AtomicUsize>);
        impl OutputDevice for Device {
            type Target = Texture;
            fn invalidate_pending_presentations(&mut self) {}
            fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<OutputFrame<Texture>> {
                let texture = Texture {
                    rendered: false,
                    releases: self.0.clone(),
                };
                let bounds = request.bounds();
                Ok(
                    request.bind(texture, bounds, move |texture, damage, swap, feedback| {
                        assert!(texture.rendered);
                        assert_eq!(damage, &[bounds]);
                        let now = Instant::now();
                        swap(now, now);
                        feedback(PresentationOutcome::Unavailable(
                            PresentationUnavailableReason::BackendHasNoTimestamp,
                        ));
                        Ok(())
                    }),
                )
            }
        }
        let releases = Arc::new(AtomicUsize::new(0));
        let mut output: Box<dyn OutputDevice<Target = Texture>> =
            Box::new(Device(releases.clone()));
        drop(output.acquire_frame(request(1, 4, 2)).unwrap());
        assert_eq!(releases.load(Ordering::Relaxed), 1);
        let mut frame = output.acquire_frame(request(2, 4, 2)).unwrap();
        frame.target_mut().rendered = true;
        frame
            .present(Box::new(|_, _| {}), Box::new(|_| {}))
            .unwrap();
        assert_eq!(releases.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn only_consecutive_matching_frames_reuse_pixels() {
        let mut previous = None;
        for (sequence, w, h, valid) in [
            (1, 4, 2, false),
            (2, 4, 2, true),
            (4, 4, 2, false),
            (5, 2, 4, false),
        ] {
            let req = request(sequence, w, h);
            let (mut buffer, repair) =
                SoftwareBuffer::acquire(previous, &req, PixelFormat::Rgba8888).unwrap();
            if valid {
                assert_eq!(buffer.pixels()[0], 42);
                assert!(repair.IsEmpty());
            } else {
                assert_eq!(repair, req.bounds());
            }
            buffer.pixels_mut()[0] = 42;
            previous = Some(buffer);
        }
    }

    #[test]
    fn submission_includes_clipped_changes_and_backing_repair() {
        let req = request(1, 4, 2);
        let (buffer, _) = SoftwareBuffer::acquire(None, &req, PixelFormat::Rgba8888).unwrap();
        let repair = Rect::FromXYWH(3, 0, 1, 1);
        let frame = req.bind_software(buffer, repair, move |_, damage, swap, feedback| {
            assert_eq!(damage, &[Rect::FromXYWH(0, 1, 1, 1), repair]);
            swap(Instant::now(), Instant::now());
            feedback(PresentationOutcome::Unavailable(
                PresentationUnavailableReason::OffscreenTarget,
            ));
            Ok(())
        });
        assert_eq!(frame.framebuffer_damage(), repair);
        frame
            .present(Box::new(|_, _| {}), Box::new(|_| {}))
            .unwrap();
    }
}
