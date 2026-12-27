use skia::src::core::SkBlitRow::SkBlitRow;

#[test]
fn color32_matches_premultiplied_skia_kernel_at_every_alpha() {
    // Cover unaligned starts, the four-pixel vector and every scalar tail.
    let source: Vec<_> = (0..260u32)
        .map(|n| n.wrapping_mul(0x9e37_79b9))
        .collect();
    for alpha in 0..=255u32 {
        let color = (alpha << 24) | (alpha << 16) | ((alpha / 2) << 8) | (alpha / 3);
        for count in [0, 1, 2, 3, 4, 5, 6, 7, 256, 258] {
            let mut row = source.clone();
            SkBlitRow::Color32(&mut row[1..], count, color);
            assert_eq!(row[0], source[0]);
            assert_eq!(row[count + 1..], source[count + 1..]);
            for i in 1..=count {
                let mut expected = color;
                for shift in [0, 8, 16, 24] {
                    let channel = (source[i] >> shift) & 255;
                    expected += ((channel * (256 - alpha)) >> 8) << shift;
                }
                assert_eq!(row[i], expected, "alpha={alpha}, count={count}, i={i}");
            }
        }
    }
}
