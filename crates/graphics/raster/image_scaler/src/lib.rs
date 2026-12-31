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

// A Chromium mip target rounds each axis up, while Skia's generated mip chain
// halves each axis.  Only request a mip when both axes land on the same exact
// power-of-two level.  Otherwise mip-nearest can select a smaller allocation
// (for example 247 -> 123) and then enlarge it to Chromium's 124px target.
fn IsExactMipScale(source_size: Size, target_size: Size) -> bool {
    if source_size.width() <= 0
        || source_size.height() <= 0
        || target_size.width() <= 0
        || target_size.height() <= 0
        || source_size.width() % target_size.width() != 0
        || source_size.height() % target_size.height() != 0
    {
        return false;
    }
    let width_scale = source_size.width() / target_size.width();
    let height_scale = source_size.height() / target_size.height();
    width_scale == height_scale && width_scale > 1 && (width_scale as u32).is_power_of_two()
}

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
        // Source PaintFlags::FilterQualityToSkSamplingOptions(kMedium). Chromium's
        // rounded-up cache dimensions can sit between generated mip levels; use
        // the bilinear component directly for that case instead of selecting a
        // smaller mip and scaling it back up.
        let sampling = if IsExactMipScale(source_rect.size(), target_size) {
            SkSamplingOptions::with_filter_mipmap(SkFilterMode::kLinear, SkMipmapMode::kNearest)
        } else {
            SkSamplingOptions::with_filter(SkFilterMode::kLinear)
        };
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
    fn exact_mip_scale_rejects_rounded_up_axes() {
        assert!(IsExactMipScale(Size::new(160, 56), Size::new(80, 28)));
        assert!(IsExactMipScale(Size::new(234, 60), Size::new(117, 30)));
        assert!(IsExactMipScale(Size::new(160, 64), Size::new(40, 16)));
        assert!(!IsExactMipScale(Size::new(247, 64), Size::new(124, 32)));
        assert!(!IsExactMipScale(Size::new(247, 64), Size::new(62, 16)));
    }
}
