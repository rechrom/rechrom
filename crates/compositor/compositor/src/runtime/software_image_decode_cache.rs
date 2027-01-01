//! CPU software ImageDecodeCache. Tile tasks and raster draws share a
//! frame/scale entry. The last unref releases its working-set charge and
//! makes the decoded image eligible for least-recently-used eviction.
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
use discardable_memory::{DiscardableMemory, DiscardableMemoryAllocator};
use memory_allocator::MemoryAllocator;
use std::{
    collections::{BTreeMap, HashMap},
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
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
            decodes: Arc::new(Mutex::new(DecodedImages {
                budget: init.budget_bytes,
                memory: init.discardable_memory,
                ..Default::default()
            })),
        })
    }
}

struct SoftwareImages {
    scaler: Arc<dyn IImageScaler>,
    budget: usize,
    failure: Arc<EngineRasterFailure>,
    values: Arc<dyn CpuPaintValueServices>,
    next_request: AtomicU64,
    decodes: Arc<Mutex<DecodedImages>>,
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
    _draw: Option<DrawRef>,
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

enum DecodedPixels {
    Transient(Arc<image_resource::PixelBuffer>),
    Discardable(DiscardableMemory),
}

impl DecodedPixels {
    fn data(&self) -> &Arc<image_resource::PixelBuffer> {
        match self {
            Self::Transient(pixels) => pixels,
            Self::Discardable(block) => block.data(),
        }
    }
}

type CachedCandidate = (Size, Arc<image_resource::PixelBuffer>, DrawRef);

struct DecodeSlot {
    memory: Option<DiscardableMemoryAllocator>,
    bytes: usize,
    block: Mutex<Option<DecodedPixels>>,
}

impl DecodeSlot {
    fn pixels(
        &self,
        decode: impl FnOnce(&Self) -> io::Result<DecodedPixels>,
    ) -> io::Result<Arc<image_resource::PixelBuffer>> {
        // Only sibling tiles for this exact frame/scale wait for the codec.
        let mut slot = self.block.lock().unwrap();
        if let Some(block) = &*slot {
            return Ok(block.data().clone());
        }
        let block = decode(self)?;
        let frame = block.data().clone();
        *slot = Some(block);
        Ok(frame)
    }

    // cc/tiles/software_image_decode_cache_utils.cc:68-108. Allocate the
    // final target before decoding. Only a complete image is published.
    fn produce(
        &self,
        allocator: &MemoryAllocator,
        write: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<DecodedPixels> {
        if let Some(memory) = &self.memory {
            let mut block = memory.allocate_locked_in(self.bytes, allocator)?;
            write(block.data_mut().expect("new block is exclusive"))?;
            Ok(DecodedPixels::Discardable(block))
        } else {
            let mut target = image_resource::PixelBuffer::try_zeroed_in(self.bytes, allocator)?;
            write(&mut target)?;
            Ok(DecodedPixels::Transient(Arc::new(target)))
        }
    }

    // cc/tiles/software_image_decode_cache_utils.cc:496-517. Only the
    // zero-to-one transition needs to re-lock. No codec can be running
    // without a draw reference, so the idle slot mutex is uncontended.
    fn relock(&self) -> bool {
        let mut slot = self.block.lock().unwrap();
        if let Some(DecodedPixels::Discardable(block)) = slot.as_mut() {
            if block.lock() {
                return true;
            }
        }
        *slot = None;
        false
    }
}

struct DecodeEntry {
    // A weak reference reserves the key's allocation identity even if a
    // later frame replaces the source while its decoded mip is unlocked.
    _source: Weak<dyn Send + Sync>,
    refs: usize,
    budgeted: bool,
    last_use: u64,
    slot: Arc<DecodeSlot>,
}

// cc/tiles/software_image_decode_cache.cc:39,157-160,625-655.
const MAX_CACHE_ENTRIES: usize = 1000;

#[derive(Default)]
struct DecodedImages {
    entries: HashMap<DecodeKey, DecodeEntry>,
    unlocked: BTreeMap<u64, DecodeKey>,
    clock: u64,
    budgeted_bytes: usize,
    memory: Option<DiscardableMemoryAllocator>,
    budget: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecodeUse {
    Task,
    Draw,
}

struct DrawRef {
    cache: Arc<Mutex<DecodedImages>>,
    key: DecodeKey,
    slot: Arc<DecodeSlot>,
}

impl Drop for DrawRef {
    fn drop(&mut self) {
        // SoftwareImageDecodeCache::DrawWithImageFinished (cc:616-623).
        self.cache.lock().unwrap().Unref(self.key);
    }
}

impl DrawRef {
    // cc/tiles/software_image_decode_cache.cc:499-536. All scaled keys here
    // are mips. Probe larger levels in order, preserving the exact frame and
    // clipped source rect. Never wait on a codec while holding the cache lock.
    fn FindCachedCandidate(
        cache: &Arc<Mutex<DecodedImages>>,
        key: DecodeKey,
    ) -> Option<CachedCandidate> {
        use compositor_tile::mipmap_util::MipMapUtil;
        let mut images = cache.lock().unwrap();
        let source = Size::new(key.source_width, key.source_height);
        let target = Size::new(key.target_width, key.target_height);
        for level in (0..MipMapUtil::GetLevelForSize(source, target)).rev() {
            let size = MipMapUtil::GetSizeForLevel(source, level);
            let candidate = DecodeKey {
                target_width: size.width(),
                target_height: size.height(),
                ..key
            };
            let Some(entry) = images.entries.get(&candidate) else { continue };
            if entry.refs == 0 && !entry.slot.relock() {
                continue;
            }
            let Ok(block) = entry.slot.block.try_lock() else { continue };
            let Some(pixels) = block.as_ref().map(|block| block.data().clone()) else { continue };
            drop(block);
            // Keep the source locked through scaling, including a concurrent
            // purge or ClearCache. The draw guard balances it on every exit.
            let slot = images.RefLocked(candidate);
            return Some((size, pixels, Self { cache: cache.clone(), key: candidate, slot }));
        }
        None
    }
}

impl DecodedImages {
    fn RefLocked(&mut self, key: DecodeKey) -> Arc<DecodeSlot> {
        let entry = self.entries.get_mut(&key).expect("referenced image is cached");
        if entry.refs == 0 {
            self.unlocked.remove(&entry.last_use);
        }
        self.clock += 1;
        entry.last_use = self.clock;
        entry.refs += 1;
        entry.slot.clone()
    }

    // SoftwareImageDecodeCache::GetTaskForImageAndRefInternal (cc:216-249)
    // budgets an image only once. GetDecodedImageForDrawInternal (cc:583-609)
    // also refs the entry, even when it could not be budgeted ahead of time.
    fn Ref(
        &mut self,
        key: DecodeKey,
        usage: DecodeUse,
        source: impl FnOnce() -> Weak<dyn Send + Sync>,
    ) -> Option<Arc<DecodeSlot>> {
        let bytes = key.locked_bytes();
        let budget = usage == DecodeUse::Task && !self.entries.get(&key).is_some_and(|e| e.budgeted);
        if budget && bytes > self.budget.saturating_sub(self.budgeted_bytes) {
            return None;
        }
        let entry = self.entries.entry(key).or_insert_with(|| DecodeEntry {
            _source: source(),
            refs: 0,
            budgeted: false,
            last_use: 0,
            slot: Arc::new(DecodeSlot {
                memory: self.memory.clone(),
                bytes,
                block: Mutex::new(None),
            }),
        });
        if budget {
            entry.budgeted = true;
            self.budgeted_bytes += bytes;
        }
        if entry.refs == 0 && entry.last_use != 0 {
            entry.slot.relock();
        }
        let slot = self.RefLocked(key);
        self.ReduceCacheUsageUntilWithinLimit(MAX_CACHE_ENTRIES);
        Some(slot)
    }

    // cc/tiles/software_image_decode_cache.cc:315-327. Unlock on the
    // final ref. Keep decoded pixels available for the next raster task.
    fn Unref(&mut self, key: DecodeKey) {
        let entry = self.entries.get_mut(&key).expect("unbalanced image reference");
        entry.refs -= 1;
        if entry.refs != 0 {
            return;
        }
        if entry.budgeted {
            self.budgeted_bytes -= key.locked_bytes();
            entry.budgeted = false;
        }
        // A cancelled task or failed decode may never have produced pixels.
        // A host without a pool retains pixels only while referenced.
        let mut slot = entry.slot.block.lock().unwrap();
        let Some(DecodedPixels::Discardable(block)) = slot.as_mut() else {
            drop(slot);
            self.entries.remove(&key);
            return;
        };
        block.unlock();
        drop(slot);
        self.unlocked.insert(entry.last_use, key);
        self.ReduceCacheUsageUntilWithinLimit(MAX_CACHE_ENTRIES);
    }

    // cc:625-655. Only the entry count applies here. The allocator can
    // independently discard unlocked storage without removing the key.
    fn ReduceCacheUsageUntilWithinLimit(&mut self, limit: usize) {
        while self.entries.len() > limit {
            let Some((_, key)) = self.unlocked.pop_first() else { break };
            let entry = self.entries.remove(&key).expect("unlocked image is cached");
            debug_assert_eq!(entry.refs, 0);
        }
    }
}

// Source: cc/tiles/software_image_decode_cache_utils.cc:189-263.
fn GenerateScaledImage(
    slot: &DecodeSlot,
    scaler: &dyn IImageScaler,
    source: &image_resource::PixelBuffer,
    source_size: Size,
    source_rect: layerize_commit::geometry::Rect,
    target_size: Size,
) -> io::Result<DecodedPixels> {
    if target_size.width() <= 0 || target_size.height() <= 0 {
        return Err(io::Error::other("empty scaled image"));
    }
    let target_len = (target_size.width() as usize)
        .checked_mul(target_size.height() as usize)
        .and_then(|area| area.checked_mul(4))
        .filter(|&len| len <= isize::MAX as usize)
        .ok_or_else(|| io::Error::other("invalid scaled image dimensions"))?;
    if target_len != slot.bytes {
        return Err(io::Error::other("scaled image size does not match decode slot"));
    }
    slot.produce(source.allocator(), |target| {
        scaler.ScaleImage(source, source_size, source_rect, target, target_size)
    })
}

impl IImageDecodeCache for SoftwareImages {
    // Source: software_image_decode_cache.cc:647-655.
    fn ClearCache(&self) {
        self.decodes.lock().unwrap().ReduceCacheUsageUntilWithinLimit(0);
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
                result.need_unref = self.decodes.lock().unwrap().Ref(key, DecodeUse::Task, || {
                    image.image.0.BitmapFrameAllocation(image.frame_index).expect("valid frame key")
                }).is_some();
                result.is_at_raster_decode = !result.need_unref;
            }
        }
        result
    }
    fn UnrefImage(&self, image: &CpuDrawImage) {
        let key = DecodeKey::ForDraw(image, RasterPlan(image)).expect("referenced bitmap frame");
        self.decodes.lock().unwrap().Unref(key);
    }
    fn ReduceCacheUsage(&self) {
        self.decodes.lock().unwrap().ReduceCacheUsageUntilWithinLimit(MAX_CACHE_ENTRIES);
    }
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
        let draw = key.map(|key| {
            let slot = self.decodes.lock().unwrap().Ref(key, DecodeUse::Draw, || {
                paint.BitmapFrameAllocation(image.frame_index).expect("valid frame key")
            }).expect("at-raster draws do not require a budget reservation");
            DrawRef { cache: self.decodes.clone(), key, slot }
        });
        // cc/tiles/software_image_decode_cache.cc:388-470. Prefer a live
        // candidate. Only a whole-image draw may decode directly to a mip.
        let decode = |slot: &DecodeSlot| {
            let direct = |size| {
                if slot.memory.is_none() {
                    // Owning codecs can lend their existing allocation.
                    return paint.Decode(size, image.frame_index).map(DecodedPixels::Transient);
                }
                slot.produce(paint.PixelAllocator(image.frame_index)?, |target| {
                    paint.DecodeInto(size, image.frame_index, target)
                })
            };
            let SoftwareRasterPlan::SubrectAndScale {
                source_rect,
                target_size,
                ..
            } = plan else {
                return direct(paint.size());
            };
            // Pin the candidate before allocating a target that could
            // otherwise evict the source.
            let candidate = DrawRef::FindCachedCandidate(
                &self.decodes, key.expect("scaled image has a cache key"),
            );
            if let Some((size, pixels, _source_draw)) = candidate {
                let rect =
                    layerize_commit::geometry::Rect::FromXYWH(0, 0, size.width(), size.height());
                return GenerateScaledImage(slot, &*self.scaler, &pixels, size, rect, target_size);
            }
            if source_rect.size() == paint.size()
                && paint.GetSupportedDecodeSize(target_size) == target_size
            {
                match direct(target_size) {
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                    result => return result,
                }
            }
            let pixels = paint.GetSwSkImage(image.frame_index)?;
            GenerateScaledImage(slot, &*self.scaler, &pixels, paint.size(), source_rect, target_size)
        };
        let pixels = match &draw {
            Some(draw) => draw.slot.pixels(decode)?,
            None => paint.GetSwSkImage(image.frame_index)?,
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
            _draw: draw,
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

    fn source() -> Weak<dyn Send + Sync> {
        let weak = Arc::downgrade(&Arc::new(()));
        weak
    }

    fn fill(slot: &DecodeSlot, value: u8) -> io::Result<DecodedPixels> {
        slot.produce(&Default::default(), |pixels| {
            pixels.fill(value);
            Ok(())
        })
    }

    fn test_key() -> DecodeKey {
        DecodeKey {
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
        }
    }

    #[test]
    fn without_pool_only_overlapping_references_share_pixels() {
        let mut cache = DecodedImages { budget: 4, ..Default::default() };
        let key = test_key();
        cache.Ref(key, DecodeUse::Task, source).unwrap();
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        let first = slot.pixels(|slot| fill(slot, 0)).unwrap();
        let weak = Arc::downgrade(&first);
        drop(first);
        drop(slot);
        cache.Unref(key);
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        slot.pixels(|_| panic!("overlapping draw decoded twice")).unwrap();
        drop(slot);
        cache.Unref(key);
        assert!(weak.upgrade().is_some());
        cache.Unref(key);
        assert!(weak.upgrade().is_none());
        assert!(cache.entries.is_empty());
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        let fresh = slot.pixels(|slot| fill(slot, 1)).unwrap();
        assert_eq!(fresh.as_slice(), &[1; 4]);
        cache.Unref(key);
    }

    #[test]
    fn last_unref_unlocks_pixels_until_eviction() {
        let key = test_key();
        let memory = DiscardableMemoryAllocator::new(64);
        let mut cache = DecodedImages {
            budget: 4,
            memory: Some(memory.clone()),
            ..Default::default()
        };
        assert!(cache.Ref(key, DecodeUse::Task, source).is_some());
        assert!(cache.Ref(key, DecodeUse::Task, source).is_some());
        assert_eq!(cache.budgeted_bytes, 4);
        let other = DecodeKey {
            source_allocation: 2,
            ..key
        };
        assert!(cache.Ref(other, DecodeUse::Task, source).is_none());
        let draw = cache.entries[&key]
            .slot
            .pixels(|slot| slot.produce(&Default::default(), |pixels| {
                pixels.copy_from_slice(&[1, 2, 3, 255]);
                Ok(())
            }))
            .unwrap();
        let weak = Arc::downgrade(&draw);
        cache.Unref(key);
        let second = cache.entries[&key]
            .slot
            .pixels(|_| panic!("duplicate decode"))
            .unwrap();
        assert!(Arc::ptr_eq(&draw, &second));
        drop(second);
        cache.Unref(key);
        assert_eq!(cache.budgeted_bytes, 0);
        drop(draw);
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        let draw = slot.pixels(|_| panic!("decoded the same frame again")).unwrap();
        assert!(Arc::ptr_eq(&draw, &weak.upgrade().unwrap()));
        drop(slot);
        cache.ReduceCacheUsageUntilWithinLimit(0);
        assert!(cache.entries.contains_key(&key));
        cache.Unref(key);
        assert!(cache.Ref(other, DecodeUse::Task, source).is_some());
        // A second reservation exhausts the working set without displacing
        // an unlocked decode. A draw may still lock and reuse it.
        drop(draw);
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        let draw = slot.pixels(|_| panic!("reservation discarded idle image")).unwrap();
        memory.purge_unlocked_memory();
        assert_eq!(draw.as_slice(), &[1, 2, 3, 255]);
        drop(draw);
        assert!(weak.upgrade().is_some());
        drop(slot);
        cache.Unref(key);
        memory.purge_unlocked_memory();
        assert!(weak.upgrade().is_none());
        assert!(cache.entries.contains_key(&key));
        cache.Unref(other);
        let slot = cache.Ref(key, DecodeUse::Draw, source).unwrap();
        let fresh = slot.pixels(|slot| slot.produce(&Default::default(), |pixels| {
            pixels.copy_from_slice(&[4, 5, 6, 255]);
            Ok(())
        })).unwrap();
        assert_eq!(fresh.as_slice(), &[4, 5, 6, 255]);
        cache.Unref(key);
        drop(slot);
        cache.ReduceCacheUsageUntilWithinLimit(0);
        assert_eq!(memory.bytes_allocated(), 0);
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
        let memory = DiscardableMemoryAllocator::new(512);
        let mut cache = DecodedImages {
            budget: 512,
            memory: Some(memory.clone()),
            ..Default::default()
        };
        for side in [8, 4] {
            let larger = DecodeKey { target_width: side, target_height: side, ..key };
            assert!(cache.Ref(larger, DecodeUse::Task, source).is_some());
            cache.entries[&larger].slot.pixels(|slot| fill(slot, 0)).unwrap();
        }
        let cache = Arc::new(Mutex::new(cache));
        let candidate = |key| DrawRef::FindCachedCandidate(&cache, key);
        assert_eq!(candidate(key).unwrap().0, Size::new(4, 4));
        for other in [
            DecodeKey { frame_index: 1, ..key },
            DecodeKey { source_x: 1, ..key },
            DecodeKey { source_allocation: 2, ..key },
        ] {
            assert!(candidate(other).is_none());
        }
        for side in [4, 8] {
            cache.lock().unwrap().Unref(DecodeKey { target_width: side, target_height: side, ..key });
        }
        assert_eq!(candidate(key).unwrap().0, Size::new(4, 4));
        let full = DecodeKey { target_width: 8, target_height: 8, ..key };
        {
            let mut cache = cache.lock().unwrap();
            assert!(cache.Ref(full, DecodeUse::Draw, source).is_some());
            cache.Unref(full);
            cache.ReduceCacheUsageUntilWithinLimit(1);
        }
        let source = candidate(key).unwrap();
        assert_eq!(source.0, Size::new(8, 8));
        memory.purge_unlocked_memory();
        assert_eq!(memory.bytes_allocated(), full.locked_bytes());
        drop(source);
        memory.purge_unlocked_memory();
        assert!(candidate(key).is_none());
        assert_eq!(memory.bytes_allocated(), 0);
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
        let owner = MemoryAllocator::new("ImagePixels");
        let src = image_resource::PixelBuffer::new_in(vec![0; 32], &owner);
        let slot = DecodeSlot {
            memory: Some(DiscardableMemoryAllocator::new(4)),
            bytes: 4,
            block: Mutex::new(None),
        };
        let result = slot.pixels(|slot| GenerateScaledImage(
            slot, &Scaler(&src), &src, Size::new(4, 2), Rect::FromXYWH(2, 0, 2, 2), Size::new(1, 1),
        )).unwrap();
        assert_eq!(result.as_slice(), &[1, 2, 3, 255]);
        assert_eq!(owner.stats().unwrap().live_bytes, 36);
    }

    #[test]
    fn producer_writes_final_storage_and_failure_rolls_back() {
        let memory = DiscardableMemoryAllocator::new(4);
        let owner = MemoryAllocator::new("ImagePixels");
        let slot = DecodeSlot {
            memory: Some(memory.clone()),
            bytes: 4,
            block: Mutex::new(None),
        };
        let failed = slot.pixels(|slot| slot.produce(&owner, |pixels| {
            pixels.fill(7);
            Err(io::ErrorKind::InvalidData.into())
        }));
        assert!(failed.is_err());
        assert_eq!(memory.bytes_allocated(), 0);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
        let mut address = std::ptr::null();
        let published = slot.pixels(|slot| slot.produce(&owner, |pixels| {
            address = pixels.as_ptr();
            assert_eq!(owner.stats().unwrap().live_bytes, 4);
            assert_eq!(memory.bytes_allocated(), 4);
            pixels.fill(9);
            Ok(())
        })).unwrap();
        assert_eq!(address, published.as_ptr());
        assert_eq!(published.as_slice(), &[9; 4]);
    }
}
