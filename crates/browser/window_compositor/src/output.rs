//! Display capture and memory output. The native device is supplied by the host.
use crate::{FrameProvenance, Viewport};
#[cfg(test)]
use platform::host::output::OutputSize;
use platform::host::output::{
    FrameRequest, OutputDevice, PixelBuffer, PixelFormat, PresentationOutcome,
    PresentationUnavailableReason, SoftwareBuffer, SoftwareFrame, SoftwareOutputDevice,
};
use std::{
    io,
    sync::{Arc, Mutex},
};

// Trace targets describe window surfaces, independent of the active tab's PageId.
pub const CONTENT_TRACE_TARGET: u64 = 1;
pub const TOOLBAR_TRACE_TARGET: u64 = 2;

pub fn memory_diagnostics_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RECHROM_MEMORY_DIAGNOSTICS").is_some())
}
pub fn diagnostic_time_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}
/// Immutable RGBA readback used by screenshots and diagnostics. Presentation
/// has already completed before this value is created; it carries no renderer,
/// raster-engine or drawing-library capability.
pub struct CapturedSurface {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CapturedSurface {
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> io::Result<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|length| length.checked_mul(4))
            .ok_or_else(|| io::Error::other("captured surface dimensions overflow"))?;
        if pixels.len() != expected {
            return Err(io::Error::other(
                "captured surface pixels do not match its dimensions",
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    fn copy_pixels(&self) -> (u32, u32, Vec<u8>) {
        (self.width, self.height, self.pixels.clone())
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

pub struct WindowFrame {
    pub provenance: Option<FrameProvenance>,
    pub viewport: Viewport,
    pub toolbar: CapturedSurface,
    pub content: CapturedSurface,
}
impl WindowFrame {
    /// Read a single presentation. Both child surfaces and their placement
    /// belong to this frame, even if the window has since been resized.
    pub fn copy_output(&self, target: CopyOutputTarget) -> Result<CopyOutputResult, String> {
        let (width, height, pixels) = match target {
            CopyOutputTarget::Page => self.content.copy_pixels(),
            CopyOutputTarget::Toolbar if self.toolbar.height == 0 => {
                return Err("no toolbar in this window".into());
            }
            CopyOutputTarget::Toolbar => self.toolbar.copy_pixels(),
            CopyOutputTarget::Root => {
                let (top, bottom) = if self.viewport.toolbar_at_bottom {
                    (&self.content, &self.toolbar)
                } else {
                    (&self.toolbar, &self.content)
                };
                if top.width != bottom.width {
                    return Err("browser root child widths do not match".into());
                }
                let pixels = [top.pixels(), bottom.pixels()].concat();
                (top.width, top.height + bottom.height, pixels)
            }
        };
        Ok(CopyOutputResult { width, height, pixels, provenance: self.provenance })
    }
}

pub type FrameMailbox = Arc<Mutex<Option<WindowFrame>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOutputTarget {
    Page,
    Toolbar,
    /// The completed BrowserView display root, including browser-owned
    /// backdrops and every embedded child Surface.
    Root,
}

#[derive(Debug)]
pub struct CopyOutputResult {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub provenance: Option<FrameProvenance>,
}

pub type Screencast = fn(u64, &[u32], usize, u32, u32, u32);

/// The embedding owns notification delivery and any optional diagnostics.
pub trait DisplayClient: Send + Sync {
    fn frame_ready(&self);
    fn swap_completed(&self, viewport: Viewport);
    fn drag_regions(&self, viewport: Viewport, sequence: u64, regions: Vec<platform::host::window::DragRegion>);
    fn fatal(&self, source: &'static str, error: io::Error);
    fn publish(&self, _frame: WindowFrame) {}
    fn offscreen_published(&self, _sequence: u64, _provenance: FrameProvenance) {}
    fn screencast(&self) -> Option<Screencast> { None }
}

pub enum DisplayTarget {
    Window(Box<SoftwareOutputDevice>),
    Offscreen(MemoryOutput),
}

#[derive(Default)]
pub struct MemoryOutput {
    last: Arc<Mutex<Option<SoftwareBuffer>>>,
}

impl OutputDevice for MemoryOutput {
    type Target = dyn PixelBuffer;

    fn invalidate_pending_presentations(&mut self) {
        // Keep the last completed image available for CopyOutput. Abandoned
        // candidates cannot be published to the next surface.
        let previous = self.last.lock().unwrap().take();
        self.last = Arc::new(Mutex::new(previous));
    }

    fn acquire_frame(&mut self, request: FrameRequest) -> io::Result<SoftwareFrame> {
        let previous = self.last.lock().unwrap().take();
        let (buffer, repair) = SoftwareBuffer::acquire(previous, &request, PixelFormat::Bgra8888)?;
        let destination = self.last.clone();
        let sequence = request.sequence;
        Ok(
            request.bind_software(buffer, repair, move |buffer, _, swap, feedback| {
                let now = std::time::Instant::now();
                browser_tracing::instant(
                    "frame",
                    "OffscreenFrameComplete",
                    &[("present_sequence", sequence as f64)],
                );
                *destination.lock().unwrap() = Some(buffer);
                swap(now, now);
                feedback(PresentationOutcome::Unavailable(
                    PresentationUnavailableReason::OffscreenTarget,
                ));
                Ok(())
            }),
        )
    }
}

pub(crate) fn finish_render(
    frame: &mut SoftwareFrame,
    viewport: Viewport,
    sequence: u64,
) {
    static OPTICAL_PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OPTICAL_PROBE
        .get_or_init(|| std::env::var_os("BROWSER_PRESENTATION_PROBE").is_some_and(|v| v == "1"))
    {
        let buffer = frame.target_mut();
        let stride = buffer.row_stride();
        let format = buffer.format();
        paint_optical_sequence(
            buffer.pixels_mut(),
            stride,
            viewport.width,
            viewport.height,
            viewport.scale,
            format,
            sequence,
        );
    }
}

pub(crate) fn readback_frame(
    buffer: &dyn PixelBuffer,
    viewport: Viewport,
    readback: browser::DisplayReadback,
) -> io::Result<WindowFrame> {
    readback_pixels(
        buffer.pixels(),
        buffer.row_stride(),
        buffer.format(),
        viewport,
        readback,
    )
}

impl DisplayTarget {
    pub(crate) fn is_window(&self) -> bool {
        matches!(self, Self::Window(_))
    }

    pub(crate) fn device(&mut self) -> &mut SoftwareOutputDevice {
        match self {
            Self::Window(device) => device.as_mut(),
            Self::Offscreen(device) => device,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_pixels(width: u32, pixels: &[u32]) -> Self {
        assert_eq!(pixels.len() % width as usize, 0);
        let request = FrameRequest {
            size: OutputSize {
                width,
                height: (pixels.len() / width as usize) as u32,
                scale: 1.,
            },
            sequence: 0,
            damage: Vec::new(),
        };
        let (mut buffer, _) =
            SoftwareBuffer::acquire(None, &request, PixelFormat::Bgra8888).unwrap();
        buffer.pixels_mut().copy_from_slice(pixels);
        Self::Offscreen(MemoryOutput {
            last: Arc::new(Mutex::new(Some(buffer))),
        })
    }

    /// Sample the completed memory target's page region for an active
    /// DevTools screencast.
    pub(crate) fn screencast(&self, viewport: Viewport, sequence: u64, capture: Screencast) {
        if let Self::Offscreen(device) = self {
            let last = device.last.lock().unwrap();
            let Some(buffer) = last.as_ref() else { return };
            let pixels = buffer.pixels();
            let toolbar_height = viewport.toolbar_pixels();
            if pixels.len() >= viewport.width as usize * viewport.height as usize {
                capture(
                    sequence,
                    pixels,
                    viewport.width as usize,
                    viewport.width,
                    viewport.content_top(),
                    viewport.height.saturating_sub(toolbar_height),
                );
            }
        }
    }

    /// Read the last completed memory target for a Viz CopyOutput request.
    /// Native targets continue to use their pre-presentation diagnostic copy:
    /// after handing a prepared buffer to the platform it is no longer owned
    /// by this object.
    pub(crate) fn copy_output_rgba(
        &self,
        viewport: Viewport,
        target: CopyOutputTarget,
        readback: browser::DisplayReadback,
    ) -> io::Result<CopyOutputResult> {
        match self {
            Self::Offscreen(device) => {
                let last = device.last.lock().unwrap();
                let buffer = last
                    .as_ref()
                    .ok_or_else(|| io::Error::other("no completed frame"))?;
                let toolbar_height = viewport.toolbar_pixels();
                let (start_y, height) = match target {
                    CopyOutputTarget::Page => (
                        viewport.content_top(),
                        viewport.height.saturating_sub(toolbar_height),
                    ),
                    CopyOutputTarget::Toolbar => {
                        (viewport.toolbar_top(), toolbar_height)
                    }
                    CopyOutputTarget::Root => (0, viewport.height),
                };
                Ok(CopyOutputResult {
                    width: viewport.width,
                    height,
                    pixels: readback(
                        buffer.pixels(),
                        buffer.row_stride(),
                        buffer.format(),
                        viewport.width,
                        start_y,
                        height,
                    )?,
                    provenance: None,
                })
            }
            Self::Window(_) => Err(io::Error::other(
                "native CopyOutput uses the retained diagnostic frame",
            )),
        }
    }
}

#[cfg(test)]
struct TestPagePixels {
    viewport: Viewport,
    pixels: Vec<u32>,
}

#[cfg(test)]
fn draw_page_surfaces(
    pages: &[(&TestPagePixels, crate::scene::DeviceRect)],
    pixels: &mut [u32],
    stride: usize,
    viewport: Viewport,
    format: PixelFormat,
) -> io::Result<()> {
    if stride < viewport.width as usize
        || pixels.len() < stride.saturating_mul(viewport.height as usize)
    {
        return Err(io::Error::other("invalid window target"));
    }
    // The normal browser scene covers the complete output (browser UI plus page).
    // Clearing that target first writes every pixel twice and can push an
    // otherwise ready scroll frame past its display-link latch. Keep the clear
    // for sparse scenes; complete scenes overwrite every visible pixel below.
    if !placements_cover_viewport(pages, viewport) {
        for row in pixels
            .chunks_exact_mut(stride)
            .take(viewport.height as usize)
        {
            row[..viewport.width as usize].fill(0);
        }
    }
    for (frame, destination) in pages {
        // A top-level resize may embed the preceding Page surface for one or
        // more compositor frames. Keep its pixels at their native size and
        // clip them to the new layer bounds. This is SurfaceLayer's
        // stretch_content_to_fill_bounds=false behavior: expanding exposes the
        // cleared gutter, shrinking clips, and a newly laid-out surface
        // replaces the fallback as soon as it arrives.
        let left = destination.x.max(0) as usize;
        let top = destination.y.max(0) as usize;
        let drawn_width = destination.width.min(frame.viewport.width);
        let drawn_height = destination.height.min(frame.viewport.height);
        let right =
            (destination.x as i64 + drawn_width as i64).clamp(0, viewport.width as i64) as usize;
        let bottom =
            (destination.y as i64 + drawn_height as i64).clamp(0, viewport.height as i64) as usize;
        if left >= right || top >= bottom {
            continue;
        }
        let source_x = (left as i64 - destination.x as i64) as usize;
        let source_y = (top as i64 - destination.y as i64) as usize;
        for row in 0..bottom - top {
            let src = (source_y + row) * frame.viewport.width as usize + source_x;
            let dst = (top + row) * stride + left;
            let source = &frame.pixels[src..src + right - left];
            let target = &mut pixels[dst..dst + right - left];
            target.copy_from_slice(source);
            if format == PixelFormat::Bgrx8888 {
                for pixel in target {
                    *pixel &= 0x00ff_ffff;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
fn placements_cover_viewport(
    pages: &[(&TestPagePixels, crate::scene::DeviceRect)],
    viewport: Viewport,
) -> bool {
    let width = viewport.width as i64;
    let height = viewport.height as i64;
    if width == 0 || height == 0 {
        return true;
    }
    let mut rectangles = Vec::with_capacity(pages.len());
    let mut y_edges = vec![0, height];
    for (frame, destination) in pages {
        let left = (destination.x as i64).clamp(0, width);
        let top = (destination.y as i64).clamp(0, height);
        let right = (destination.x as i64 + destination.width.min(frame.viewport.width) as i64)
            .clamp(0, width);
        let bottom = (destination.y as i64 + destination.height.min(frame.viewport.height) as i64)
            .clamp(0, height);
        if left < right && top < bottom {
            rectangles.push((left, top, right, bottom));
            y_edges.extend([top, bottom]);
        }
    }
    y_edges.sort_unstable();
    y_edges.dedup();
    y_edges.windows(2).all(|band| {
        let (top, bottom) = (band[0], band[1]);
        if top == bottom {
            return true;
        }
        let mut intervals: Vec<_> = rectangles
            .iter()
            .filter_map(|&(left, rect_top, right, rect_bottom)| {
                (rect_top <= top && rect_bottom >= bottom).then_some((left, right))
            })
            .collect();
        intervals.sort_unstable();
        let mut covered = 0;
        for (left, right) in intervals {
            if left > covered {
                return false;
            }
            covered = covered.max(right);
            if covered >= width {
                return true;
            }
        }
        false
    })
}

#[cfg(test)]
pub struct SurfaceLayer<'a> {
    pub surface: &'a CapturedSurface,
    pub x: u32,
    pub y: u32,
}

fn readback_pixels(
    pixels: &[u32],
    row_stride: usize,
    format: PixelFormat,
    viewport: Viewport,
    readback: browser::DisplayReadback,
) -> io::Result<WindowFrame> {
    let rows = |start_y: u32, height: u32| {
        CapturedSurface::from_pixels(
            viewport.width,
            height,
            readback(
                pixels,
                row_stride,
                format,
                viewport.width,
                start_y,
                height,
            )?,
        )
    };
    let toolbar_height = viewport.toolbar_pixels();
    Ok(WindowFrame {
        provenance: None,
        viewport,
        toolbar: rows(viewport.toolbar_top(), toolbar_height)?,
        content: rows(viewport.content_top(), viewport.height - toolbar_height)?,
    })
}

fn paint_optical_sequence(
    pixels: &mut [u32],
    stride: usize,
    width: u32,
    height: u32,
    scale: f64,
    format: PixelFormat,
    present_sequence: u64,
) {
    let sequence = (present_sequence & 0xfff) as u16;
    let checksum = (sequence ^ (sequence >> 6) ^ 0x2d) & 0x3f;
    let cells = [
        5,
        sequence & 7,
        (sequence >> 3) & 7,
        (sequence >> 6) & 7,
        (sequence >> 9) & 7,
        checksum & 7,
        (checksum >> 3) & 7,
        3,
    ];
    let edge = |css: usize, bound: u32| ((css as f64 * scale).round() as usize).min(bound as usize);
    // Keep the diagnostic marker below native titlebar and recording controls.
    let top = edge(48, height);
    let bottom = edge(52, height);
    for (index, bits) in cells.iter().enumerate() {
        let red = if bits & 1 != 0 { 255u32 } else { 0 };
        let green = if bits & 2 != 0 { 255u32 } else { 0 };
        let blue = if bits & 4 != 0 { 255u32 } else { 0 };
        let packed = match format {
            PixelFormat::Bgra8888 => 0xff00_0000 | red << 16 | green << 8 | blue,
            PixelFormat::Bgrx8888 => red << 16 | green << 8 | blue,
            _ => 0xff00_0000 | blue << 16 | green << 8 | red,
        };
        let left = edge(8 + index * 3, width);
        let right = edge(11 + index * 3, width);
        for y in top..bottom {
            pixels[y * stride + left..y * stride + right].fill(packed);
        }
    }
}

#[cfg(test)]
pub(crate) fn compose_layers(
    buffer: &mut [u32],
    width: u32,
    height: u32,
    layers: &[SurfaceLayer<'_>],
) {
    buffer.fill(0x00ff_ffff);
    for layer in layers {
        copy_layer(buffer, width, height, layer);
    }
}

#[cfg(test)]
fn copy_layer(buffer: &mut [u32], width: u32, height: u32, layer: &SurfaceLayer<'_>) {
    let (source_width, source_height) = layer.surface.size();
    let rows = source_height.min(height.saturating_sub(layer.y));
    let columns = source_width.min(width.saturating_sub(layer.x));
    if columns == 0 || rows == 0 {
        return;
    }
    let pixels = layer.surface.pixels();
    for y in 0..rows as usize {
        let src = y * source_width as usize * 4;
        let dst = (y + layer.y as usize) * width as usize + layer.x as usize;
        rgba_to_window_rgb(
            &mut buffer[dst..dst + columns as usize],
            &pixels[src..src + columns as usize * 4],
        );
    }
}

// softbuffer accepts numeric 0x00RRGGBB words, whereas our CPU readback is
// RGBA bytes. This is a window-format adapter, not Skia alpha conversion.
// Convert complete groups without per-pixel slice/trait overhead in DEBUG.
#[cfg(test)]
fn rgba_to_window_rgb(dst: &mut [u32], src: &[u8]) {
    assert_eq!(src.len(), dst.len() * 4);
    let mut offset = 0;
    #[cfg(target_endian = "little")]
    {
        #[repr(C, packed)]
        struct Block {
            w0: u64,
            w1: u64,
            w2: u64,
            w3: u64,
            w4: u64,
            w5: u64,
            w6: u64,
            w7: u64,
            w8: u64,
            w9: u64,
            w10: u64,
            w11: u64,
            w12: u64,
            w13: u64,
            w14: u64,
            w15: u64,
            w16: u64,
            w17: u64,
            w18: u64,
            w19: u64,
            w20: u64,
            w21: u64,
            w22: u64,
            w23: u64,
            w24: u64,
            w25: u64,
            w26: u64,
            w27: u64,
            w28: u64,
            w29: u64,
            w30: u64,
            w31: u64,
        }
        #[inline(always)]
        fn swizzle(v: u64) -> u64 {
            ((v & 0x0000_00ff_0000_00ff) << 16)
                | (v & 0x0000_ff00_0000_ff00)
                | ((v & 0x00ff_0000_00ff_0000) >> 16)
        }
        while offset + 64 <= dst.len() {
            // SAFETY: Both blocks cover 64 complete pixels within checked
            // slices; packed fields allow either source/destination alignment.
            // Shared source and exclusive destination slices cannot overlap.
            unsafe {
                let input = src.as_ptr().add(offset * 4).cast::<Block>();
                let output = dst.as_mut_ptr().add(offset).cast::<Block>();
                (*output).w0 = swizzle((*input).w0);
                (*output).w1 = swizzle((*input).w1);
                (*output).w2 = swizzle((*input).w2);
                (*output).w3 = swizzle((*input).w3);
                (*output).w4 = swizzle((*input).w4);
                (*output).w5 = swizzle((*input).w5);
                (*output).w6 = swizzle((*input).w6);
                (*output).w7 = swizzle((*input).w7);
                (*output).w8 = swizzle((*input).w8);
                (*output).w9 = swizzle((*input).w9);
                (*output).w10 = swizzle((*input).w10);
                (*output).w11 = swizzle((*input).w11);
                (*output).w12 = swizzle((*input).w12);
                (*output).w13 = swizzle((*input).w13);
                (*output).w14 = swizzle((*input).w14);
                (*output).w15 = swizzle((*input).w15);
                (*output).w16 = swizzle((*input).w16);
                (*output).w17 = swizzle((*input).w17);
                (*output).w18 = swizzle((*input).w18);
                (*output).w19 = swizzle((*input).w19);
                (*output).w20 = swizzle((*input).w20);
                (*output).w21 = swizzle((*input).w21);
                (*output).w22 = swizzle((*input).w22);
                (*output).w23 = swizzle((*input).w23);
                (*output).w24 = swizzle((*input).w24);
                (*output).w25 = swizzle((*input).w25);
                (*output).w26 = swizzle((*input).w26);
                (*output).w27 = swizzle((*input).w27);
                (*output).w28 = swizzle((*input).w28);
                (*output).w29 = swizzle((*input).w29);
                (*output).w30 = swizzle((*input).w30);
                (*output).w31 = swizzle((*input).w31);
            }
            offset += 64;
        }
    }
    for x in offset..dst.len() {
        let pixel = &src[x * 4..x * 4 + 4];
        dst[x] = (u32::from(pixel[0]) << 16) | (u32::from(pixel[1]) << 8) | u32::from(pixel[2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_frame(width: u32, height: u32, pixels: Vec<u32>) -> TestPagePixels {
        TestPagePixels {
            viewport: Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width,
                height,
                scale: 1.0,
            },
            pixels,
        }
    }

    #[test]
    fn stale_resize_surface_keeps_source_size_and_exposes_gutter() {
        let frame = page_frame(2, 2, vec![1, 2, 3, 4]);
        let placement = crate::scene::DeviceRect::new(0, 0, 4, 2);
        let viewport = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 4,
            height: 2,
            scale: 1.0,
        };
        let mut pixels = vec![99; 8];
        draw_page_surfaces(
            &[(&frame, placement)],
            &mut pixels,
            4,
            viewport,
            PixelFormat::Bgra8888,
        )
        .unwrap();
        assert_eq!(pixels, vec![1, 2, 0, 0, 3, 4, 0, 0]);
    }

    #[test]
    fn offscreen_readback_excludes_toolbar_and_keeps_rgba_channels() {
        let readback = browser::DisplayEngines::new(Default::default()).readback;
        for scale in [1.0, 2.0] {
            let viewport = Viewport {
                toolbar_height: 48,
                toolbar_at_bottom: false,
                width: 4,
                height: (48.0_f64 * scale).round() as u32 + 3,
                scale,
            };
            let toolbar_pixels = viewport.toolbar_pixels() as usize * viewport.width as usize;
            let mut pixels = vec![0xff33_2211; viewport.width as usize * viewport.height as usize];
            pixels[toolbar_pixels..].fill(0xff91_3a7f);
            let frame = readback_pixels(&pixels, 4, PixelFormat::Bgra8888, viewport, readback).unwrap();
            assert_eq!(frame.content.size(), (4, 3));
            assert_eq!(frame.toolbar.size(), (4, viewport.toolbar_pixels()));
            assert!(frame
                .content
                .pixels()
                .chunks_exact(4)
                .all(|pixel| pixel == [0x91, 0x3a, 0x7f, 255]));
            assert!(frame
                .toolbar
                .pixels()
                .chunks_exact(4)
                .all(|pixel| pixel == [0x33, 0x22, 0x11, 255]));
        }
    }

    #[test]
    fn completed_offscreen_target_supports_on_demand_copy_output() {
        let readback = browser::DisplayEngines::new(Default::default()).readback;
        let viewport = Viewport {
            toolbar_height: 48,
            toolbar_at_bottom: false,
            width: 2,
            height: 48 + 1,
            scale: 1.0,
        };
        let toolbar_pixels = viewport.toolbar_pixels() as usize * viewport.width as usize;
        let mut pixels = vec![0xff30_2010; viewport.width as usize * viewport.height as usize];
        pixels[toolbar_pixels..].fill(0xff60_5040);
        let target = DisplayTarget::with_pixels(viewport.width, &pixels);

        let toolbar = target
            .copy_output_rgba(viewport, CopyOutputTarget::Toolbar, readback)
            .unwrap();
        let page = target
            .copy_output_rgba(viewport, CopyOutputTarget::Page, readback)
            .unwrap();
        let root = target
            .copy_output_rgba(viewport, CopyOutputTarget::Root, readback)
            .unwrap();

        assert_eq!(
            (toolbar.width, toolbar.height),
            (2, viewport.toolbar_pixels())
        );
        assert_eq!((page.width, page.height), (2, 1));
        assert_eq!((root.width, root.height), (2, viewport.height));
        assert!(toolbar
            .pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [0x30, 0x20, 0x10, 255]));
        assert!(page
            .pixels
            .chunks_exact(4)
            .all(|pixel| pixel == [0x60, 0x50, 0x40, 255]));
        assert_eq!(
            root.pixels,
            toolbar
                .pixels
                .iter()
                .chain(&page.pixels)
                .copied()
                .collect::<Vec<_>>()
        );

        // A toolbar request does not inspect or convert the page rows.
        let toolbar_only = DisplayTarget::with_pixels(viewport.width, &pixels[..toolbar_pixels]);
        assert!(toolbar_only
            .copy_output_rgba(viewport, CopyOutputTarget::Toolbar, readback)
            .is_ok());
        assert!(toolbar_only
            .copy_output_rgba(viewport, CopyOutputTarget::Page, readback)
            .is_err());
    }

    #[test]
    fn readback_swizzle_matches_scalar_bytes_for_contiguous_and_padded_rows() {
        let readback = browser::DisplayEngines::new(Default::default()).readback;
        let viewport = Viewport {
            toolbar_height: 48,
            toolbar_at_bottom: false,
            width: 17,
            height: 48 + 3,
            scale: 1.0,
        };
        let toolbar_height = viewport.toolbar_pixels();
        for row_stride in [viewport.width as usize, viewport.width as usize + 3] {
            let pixels = (0..row_stride * viewport.height as usize)
                .map(|index| {
                    let red = (index as u32 * 17) & 255;
                    let green = (index as u32 * 29) & 255;
                    let blue = (index as u32 * 43) & 255;
                    let alpha = (index as u32 * 61) & 255;
                    alpha << 24 | red << 16 | green << 8 | blue
                })
                .collect::<Vec<_>>();
            for format in [PixelFormat::Bgra8888, PixelFormat::Bgrx8888, PixelFormat::Rgba8888] {
                let frame = readback_pixels(&pixels, row_stride, format, viewport, readback).unwrap();
                let scalar_rows = |start_y: u32, height: u32| {
                    let mut expected = Vec::new();
                    for y in start_y..start_y + height {
                        let row_start = y as usize * row_stride;
                        for pixel in &pixels[row_start..row_start + viewport.width as usize] {
                            let bytes = pixel.to_ne_bytes();
                            expected.extend_from_slice(&match format {
                                PixelFormat::Rgba8888 => bytes,
                                PixelFormat::Bgra8888 => [bytes[2], bytes[1], bytes[0], bytes[3]],
                                PixelFormat::Bgrx8888 => [bytes[2], bytes[1], bytes[0], 255],
                            });
                        }
                    }
                    expected
                };
                assert_eq!(frame.toolbar.pixels(), scalar_rows(0, toolbar_height));
                assert_eq!(
                    frame.content.pixels(),
                    scalar_rows(toolbar_height, viewport.height - toolbar_height)
                );
            }
        }
    }

    #[test]
    fn offscreen_completion_acknowledges_once_without_window_target() {
        let mut target = DisplayTarget::Offscreen(Default::default());
        assert!(!target.is_window());
        let completions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = completions.clone();
        target
            .device()
            .acquire_frame(FrameRequest {
                size: OutputSize {
                    width: 1,
                    height: 1,
                    scale: 1.,
                },
                sequence: 42,
                damage: Vec::new(),
            })
            .unwrap()
            .present(
                Box::new(move |started, finished| {
                    assert_eq!(started, finished);
                    observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }),
                Box::new(|feedback| {
                    assert!(matches!(
                        feedback,
                        browser::page::PagePresentationOutcome::Unavailable(
                            browser::page::PagePresentationUnavailableReason::OffscreenTarget
                        )
                    ));
                }),
            )
            .unwrap();
        assert_eq!(completions.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
    #[test]
    fn window_format_swizzle_handles_every_channel_alignment_tail_and_guard() {
        for count in 0..=65 {
            for misalign in 0..8 {
                for dst_offset in 0..3 {
                    let mut input = vec![0xc3; misalign + count * 4 + 9];
                    for i in 0..count * 4 {
                        input[misalign + i] = (i.wrapping_mul(71) + count * 13 + misalign) as u8;
                    }
                    let src = &input[misalign..misalign + count * 4];
                    let mut dst = vec![0x9e51_a2c7; dst_offset + count + 5];
                    rgba_to_window_rgb(&mut dst[dst_offset..dst_offset + count], src);
                    for i in 0..count {
                        assert_eq!(
                            dst[dst_offset + i],
                            (u32::from(src[4 * i]) << 16)
                                | (u32::from(src[4 * i + 1]) << 8)
                                | u32::from(src[4 * i + 2])
                        );
                    }
                    assert!(dst[..dst_offset]
                        .iter()
                        .chain(&dst[dst_offset + count..])
                        .all(|&v| v == 0x9e51_a2c7));
                }
            }
        }
        let input: Vec<u8> = (0..=255u8)
            .flat_map(|v| [v, v.wrapping_mul(37), 255 - v, v.wrapping_mul(13)])
            .collect();
        let mut dst = vec![0; 256];
        rgba_to_window_rgb(&mut dst, &input);
        for (pixel, &output) in input.chunks_exact(4).zip(&dst) {
            assert_eq!(
                output,
                (u32::from(pixel[0]) << 16) | (u32::from(pixel[1]) << 8) | u32::from(pixel[2])
            );
        }
    }

    #[test]
    fn clipped_layers_keep_white_outside_and_preserve_source_stride() {
        for width in [1, 7, 8, 9, 17] {
            for x in 0..=width + 1 {
                for y in 0..=6 {
                    let src: Vec<u8> = (0..11 * 4 * 4).map(|i| (i * 17) as u8).collect();
                    let surface =
                        CapturedSurface::from_pixels(11, 4, src.clone()).unwrap();
                    let mut actual = vec![0; width as usize * 5];
                    compose_layers(
                        &mut actual,
                        width,
                        5,
                        &[SurfaceLayer {
                            surface: &surface,
                            x,
                            y,
                        }],
                    );
                    let mut expected = vec![0x00ff_ffff; width as usize * 5];
                    for sy in 0..4u32 {
                        for sx in 0..11u32 {
                            if x + sx < width && y + sy < 5 {
                                let i = (sy * 11 + sx) as usize * 4;
                                expected[((y + sy) * width + x + sx) as usize] =
                                    (u32::from(src[i]) << 16)
                                        | (u32::from(src[i + 1]) << 8)
                                        | u32::from(src[i + 2]);
                            }
                        }
                    }
                    assert_eq!(actual, expected);
                }
            }
        }
    }
}
