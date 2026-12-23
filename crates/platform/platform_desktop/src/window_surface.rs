//! Desktop host buffer acquisition, swap and native presentation feedback.
use platform::host::output::{OutputBuffer, OutputDevice, OutputSize, Presentation, SwapAck};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use renderer::{HostPixelStorage, PixelFormat};
#[cfg(target_os = "macos")]
use std::sync::Arc;
use std::{any::Any, io, num::NonZeroU32};
pub(crate) type WindowTarget =
    WindowSurface<std::sync::Arc<winit::window::Window>, std::sync::Arc<winit::window::Window>>;

pub struct WindowSurface<D, W> {
    surface: softbuffer::Surface<D, W>,
    _context: softbuffer::Context<D>,
    width: u32,
    height: u32,
}

pub(crate) struct PreparedWindowFrame {
    #[cfg(target_os = "macos")]
    buffer: softbuffer::PreparedBuffer,
    #[cfg(not(target_os = "macos"))]
    pixels: Vec<u32>,
    #[cfg(not(target_os = "macos"))]
    row_stride: usize,
}

impl HostPixelStorage for PreparedWindowFrame {
    fn pixels(&self) -> &[u32] {
        #[cfg(target_os = "macos")]
        {
            self.buffer.pixels()
        }
        #[cfg(not(target_os = "macos"))]
        {
            &self.pixels
        }
    }

    fn pixels_mut(&mut self) -> &mut [u32] {
        #[cfg(target_os = "macos")]
        {
            self.buffer.pixels_mut()
        }
        #[cfg(not(target_os = "macos"))]
        {
            &mut self.pixels
        }
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl OutputBuffer for PreparedWindowFrame {
    fn row_stride(&self) -> usize {
        #[cfg(target_os = "macos")]
        {
            self.buffer.row_stride()
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.row_stride
        }
    }

    fn format(&self) -> PixelFormat {
        #[cfg(target_os = "macos")]
        {
            match self.buffer.pixel_format() {
                softbuffer::BufferFormat::Xrgb8888 => PixelFormat::Bgrx8888,
                softbuffer::BufferFormat::Argb8888 => PixelFormat::Bgra8888,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            PixelFormat::Bgrx8888
        }
    }

    fn retained(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.buffer.retained()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

fn error(error: softbuffer::SoftBufferError) -> io::Error {
    io::Error::other(error.to_string())
}

impl<D: HasDisplayHandle, W: HasWindowHandle> WindowSurface<D, W> {
    pub fn new(display: D, window: W) -> io::Result<Self> {
        let context = softbuffer::Context::new(display).map_err(error)?;
        let surface = softbuffer::Surface::new(&context, window).map_err(error)?;
        Ok(Self {
            surface,
            _context: context,
            width: 0,
            height: 0,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) -> io::Result<()> {
        self.width = width;
        self.height = height;
        if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            self.surface.resize(w, h).map_err(error)?;
        }
        Ok(())
    }
}

impl OutputDevice for WindowTarget {
    fn invalidate_pending_presentations(&mut self) {
        #[cfg(target_os = "macos")]
        self.surface.invalidate_pending_prepared_presentations();
    }

    /// Acquire the host-owned target that Renderer will bind directly.
    fn prepare_render_target(
        &mut self,
        viewport: OutputSize,
        present_sequence: u64,
        damage: &[compositor_tree::geometry::Rect],
    ) -> io::Result<Box<dyn OutputBuffer>> {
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
            let buffer = self
                .surface
                .prepared_buffer_with_damage(&native_damage)
                .map_err(error)?;
            buffer
        };
        #[cfg(not(target_os = "macos"))]
        let buffer = vec![0u32; self.width as usize * self.height as usize];
        #[cfg(not(target_os = "macos"))]
        let row_stride = self.width as usize;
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
        {
            Ok(Box::new(PreparedWindowFrame { buffer }))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Box::new(PreparedWindowFrame {
                pixels: buffer,
                row_stride,
            }))
        }
    }

    /// Submit a complete frame. No page, tile, raster or composition work is
    /// performed here; macOS transfers the prepared IOSurface without a copy.
    fn present_prepared(
        &mut self,
        prepared: Box<dyn OutputBuffer>,
        present_sequence: u64,
        on_swap_ack: SwapAck,
        on_presentation: Presentation,
    ) -> io::Result<()> {
        let prepared = *prepared
            .into_any()
            .downcast::<PreparedWindowFrame>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "foreign window buffer"))?;
        let on_presentation: softbuffer::PresentationCallback = Box::new(move |feedback| {
            use platform::host::output::{
                PresentationOutcome as Outcome, PresentationUnavailableReason as Reason,
            };
            on_presentation(match feedback {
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
            });
        });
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
            self.surface
                .present_prepared_with_presentation_feedback(
                    prepared.buffer,
                    callback,
                    on_presentation,
                    Some(transaction_observer(context, present_sequence)),
                )
                .map_err(error)?;
        } else {
            self.surface
                .present_prepared_with_presentation_feedback(
                    prepared.buffer,
                    callback,
                    on_presentation,
                    None,
                )
                .map_err(error)?;
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut buffer = self.surface.buffer_mut().map_err(error)?;
            let target_stride = buffer.row_stride();
            if target_stride == prepared.row_stride {
                buffer.copy_from_slice(&prepared.pixels);
            } else {
                for (source, target) in prepared
                    .pixels
                    .chunks_exact(prepared.row_stride)
                    .zip(buffer.chunks_exact_mut(target_stride))
                {
                    target[..self.width as usize].copy_from_slice(&source[..self.width as usize]);
                }
            }
            buffer
                .present_with_presentation_feedback(callback, on_presentation)
                .map_err(error)?;
        }
        trace.set("succeeded", 1.0);
        Ok(())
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
