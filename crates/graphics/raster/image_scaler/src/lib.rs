//! Skia sampling for images selected by the software decode cache.
#![allow(non_snake_case)]

use gfx::geometry::{Rect, Size};
use raster_contracts::{pixel_len, IImageScaler};
use skia::{
    include::core::{
        SkAlphaType::SkAlphaType,
        SkSamplingOptions::{SkFilterMode, SkMipmapMode, SkSamplingOptions},
    },
    src::core::{SkImageInfo::SkImageInfo, SkPixmap::SkPixmap, SkRect::SkIRect},
};
use std::io;

pub struct ImageScalerEngine;

// Source: cc/tiles/software_image_decode_cache_utils.cc:189-263.
impl IImageScaler for ImageScalerEngine {
    fn ScaleImage(
        &self,
        source: &[u8],
        source_size: Size,
        source_rect: Rect,
        target: &mut [u8],
        target_size: Size,
    ) -> io::Result<()> {
        if source.len() != pixel_len(source_size)? || target.len() != pixel_len(target_size)? {
            return Err(io::Error::other(
                "software image allocation does not match its dimensions",
            ));
        }
        let source_row_bytes = source_size.width() as usize * 4;
        let source_info = SkImageInfo::Make(
            source_size.width(),
            source_size.height(),
            skia::include::core::SkColorType::kN32_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
        );
        let source_pixmap = SkPixmap::new(&source_info, source.as_ptr(), source_row_bytes);
        let mut source_subset = SkPixmap::default();
        if !source_pixmap.extractSubset(
            &mut source_subset,
            &SkIRect::make_xywh(
                source_rect.x(),
                source_rect.y(),
                source_rect.width(),
                source_rect.height(),
            ),
        ) || source_subset.width() != source_rect.width()
            || source_subset.height() != source_rect.height()
        {
            return Err(io::Error::other(
                "software image source subset is out of bounds",
            ));
        }

        let target_row_bytes = target_size.width() as usize * 4;
        let target_info = SkImageInfo::Make(
            target_size.width(),
            target_size.height(),
            skia::include::core::SkColorType::kN32_SkColorType,
            SkAlphaType::kPremul_SkAlphaType,
        );
        let target_pixmap = SkPixmap::new(&target_info, target.as_mut_ptr(), target_row_bytes);
        // cc/tiles/software_image_decode_cache_utils.cc:251-262 and
        // cc/paint/paint_flags.cc:172-176,193-197. Always pass kMedium.
        // SkMipmapAccessor selects the level from the actual inverse scale,
        // including when the cache rounded the target dimensions up.
        let sampling =
            SkSamplingOptions::with_filter_mipmap(SkFilterMode::kLinear, SkMipmapMode::kNearest);
        // The lengths match the N32 layouts and the mutable destination is
        // exclusive for the lifetime of both pixmaps and the synchronous draw.
        if !unsafe { source_subset.scalePixels(&target_pixmap, &sampling) }
            .map_err(|error| io::Error::other(format!("software image scaling failed: {error}")))?
        {
            return Err(io::Error::other("software image scaling was rejected"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_uses_only_the_requested_subset_and_validates_layout() {
        let scaler = ImageScalerEngine;
        let src = [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255];
        let mut dst = [0; 4];
        let size = Size::new(3, 1);
        let target = Size::new(1, 1);
        let rect = Rect::FromXYWH(1, 0, 1, 1);
        scaler
            .ScaleImage(&src, size, rect, &mut dst, target)
            .unwrap();
        assert_eq!(dst, [4, 5, 6, 255]);
        assert!(scaler
            .ScaleImage(&src[..8], size, rect, &mut dst, target)
            .is_err());
        assert!(scaler
            .ScaleImage(&src, size, rect, &mut dst[..3], target)
            .is_err());
        assert!(scaler
            .ScaleImage(&src, size, Rect::FromXYWH(2, 0, 2, 1), &mut dst, target)
            .is_err());
    }

    #[test]
    fn scale_fixture_uses_premultiplied_medium_quality_pixels() {
        let mut source = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                source.extend_from_slice(match (x < 2, y < 2) {
                    (true, true) => &[255, 0, 0, 255],
                    (false, true) => &[0, 255, 0, 255],
                    (true, false) => &[0, 0, 255, 255],
                    (false, false) => &[0, 0, 0, 0],
                });
            }
        }
        let mut image = [0; 16];
        let scaler = ImageScalerEngine;
        scaler
            .ScaleImage(
                &source,
                Size::new(4, 4),
                Rect::FromXYWH(0, 0, 4, 4),
                &mut image,
                Size::new(2, 2),
            )
            .unwrap();
        assert_eq!(
            image.as_slice(),
            &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn rounded_cache_size_still_uses_the_intermediate_mip() {
        // An opaque black 16x9 image with a white top row, drawn at 4x3
        // in Chromium. The 8x4 mip retains the line. Sampling level zero
        // directly misses it, and going to 4x2 attenuates it too much.
        let mut source = [[0u8, 0, 0, 255]; 16 * 9];
        source[..16].fill([255; 4]);
        let mut target = [[0u8; 4]; 4 * 3];
        ImageScalerEngine
            .ScaleImage(
                source.as_flattened(),
                Size::new(16, 9),
                Rect::FromXYWH(0, 0, 16, 9),
                target.as_flattened_mut(),
                Size::new(4, 3),
            )
            .unwrap();
        assert_eq!(target[..4], [[53, 53, 53, 255]; 4]);
        assert_eq!(target[4..], [[0, 0, 0, 255]; 8]);
    }
}
