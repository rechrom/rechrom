use skia::src::core::SkBlurEngine::{Pass, ThreeBoxApproxPass};
use std::ptr::{null, null_mut};

#[test]
fn three_box_blur_preserves_channels_across_segments_and_strides() {
    // Scalar SkBlurEngine.cpp:635-705 results. The even window uses a
    // different third ring and divisor. Stride 3 models a column pass.
    let pixels = [0u32, 0xff880700, 0x7f224411, 0, 0x80402010];
    for (width, expected) in [
        (
            3,
            [0x47220902, 0x632d1204, 0x682e1706, 0x55251707, 0x39191006],
        ),
        (
            4,
            [0x3e1d0b03, 0x4b220f04, 0x50241105, 0x49211105, 0x391a0f05],
        ),
    ] {
        let mut scratch = [[0u32; 4]; 12];
        let mut pass = ThreeBoxApproxPass::Make(width, &mut scratch);
        for step in [1usize, 3] {
            let mut src = vec![0xdeadbeef; (pixels.len() - 1) * step + 1];
            for (slot, pixel) in src.iter_mut().step_by(step).zip(pixels) {
                *slot = pixel;
            }
            let mut dst = vec![0xdeadbeef; src.len()];
            let stride = step as i32;
            let border = pass.border();
            let middle = pixels.len() as i32 - border;
            pass.startBlur();
            // Prime the rings, emit the part with input, then drain with
            // transparent black. Only the strided pixels may be touched.
            unsafe {
                pass.blurSegment(border, src.as_ptr(), stride, null_mut(), 0);
                pass.blurSegment(
                    middle,
                    src.as_ptr().add(border as usize * step),
                    stride,
                    dst.as_mut_ptr(),
                    stride,
                );
                pass.blurSegment(
                    border,
                    null(),
                    0,
                    dst.as_mut_ptr().add(middle as usize * step),
                    stride,
                );
            }
            for (i, &value) in dst.iter().enumerate() {
                assert_eq!(
                    value,
                    if i % step == 0 {
                        expected[i / step]
                    } else {
                        0xdeadbeef
                    }
                );
            }
        }
    }
}
