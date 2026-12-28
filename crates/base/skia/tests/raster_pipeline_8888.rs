// These run through SkOpts. On Web, also check that the tested programs
// actually have SIMD kernels and the unsupported ones retain highp fallback.
use skia::src::core::{
    SkArenaAlloc::SkArenaAlloc,
    SkRasterPipeline::SkRasterPipeline,
    SkRasterPipelineOpContexts::{GatherCtx, MemoryCtx},
    SkRasterPipelineOpList::SkRasterPipelineOp as Op,
};
use std::ptr::{addr_of_mut, null_mut};

#[cfg(target_arch = "wasm32")]
#[test]
fn web_stage_selection() {
    use skia::src::core::SkOpts;
    assert_eq!(*SkOpts::raster_pipeline_lowp_stride, 8);
    for op in [
        Op::seed_shader,
        Op::matrix_translate,
        Op::gather_8888,
        Op::load_8888,
        Op::clamp_01,
        Op::srcover_rgba_8888,
        Op::store_8888,
    ] {
        assert!(SkOpts::ops_lowp[op as usize].is_some(), "{op:?}");
    }
    assert!(SkOpts::ops_lowp[Op::bilerp_clamp_8888 as usize].is_none());
    assert!(SkOpts::ops_highp[Op::bilerp_clamp_8888 as usize].is_some());
}

fn over(src: u32, dst: u32) -> u32 {
    // src/opts/SkRasterPipeline_opts.h:5705-5728,7229-7238. The fused
    // x86 lowp stage uses the approximate divide. NEON and Web round.
    let approximate = !cfg!(any(target_arch = "wasm32", target_arch = "aarch64"))
        && skia::src::core::SkOpts::ops_lowp[Op::srcover_rgba_8888 as usize].is_some();
    let inv = 255 - (src >> 24);
    let mut result = 0;
    for shift in [0, 8, 16, 24] {
        let a = (src >> shift) & 255;
        let b = (dst >> shift) & 255;
        let scaled = if approximate {
            (b * inv + 255) >> 8
        } else {
            (b * inv + 127) / 255
        };
        result |= (a + scaled) << shift;
    }
    result
}

#[test]
fn source_over_respects_padded_rows_and_every_tail() {
    const STRIDE: usize = 43;
    let mut src = Vec::new();
    for i in 0..STRIDE * 11 {
        let a = (i * 37 % 256) as u32;
        src.push(u32::from_le_bytes([
            (a / 3) as u8,
            a as u8,
            (a / 2) as u8,
            a as u8,
        ]));
    }
    let mut input = MemoryCtx {
        pixels: src.as_mut_ptr().cast(),
        stride: STRIDE as i32,
    };
    let mut output = MemoryCtx {
        pixels: null_mut(),
        stride: STRIDE as i32,
    };
    let mut arena = SkArenaAlloc::new(1024);
    // Contexts and source stay live. Rebind the destination each time, just
    // as the raster pipeline blitter does between draws.
    unsafe {
        let mut p = SkRasterPipeline::new(&mut arena);
        p.append(Op::load_8888, addr_of_mut!(input).cast());
        p.append(Op::clamp_01, null_mut());
        p.append(Op::srcover_rgba_8888, addr_of_mut!(output).cast());
        let mut program = p.compile().unwrap();
        for width in 1..=39 {
            let mut dst = vec![0xff985721u32; STRIDE * 11];
            let mut expected = dst.clone();
            for y in 1..10 {
                for x in 3..3 + width {
                    let i = y * STRIDE + x;
                    expected[i] = over(src[i], expected[i]);
                }
            }
            output.pixels = dst.as_mut_ptr().cast();
            program.run(3, 1, width, 9);
            assert_eq!(dst, expected, "width {width}");
            assert_eq!(input.pixels, src.as_mut_ptr().cast());
            assert_eq!(output.pixels, dst.as_mut_ptr().cast());
        }
    }
}

#[test]
fn nearest_translation_clamps_each_lane_at_image_edges() {
    let source: Vec<u32> = (0..17 * 5).map(|i| 0xff123400 + i).collect();
    let mut gather = GatherCtx::new(source.as_ptr().cast(), 17, 13., 5., [0.; 16]);
    let mut dest = [0u32; 31 * 9];
    let mut store = MemoryCtx {
        pixels: dest.as_mut_ptr().cast(),
        stride: 31,
    };
    let mut delta = [-4.5f32, -1.5];
    let mut arena = SkArenaAlloc::new(1024);
    unsafe {
        let mut p = SkRasterPipeline::new(&mut arena);
        p.append(Op::seed_shader, null_mut());
        p.append(Op::matrix_translate, delta.as_mut_ptr().cast());
        p.append(Op::gather_8888, addr_of_mut!(gather).cast());
        p.append(Op::store_8888, addr_of_mut!(store).cast());
        let mut program = p.compile().unwrap();
        for down in [false, true] {
            gather.roundDownAtInteger = down;
            program.run(2, 0, 29, 9);
            for y in 0usize..9 {
                for x in 0usize..31 {
                    let u = x
                        .saturating_sub(4 + gather.roundDownAtInteger as usize)
                        .min(12);
                    let v = y
                        .saturating_sub(1 + gather.roundDownAtInteger as usize)
                        .min(4);
                    let expected = if x < 2 { 0 } else { source[17 * v + u] };
                    assert_eq!(dest[31 * y + x], expected, "{x},{y} down={down}");
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[test]
fn web_row_dispatch_matches_scalar_for_overlap_and_short_rows() {
    use skia::src::core::{SkColorPriv::SkPMSrcOver, SkOpts};
    let source: Vec<u32> = (0..123u32)
        .map(|i| match i / 16 % 3 {
            0 => 0,
            1 => 0xff123456,
            _ => 0x80000000 | i * 0x010101,
        })
        .collect();
    for start in [0, 12, 16, 17, 27, 31, 32, 33, 35, 36, 47, 48, 55] {
        for width in 0..=65 {
            let mut actual = source.clone();
            let mut expected = source.clone();
            for x in 0..width {
                expected[start + x] = SkPMSrcOver(expected[32 + x], expected[start + x]);
            }
            let p = actual.as_mut_ptr();
            unsafe {
                SkOpts::blit_row_s32a_opaque(p.add(start), p.add(32), width as i32, 255);
            }
            assert_eq!(actual, expected, "start {start}, width {width}");
        }
    }
}
