//! Desktop host buffer acquisition, swap and native presentation feedback.
#[cfg(not(target_os = "macos"))]
use platform::host::output::SoftwareBuffer;
use platform::host::output::{FrameRequest, OutputDevice, PixelBuffer, PixelFormat, SoftwareFrame};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{
    io,
    num::NonZeroU32,
    sync::{Arc, Mutex},
};
pub(crate) type WindowTarget =
    WindowSurface<std::sync::Arc<winit::window::Window>, std::sync::Arc<winit::window::Window>>;

pub struct WindowSurface<D, W> {
    surface: Arc<Mutex<softbuffer::Surface<D, W>>>,
    _context: softbuffer::Context<D>,
    #[cfg(not(target_os = "macos"))]
    last: Arc<Mutex<Option<SoftwareBuffer>>>,
    width: u32,
    height: u32,
}

#[cfg(target_os = "macos")]
struct PreparedWindowFrame(softbuffer::PreparedBuffer);

#[cfg(target_os = "macos")]
impl PixelBuffer for PreparedWindowFrame {
    fn pixels(&self) -> &[u32] {
        self.0.pixels()
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        self.0.pixels_mut()
    }
    fn row_stride(&self) -> usize {
        self.0.row_stride()
    }
    fn format(&self) -> PixelFormat {
        match self.0.pixel_format() {
            softbuffer::BufferFormat::Xrgb8888 => PixelFormat::Bgrx8888,
            softbuffer::BufferFormat::Argb8888 => PixelFormat::Bgra8888,
        }
    }
}

fn error(error: softbuffer::SoftBufferError) -> io::Error {
    io::Error::other(error.to_string())
}

fn presentation_outcome(
    feedback: softbuffer::PresentationFeedback,
) -> platform::host::output::PresentationOutcome {
    use platform::host::output::{
        PresentationOutcome as Outcome, PresentationUnavailableReason as Reason,
    };
    match feedback {
        softbuffer::PresentationFeedback::Presented {
            timestamp,
            interval,
            flags,
        } => Outcome::Presented {
            timestamp,
            interval,
            flags,
        },
        softbuffer::PresentationFeedback::Unavailable(reason) => {
            Outcome::Unavailable(match reason {
                softbuffer::PresentationUnavailableReason::BackendHasNoTimestamp => {
                    Reason::BackendHasNoTimestamp
                }
                softbuffer::PresentationUnavailableReason::DiscardedBeforePresentation => {
                    Reason::DiscardedBeforePresentation
                }
                softbuffer::PresentationUnavailableReason::OffscreenTarget => {
                    Reason::OffscreenTarget
                }
            })
        }
    }
}

impl<D: HasDisplayHandle, W: HasWindowHandle> WindowSurface<D, W> {
    pub fn new(display: D, window: W) -> io::Result<Self> {
        let context = softbuffer::Context::new(display).map_err(error)?;
        let surface = softbuffer::Surface::new(&context, window).map_err(error)?;
        Ok(Self {
            surface: Arc::new(Mutex::new(surface)),
            _context: context,
            #[cfg(not(target_os = "macos"))]
            last: Arc::default(),
            width: 0,
            height: 0,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) -> io::Result<()> {
        self.width = width;
        self.height = height;
        if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            self.surface.lock().unwrap().resize(w, h).map_err(error)?;
        }
        Ok(())
    }
}

impl OutputDevice for WindowTarget {
    type Target = dyn PixelBuffer;

    fn invalidate_pending_presentations(&mut self) {
        #[cfg(not(target_os = "macos"))]
        {
            self.last = Arc::default();
        }
        #[cfg(target_os = "macos")]
        self.surface
            .lock()
            .unwrap()
            .invalidate_pending_prepared_presentations();
    }

    /// Acquire the host-owned target that Renderer will bind directly.
    fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<SoftwareFrame> {
        let viewport = request.size;
        let present_sequence = request.sequence;
        let damage = &request.damage;
        let mut frame_trace = browser_tracing::span("present", "PrepareWindowFrame");
        frame_trace.set("present_sequence", present_sequence as f64);
        frame_trace.set("width", viewport.width as f64);
        frame_trace.set("height", viewport.height as f64);
        frame_trace.set("device_scale", viewport.scale);
        frame_trace.set("succeeded", 0.0);
        if self.width != viewport.width || self.height != viewport.height {
            self.resize(viewport.width, viewport.height)?;
        }
        let acquire_trace = browser_tracing::span("present", "AcquirePreparedBuffer");
        #[cfg(target_os = "macos")]
        let buffer = {
            let bounds = compositor_tree::geometry::Rect::FromXYWH(
                0,
                0,
                viewport.width as i32,
                viewport.height as i32,
            );
            let native_damage: Vec<_> = damage
                .iter()
                .filter_map(|damage| {
                    let mut damage = *damage;
                    damage.Intersect(bounds);
                    (!damage.IsEmpty()).then(|| softbuffer::Rect {
                        x: damage.x() as u32,
                        y: damage.y() as u32,
                        width: NonZeroU32::new(damage.width() as u32)
                            .expect("non-empty damage width"),
                        height: NonZeroU32::new(damage.height() as u32)
                            .expect("non-empty damage height"),
                    })
                })
                .collect();
            self.surface
                .lock()
                .unwrap()
                .prepared_buffer_with_damage(&native_damage)
                .map_err(error)?
        };
        #[cfg(not(target_os = "macos"))]
        let (prepared, repair) = SoftwareBuffer::acquire(
            self.last.lock().unwrap().take(),
            &request,
            PixelFormat::Bgrx8888,
        )?;
        #[cfg(not(target_os = "macos"))]
        let last = self.last.clone();
        drop(acquire_trace);
        frame_trace.set(
            "damage_pixels",
            damage
                .iter()
                .map(|damage| damage.width().max(0) as f64 * damage.height().max(0) as f64)
                .sum(),
        );

        frame_trace.set("succeeded", 1.0);
        #[cfg(target_os = "macos")]
        let repair = if buffer.retained() {
            Default::default()
        } else {
            request.bounds()
        };
        #[cfg(target_os = "macos")]
        let prepared = PreparedWindowFrame(buffer);
        #[cfg(not(target_os = "macos"))]
        let bounds = request.bounds();
        let surface = self.surface.clone();
        Ok(request.bind_software(
            prepared,
            repair,
            move |prepared, _damage, on_swap_ack, on_presentation| {
                let mut surface = surface.lock().unwrap();
                let on_presentation: softbuffer::PresentationCallback =
                    Box::new(move |feedback| on_presentation(presentation_outcome(feedback)));
                let context = browser_tracing::context();
                let ready_at = std::time::Instant::now();
                let mut trace = browser_tracing::span("present", "PresentPreparedFrame");
                trace.set("present_sequence", present_sequence as f64);
                trace.set("succeeded", 0.0);
                let callback: softbuffer::PresentCallback = Box::new(move |started, finished| {
                    let _context = browser_tracing::scope(context);
                    browser_tracing::interval("present", "PresentQueue", ready_at, started, &[]);
                    browser_tracing::interval(
                        "present",
                        "PresentReturn",
                        started,
                        finished,
                        &[
                            ("succeeded", 1.0),
                            ("window_thread", cfg!(target_os = "macos") as u8 as f64),
                            ("present_sequence", present_sequence as f64),
                        ],
                    );
                    on_swap_ack(started, finished);
                });
                #[cfg(target_os = "macos")]
                static OPTICAL_PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                #[cfg(target_os = "macos")]
                let optical_probe = *OPTICAL_PROBE.get_or_init(|| {
                    std::env::var_os("BROWSER_PRESENTATION_PROBE").is_some_and(|v| v == "1")
                });
                #[cfg(target_os = "macos")]
                if optical_probe {
                    surface
                        .present_prepared_with_presentation_feedback(
                            prepared.0,
                            callback,
                            on_presentation,
                            Some(transaction_observer(context, present_sequence)),
                        )
                        .map_err(error)?;
                } else {
                    surface
                        .present_prepared_with_presentation_feedback(
                            prepared.0,
                            callback,
                            on_presentation,
                            None,
                        )
                        .map_err(error)?;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let mut buffer = surface.buffer_mut().map_err(error)?;
                    let target_stride = buffer.row_stride();
                    // The staging image is complete. Only trust native pixels
                    // outside damage when this was the last posted buffer.
                    let rects = if buffer.age() == 1 {
                        _damage
                    } else {
                        std::slice::from_ref(&bounds)
                    };
                    for rect in rects {
                        let x = rect.x() as usize;
                        let width = rect.width() as usize;
                        for row in rect.y() as usize..rect.bottom() as usize {
                            let src = row * prepared.row_stride() + x;
                            let dst = row * target_stride + x;
                            buffer[dst..dst + width]
                                .copy_from_slice(&prepared.pixels()[src..src + width]);
                        }
                    }
                    buffer
                        .present_with_presentation_feedback(callback, on_presentation)
                        .map_err(error)?;
                    *last.lock().unwrap() = Some(prepared);
                }
                trace.set("succeeded", 1.0);
                Ok(())
            },
        ))
    }
}

#[cfg(target_os = "macos")]
fn transaction_observer(
    context: browser_tracing::Context,
    present_sequence: u64,
) -> softbuffer::NativeTransactionObserver {
    Arc::new(move |phase, surface_id, at| {
        // CA handlers can run after another BeginFrame has started.
        // They observe a transaction phase, not WindowServer presentation.
        // Associate the registration with its immutable originating update.
        let _context = browser_tracing::scope(context);
        #[cfg(target_os = "macos")]
        let host_time_ns = {
            let (sample_at, host_ns) = platform_macos::vsync::sample_host_clock();
            if at >= sample_at {
                host_ns + at.duration_since(sample_at).as_nanos() as f64
            } else {
                host_ns - sample_at.duration_since(at).as_nanos() as f64
            }
        };
        #[cfg(not(target_os = "macos"))]
        let host_time_ns = f64::NAN;
        let name = match phase {
            softbuffer::NativeTransactionPhase::PreCommit => "CAPreCommitHandler",
            softbuffer::NativeTransactionPhase::PostCommit => "CAPostCommitHandler",
        };
        browser_tracing::instant_at(
            "present",
            name,
            at,
            &[
                ("present_sequence", present_sequence as f64),
                ("iosurface_id", surface_id as f64),
                ("host_time_ns", host_time_ns),
            ],
        );
    })
}
