// Copyright 2017 Google LLC. BSD-style license.
// WebAssembly implementation of Skia's lowp stage ABI. Each register holds
// eight u16 lanes. Missing table entries make Skia rebuild the entire program
// with the highp table, including its own start function and tail policy.
#![allow(improper_ctypes_definitions)]
use crate::src::core::SkOpts::StageFn;
use crate::src::core::SkRasterPipeline::SkRasterPipelineStage as Stage;
use crate::src::core::SkRasterPipelineOpContexts::{GatherCtx, MemoryCtx, MemoryCtxPatch};
use crate::src::core::SkRasterPipelineOpList::{
    kNumRasterPipelineLowpOps, SkRasterPipelineOp as Op,
};
use core::arch::wasm32::*;

type Channels = [v128; 4];
type Kernel =
    unsafe extern "C" fn(*mut Stage, usize, usize, v128, v128, v128, v128, v128, v128, v128, v128);

// Source: src/opts/SkRasterPipeline_opts.h:5533-5577
// SAFETY: The caller supplies a homogeneous compiled lowp program and all its
// memory patches. The patch helpers redirect partial spans to padded scratch.
#[target_feature(enable = "simd128")]
pub(crate) unsafe fn start_pipeline(
    x0: usize,
    y0: usize,
    right: usize,
    bottom: usize,
    program: *mut Stage,
    patches: &mut [MemoryCtxPatch],
    tail: *mut u8,
) {
    let start: Kernel = core::mem::transmute((*program).r#fn);
    let z = i16x8_splat(0);
    for y in y0..bottom {
        let mut x = x0;
        while x < right && right - x >= 8 {
            start(program, x, y, z, z, z, z, z, z, z, z);
            x += 8;
        }
        let n = right.saturating_sub(x);
        if n != 0 {
            if !tail.is_null() {
                *tail = n as u8;
            }
            super::patch_memory_contexts(patches, x, y, n);
            start(program, x, y, z, z, z, z, z, z, z, z);
            super::restore_memory_contexts(patches, x, y, n);
            if !tail.is_null() {
                *tail = 0xff;
            }
        }
    }
}

#[target_feature(enable = "simd128")]
unsafe extern "C" fn just_return(
    _: *mut Stage,
    _: usize,
    _: usize,
    _: v128,
    _: v128,
    _: v128,
    _: v128,
    _: v128,
    _: v128,
    _: v128,
    _: v128,
) {
}

pub(crate) const TERMINAL: StageFn =
    unsafe { core::mem::transmute::<Kernel, StageFn>(just_return) };

// Source: src/opts/SkRasterPipeline_opts.h:5594-5684
// Keep the vector arguments in the indirect call signature. No per-pixel
// interpreter or second program is needed for dispatch.
macro_rules! stages {
    ($($op:ident |$ctx:ident, $x:ident, $y:ident, $s:ident, $d:ident| $body:block)*) => {
        $(
            #[allow(unused_mut, unused_variables, unused_assignments)]
            #[target_feature(enable = "simd128")]
            unsafe extern "C" fn $op(
                p: *mut Stage, $x: usize, $y: usize,
                r: v128, g: v128, b: v128, a: v128,
                dr: v128, dg: v128, db: v128, da: v128,
            ) {
                let $ctx = (*p).ctx;
                let mut $s = [r, g, b, a];
                let mut $d = [dr, dg, db, da];
                $body
                let next = p.add(1);
                let f: Kernel = core::mem::transmute((*next).r#fn);
                become f(next, $x, $y, $s[0], $s[1], $s[2], $s[3], $d[0], $d[1], $d[2], $d[3]);
            }
        )*
        pub(crate) static OPS: [Option<StageFn>; kNumRasterPipelineLowpOps] = {
            let mut ops = [None; kNumRasterPipelineLowpOps];
            $(ops[Op::$op as usize] = Some(unsafe { core::mem::transmute::<Kernel, StageFn>($op) });)*
            ops
        };
    }
}

// Source: src/opts/SkRasterPipeline_opts.h:6299-6305,6452-6580
#[inline]
unsafe fn address<T>(ctx: *mut core::ffi::c_void, x: usize, y: usize) -> *mut T {
    let m = &*ctx.cast::<MemoryCtx>();
    m.pixels
        .cast::<T>()
        .wrapping_add(y.wrapping_mul(m.stride as usize).wrapping_add(x))
}

#[inline]
#[target_feature(enable = "simd128")]
unsafe fn load(ptr: *const v128) -> Channels {
    let lo = v128_load(ptr);
    let hi = v128_load(ptr.add(1));
    unpack(lo, hi)
}

#[inline]
#[target_feature(enable = "simd128")]
fn unpack(lo: v128, hi: v128) -> Channels {
    let rg = i8x16_shuffle::<0, 4, 8, 12, 16, 20, 24, 28, 1, 5, 9, 13, 17, 21, 25, 29>(lo, hi);
    let ba = i8x16_shuffle::<2, 6, 10, 14, 18, 22, 26, 30, 3, 7, 11, 15, 19, 23, 27, 31>(lo, hi);
    [
        u16x8_extend_low_u8x16(rg),
        u16x8_extend_high_u8x16(rg),
        u16x8_extend_low_u8x16(ba),
        u16x8_extend_high_u8x16(ba),
    ]
}

#[inline]
#[target_feature(enable = "simd128")]
unsafe fn store(ptr: *mut v128, [r, g, b, a]: Channels) {
    let rg = u8x16_narrow_i16x8(r, g);
    let ba = u8x16_narrow_i16x8(b, a);
    v128_store(
        ptr,
        i8x16_shuffle::<0, 8, 16, 24, 1, 9, 17, 25, 2, 10, 18, 26, 3, 11, 19, 27>(rg, ba),
    );
    v128_store(
        ptr.add(1),
        i8x16_shuffle::<4, 12, 20, 28, 5, 13, 21, 29, 6, 14, 22, 30, 7, 15, 23, 31>(rg, ba),
    );
}

// Source: src/opts/SkRasterPipeline_opts.h:5705-5734,6232-6236,7229-7238
#[inline]
#[target_feature(enable = "simd128")]
fn scale(v: v128, alpha: v128) -> v128 {
    let t = u16x8_add(u16x8_mul(v, alpha), u16x8_splat(128));
    u16x8_shr(u16x8_add(t, u16x8_shr(t, 8)), 8)
}

#[inline]
#[target_feature(enable = "simd128")]
fn over(s: Channels, d: Channels) -> Channels {
    let inv = u16x8_sub(u16x8_splat(255), s[3]);
    [
        u16x8_add(s[0], scale(d[0], inv)),
        u16x8_add(s[1], scale(d[1], inv)),
        u16x8_add(s[2], scale(d[2], inv)),
        u16x8_add(s[3], scale(d[3], inv)),
    ]
}

// Source: src/opts/SkRasterPipeline_opts.h:6306-6321,6581-6585
// Clamp before indexing. roundDownAtInteger is a one-ULP shift of the
// positive coordinate, not a change to the rounded integer index.
#[inline]
#[target_feature(enable = "simd128")]
fn indices(x: v128, y: v128, c: &GatherCtx) -> v128 {
    let shift = i32x4_splat(c.roundDownAtInteger as i32);
    let pos = f32x4_splat(f32::MIN_POSITIVE);
    let w = f32x4_splat(c.width.next_down());
    let h = f32x4_splat(c.height.next_down());
    let ix = u32x4_trunc_sat_f32x4(i32x4_sub(f32x4_min(f32x4_max(pos, x), w), shift));
    let iy = u32x4_trunc_sat_f32x4(i32x4_sub(f32x4_min(f32x4_max(pos, y), h), shift));
    i32x4_add(ix, i32x4_mul(iy, i32x4_splat(c.stride)))
}

#[inline]
#[target_feature(enable = "simd128")]
unsafe fn gather(c: &GatherCtx, ix: v128) -> v128 {
    let pixels = c.pixels.cast::<u32>();
    let first = u32x4_extract_lane::<0>(ix);
    // The common translated image spans four adjacent texels. At edges
    // and for non-unit scales, read exactly the four clamped addresses.
    let consecutive = u32x4_add(u32x4_splat(first), u32x4(0, 1, 2, 3));
    if i32x4_all_true(i32x4_eq(ix, consecutive)) {
        return v128_load(pixels.wrapping_add(first as usize).cast());
    }
    u32x4(
        pixels.wrapping_add(first as usize).read_unaligned(),
        pixels
            .wrapping_add(u32x4_extract_lane::<1>(ix) as usize)
            .read_unaligned(),
        pixels
            .wrapping_add(u32x4_extract_lane::<2>(ix) as usize)
            .read_unaligned(),
        pixels
            .wrapping_add(u32x4_extract_lane::<3>(ix) as usize)
            .read_unaligned(),
    )
}

stages! {
    // Source: src/opts/SkRasterPipeline_opts.h:6088-6124,6581-6585
    // Before sampling, the four registers contain two halves each of x and y.
    seed_shader |ctx, x, y, s, d| {
        let left = f32x4_splat(x as f32);
        let row = f32x4_splat(y as f32 + 0.5);
        s = [
            f32x4_add(left, f32x4(0.5, 1.5, 2.5, 3.5)),
            f32x4_add(left, f32x4(4.5, 5.5, 6.5, 7.5)),
            row,
            row,
        ];
    }
    matrix_translate |ctx, x, y, s, d| {
        let [tx, ty] = *ctx.cast::<[f32; 2]>();
        for i in 0..2 {
            s[i] = f32x4_add(s[i], f32x4_splat(tx));
            s[i + 2] = f32x4_add(s[i + 2], f32x4_splat(ty));
        }
    }
    matrix_scale_translate |ctx, x, y, s, d| {
        let [sx, sy, tx, ty] = *ctx.cast::<[f32; 4]>();
        for i in 0..2 {
            s[i] = f32x4_add(f32x4_mul(s[i], f32x4_splat(sx)), f32x4_splat(tx));
            s[i + 2] = f32x4_add(f32x4_mul(s[i + 2], f32x4_splat(sy)), f32x4_splat(ty));
        }
    }
    gather_8888 |ctx, x, y, s, d| {
        let c = &*ctx.cast::<GatherCtx>();
        let lo = gather(c, indices(s[0], s[2], c));
        let hi = gather(c, indices(s[1], s[3], c));
        s = unpack(lo, hi);
    }

    // Source: src/opts/SkRasterPipeline_opts.h:6162-6171,6219-6224
    clamp_01 |ctx, x, y, s, d| {
        for c in &mut s {
            *c = u16x8_min(*c, u16x8_splat(255));
        }
    }
    clamp_a_01 |ctx, x, y, s, d| {
        s[3] = u16x8_min(s[3], u16x8_splat(255));
    }
    swap_rb |ctx, x, y, s, d| {
        s.swap(0, 2);
    }
    swap_rb_dst |ctx, x, y, s, d| {
        d.swap(0, 2);
    }
    force_opaque |ctx, x, y, s, d| {
        s[3] = u16x8_splat(255);
    }
    force_opaque_dst |ctx, x, y, s, d| {
        d[3] = u16x8_splat(255);
    }
    move_src_dst |ctx, x, y, s, d| {
        d = s;
    }
    move_dst_src |ctx, x, y, s, d| {
        s = d;
    }
    swap_src_dst |ctx, x, y, s, d| {
        core::mem::swap(&mut s, &mut d);
    }
    // Source: src/opts/SkRasterPipeline_opts.h:6572-6580,7229-7238
    load_8888 |ctx, x, y, s, d| {
        s = load(address::<u32>(ctx, x, y).cast());
    }
    load_8888_dst |ctx, x, y, s, d| {
        d = load(address::<u32>(ctx, x, y).cast());
    }
    store_8888 |ctx, x, y, s, d| {
        store(address::<u32>(ctx, x, y).cast(), s);
    }
    srcover |ctx, x, y, s, d| {
        s = over(s, d);
    }
    srcover_rgba_8888 |ctx, x, y, s, d| {
        let ptr = address::<u32>(ctx, x, y).cast();
        d = load(ptr);
        s = over(s, d);
        store(ptr, s);
    }
}
