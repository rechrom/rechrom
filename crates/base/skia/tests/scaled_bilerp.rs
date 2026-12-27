use skia::src::core::{
    SkArenaAlloc::SkArenaAlloc,
    SkRasterPipeline::SkRasterPipeline,
    SkRasterPipelineOpContexts::{GatherCtx, MemoryCtx},
    SkRasterPipelineOpList::SkRasterPipelineOp as Op,
};
use std::ptr::{addr_of_mut, null_mut};

#[test]
fn scaled_image_matches_unfused_pipeline_including_clipped_tails() {
    let source: Vec<u32> = (0..37u32 * 21)
        .map(|i| i.wrapping_mul(0x9e3779b9))
        .collect();
    let mut gather = GatherCtx::new(source.as_ptr().cast(), 37, 33., 21., [0.; 16]);
    let mut store = MemoryCtx {
        pixels: null_mut(),
        stride: 67,
    };
    for swaps in [false, true] {
        for mut matrix in [
            [0.375f32, 0.57, -1.03, 0.125],
            [1.125, 2.25, 0.75, -3.5],
            [1., 1., -0.875, 0.003],
            [1., 1., -2., 1.],
            [2.91347, 0.9731, -11.19, -1.],
            [-0.707, -1.67, 31.62, 21.0],
        ] {
            let mut arena = SkArenaAlloc::new(1024);
            // Keep every stage context and the arena at a stable address. The
            // two executions differ only in how the same program is dispatched.
            unsafe {
                let mut p = SkRasterPipeline::new(&mut arena);
                p.append(Op::seed_shader, null_mut());
                if matrix[0] == 1. && matrix[1] == 1. {
                    p.append(Op::matrix_translate, matrix[2..].as_mut_ptr().cast());
                } else {
                    p.append(Op::matrix_scale_translate, matrix.as_mut_ptr().cast());
                }
                let nearest = matrix[0] == 1. && matrix[2].fract() == 0.;
                gather.roundDownAtInteger = nearest;
                p.append(
                    if nearest {
                        Op::gather_8888
                    } else {
                        Op::bilerp_clamp_8888
                    },
                    addr_of_mut!(gather).cast(),
                );
                if swaps {
                    p.append(Op::swap_rb, null_mut());
                }
                p.append(Op::clamp_01, null_mut());
                if swaps {
                    p.append(Op::swap_rb, null_mut());
                }
                p.append(Op::store_8888, addr_of_mut!(store).cast());
                let mut compiled = p.compile().unwrap();
                for w in [1, 2, 3, 7, 8, 17, 60, 61] {
                    let mut expected = vec![0x11223344u32; 67 * 32];
                    let mut actual = expected.clone();
                    store.pixels = expected.as_mut_ptr().cast();
                    p.run(3, 2, w, 17).unwrap();
                    store.pixels = actual.as_mut_ptr().cast();
                    compiled.run(3, 2, w, 17);
                    if let Some(i) = actual.iter().zip(&expected).position(|(a, b)| a != b) {
                        panic!(
                            "matrix {matrix:?}, w={w}, at {i}: {:08x} vs {:08x}",
                            actual[i], expected[i]
                        );
                    }
                }
            }
        }
    }
}
