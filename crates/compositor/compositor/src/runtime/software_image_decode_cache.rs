//! CPU software ImageDecodeCache. The tile and predecode lists pin the
//! requested frame/scale, not its unscaled candidate. The last unref retires
//! the entry immediately. A raster lease can outlive that entry.
use super::{host_owners::*, images::*, paint::*, resources::RasterColorSpace};
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplImageDecodeCache;
use crate::cc::raster::tile_task::TileTaskRef;
use crate::cc::tiles::tile_manager::RasterCompletion;
use compositor_resource::resource_types::SharedImageFormat;
use compositor_tile::tile_manager_services::{ImageDecodeCacheId, ImageTracingInfo};
use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

pub(crate) struct CpuSoftwareImageDecodeFactory {
    registry: ImageDecodeCacheRegistry,
    failure: Arc<super::raster_resources::EngineRasterFailure>,
    values: Arc<dyn CpuPaintValueServices>,
}
impl CpuSoftwareImageDecodeFactory {
    pub(crate) fn new(
        registry: ImageDecodeCacheRegistry,
        failure: Arc<super::raster_resources::EngineRasterFailure>,
        values: Arc<dyn CpuPaintValueServices>,
    ) -> Self {
        Self {
            registry,
            failure,
            values,
        }
    }
}
struct SoftwareImages {
    budget: usize,
    failure: Arc<super::raster_resources::EngineRasterFailure>,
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
struct SoftwareImageOwner {
    id: ImageDecodeCacheId,
    registry: ImageDecodeCacheRegistry,
    cache: Arc<SoftwareImages>,
}
impl Drop for SoftwareImageOwner {
    fn drop(&mut self) {
        self.registry.Unregister(self.id);
    }
}
impl HostImplImageDecodeCache for SoftwareImageOwner {
    fn ImageDecodeCacheIdentity(&self) -> ImageDecodeCacheId {
        self.id
    }
    // Source: software_image_decode_cache.cc:647-655.
    // Only referenced entries exist. Clearing them here would unbalance
    // pending tile completions, including those for cancelled work.
    fn ClearCache(&mut self) {
        self.cache.ReduceCacheUsage();
    }
    // Source: software_image_decode_cache.h:56-58, explicit software no-op.
    fn SetShouldAggressivelyFreeResources(&mut self, _aggressive: bool) {}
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
    source: &image_resource::PixelBuffer,
    source_size: Size,
    source_rect: layerize_commit::geometry::Rect,
    target_size: Size,
) -> io::Result<Arc<image_resource::PixelBuffer>> {
    use skia::{
        include::core::{
            SkAlphaType::SkAlphaType,
            SkSamplingOptions::{SkFilterMode, SkMipmapMode, SkSamplingOptions},
        },
        src::core::{SkImageInfo::SkImageInfo, SkPixmap::SkPixmap, SkRect::SkIRect},
    };

    let source_row_bytes = source_size.width() as usize * 4;
    let source_len = source_row_bytes
        .checked_mul(source_size.height() as usize)
        .ok_or_else(|| io::Error::other("software image source allocation overflow"))?;
    if source.len() != source_len {
        return Err(io::Error::other(
            "software image source allocation does not match its dimensions",
        ));
    }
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
    ) {
        return Err(io::Error::other("software image source subset is empty"));
    }

    let target_row_bytes = target_size.width() as usize * 4;
    let target_len = target_row_bytes
        .checked_mul(target_size.height() as usize)
        .ok_or_else(|| io::Error::other("software image target allocation overflow"))?;
    let mut target = source.derived(vec![0; target_len]);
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
    if !unsafe { source_subset.scalePixels(&target_pixmap, &sampling) }
        .map_err(|error| io::Error::other(format!("software image scaling failed: {error}")))?
    {
        return Err(io::Error::other("software image scaling was rejected"));
    }
    Ok(Arc::new(target))
}
impl ImageDecodeCacheBackend for SoftwareImages {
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
                return GenerateScaledImage(&pixels, size, rect, target_size);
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
            GenerateScaledImage(&pixels, paint.size(), source_rect, target_size)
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
impl ImageDecodeFactoryBackend for CpuSoftwareImageDecodeFactory {
    fn ToClosestSkColorType(&self, format: SharedImageFormat) -> SkColorType {
        ClosestColorType(format)
    }
    fn CreateGpuImageDecodeCache(
        &self,
        _provider: Option<RasterContextProvider>,
        _color: SkColorType,
        _budget: usize,
        _max: i32,
        _filter: Option<&DarkModeFilter>,
    ) -> Box<ImageDecodeCache> {
        panic!("CPU source branch never creates a GPU image decode cache")
    }
    fn CreateSoftwareImageDecodeCache(
        &self,
        _color: SkColorType,
        budget: usize,
    ) -> Box<ImageDecodeCache> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = ImageDecodeCacheId(NEXT.fetch_add(1, Ordering::Relaxed));
        assert_ne!(id.0, 0);
        let cache = Arc::new(SoftwareImages {
            budget,
            failure: self.failure.clone(),
            values: self.values.clone(),
            next_request: AtomicU64::new(1),
            decodes: Mutex::new(ActiveDecodes::default()),
        });
        self.registry.Register(id, cache.clone());
        Box::new(ImageDecodeCache(Box::new(SoftwareImageOwner {
            id,
            registry: self.registry.clone(),
            cache,
        })))
    }
}

// Source: components/viz/common/resources/shared_image_format_utils.cc:138-176;
// third_party/skia/include/core/SkColorType.h:32-145. Native enum values.
fn ClosestColorType(format: SharedImageFormat) -> SkColorType {
    assert!(format.is_single_plane());
    if format == compositor_resource::resource_types::SinglePlaneFormat::RGBA_4444 {
        return SkColorType(3);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RGBA_8888 {
        return SkColorType(4);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::BGRA_8888 {
        return SkColorType(6);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::ALPHA_8 {
        return SkColorType(1);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::BGR_565 {
        return SkColorType(2);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RGBX_8888 {
        return SkColorType(5);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::BGRX_8888 {
        return SkColorType(5);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::ETC1 {
        return SkColorType(5);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RGBA_1010102 {
        return SkColorType(7);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::BGRA_1010102 {
        return SkColorType(7);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::R_8 {
        return SkColorType(28);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::R_16 {
        return SkColorType(24);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RG_1616 {
        return SkColorType(25);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::LUMINANCE_F16 {
        return SkColorType(20);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::R_F16 {
        return SkColorType(20);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RG_88 {
        return SkColorType(19);
    }
    if format == compositor_resource::resource_types::SinglePlaneFormat::RGBA_F16 {
        return SkColorType(16);
    }
    panic!("source NOTREACHED: unrepresentable single-plane image format")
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
        let source = Arc::new(image_resource::PixelBuffer::from(source));
        let image = GenerateScaledImage(
            &source,
            Size::new(4, 4),
            Rect::FromXYWH(0, 0, 4, 4),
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
