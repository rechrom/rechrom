//! Centered 4:2:0 plane sampling and conversion to the display color space.
use crate::transfer::{bt709_apple_to_srgb_byte, srgb_encoded_byte};
use gfx::{
    color_space::{ColorMatrixId, ColorPrimaryId, ColorRangeId, ColorTransferId},
    geometry::Size,
};
use raster::Nv12ReadView;
use std::io;

#[cfg(target_arch = "wasm32")]
mod wasm;

#[derive(Clone, Copy)]
struct BilinearAxis {
    lower: usize,
    upper: usize,
    fraction: f32,
}

#[inline]
fn bilinear_axis(coordinate: f32, length: usize) -> BilinearAxis {
    let floor = coordinate.floor();
    let lower = (floor as isize).clamp(0, length.saturating_sub(1) as isize) as usize;
    let upper = ((floor as isize) + 1).clamp(0, length.saturating_sub(1) as isize) as usize;
    BilinearAxis {
        lower,
        upper,
        fraction: coordinate - floor,
    }
}

#[inline]
fn bilinear_plane_sample_precomputed(
    bytes: &[u8],
    stride: usize,
    x: BilinearAxis,
    y: BilinearAxis,
    pixel_stride: usize,
    channel: usize,
) -> f32 {
    let top_offset = y.lower * stride + channel;
    let bottom_offset = y.upper * stride + channel;
    let value = |offset| bytes[offset] as f32 / 255.0;
    let top = value(top_offset + x.lower * pixel_stride) * (1.0 - x.fraction)
        + value(top_offset + x.upper * pixel_stride) * x.fraction;
    let bottom = value(bottom_offset + x.lower * pixel_stride) * (1.0 - x.fraction)
        + value(bottom_offset + x.upper * pixel_stride) * x.fraction;
    top * (1.0 - y.fraction) + bottom * y.fraction
}

#[inline]
fn yuv_row(matrix: [[f32; 3]; 3], translate: [f32; 3], yuv: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| {
        (matrix[row][0] * yuv[0]
            + matrix[row][1] * yuv[1]
            + matrix[row][2] * yuv[2]
            + translate[row])
            .clamp(0.0, 1.0)
    })
}

pub(crate) fn sample(video: Nv12ReadView<'_>, output: Size) -> io::Result<Vec<u8>> {
    let width = video.size.width();
    let height = video.size.height();
    // ui/gfx/color_space.cc GetTransferFunction: BT709 / SMPTE170M content
    // renders with the sRGB curve, so its encoded values pass to the sRGB
    // output unchanged; BT709_APPLE is the macOS gamma 1.961 curve.
    // Deviation: SMPTE170M primaries are not gamut-mapped to the BT709 /
    // sRGB output primaries (the difference is below one 8-bit step for
    // most colors).
    let transfer: fn(f32) -> u8 = match video.color_space.transfer {
        ColorTransferId::Bt709Apple if video.color_space.primaries == ColorPrimaryId::Bt709 => {
            bt709_apple_to_srgb_byte
        }
        ColorTransferId::Bt709
            if matches!(
                video.color_space.primaries,
                ColorPrimaryId::Bt709 | ColorPrimaryId::Smpte170M
            ) =>
        {
            srgb_encoded_byte
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "translated video renderer received an unsupported color space",
            ));
        }
    };
    if width <= 0 || height <= 0 || video.color_space.range != ColorRangeId::Limited {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "translated video renderer received an unsupported color space",
        ));
    }
    if output.IsEmpty() {
        return Err(io::Error::other("translated video output size is empty"));
    }
    let (width, height) = (width as usize, height as usize);
    let (output_width, output_height) = (output.width() as usize, output.height() as usize);
    let chroma_width = width.div_ceil(2);
    let chroma_height = height.div_ceil(2);
    let y_bytes = video
        .y_stride
        .checked_mul(height)
        .ok_or_else(|| io::Error::other("translated video luma byte count overflow"))?;
    let uv_bytes = video
        .uv_stride
        .checked_mul(chroma_height)
        .ok_or_else(|| io::Error::other("translated video chroma byte count overflow"))?;
    if video.y_stride < width
        || video.uv_stride < chroma_width * 2
        || video.y_plane.len() < y_bytes
        || video.uv_plane.len() < uv_bytes
    {
        return Err(io::Error::other(
            "translated video planes do not match their dimensions",
        ));
    }

    // Source: third_party/skia/src/core/SkYUVMath.cpp with
    // SK_YUV_COLOR_SPACE_HIGH_PRECISION. from_bits preserves Chromium's
    // hexadecimal f32 constants exactly.
    let (matrix, translate) = match video.color_space.matrix {
        ColorMatrixId::Bt709 => (
            [
                [
                    f32::from_bits(0x3f95_0a86),
                    f32::from_bits(0xb1a9_95ba),
                    f32::from_bits(0x3fe5_788b),
                ],
                [
                    f32::from_bits(0x3f95_0a85),
                    f32::from_bits(0xbe5a_5dd7),
                    f32::from_bits(0xbf08_6cbf),
                ],
                [
                    f32::from_bits(0x3f95_0a85),
                    f32::from_bits(0x4007_3197),
                    f32::from_bits(0xb2b2_aaa5),
                ],
            ],
            [
                f32::from_bits(0xbf79_12ef),
                f32::from_bits(0x3e9a_5bf0),
                f32::from_bits(0xbf91_1353),
            ],
        ),
        ColorMatrixId::Smpte170M => (
            [
                [
                    f32::from_bits(0x3f95_0a86),
                    f32::from_bits(0xb077_764c),
                    f32::from_bits(0x3fcc_4a9b),
                ],
                [
                    f32::from_bits(0x3f95_0a86),
                    f32::from_bits(0xbec8_9512),
                    f32::from_bits(0xbf50_1ea7),
                ],
                [
                    f32::from_bits(0x3f95_0a86),
                    f32::from_bits(0x4001_1a55),
                    f32::from_bits(0x3296_f05b),
                ],
            ],
            [
                f32::from_bits(0xbf5f_cbb8),
                f32::from_bits(0x3f08_1b63),
                f32::from_bits(0xbf8a_f5f4),
            ],
        ),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "translated video renderer received an unsupported YUV matrix",
            ));
        }
    };
    let pixels = output_width
        .checked_mul(output_height)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| io::Error::other("translated video output byte count overflow"))?;
    let mut rgba = vec![0_u8; pixels];
    let source_x: Vec<f32> = (0..output_width)
        .map(|x| (x as f32 + 0.5) * width as f32 / output_width as f32 - 0.5)
        .collect();
    let luma_x: Vec<BilinearAxis> = source_x.iter().map(|x| bilinear_axis(*x, width)).collect();
    // KeyHelpers.cpp configures centered siting and the Graphite shader keeps
    // UV coordinates in Y texel space. At a Y texel center that becomes
    // x/2-.25, y/2-.25 in UV texel space. Clamp mirrors the texture sampler.
    let chroma_x: Vec<BilinearAxis> = source_x
        .iter()
        .map(|x| bilinear_axis(*x * 0.5 - 0.25, chroma_width))
        .collect();
    // Only vectorize exact 1:1 texel centers with the sRGB transfer.
    // Use the computed taps to check that no rounding shifted the centers.
    #[cfg(target_arch = "wasm32")]
    let interior = if (width, height) == (output_width, output_height)
        && video.color_space.transfer == ColorTransferId::Bt709
    {
        wasm::interior(&luma_x, &chroma_x)
    } else {
        0
    };
    let fill_rows = |start_y: usize, rows: &mut [u8]| {
        for (local_y, row) in rows.chunks_exact_mut(output_width * 4).enumerate() {
            let y = start_y + local_y;
            let source_y = (y as f32 + 0.5) * height as f32 / output_height as f32 - 0.5;
            let luma_y = bilinear_axis(source_y, height);
            let chroma_y = bilinear_axis(source_y * 0.5 - 0.25, chroma_height);
            #[cfg(target_arch = "wasm32")]
            let remaining = if interior > 0 && luma_y.fraction == 0.0 {
                let y_start = luma_y.lower * video.y_stride + 2;
                let uv_row = |index: usize| {
                    let start = index * video.uv_stride;
                    &video.uv_plane[start..start + interior + 4]
                };
                // SAFETY: Rechrom Web requires SIMD128. The original
                // sampler handles clamped edges and the partial block.
                unsafe {
                    wasm::convert(
                        &mut row[8..(2 + interior) * 4],
                        &video.y_plane[y_start..y_start + interior],
                        uv_row(chroma_y.lower),
                        uv_row(chroma_y.upper),
                        chroma_y.fraction,
                        matrix,
                        translate,
                    );
                }
                (0..2).chain(2 + interior..output_width)
            } else {
                (0..0).chain(0..output_width)
            };
            #[cfg(not(target_arch = "wasm32"))]
            let remaining = 0..output_width;
            for x in remaining {
                let yuv = [
                    bilinear_plane_sample_precomputed(
                        video.y_plane,
                        video.y_stride,
                        luma_x[x],
                        luma_y,
                        1,
                        0,
                    ),
                    bilinear_plane_sample_precomputed(
                        video.uv_plane,
                        video.uv_stride,
                        chroma_x[x],
                        chroma_y,
                        2,
                        0,
                    ),
                    bilinear_plane_sample_precomputed(
                        video.uv_plane,
                        video.uv_stride,
                        chroma_x[x],
                        chroma_y,
                        2,
                        1,
                    ),
                ];
                let encoded = yuv_row(matrix, translate, yuv);
                let offset = x * 4;
                row[offset] = transfer(encoded[0]);
                row[offset + 1] = transfer(encoded[1]);
                row[offset + 2] = transfer(encoded[2]);
                row[offset + 3] = 255;
            }
        }
    };
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8)
        .min(output_height.max(1));
    if workers > 1 && output_width.saturating_mul(output_height) >= 256 * 1024 {
        let rows_per_worker = output_height.div_ceil(workers);
        let bytes_per_worker = rows_per_worker * output_width * 4;
        std::thread::scope(|scope| {
            for (worker, rows) in rgba.chunks_mut(bytes_per_worker).enumerate() {
                scope.spawn(move || fill_rows(worker * rows_per_worker, rows));
            }
        });
    } else {
        fill_rows(0, &mut rgba);
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::color_space::RasterColorSpace;

    fn bt709_apple() -> RasterColorSpace {
        RasterColorSpace {
            primaries: ColorPrimaryId::Bt709,
            transfer: ColorTransferId::Bt709Apple,
            matrix: ColorMatrixId::Bt709,
            range: ColorRangeId::Limited,
            ..Default::default()
        }
    }

    #[test]
    fn bt709_apple_conversion_uses_normal_gpu_fp32_stages() {
        let size = Size::new(1, 1);
        let rgba = sample(
            Nv12ReadView {
                size,
                color_space: bt709_apple(),
                y_stride: 1,
                uv_stride: 2,
                y_plane: &[16],
                uv_plane: &[16, 114],
            },
            size,
        )
        .unwrap();

        assert_eq!(rgba, [0, 34, 0, 255]);
    }

    #[test]
    fn centered_bilinear_chroma_matches_normal_gpu_pixel_fixture() {
        // Padding bytes make the fixture also verify that plane strides, not
        // logical widths, locate the following row.
        let y = [
            16, 64, 128, 235, 0xee, 0xee, 32, 80, 144, 220, 0xee, 0xee, 48, 96, 160, 200, 0xee,
            0xee, 64, 112, 176, 180, 0xee, 0xee,
        ];
        let uv = [16, 240, 128, 128, 0xdd, 0xdd, 240, 16, 90, 200, 0xdd, 0xdd];
        let size = Size::new(4, 4);
        let rgba = sample(
            Nv12ReadView {
                size,
                color_space: bt709_apple(),
                y_stride: 6,
                uv_stride: 6,
                y_plane: &y,
                uv_plane: &uv,
            },
            size,
        )
        .unwrap();

        assert_eq!(
            rgba,
            [
                207, 0, 0, 255, 212, 32, 0, 255, 189, 133, 81, 255, 255, 255, 255, 255, 130, 0, 0,
                255, 168, 68, 0, 255, 205, 150, 116, 255, 255, 233, 222, 255, 0, 63, 166, 255, 48,
                112, 176, 255, 220, 165, 162, 255, 255, 199, 164, 255, 0, 103, 255, 255, 0, 142,
                255, 255, 236, 181, 193, 255, 255, 170, 122, 255,
            ]
        );
    }
}
