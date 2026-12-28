// Source: src/opts/SkRasterPipeline_opts.h:2300-2348,3680-3685,3828-3852.
// For a linear gradient the shader consumes just the transformed x coordinate.
// In the orthogonal direction only the 8x8 dither pattern can vary. Run the
// original compiled stages for one period, including their exact rounding.
use super::{MemoryCtx, Op, SkRasterPipeline};

#[derive(Clone, Copy)]
pub(super) struct Program {
    dst: *const MemoryCtx,
    affine: Option<*const [f32; 6]>,
    period: usize,
}

impl Program {
    pub(super) unsafe fn recognize(p: &SkRasterPipeline) -> Option<Self> {
        let mut stage = p.fStages;
        let mut take = |op| {
            let current = stage.as_ref()?;
            if current.stage != op {
                return None;
            }
            stage = current.prev;
            Some(current.ctx)
        };
        // No destination reads, secondary inputs, masks or coverage stages.
        let dst = take(Op::store_8888)?.cast();
        take(Op::swap_rb);
        take(Op::clamp_01);
        let period = if take(Op::dither).is_some() { 8 } else { 1 };
        take(Op::clamp_01);
        take(Op::evenly_spaced_2_stop_gradient)
            .or_else(|| take(Op::evenly_spaced_gradient))
            .or_else(|| take(Op::gradient))?;
        take(Op::clamp_x_1);
        let affine = if let Some(m) = take(Op::matrix_2x3) {
            Some(m.cast_const().cast())
        } else {
            take(Op::matrix_scale_translate).or_else(|| take(Op::matrix_translate));
            None
        };
        take(Op::seed_shader)?;
        if !stage.is_null() {
            return None;
        }
        Some(Self {
            dst,
            affine,
            period,
        })
    }

    // Reads live contexts on every run. The blitter may retarget the program.
    pub(super) unsafe fn run(
        self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        render: impl FnOnce(usize, usize),
    ) -> bool {
        let vertical = match self.affine {
            Some(m) if (*m)[0] == 0. => true,
            Some(m) if (*m)[1] != 0. => return false,
            _ => false,
        };
        let dst = &*self.dst;
        let n = self.period;
        if dst.stride <= 0
            || w > dst.stride as usize
            || w == 0
            || h == 0
            || (if vertical { w } else { h }) <= n
        {
            return false;
        }
        let stride = dst.stride as usize;
        let first = dst.pixels.cast::<[u8; 4]>().add(y * stride + x);
        if vertical {
            render(n, h);
            for row in 0..h {
                let start = first.add(row * stride);
                let mut done = n;
                while done < w {
                    let count = done.min(w - done);
                    core::ptr::copy_nonoverlapping(start, start.add(done), count);
                    done += count;
                }
            }
        } else {
            render(w, n);
            for row in n..h {
                let src = first.add((row % n) * stride);
                core::ptr::copy_nonoverlapping(src, first.add(row * stride), w);
            }
        }
        true
    }
}
