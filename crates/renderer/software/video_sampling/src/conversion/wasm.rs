use super::BilinearAxis;
use core::arch::wasm32::*;

// KeyHelpers.cpp:1954-2009. Check the actual precomputed taps, so even
// unusual dimensions that lose precision in the coordinate calculation
// use the scalar sampler. Clamp at both ends stays with that sampler.
pub(super) fn interior(luma: &[BilinearAxis], chroma: &[BilinearAxis]) -> usize {
    let len = luma.len().saturating_sub(4) & !3;
    if len == 0 {
        return 0;
    }
    for x in 2..2 + len {
        let y = luma[x];
        let uv = chroma[x];
        let upper = x.div_ceil(2);
        let fraction = if x % 2 == 0 { 0.75 } else { 0.25 };
        if y.lower != x
            || y.fraction != 0.0
            || uv.lower + 1 != upper
            || uv.upper != upper
            || uv.fraction != fraction
        {
            return 0;
        }
    }
    len
}

#[target_feature(enable = "simd128")]
unsafe fn normalized(v: v128) -> v128 {
    f32x4_div(f32x4_convert_i32x4(v), f32x4_splat(255.))
}

#[target_feature(enable = "simd128")]
unsafe fn chroma_row(bytes: &[u8; 8]) -> [v128; 2] {
    // Four adjacent pairs provide exactly the same two X taps per lane
    // as the scalar sampler, starting on the even luma column.
    // SAFETY: the fixed-size reference covers the unaligned 8-byte load.
    let pairs = u32x4_extend_low_u16x8(v128_load64_zero(bytes.as_ptr().cast()));
    let mix = |values| {
        let v = normalized(values);
        f32x4_add(
            f32x4_mul(
                i32x4_shuffle::<0, 1, 1, 2>(v, v),
                f32x4(0.25, 0.75, 0.25, 0.75),
            ),
            f32x4_mul(
                i32x4_shuffle::<1, 2, 2, 3>(v, v),
                f32x4(0.75, 0.25, 0.75, 0.25),
            ),
        )
    };
    [
        mix(v128_and(pairs, u32x4_splat(255))),
        mix(u32x4_shr(pairs, 8)),
    ]
}

// SkYUVMath.cpp:58-69,110-121. Four independent samples of the same
// matrix, followed by srgb_encoded_byte. Keep the f32 operation order
// including the division by 255, and round ties to even before packing.
#[target_feature(enable = "simd128")]
pub(super) unsafe fn convert(
    row: &mut [u8],
    luma: &[u8],
    top: &[u8],
    bottom: &[u8],
    fraction: f32,
    matrix: [[f32; 3]; 3],
    translate: [f32; 3],
) {
    let mix = |a, b| {
        f32x4_add(
            f32x4_mul(a, f32x4_splat(1. - fraction)),
            f32x4_mul(b, f32x4_splat(fraction)),
        )
    };
    for (block, dest) in row.chunks_exact_mut(16).enumerate() {
        let x = block * 4;
        let bytes: &[u8; 4] = luma[x..x + 4].try_into().unwrap();
        // SAFETY: bytes covers the unaligned 4-byte load.
        let y = normalized(u32x4_extend_low_u16x8(u16x8_extend_low_u8x16(
            v128_load32_zero(bytes.as_ptr().cast()),
        )));
        let a = chroma_row(top[x..x + 8].try_into().unwrap());
        let b = chroma_row(bottom[x..x + 8].try_into().unwrap());
        let u = mix(a[0], b[0]);
        let v = mix(a[1], b[1]);
        let channel = |c: usize| {
            let term = |value, n: usize| f32x4_mul(f32x4_splat(matrix[c][n]), value);
            let yu = f32x4_add(term(y, 0), term(u, 1));
            let rgb = f32x4_add(f32x4_add(yu, term(v, 2)), f32x4_splat(translate[c]));
            let bounded = f32x4_pmin(f32x4_pmax(rgb, f32x4_splat(0.)), f32x4_splat(1.));
            i32x4_trunc_sat_f32x4(f32x4_nearest(f32x4_mul(bounded, f32x4_splat(255.))))
        };
        let rg = v128_or(channel(0), u32x4_shl(channel(1), 8));
        let ba = v128_or(u32x4_shl(channel(2), 16), u32x4_splat(0xff000000));
        // SAFETY: each destination chunk holds exactly 16 bytes.
        v128_store(dest.as_mut_ptr().cast(), v128_or(rg, ba));
    }
}
