// Copyright 2016 Google Inc. BSD-style license.
// Fused execution of Skia's lowp scale/translate + bilerp_clamp_8888 + store.
// Keep the compiled contexts live: a blitter can change its destination between runs.
use super::{GatherCtx, MemoryCtx, Op, SkRasterPipeline};
use crate::src::core::SkOpts;
use core::arch::aarch64::*;

enum Sampling {
    ScaleTranslate(*const [f32; 4]),
    Translate(*const [f32; 2]),
    NearestTranslate(*const [f32; 2]),
}

pub(super) struct Program {
    sampling: Sampling,
    src: *const GatherCtx,
    dst: *const MemoryCtx,
}

impl Program {
    // Only fuse a complete lowp program. Clamp is redundant for normalized bytes,
    // and identical source and destination channel swaps cancel.
    pub(super) unsafe fn match_lowp(
        p: &SkRasterPipeline,
        start: SkOpts::StartPipelineFn,
    ) -> Option<Self> {
        if !matches!(p.fNumStages, 5 | 7)
            || !core::ptr::fn_addr_eq(start, (*SkOpts::start_pipeline_lowp)?)
        {
            return None;
        }
        let mut stage = p.fStages;
        let mut take = |op| {
            let current = stage.as_ref()?;
            if current.stage != op {
                return None;
            }
            stage = current.prev;
            Some(current.ctx)
        };
        let dst = take(Op::store_8888)?.cast();
        if p.fNumStages == 7 {
            take(Op::swap_rb)?;
        }
        take(Op::clamp_01)?;
        if p.fNumStages == 7 {
            take(Op::swap_rb)?;
        }
        // At the ideal raster scale, the image and device scales cancel.
        // SkImageShader::tweak_sampling changes integral translations to nearest.
        let (src, sampling) = if let Some(src) = take(Op::bilerp_clamp_8888) {
            let sampling = if let Some(m) = take(Op::matrix_scale_translate) {
                Sampling::ScaleTranslate(m.cast())
            } else {
                Sampling::Translate(take(Op::matrix_translate)?.cast())
            };
            (src.cast(), sampling)
        } else {
            let src = take(Op::gather_8888)?.cast();
            (
                src,
                Sampling::NearestTranslate(take(Op::matrix_translate)?.cast()),
            )
        };
        take(Op::seed_shader)?;
        Some(Self { sampling, src, dst })
    }

    // Same source and destination span requirements as CompiledPipeline::run.
    pub(super) unsafe fn run(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        let src = &*self.src;
        let dst = &*self.dst;
        if w < 2 || h < 2 || src.stride <= 0 || dst.stride <= 0 {
            return false;
        }
        let [sx, sy, tx, ty] = match self.sampling {
            Sampling::ScaleTranslate(m) => *m,
            Sampling::Translate(m) => [1., 1., (*m)[0], (*m)[1]],
            Sampling::NearestTranslate(m) => {
                // A gather at exact pixel centers inside the source needs
                // neither edge clamp nor rounding at integer coordinates.
                let Some(left) = translated_start(x, w, (*m)[0], src.width) else {
                    return false;
                };
                let Some(top) = translated_start(y, h, (*m)[1], src.height) else {
                    return false;
                };
                for j in 0..h {
                    let from = (top + j) * src.stride as usize + left;
                    let to = (y + j) * dst.stride as usize + x;
                    core::ptr::copy(
                        src.pixels.cast::<[u8; 4]>().add(from),
                        dst.pixels.cast::<[u8; 4]>().add(to),
                        w,
                    );
                }
                return true;
            }
        };
        if src.roundDownAtInteger {
            return false;
        }
        let columns: Vec<_> = (x..x + w)
            .map(|i| sample(i, sx, tx, src.width as i32 - 1))
            .collect();
        for j in y..y + h {
            let row = sample(j, sy, ty, src.height as i32 - 1);
            let top = src.pixels.cast::<u32>().add(row.lo * src.stride as usize);
            let bottom = src.pixels.cast::<u32>().add(row.hi * src.stride as usize);
            let wy = vdupq_n_s16(row.weight);
            let out = dst.pixels.cast::<u32>().add(j * dst.stride as usize + x);
            for (i, pair) in columns.chunks_exact(2).enumerate() {
                let pixels = bilerp(top, bottom, pair[0], pair[1], wy);
                vst1_u8(out.add(2 * i).cast(), pixels);
            }
            if w % 2 != 0 {
                let last = columns[w - 1];
                let pixels = bilerp(top, bottom, last, last, wy);
                out.add(w - 1)
                    .write_unaligned(vget_lane_u32::<0>(vreinterpret_u32_u8(pixels)));
            }
        }
        true
    }
}

fn translated_start(origin: usize, length: usize, offset: f32, limit: f32) -> Option<usize> {
    // Half-integer pixel centers are exactly representable below 2^23.
    let start = origin as f32 + offset;
    (offset.fract() == 0.
        && origin + length <= 1 << 23
        && start >= 0.
        && start + length as f32 <= limit.min((1 << 23) as f32))
    .then_some(start as usize)
}

#[derive(Clone, Copy)]
struct Sample {
    lo: usize,
    hi: usize,
    weight: i16,
}

// SkRasterPipeline_opts.h:6118-6124,7076-7125. Match the translated lowp
// matrix stage's separate multiply and add before rounding to 16.16.
fn sample(i: usize, scale: f32, offset: f32, max: i32) -> Sample {
    let c = (i as f32 + 0.5) * scale + offset;
    let q = ((65536.0 * c + 0.5).floor() as i32).saturating_sub(32768);
    let base = q >> 16;
    Sample {
        lo: base.clamp(0, max) as usize,
        hi: (base + 1).clamp(0, max) as usize,
        weight: (q ^ 0x8000) as i16,
    }
}

// SkRasterPipeline_opts.h:7126-7198. Pack two pixels across the eight lanes,
// preserving both Q15 rounding steps and the unsigned intermediate sums.
#[inline(always)]
unsafe fn bilerp(
    top: *const u32,
    bottom: *const u32,
    a: Sample,
    b: Sample,
    wy: int16x8_t,
) -> uint8x8_t {
    let wx = vcombine_s16(vdup_n_s16(a.weight), vdup_n_s16(b.weight));
    let horizontal = |row: *const u32| {
        let load = |i, j| {
            let lo = row.add(i).read_unaligned() as u64;
            let hi = row.add(j).read_unaligned() as u64;
            vreinterpretq_s16_u16(vmovl_u8(vcreate_u8(lo | (hi << 32))))
        };
        let l = load(a.lo, b.lo);
        let r = load(a.hi, b.hi);
        let width = vshlq_n_s16::<7>(vsubq_s16(r, l));
        let mid = vshlq_n_s16::<7>(vaddq_s16(r, l));
        let sum = vaddq_s16(mid, vqrdmulhq_s16(wx, width));
        vreinterpretq_s16_u16(vrshrq_n_u16::<1>(vreinterpretq_u16_s16(sum)))
    };
    let t = horizontal(top);
    let b = horizontal(bottom);
    let sum = vaddq_s16(vaddq_s16(b, t), vqrdmulhq_s16(wy, vsubq_s16(b, t)));
    vrshrn_n_u16::<8>(vreinterpretq_u16_s16(sum))
}
