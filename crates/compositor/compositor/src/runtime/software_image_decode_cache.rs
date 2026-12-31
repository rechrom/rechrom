//! CPU software ImageDecodeCache. The tile and predecode lists pin the
//! requested frame/scale, not its unscaled candidate. The last unref retires
//! the entry immediately. A raster lease can outlive that entry.
use super::{paint::*, resources::RasterColorSpace};
use crate::frame::image_decode::{
    IImageDecodeCache, IImageDecodeCacheEngine, IImageScaler, ImageDecodeCache, ImageDecodeCacheInit,
    ImageDecodeResult, ImageTaskResult,
};
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use crate::cc::raster::tile_task::TileTaskRef;
use crate::cc::tiles::tile_manager::RasterCompletion;
use compositor_resource::resource_types::SharedImageFormat;
use compositor_tile::tile_manager_services::ImageTracingInfo;
use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

/// Chromium software decode policy with one working set per frame sink.
pub struct ImageDecodeCacheEngine;
impl IImageDecodeCacheEngine for ImageDecodeCacheEngine {
    fn CreateCache(&self, init: ImageDecodeCacheInit<'_>) -> ImageDecodeCache {
        assert!(!init.caps.use_gpu_rasterization, "software cache requires CPU raster");
        assert!(init.caps.tile_format.is_single_plane());
        Arc::new(SoftwareImages {
            budget: init.budget_bytes,
            scaler: init.scaler,
            failure: init.failure,
            values: init.values,
            next_request: AtomicU64::new(1),
            decodes: Mutex::new(ActiveDecodes::default()),
        })
    }
}

struct SoftwareImages {
    scaler: Arc<dyn IImageScaler>,
    budget: usize,
    failure: Arc<EngineRasterFailure>,
    values: Arc<dyn CpuPaintValueServices>,
    next_request: AtomicU64,
    decodes: Mutex<ActiveDecodes>,
}
impl SoftwareImages {
    // Source: cc/tiles/software_image_decode_cache.cc:538-560.
    fn UseCacheForDrawImage(&self, image: &CpuDrawImage) -> bool {
        if image.image.0.GetPaintRecord().is_some() {
            return false;
        }
        if image.image.0.IsLazyGenerated() {
            return true;
        }
        let target = image.target.as_ref().map(|t| &t.color_space);
        target.is_some_and(|c| c.IsValid() && *c != RasterColorSpace::CreateSRGB())
    }
    fn RequiresUnavailableColorConversion(&self, image: &CpuDrawImage) -> bool {
        let target = image.target.as_ref().map(|target| &target.color_space);
        target.is_some_and(|color| color.IsValid() && *color != RasterColorSpace::CreateSRGB())
    }
    fn Reject(&self, message: &'static str) {
        self.failure
            .OnRasterFailure(io::Error::new(io::ErrorKind::Unsupported, message));
    }
}
struct SoftwareImageLease {
    size: Size,
    pixels: Arc<image_resource::PixelBuffer>,
    scale_adjustment: SizeF,
    src_rect_offset: Vector2dF,
    quality: CpuFilterQuality,
}
impl CpuDecodedImageLease for SoftwareImageLease {
    fn size(&self) -> Size {
        self.size
    }
    fn format(&self) -> &SharedImageFormat {
        if skia::include::core::SkColorType::kN32_SkColorType
            == skia::include::core::SkColorType::SkColorType::kBGRA_8888_SkColorType
        {
            &compositor_resource::resource_types::SinglePlaneFormat::BGRA_8888
        } else {
            &compositor_resource::resource_types::SinglePlaneFormat::RGBA_8888
        }
    }
    fn row_bytes(&self) -> usize {
        self.size.width() as usize * 4
    }
    fn pixels(&self) -> &[u8] {
        self.pixels.as_slice()
    }
    fn scale_adjustment(&self) -> SizeF {
        self.scale_adjustment
    }
    fn src_rect_offset(&self) -> Vector2dF {
        self.src_rect_offset
    }
    fn filter_quality(&self) -> CpuFilterQuality {
        self.quality
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SoftwareRasterPlan {
    Original,
    SubrectAndScale {
        source_rect: layerize_commit::geometry::Rect,
        target_size: Size,
        scale_adjustment: SizeF,
        src_rect_offset: Vector2dF,
    },
}

// Source: cc/tiles/software_image_decode_cache_utils.cc:318-360.
fn RasterPlan(image: &CpuDrawImage) -> SoftwareRasterPlan {
    RasterPlanFor(
        image.image.0.size(),
        image.source_rect,
        image.filter_quality,
        image.scale,
        image.matrix_is_decomposable,
    )
}

fn RasterPlanFor(
    source_size: Size,
    mut source_rect: layerize_commit::geometry::Rect,
    filter_quality: CpuFilterQuality,
    scale: layerize_commit::geometry::Vector2dF,
    matrix_is_decomposable: bool,
) -> SoftwareRasterPlan {
    use compositor_tile::mipmap_util::MipMapUtil;

    source_rect.Intersect(layerize_commit::geometry::Rect::FromXYWH(
        0,
        0,
        source_size.width(),
        source_size.height(),
    ));
    if source_rect.IsEmpty() {
        return SoftwareRasterPlan::Original;
    }
    let target_size = Size::new(
        (source_rect.width() as f32 * scale.x()).abs().round() as i32,
        (source_rect.height() as f32 * scale.y()).abs().round() as i32,
    );
    if target_size.width() == 0 || target_size.height() == 0 {
        return SoftwareRasterPlan::Original;
    }
    let mip_level = MipMapUtil::GetLevelForSize(source_rect.size(), target_size);
    if filter_quality == CpuFilterQuality::kNone || mip_level == 0 || !matrix_is_decomposable {
        return SoftwareRasterPlan::Original;
    }
    let target_size = MipMapUtil::GetSizeForLevel(source_rect.size(), mip_level);
    SoftwareRasterPlan::SubrectAndScale {
        source_rect,
        target_size,
        scale_adjustment: MipMapUtil::GetScaleAdjustmentForSize(source_rect.size(), target_size),
        src_rect_offset: Vector2dF::new(-source_rect.x() as f32, -source_rect.y() as f32),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DecodeKey {
    stable_id: compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId,
    frame_index: usize,
    source_allocation: usize,
    bitmap_width: i32,
    bitmap_height: i32,
    premultiplied: bool,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    target_width: i32,
    target_height: i32,
}

impl DecodeKey {
    // Source: cc/tiles/software_image_decode_cache_utils.cc:318-360.
    fn ForDraw(image: &CpuDrawImage, plan: SoftwareRasterPlan) -> Option<Self> {
        let paint = &image.image.0;
        let (source_allocation, premultiplied) = paint.BitmapFrameIdentity(image.frame_index)?;
        let size = paint.size();
        let (rect, target) = match plan {
            SoftwareRasterPlan::Original => (
                layerize_commit::geometry::Rect::FromXYWH(0, 0, size.width(), size.height()),
                size,
            ),
            SoftwareRasterPlan::SubrectAndScale {
                source_rect,
                target_size,
                ..
            } => (source_rect, target_size),
        };
        Some(Self {
            stable_id: paint.stable_id(),
            frame_index: image.frame_index,
            source_allocation,
            bitmap_width: size.width(),
            bitmap_height: size.height(),
            premultiplied,
            source_x: rect.x(),
            source_y: rect.y(),
            source_width: rect.width(),
            source_height: rect.height(),
            target_width: target.width(),
            target_height: target.height(),
        })
    }

    fn locked_bytes(self) -> usize {
        (self.target_width as usize)
            .saturating_mul(self.target_height as usize)
            .saturating_mul(4)
    }
}

#[derive(Default)]
struct DecodeSlot(Mutex<Option<Arc<image_resource::PixelBuffer>>>);

impl DecodeSlot {
    fn pixels(
        &self,
        decode: impl FnOnce() -> io::Result<Arc<image_resource::PixelBuffer>>,
    ) -> io::Result<Arc<image_resource::PixelBuffer>> {
        // Only sibling tiles for this exact frame/scale wait for the codec.
        let mut pixels = self.0.lock().unwrap();
        if let Some(pixels) = &*pixels {
            return Ok(pixels.clone());
        }
        let frame = decode()?;
        *pixels = Some(frame.clone());
        Ok(frame)
    }
}

struct ActiveDecode {
    refs: usize,
    slot: Arc<DecodeSlot>,
}

#[derive(Default)]
struct ActiveDecodes {
    entries: HashMap<DecodeKey, ActiveDecode>,
    bytes: usize,
}

impl ActiveDecodes {
    // cc/tiles/software_image_decode_cache.cc:499-536. All scaled keys here
    // are mips. Probe larger levels in order, preserving the exact frame and
    // clipped source rect. Never wait on a codec while holding the cache lock.
    fn FindCachedCandidate(
        &self,
        key: DecodeKey,
    ) -> Option<(Size, Arc<image_resource::PixelBuffer>)> {
        use compositor_tile::mipmap_util::MipMapUtil;
        let source = Size::new(key.source_width, key.source_height);
        let target = Size::new(key.target_width, key.target_height);
        for level in (0..MipMapUtil::GetLevelForSize(source, target)).rev() {
            let size = MipMapUtil::GetSizeForLevel(source, level);
            let candidate = DecodeKey {
                target_width: size.width(),
                target_height: size.height(),
                ..key
            };
            if let Some(entry) = self.entries.get(&candidate) {
                if let Ok(pixels) = entry.slot.0.try_lock() {
                    if let Some(pixels) = pixels.as_ref() {
                        return Some((size, pixels.clone()));
                    }
                }
            }
        }
        None
    }

    // cc/tiles/software_image_decode_cache.cc:216-249. Only the first
    // request for this key needs working-set space. Over-budget draws
    // decode at raster and own their pixels directly.
    fn Ref(&mut self, key: DecodeKey, budget: usize) -> bool {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.refs += 1;
            return true;
        }
        let bytes = key.locked_bytes();
        if bytes > budget.saturating_sub(self.bytes) {
            return false;
        }
        self.bytes += bytes;
        self.entries.insert(
            key,
            ActiveDecode {
                refs: 1,
                slot: Arc::default(),
            },
        );
        true
    }

    // cc/tiles/software_image_decode_cache.cc:315-327. Our allocator has
    // no discardable pages. Retire the slot on the last task ref instead
    // of keeping unlocked pixels in an LRU. Live draws own their own Arc.
    fn Unref(&mut self, key: DecodeKey) {
        let entry = self
            .entries
            .get_mut(&key)
            .expect("unbalanced image task reference");
        entry.refs -= 1;
        if entry.refs == 0 {
            self.bytes -= key.locked_bytes();
            self.entries.remove(&key);
        }
    }
}

// Source: cc/tiles/software_image_decode_cache_utils.cc:189-263.
fn GenerateScaledImage(
    scaler: &dyn IImageScaler,
    source: &image_resource::PixelBuffer,
    source_size: Size,
    source_rect: layerize_commit::geometry::Rect,
    target_size: Size,
) -> io::Result<Arc<image_resource::PixelBuffer>> {
    if target_size.width() <= 0 || target_size.height() <= 0 {
        return Err(io::Error::other("empty scaled image"));
    }
    let target_len = (target_size.width() as usize)
        .checked_mul(target_size.height() as usize)
        .and_then(|area| area.checked_mul(4))
        .filter(|&len| len <= isize::MAX as usize)
        .ok_or_else(|| io::Error::other("invalid scaled image dimensions"))?;
    let mut target = source.derived(vec![0; target_len]);
    scaler.ScaleImage(source, source_size, source_rect, &mut target, target_size)?;
    Ok(Arc::new(target))
}

impl IImageDecodeCache for SoftwareImages {
    // Source: software_image_decode_cache.cc:647-655.
    // Only referenced entries exist. Clearing them here would unbalance
    // pending tile completions, including those for cancelled work.
    fn ClearCache(&self) {
        self.ReduceCacheUsage();
    }
    // Source: software_image_decode_cache.h:56-58, explicit software no-op.
    fn SetShouldAggressivelyFreeResources(&self, _aggressive: bool) {}
    // Source: cc/tiles/software_image_decode_cache.cc:199-249.
    fn GetTaskForImageAndRef(
        &self,
        image: &CpuDrawImage,
        _tracing: ImageTracingInfo,
    ) -> ImageTaskResult {
        let mut result = ImageTaskResult {
            task: None,
            need_unref: false,
            is_at_raster_decode: false,
        };
        if self.RequiresUnavailableColorConversion(image) {
            self.Reject("non-sRGB software image conversion backend is not available");
        } else if self.UseCacheForDrawImage(image) {
            if let Some(key) = DecodeKey::ForDraw(image, RasterPlan(image)) {
                result.need_unref = self.decodes.lock().unwrap().Ref(key, self.budget);
                result.is_at_raster_decode = !result.need_unref;
            }
        }
        result
    }
    fn UnrefImage(&self, image: &CpuDrawImage) {
        let key = DecodeKey::ForDraw(image, RasterPlan(image)).expect("referenced bitmap frame");
        self.decodes.lock().unwrap().Unref(key);
    }
    // The last unref already evicts every unused entry.
    fn ReduceCacheUsage(&self) {}
    // Source: software_image_decode_cache.h:62, explicit software no-op.
    fn RecordCacheStats(&self) {}
    fn MaximumMemoryLimitBytes(&self) -> usize {
        self.budget
    }
    fn QueueImageDecode(
        &self,
        image: CpuDrawImage,
        _speculative: bool,
        completion: Box<dyn FnOnce(u64, ImageDecodeResult) + Send>,
    ) -> u64 {
        let request = self.next_request.fetch_add(1, Ordering::Relaxed);
        assert_ne!(request, 0);
        if self.RequiresUnavailableColorConversion(&image) {
            completion(request, ImageDecodeResult::Failure);
        } else {
            completion(request, ImageDecodeResult::DecodeNotRequired);
        }
        request
    }
    fn UnlockImageDecode(&self, _request: u64) {
        panic!("DecodeNotRequired never creates an ImageController locked request")
    }
    fn ExternalDependencyCompletedForTask(&self, _task: TileTaskRef<RasterCompletion>) {
        panic!("the decoded producer allocation requires no decode task")
    }
    fn FlushDecodeTasks(&self) {}
    // Source: cc/raster/playback_image_provider.cc:43-91;
    // cc/tiles/software_image_decode_cache.cc:583-609. Concrete PaintImages
    // return their original allocation; only producers that retain Chromium's
    // lazy-generated fact enter the mip-sized software cache.
    fn GetRasterContent(
        &self,
        image: &CpuDrawImage,
        gpu: bool,
    ) -> CpuScopedRasterResult {
        if let Some(record) = image.image.0.GetPaintRecord() {
            return CpuScopedRasterResult::Record(CpuPaintRecord::from_source(
                record.record,
                self.values.clone(),
            ));
        }
        if gpu || self.RequiresUnavailableColorConversion(image) {
            self.Reject("software image requires an unavailable GPU/color conversion backend");
            return CpuScopedRasterResult::Unavailable;
        }
        match self.Decode(image) {
            Ok(lease) => CpuScopedRasterResult::Decoded(Box::new(lease)),
            // cc/tiles/software_image_decode_cache.cc:363-366,474-479.
            // A valid header can still be followed by invalid encoded data.
            // Skip that image without turning it into a tile engine failure.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                CpuScopedRasterResult::Unavailable
            }
            Err(error) => {
                self.failure.OnRasterFailure(error);
                CpuScopedRasterResult::Unavailable
            }
        }
    }
}

impl SoftwareImages {
    fn Decode(&self, image: &CpuDrawImage) -> io::Result<SoftwareImageLease> {
        let paint = &image.image.0;
        let use_cache = self.UseCacheForDrawImage(image);
        let plan = if use_cache {
            RasterPlan(image)
        } else {
            SoftwareRasterPlan::Original
        };
        let key = if use_cache {
            Some(
                DecodeKey::ForDraw(image, plan)
                    .ok_or_else(|| io::Error::other("missing bitmap frame"))?,
            )
        } else {
            None
        };
        let slot = key.and_then(|key| {
            let decodes = self.decodes.lock().unwrap();
            decodes.entries.get(&key).map(|entry| entry.slot.clone())
        });
        // cc/tiles/software_image_decode_cache.cc:388-470. Prefer a live
        // candidate. Only a whole-image draw may decode directly to a mip.
        let decode = || {
            let SoftwareRasterPlan::SubrectAndScale {
                source_rect,
                target_size,
                ..
            } = plan else {
                return paint.GetSwSkImage(image.frame_index);
            };
            let candidate = self
                .decodes
                .lock()
                .unwrap()
                .FindCachedCandidate(key.expect("scaled image has a cache key"));
            if let Some((size, pixels)) = candidate {
                let rect =
                    layerize_commit::geometry::Rect::FromXYWH(0, 0, size.width(), size.height());
                return GenerateScaledImage(&*self.scaler, &pixels, size, rect, target_size);
            }
            if source_rect.size() == paint.size()
                && paint.GetSupportedDecodeSize(target_size) == target_size
            {
                match paint.Decode(target_size, image.frame_index) {
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                    result => return result,
                }
            }
            let pixels = paint.GetSwSkImage(image.frame_index)?;
            GenerateScaledImage(&*self.scaler, &pixels, paint.size(), source_rect, target_size)
        };
        let pixels = match slot {
            Some(slot) => slot.pixels(decode)?,
            None => decode()?,
        };
        let (size, scale_adjustment, src_rect_offset) = match plan {
            SoftwareRasterPlan::Original => {
                (paint.size(), SizeF::new(1., 1.), Vector2dF::new(0., 0.))
            }
            SoftwareRasterPlan::SubrectAndScale {
                target_size,
                scale_adjustment,
                src_rect_offset,
                ..
            } => (target_size, scale_adjustment, src_rect_offset),
        };
        Ok(SoftwareImageLease {
            size,
            pixels,
            scale_adjustment,
            src_rect_offset,
            quality: if use_cache && image.filter_quality != CpuFilterQuality::kNone {
                CpuFilterQuality::kLow
            } else {
                image.filter_quality
            },
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use layerize_commit::geometry::Rect;
    use layerize_commit::geometry::Vector2dF;

    #[test]
    fn tile_refs_share_a_decode_and_evict_on_last_unref() {
        let key = DecodeKey {
            stable_id: image_resource::PaintImageId::allocate(),
            frame_index: 0,
            source_allocation: 1,
            bitmap_width: 2,
            bitmap_height: 2,
            premultiplied: false,
            source_x: 0,
            source_y: 0,
            source_width: 2,
            source_height: 2,
            target_width: 1,
            target_height: 1,
        };
        let mut cache = ActiveDecodes::default();
        assert!(cache.Ref(key, 4));
        assert!(cache.Ref(key, 4));
        assert_eq!(cache.bytes, 4);
        let other = DecodeKey {
            source_allocation: 2,
            ..key
        };
        assert!(!cache.Ref(other, 4));
        let draw = cache.entries[&key]
            .slot
            .pixels(|| {
                Ok(Arc::new(image_resource::PixelBuffer::from(vec![
                    1, 2, 3, 255,
                ])))
            })
            .unwrap();
        let weak = Arc::downgrade(&draw);
        cache.Unref(key);
        let second = cache.entries[&key]
            .slot
            .pixels(|| panic!("duplicate decode"))
            .unwrap();
        assert!(Arc::ptr_eq(&draw, &second));
        drop(second);
        cache.Unref(key);
        assert!(cache.entries.is_empty());
        assert_eq!(cache.bytes, 0);
        assert_eq!(draw.as_slice(), &[1, 2, 3, 255]);
        drop(draw);
        assert!(weak.upgrade().is_none());
        assert!(cache.Ref(other, 4));
        cache.Unref(other);
    }

    #[test]
    fn scale_candidate_requires_a_live_matching_source_and_frame() {
        let key = DecodeKey {
            stable_id: image_resource::PaintImageId::allocate(),
            frame_index: 0,
            source_allocation: 1,
            bitmap_width: 8,
            bitmap_height: 8,
            premultiplied: false,
            source_x: 0,
            source_y: 0,
            source_width: 8,
            source_height: 8,
            target_width: 2,
            target_height: 2,
        };
        let mut cache = ActiveDecodes::default();
        for side in [8, 4] {
            let larger = DecodeKey { target_width: side, target_height: side, ..key };
            assert!(cache.Ref(larger, 512));
            cache.entries[&larger].slot.pixels(|| {
                Ok(Arc::new(vec![0; larger.locked_bytes()].into()))
            }).unwrap();
        }
        assert_eq!(cache.FindCachedCandidate(key).unwrap().0, Size::new(4, 4));
        for other in [
            DecodeKey { frame_index: 1, ..key },
            DecodeKey { source_x: 1, ..key },
            DecodeKey { source_allocation: 2, ..key },
        ] {
            assert!(cache.FindCachedCandidate(other).is_none());
        }
        for side in [4, 8] {
            cache.Unref(DecodeKey { target_width: side, target_height: side, ..key });
        }
        assert!(cache.FindCachedCandidate(key).is_none());
    }

    #[test]
    fn minified_156_by_96_input_selects_the_source_mip_level() {
        let plan = RasterPlanFor(
            Size::new(156, 96),
            Rect::FromXYWH(0, 0, 156, 96),
            CpuFilterQuality::kMedium,
            Vector2dF::new(45.5 / 156., 28. / 96.),
            true,
        );
        assert_eq!(
            plan,
            SoftwareRasterPlan::SubrectAndScale {
                source_rect: Rect::FromXYWH(0, 0, 156, 96),
                target_size: Size::new(78, 48),
                scale_adjustment: SizeF::new(0.5, 0.5),
                src_rect_offset: Vector2dF::new(0., 0.),
            }
        );
    }

    #[test]
    fn subrect_plan_preserves_chromium_offset_and_scale_contract() {
        let plan = RasterPlanFor(
            Size::new(156, 96),
            Rect::FromXYWH(10, 20, 100, 60),
            CpuFilterQuality::kMedium,
            Vector2dF::new(0.3, 0.3),
            true,
        );
        assert_eq!(
            plan,
            SoftwareRasterPlan::SubrectAndScale {
                source_rect: Rect::FromXYWH(10, 20, 100, 60),
                target_size: Size::new(50, 30),
                scale_adjustment: SizeF::new(0.5, 0.5),
                src_rect_offset: Vector2dF::new(-10., -20.),
            }
        );
        assert_eq!(
            RasterPlanFor(
                Size::new(156, 96),
                Rect::FromXYWH(0, 0, 156, 96),
                CpuFilterQuality::kNone,
                Vector2dF::new(0.25, 0.25),
                true,
            ),
            SoftwareRasterPlan::Original
        );
    }

    #[test]
    fn scale_lends_source_and_returns_only_a_completed_allocation() {
        struct Scaler<'a>(&'a [u8]);
        impl IImageScaler for Scaler<'_> {
            fn ScaleImage(
                &self,
                src: &[u8],
                size: Size,
                rect: Rect,
                dst: &mut [u8],
                target: Size,
            ) -> io::Result<()> {
                assert!(std::ptr::eq(src, self.0));
                assert_eq!(size, Size::new(4, 2));
                assert_eq!(rect, Rect::FromXYWH(2, 0, 2, 2));
                assert_eq!(target, Size::new(1, 1));
                dst.copy_from_slice(&[1, 2, 3, 255]);
                Ok(())
            }
        }
        let src = image_resource::PixelBuffer::from(vec![0; 32]);
        let result = GenerateScaledImage(
            &Scaler(&src), &src, Size::new(4, 2), Rect::FromXYWH(2, 0, 2, 2), Size::new(1, 1),
        ).unwrap();
        assert_eq!(result.as_slice(), &[1, 2, 3, 255]);
    }
}
