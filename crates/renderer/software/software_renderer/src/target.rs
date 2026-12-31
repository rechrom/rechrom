//! Host-owned output for the concrete Skia renderer backend.

use std::{
    any::Any,
    io,
    ops::{Deref, DerefMut},
};

pub use render_contracts::{HostPixelStorage, PixelFormat};

/// Convert native little-endian N32/BGRA pixels to RGBA bytes for host
/// readback. Chromium's Skia swizzle is involutive: the same translated
/// `RGBA_to_BGRA` kernel exchanges red and blue in either direction.
///
/// The renderer package owns the concrete Skia call so embedders keep using
/// backend-neutral byte and pixel slices.
pub fn swizzle_bgra_to_rgba(source: &[u32], output: &mut [u8]) -> bool {
    let Some(required) = source.len().checked_mul(4) else {
        return false;
    };
    if output.len() != required || source.len() > i32::MAX as usize {
        return false;
    }

    #[cfg(all(target_arch = "aarch64", target_endian = "little"))]
    unsafe {
        // Source: third_party/skia/src/core/SkSwizzlePriv.h:18-25 and
        // third_party/skia/src/opts/SkSwizzler_opts.inc:400-401.
        skia::src::core::SkSwizzler_opts::RGBA_to_BGRA(
            output.as_mut_ptr().cast(),
            source.as_ptr(),
            source.len() as i32,
        );
    }

    #[cfg(not(all(target_arch = "aarch64", target_endian = "little")))]
    for (pixel, target) in source.iter().zip(output.chunks_exact_mut(4)) {
        let bytes = pixel.to_ne_bytes();
        target.copy_from_slice(&[bytes[2], bytes[1], bytes[0], bytes[3]]);
    }
    true
}

/// Copy visible pixels from a band of host rows to tightly packed RGBA bytes.
/// Stride counts pixels. Padding never appears in the result.
pub fn readback_rgba(
    pixels: &[u32],
    row_stride: usize,
    format: PixelFormat,
    width: u32,
    start_y: u32,
    height: u32,
) -> io::Result<Vec<u8>> {
    let width = width as usize;
    let end = start_y
        .checked_add(height)
        .and_then(|end| (end as usize).checked_mul(row_stride))
        .filter(|&end| row_stride >= width && end <= pixels.len())
        .ok_or_else(|| io::Error::other("readback source dimensions mismatch"))?;
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let source = &pixels[start_y as usize * row_stride..end];
    let length = width
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| io::Error::other("readback dimensions overflow"))?;
    let mut rgba = vec![0; length];
    let convert = |src: &[u32], dst: &mut [u8]| -> io::Result<()> {
        if format == PixelFormat::Rgba8888 {
            dst.copy_from_slice(bytemuck::cast_slice(src));
        } else if !swizzle_bgra_to_rgba(src, dst) {
            return Err(io::Error::other("readback swizzle dimensions mismatch"));
        }
        Ok(())
    };
    if row_stride == width {
        convert(source, &mut rgba)?;
    } else {
        for (src, dst) in source
            .chunks_exact(row_stride)
            .zip(rgba.chunks_exact_mut(width * 4))
        {
            convert(&src[..width], dst)?;
        }
    }
    if format == PixelFormat::Bgrx8888 {
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod swizzle_tests {
    use super::{readback_rgba, swizzle_bgra_to_rgba, PixelFormat::*};

    #[test]
    fn readback_skips_padding_and_respects_the_host_format() {
        let px = u32::from_ne_bytes;
        let source = [0, 0, px([1, 2, 3, 4]), 0, px([5, 6, 7, 8]), 0];
        let read = |format| readback_rgba(&source, 2, format, 1, 1, 2).unwrap();
        assert_eq!(read(Rgba8888), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(read(Bgra8888), [3, 2, 1, 4, 7, 6, 5, 8]);
        assert_eq!(read(Bgrx8888), [3, 2, 1, 255, 7, 6, 5, 255]);
    }

    #[test]
    fn readback_checks_row_bounds_before_indexing_or_allocating() {
        assert!(readback_rgba(&[], 0, Rgba8888, 0, 0, 1).unwrap().is_empty());
        assert!(readback_rgba(&[0], 1, Rgba8888, 1, 1, 0)
            .unwrap()
            .is_empty());
        assert!(readback_rgba(&[0], 1, Bgra8888, 2, 0, 1).is_err());
        assert!(readback_rgba(&[0], 1, Bgra8888, 1, 1, 1).is_err());
        assert!(readback_rgba(&[], 1, Bgra8888, 1, u32::MAX, 1).is_err());
        assert!(readback_rgba(&[], usize::MAX, Bgra8888, 1, 0, 2).is_err());
    }

    #[test]
    fn translated_swizzle_matches_scalar_bytes_across_vector_tail() {
        let source = (0..17_u32)
            .map(|index| {
                let red = index.wrapping_mul(17) & 255;
                let green = index.wrapping_mul(29) & 255;
                let blue = index.wrapping_mul(43) & 255;
                let alpha = index.wrapping_mul(61) & 255;
                alpha << 24 | red << 16 | green << 8 | blue
            })
            .collect::<Vec<_>>();
        let expected = source
            .iter()
            .flat_map(|pixel| {
                let bytes = pixel.to_ne_bytes();
                [bytes[2], bytes[1], bytes[0], bytes[3]]
            })
            .collect::<Vec<_>>();
        let mut output = vec![0; expected.len()];
        assert!(swizzle_bgra_to_rgba(&source, &mut output));
        assert_eq!(output, expected);
        assert!(!swizzle_bgra_to_rgba(&source, &mut output[..4]));
    }
}

/// A render-pass backing can temporarily exchange its owned pixels with the
/// host's native target. This is the translated SoftwareRenderer root-target
/// handoff: object identity and allocation ownership stay with the host.
pub enum PixelStorage {
    Owned(Vec<u32>),
    Host(Box<dyn HostPixelStorage>),
}

impl PixelStorage {
    pub fn owned(pixels: Vec<u32>) -> Self {
        Self::Owned(pixels)
    }

    pub fn host(storage: impl HostPixelStorage) -> Self {
        Self::Host(Box::new(storage))
    }

    pub fn into_host<T: Any>(self) -> Result<Box<T>, Box<dyn Any>> {
        match self {
            Self::Host(storage) => storage.into_any().downcast::<T>(),
            Self::Owned(pixels) => Err(Box::new(pixels)),
        }
    }

    pub fn as_slice(&self) -> &[u32] {
        self
    }

    pub fn as_mut_slice(&mut self) -> &mut [u32] {
        self
    }
}

impl Deref for PixelStorage {
    type Target = [u32];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(pixels) => pixels,
            Self::Host(storage) => storage.pixels(),
        }
    }
}

impl DerefMut for PixelStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Owned(pixels) => pixels,
            Self::Host(storage) => storage.pixels_mut(),
        }
    }
}

pub struct RenderTarget {
    pub width: u32,
    pub height: u32,
    pub row_stride: usize,
    pub format: PixelFormat,
    /// Move-only output storage bound directly as the root framebuffer.
    pub pixels: PixelStorage,
    /// Extra output pixels to restore from this aggregate, in device coordinates.
    pub framebuffer_damage: gfx::geometry::Rect,
}
