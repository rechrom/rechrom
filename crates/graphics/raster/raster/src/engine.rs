//! Cc-selected raster execution and immutable resource leases.
//! No layerization, tile-priority, cancellation, graph or compositor state lives
//! here. Offscreen draws return pixels directly. Tile writes publish through cc.
#![allow(non_snake_case)]
use crate::{
    IRasterEngine, ITilePlaybackEngine, RasterBuffer, RasterComponents, RasterOutput,
    RasterPlayback, RasterQueries, RasterRequest, TileTarget,
};
use gfx::color_space::{
    ColorMatrixId, ColorPrimaryId, ColorRangeId, ColorTransferId, RasterColorSpace,
};
use gfx::geometry::{Rect, Size};
use memory_allocator::MemoryAllocator;
use raster_contracts::pixel_len;
use std::{
    collections::HashMap,
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};
use viz_common::shared_image_format::{
    ChannelFormat, PlaneConfig, SharedImageFormat, SinglePlaneFormat, Subsampling,
};
use viz_common::{
    raster_resource_lease::RasterResourceLease,
    returned_resource::{CommandBufferNamespace, RasterSyncToken},
    shared_image::{
        RasterDumpGuid, RasterSharedImage, RasterWriteMapping, ResourcePoolMemoryDump,
        SharedImageBackend, SharedImageTracingImportance,
    },
    transferable_resource::{
        RasterResourceSource, RasterSynchronizationType, RasterTransferableResource,
    },
    ResourceId,
};

/// Current backend's immutable host-memory resource. This representation is
/// private to `raster`; compositor and Viz retain only `RasterResourceLease`.
struct HostMemoryResource {
    resource: ResourceId,
    size: Size,
    format: SharedImageFormat,
    color_space: RasterColorSpace,
    row_bytes: usize,
    pixels: Vec<u8, MemoryAllocator>,
    opaque: bool,
    tile_content: bool,
}
impl RasterResourceLease for HostMemoryResource {
    fn resource_id(&self) -> ResourceId {
        self.resource
    }
    fn size(&self) -> Size {
        self.size
    }
    fn format(&self) -> SharedImageFormat {
        self.format
    }
    fn is_opaque(&self) -> bool {
        self.opaque
    }
    fn color_space(&self) -> RasterColorSpace {
        self.color_space.clone()
    }
    fn backend_resource(&self) -> &(dyn std::any::Any + Send + Sync) {
        self
    }
}

/// Immutable decoder-owned multiplanar lease. Unlike tile allocations this is
/// never acquired for raster writes: VideoFrameSubmitter replaces the whole
/// resource when a new frame is published.
struct HostVideoResource {
    resource: ResourceId,
    size: Size,
    format: SharedImageFormat,
    color_space: RasterColorSpace,
    y_stride: usize,
    uv_stride: usize,
    y_plane: Arc<Vec<u8>>,
    uv_plane: Arc<Vec<u8>>,
}
impl RasterResourceLease for HostVideoResource {
    fn resource_id(&self) -> ResourceId {
        self.resource
    }
    fn size(&self) -> Size {
        self.size
    }
    fn format(&self) -> SharedImageFormat {
        self.format
    }
    fn is_opaque(&self) -> bool {
        true
    }
    fn color_space(&self) -> RasterColorSpace {
        self.color_space.clone()
    }
    fn backend_resource(&self) -> &(dyn std::any::Any + Send + Sync) {
        self
    }
}

pub struct Nv12ReadView<'a> {
    pub size: Size,
    pub y_stride: usize,
    pub uv_stride: usize,
    pub y_plane: &'a [u8],
    pub uv_plane: &'a [u8],
    pub color_space: RasterColorSpace,
}

pub fn MapVideoResourceForRead(resource: &dyn RasterResourceLease) -> io::Result<Nv12ReadView<'_>> {
    let resource = resource
        .backend_resource()
        .downcast_ref::<HostVideoResource>()
        .ok_or_else(|| io::Error::other("raster resource is not a host-readable NV12 frame"))?;
    Ok(Nv12ReadView {
        size: resource.size,
        y_stride: resource.y_stride,
        uv_stride: resource.uv_stride,
        y_plane: resource.y_plane.as_slice(),
        uv_plane: resource.uv_plane.as_slice(),
        color_space: resource.color_space.clone(),
    })
}

/// Call-scoped mapping returned to a renderer that needs host-readable bytes.
/// The compositor and Viz never see this value. A future backend may provide a
/// different mapping implementation without changing their contracts.
pub struct RasterReadView<'a> {
    size: Size,
    format: SharedImageFormat,
    row_bytes: usize,
    bytes: &'a [u8],
}
impl RasterReadView<'_> {
    pub fn size(&self) -> Size {
        self.size
    }
    pub fn format(&self) -> SharedImageFormat {
        self.format
    }
    pub fn row_bytes(&self) -> usize {
        self.row_bytes
    }
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
}

/// Maps an opaque raster resource for the current host-readable renderer.
/// Backend representation stays inside this crate; failure means the selected
/// renderer and resource backend are incompatible.
pub fn MapResourceForRead(resource: &dyn RasterResourceLease) -> io::Result<RasterReadView<'_>> {
    let resource = resource
        .backend_resource()
        .downcast_ref::<HostMemoryResource>()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "raster resource is not host-readable",
            )
        })?;
    Ok(RasterReadView {
        size: resource.size,
        format: resource.format,
        row_bytes: resource.row_bytes,
        bytes: &resource.pixels,
    })
}
struct AllocationState {
    pixels: Option<Arc<HostMemoryResource>>,
    rasterizing: bool,
    destruction_token: RasterSyncToken,
}
impl AllocationState {
    // The shared image owns the pixels. An outstanding read lease prevents
    // either kind of writer from taking its storage.
    fn TakePixelsForWrite(&mut self) -> io::Result<Option<HostMemoryResource>> {
        if self.rasterizing {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "raster allocation already has an exclusive raster/write lease",
            ));
        }
        self.pixels
            .take()
            .map(Arc::try_unwrap)
            .transpose()
            .map_err(|pixels| {
                self.pixels = Some(pixels);
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "raster allocation still has a live immutable read lease",
                )
            })
    }
}
struct Allocation {
    allocator: MemoryAllocator,
    resource: ResourceId,
    size: Size,
    format: SharedImageFormat,
    color_space: RasterColorSpace,
    creation: RasterSyncToken,
    completed: AtomicU64,
    release_counter: Arc<AtomicU64>,
    state: Mutex<AllocationState>,
}

struct VideoAllocation {
    resource: ResourceId,
    creation: RasterSyncToken,
    destruction_token: Mutex<RasterSyncToken>,
    lease: Arc<HostVideoResource>,
}

impl SharedImageBackend for VideoAllocation {
    fn RasterAllocationId(&self) -> ResourceId {
        self.resource
    }
    fn creation_sync_token(&self) -> RasterSyncToken {
        self.creation
    }
    fn EndImport(&self, _token: &RasterSyncToken) -> RasterSyncToken {
        self.creation
    }
    fn UpdateDestructionSyncToken(&self, token: &RasterSyncToken) {
        *self
            .destruction_token
            .lock()
            .expect("video allocation lock poisoned") = *token;
    }
    fn OnMemoryDump(
        &self,
        dump: &mut dyn ResourcePoolMemoryDump<RasterDumpGuid>,
        _guid: &RasterDumpGuid,
        _importance: SharedImageTracingImportance,
    ) {
        let guid = dump.CreateAllocatorDump(&format!("cpu_video_image/{}", self.resource.0));
        dump.AddScalar(
            &guid,
            "size",
            "bytes",
            (self.lease.y_plane.len() + self.lease.uv_plane.len()) as u64,
        );
    }
    fn RasterReadLease(&self) -> Option<Arc<dyn RasterResourceLease>> {
        Some(self.lease.clone())
    }
    fn MapRasterWrite(self: Arc<Self>) -> io::Result<Box<dyn RasterWriteMapping>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "immutable video resources cannot be mapped for raster writes",
        ))
    }
}
/// Exclusive write ownership of the very same N32 allocation. The
/// Vec is moved out of its sole published host-memory owner, never copied. The
/// independent command-buffer counter is an execution capability, not a
/// retained provider/host/tree reference.
struct HostMemoryWrite {
    allocation: Arc<Allocation>,
    pixels: Option<HostMemoryResource>,
}
impl RasterWriteMapping for HostMemoryWrite {
    fn size(&self) -> Size {
        self.allocation.size
    }
    fn format(&self) -> SharedImageFormat {
        self.allocation.format
    }
    fn row_bytes(&self) -> usize {
        self.pixels
            .as_ref()
            .expect("live raster write lease")
            .row_bytes
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self
            .pixels
            .as_mut()
            .expect("live raster write lease")
            .pixels
    }
}
impl Drop for HostMemoryWrite {
    fn drop(&mut self) {
        let mut pixels = self
            .pixels
            .take()
            .expect("raster write lease published exactly once");
        pixels.opaque = pixels_opaque(&pixels.pixels);
        let mut state = self
            .allocation
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        debug_assert!(state.rasterizing && state.pixels.is_none());
        state.pixels = Some(Arc::new(pixels));
        let point = self
            .allocation
            .release_counter
            .fetch_add(1, Ordering::Relaxed);
        self.allocation.completed.store(point, Ordering::Release);
        state.rasterizing = false;
    }
}
impl Allocation {
    fn pixels(&self, len: usize) -> io::Result<Vec<u8, MemoryAllocator>> {
        let mut bytes = Vec::new_in(self.allocator.clone());
        bytes.try_reserve_exact(len).map_err(io::Error::other)?;
        bytes.resize(len, 0);
        Ok(bytes)
    }

    // Initial UI uploads can hold the same exclusive mapping on the stack.
    // Only callers returning a mapping across the Viz boundary need a box.
    fn BeginWrite(self: Arc<Self>) -> io::Result<HostMemoryWrite> {
        let pixels = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| io::Error::other("raster allocation lock poisoned"))?;
            let mut pixels = match state.TakePixelsForWrite()? {
                Some(pixels) => pixels,
                None => {
                    let len = pixel_len(self.size)?;
                    let bytes = self.pixels(len)?;
                    HostMemoryResource {
                        resource: self.resource,
                        size: self.size,
                        format: self.format,
                        color_space: self.color_space.clone(),
                        row_bytes: self.size.width() as usize * 4,
                        pixels: bytes,
                        opaque: false,
                        tile_content: false,
                    }
                }
            };
            // External writes do not correspond to a Tile's previous raster
            // content identity. A later raster cannot claim partial reuse of it.
            pixels.tile_content = false;
            state.rasterizing = true;
            pixels
        };
        Ok(HostMemoryWrite {
            allocation: self,
            pixels: Some(pixels),
        })
    }
}

impl SharedImageBackend for Allocation {
    fn MapRasterWrite(self: Arc<Self>) -> io::Result<Box<dyn RasterWriteMapping>> {
        Ok(Box::new(self.BeginWrite()?))
    }
    fn RasterAllocationId(&self) -> ResourceId {
        self.resource
    }
    fn creation_sync_token(&self) -> RasterSyncToken {
        self.creation
    }
    fn EndImport(&self, _token: &RasterSyncToken) -> RasterSyncToken {
        // raster writes are complete before publication. The acquired release point
        // belongs to this real in-process allocation and execution sequence.
        let mut token = self.creation;
        token.release_count = self.completed.load(Ordering::Acquire);
        token.verified_flush = true;
        token
    }
    fn UpdateDestructionSyncToken(&self, token: &RasterSyncToken) {
        self.state
            .lock()
            .expect("raster allocation lock poisoned")
            .destruction_token = *token;
    }
    fn OnMemoryDump(
        &self,
        dump: &mut dyn ResourcePoolMemoryDump<RasterDumpGuid>,
        _guid: &RasterDumpGuid,
        _importance: SharedImageTracingImportance,
    ) {
        let guid = dump.CreateAllocatorDump(&format!("cpu_shared_image/{}", self.resource.0));
        let state = self.state.lock().expect("raster allocation lock poisoned");
        let bytes = state
            .pixels
            .as_ref()
            .map_or(0, |pixels| pixels.pixels.len());
        dump.AddScalar(&guid, "size", "bytes", bytes as u64);
    }
    fn RasterReadLease(&self) -> Option<Arc<dyn RasterResourceLease>> {
        self.state
            .lock()
            .expect("raster allocation lock poisoned")
            .pixels
            .as_ref()
            .map(|pixels| Arc::clone(pixels) as Arc<dyn RasterResourceLease>)
    }
}
struct ProviderState {
    allocator: MemoryAllocator,
    allocations: Mutex<HashMap<ResourceId, Weak<Allocation>>>,
    components: RasterComponents,
    next_release: Arc<AtomicU64>,
    next_allocation: AtomicU64,
    command_buffer: u64,
}
/// Raster package service boundary. It owns raster allocation identity, replay
/// admission, component lifetime and immutable publication. Compositor owns tile
/// selection and scheduling; the selected engines cannot publish resources.
#[derive(Clone)]
pub struct RasterEngine(Arc<ProviderState>);

impl RasterEngine {
    /// All clients of a command buffer share these instances and one allocation index.
    pub fn new(
        command_buffer: u64,
        allocator: MemoryAllocator,
        components: RasterComponents,
    ) -> Self {
        Self(Arc::new(ProviderState {
            allocator,
            allocations: Mutex::new(HashMap::new()),
            components,
            next_release: Arc::new(AtomicU64::new(1)),
            next_allocation: AtomicU64::new(1),
            command_buffer,
        }))
    }
    fn token(&self) -> RasterSyncToken {
        let mut token = RasterSyncToken::new(
            CommandBufferNamespace::InProcess,
            self.0.command_buffer,
            self.0.next_release.fetch_add(1, Ordering::Relaxed),
        );
        token.verified_flush = true;
        token
    }
    /// Called by the actual resource allocator, before cc acquires a raster buffer.
    /// The provider retains only a weak index; ResourcePool/shared-image ownership
    /// remains authoritative and dropping the shared image frees the allocation.
    fn CreateSharedImage(
        &self,
        id: ResourceId,
        size: Size,
        format: &SharedImageFormat,
        color_space: &RasterColorSpace,
    ) -> io::Result<RasterSharedImage> {
        if id == ResourceId::default() || size.width() <= 0 || size.height() <= 0 {
            return Err(io::Error::other("invalid raster image allocation"));
        }
        validate_pixel_format(format)?;
        let format = *format;
        let mut allocations = self
            .0
            .allocations
            .lock()
            .expect("raster allocation index poisoned");
        // Caller-selected tile IDs and internally allocated UI IDs share the
        // same monotonic allocation namespace and the very same allocation table.
        self.0
            .next_allocation
            .fetch_max(id.0 as u64 + 1, Ordering::Relaxed);
        // Source SharedImage creation returns its backend allocation identity;
        // cc's logical ResourceId is only a preferred number at this allocation
        // boundary. UI allocations share this table, so an occupied preference
        // obtains a new actual identity. All acquire/export paths consume the
        // returned SharedImageBackend::RasterAllocationId(), never the hint.
        let id = if allocations
            .get(&id)
            .is_some_and(|value| value.strong_count() != 0)
        {
            self.NextAllocationLocked(&allocations)?
        } else {
            id
        };
        let allocation =
            self.CreateSharedImageLocked(&mut allocations, id, size, format, color_space.clone())?;
        Ok(RasterSharedImage::new(allocation))
    }
    fn CreateSharedImageLocked(
        &self,
        allocations: &mut HashMap<ResourceId, Weak<Allocation>>,
        id: ResourceId,
        size: Size,
        format: SharedImageFormat,
        color_space: RasterColorSpace,
    ) -> io::Result<Arc<Allocation>> {
        if allocations.get(&id).and_then(Weak::upgrade).is_some() {
            return Err(io::Error::other(
                "raster resource id already owns an allocation",
            ));
        }
        allocations.retain(|_, allocation| allocation.strong_count() != 0);
        let creation = self.token();
        let image = Arc::new(Allocation {
            allocator: self.0.allocator.clone(),
            resource: id,
            size,
            format,
            color_space,
            creation,
            completed: AtomicU64::new(creation.release_count),
            release_counter: Arc::clone(&self.0.next_release),
            state: Mutex::new(AllocationState {
                pixels: None,
                rasterizing: false,
                destruction_token: creation,
            }),
        });
        allocations.insert(id, Arc::downgrade(&image));
        Ok(image)
    }
    fn CreateUiSharedImage(
        &self,
        size: Size,
        format: &SharedImageFormat,
        color_space: &RasterColorSpace,
        pixels: Option<&[u8]>,
    ) -> io::Result<RasterSharedImage> {
        if size.width() <= 0 || size.height() <= 0 {
            return Err(io::Error::other("invalid raster UI image size"));
        }
        validate_pixel_format(format)?;
        if let Some(bytes) = pixels {
            if pixel_len(size)? != bytes.len() {
                return Err(io::Error::other(
                    "UI pixels do not match the shared image size",
                ));
            }
        }
        let allocation = {
            let mut allocations = self
                .0
                .allocations
                .lock()
                .map_err(|_| io::Error::other("raster allocation index poisoned"))?;
            let id = self.NextAllocationLocked(&allocations)?;
            self.CreateSharedImageLocked(&mut allocations, id, size, *format, color_space.clone())?
        };
        if let Some(bytes) = pixels {
            let mut mapping = allocation.clone().BeginWrite()?;
            mapping.bytes_mut().copy_from_slice(bytes);
        }
        Ok(RasterSharedImage::new(allocation))
    }

    /// Creates the one multiplanar SharedImage consumed by a video
    /// TextureDrawQuad. Plane storage remains the decoder's immutable Arc
    /// allocations and is never copied into an RGBA tile.
    fn CreateImmutableVideoSharedImage(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<RasterSharedImage> {
        if !frame.Validate() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid immutable NV12 video frame",
            ));
        }
        let size = Size::new(
            i32::try_from(frame.width).map_err(|_| io::Error::other("video width overflow"))?,
            i32::try_from(frame.height).map_err(|_| io::Error::other("video height overflow"))?,
        );
        let format =
            SharedImageFormat::MultiPlane(PlaneConfig::kY_UV, Subsampling::k420, ChannelFormat::k8);
        let color_space = RasterColorSpace {
            primaries: match frame.color_space.primaries {
                image_resource::VideoColorPrimaries::Bt709 => ColorPrimaryId::Bt709,
                image_resource::VideoColorPrimaries::Smpte170M => ColorPrimaryId::Smpte170M,
                image_resource::VideoColorPrimaries::Ebu3213E => ColorPrimaryId::Ebu3213E,
            },
            transfer: match frame.color_space.transfer {
                image_resource::VideoTransferFunction::Bt709Apple => ColorTransferId::Bt709Apple,
                image_resource::VideoTransferFunction::Bt709 => ColorTransferId::Bt709,
            },
            matrix: match frame.color_space.matrix {
                image_resource::VideoColorMatrix::Bt709 => ColorMatrixId::Bt709,
                image_resource::VideoColorMatrix::Smpte170M => ColorMatrixId::Smpte170M,
            },
            range: match frame.color_space.range {
                image_resource::VideoColorRange::Limited => ColorRangeId::Limited,
            },
            ..RasterColorSpace::default()
        };
        let id = {
            let allocations = self
                .0
                .allocations
                .lock()
                .map_err(|_| io::Error::other("raster allocation index poisoned"))?;
            self.NextAllocationLocked(&allocations)?
        };
        let creation = self.token();
        let lease = Arc::new(HostVideoResource {
            resource: id,
            size,
            format,
            color_space,
            y_stride: frame.y_stride,
            uv_stride: frame.uv_stride,
            y_plane: frame.y_plane.clone(),
            uv_plane: frame.uv_plane.clone(),
        });
        Ok(RasterSharedImage::new(Arc::new(VideoAllocation {
            resource: id,
            creation,
            destruction_token: Mutex::new(creation),
            lease,
        })))
    }

    fn NextAllocationLocked(
        &self,
        allocations: &HashMap<ResourceId, Weak<Allocation>>,
    ) -> io::Result<ResourceId> {
        loop {
            let next = self.0.next_allocation.fetch_add(1, Ordering::Relaxed);
            let next = u32::try_from(next)
                .map_err(|_| io::Error::other("raster allocation identities exhausted"))?;
            let id = ResourceId(next);
            if !allocations
                .get(&id)
                .is_some_and(|value| value.strong_count() != 0)
            {
                return Ok(id);
            }
        }
    }
    fn allocation(&self, id: ResourceId) -> io::Result<Arc<Allocation>> {
        self.0
            .allocations
            .lock()
            .expect("raster allocation index poisoned")
            .get(&id)
            .and_then(Weak::upgrade)
            .ok_or_else(|| io::Error::other("cc-selected raster resource has no live shared image"))
    }
}
fn pixels_opaque(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).all(|pixel| pixel[3] == u8::MAX)
}
fn validate_pixel_format(format: &SharedImageFormat) -> io::Result<()> {
    if *format == SinglePlaneFormat::RGBA_8888
        || *format == SinglePlaneFormat::BGRA_8888
        || *format == SinglePlaneFormat::BGRX_8888
    {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("raster format {:?} is not implemented", format),
    ))
}

struct RasterBufferSession {
    allocation: Arc<Allocation>,
    previous: Option<HostMemoryResource>,
    resource_content_id: u64,
    finished: bool,
}
impl Drop for RasterBufferSession {
    fn drop(&mut self) {
        // Dropping an acquired buffer before playback preserves its previous
        // publication. Once playback starts, success publishes new pixels and
        // failure explicitly invalidates the resource before returning.
        if !self.finished {
            let mut state = self
                .allocation
                .state
                .lock()
                .expect("raster allocation lock poisoned");
            state.rasterizing = false;
            if let Some(previous) = self.previous.take() {
                state.pixels = Some(Arc::new(previous));
            }
        }
    }
}
impl RasterBufferSession {
    /// Chromium's zero-copy provider drops a SharedImage that cannot be mapped
    /// and lets the tile checkerboard. Backend replay errors have the same
    /// publication semantics here: after write access begins, partially
    /// modified storage must never be republished as either the old or new
    /// content identity.
    fn FinishFailedPlayback(&mut self, error: io::Error) -> io::Result<()> {
        let mut state = self
            .allocation
            .state
            .lock()
            .expect("raster allocation lock poisoned");
        debug_assert!(state.rasterizing && state.pixels.is_none());
        state.pixels = None;
        state.rasterizing = false;
        self.finished = true;
        Err(error)
    }
}

fn CopyPlaybackRect(
    destination: &mut [u8],
    source: &[u8],
    allocation_size: Size,
    content_rect: &Rect,
    playback_rect: &Rect,
) -> io::Result<()> {
    if destination.len() != source.len() || destination.len() != pixel_len(allocation_size)? {
        return Err(io::Error::other(
            "partial raster buffers do not match their allocation",
        ));
    }
    let local_x = playback_rect.x() - content_rect.x();
    let local_y = playback_rect.y() - content_rect.y();
    if local_x < 0
        || local_y < 0
        || playback_rect.width() < 0
        || playback_rect.height() < 0
        || local_x + playback_rect.width() > allocation_size.width()
        || local_y + playback_rect.height() > allocation_size.height()
    {
        return Err(io::Error::other(
            "partial raster playback rect exceeds its allocation",
        ));
    }
    let row_bytes = allocation_size.width() as usize * 4;
    let copy_bytes = playback_rect.width() as usize * 4;
    let first_byte = local_y as usize * row_bytes + local_x as usize * 4;
    for row in 0..playback_rect.height() as usize {
        let begin = first_byte + row * row_bytes;
        let end = begin + copy_bytes;
        destination[begin..end].copy_from_slice(&source[begin..end]);
    }
    Ok(())
}

impl RasterBuffer for RasterBufferSession {
    fn SupportsBackgroundThreadPriority(&self) -> bool {
        false
    }
    fn Playback(
        &mut self,
        engine: &dyn ITilePlaybackEngine,
        request: RasterPlayback<'_, '_>,
    ) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::other(
                "raster buffer cannot finish playback twice",
            ));
        }
        // Source zero-copy raster providers allocate a fixed resource size.
        // Edge tiles may cover a smaller content rect; RasterSource clips and
        // translates that rect into the full allocation below.
        // cc/raster/zero_copy_raster_buffer_provider.cc:108-123.
        let has_previous = self.resource_content_id != 0;
        let mut playback_rect = *request.content_rect;
        if has_previous {
            playback_rect.Intersect(*request.invalid_content_rect);
        }
        if playback_rect.IsEmpty() {
            return Err(io::Error::other("raster task has no dirty pixels"));
        }
        // The translated CPU backend can derive temporary saveLayer bounds
        // from the device clip. For a transparent source, a dirty-rect replay
        // can therefore produce different edge coverage from the original
        // full-tile raster. A one-tile-row layer is safe to repaint in place:
        // every pixel then comes from one playback context. Multi-row layers
        // and rounded backings with explicit replay regions keep Chromium's
        // preserved-pixel partial-raster path.
        if has_previous
            && request.source.requires_clear
            && request.source.FullReplaysForPartialRaster().is_empty()
            && request.source.size().height() <= request.content_rect.height()
        {
            playback_rect = *request.content_rect;
        }
        let trace_partial = std::env::var_os("RECHROM_TRACE_PARTIAL_RASTER").is_some();
        if trace_partial {
            eprintln!(
                "partial-playback resource={} new={} old={} has_previous={} requires_clear={} content={:?} invalid={:?} playback={:?}",
                self.allocation.resource.0,
                request.new_content_id,
                self.resource_content_id,
                has_previous,
                request.source.requires_clear,
                request.content_rect,
                request.invalid_content_rect,
                playback_rect
            );
        }
        let storage = match self.previous.take() {
            Some(previous) => {
                let mut bytes = previous.pixels;
                if !has_previous {
                    // Full replay must also clear padding outside edge tiles.
                    bytes.fill(0);
                }
                bytes
            }
            None => self.allocation.pixels(pixel_len(self.allocation.size)?)?,
        };
        // cc/raster/zero_copy_raster_buffer_provider.cc:118-128. The dirty
        // intersection is the complete update, including unrelated changes
        // in the same tile. A rounded backing can require full-tile clip
        // context, but its bounds must never narrow the pixels we publish.
        let needs_full_replay = has_previous
            && playback_rect != *request.content_rect
            && request
                .source
                .FullReplaysForPartialRaster()
                .iter()
                .any(|replay| replay.replay_rect.Intersects(playback_rect));
        if trace_partial && has_previous {
            eprintln!(
                "partial-full-replay-playback hints={} selected={} playback={:?}",
                request.source.FullReplaysForPartialRaster().len(),
                needs_full_replay,
                playback_rect
            );
        }
        let content_rect = request.content_rect;
        let (mut pixels, raster_rect, preserved) = if needs_full_replay {
            let scratch = match self.allocation.pixels(storage.len()) {
                Ok(bytes) => bytes,
                Err(error) => return self.FinishFailedPlayback(error),
            };
            (scratch, content_rect, Some(storage))
        } else {
            (storage, &playback_rect, None)
        };
        let target = match TileTarget::new(
            self.allocation.size,
            self.allocation.format,
            &self.allocation.color_space,
            &mut pixels,
        ) {
            Ok(target) => target,
            Err(error) => return self.FinishFailedPlayback(error),
        };
        if let Err(error) = engine.Raster(
            RasterPlayback {
                invalid_content_rect: raster_rect,
                ..request
            },
            target,
        ) {
            return self.FinishFailedPlayback(error);
        }
        if let Some(mut storage) = preserved {
            if let Err(error) = CopyPlaybackRect(
                &mut storage,
                &pixels,
                self.allocation.size,
                content_rect,
                &playback_rect,
            ) {
                return self.FinishFailedPlayback(error);
            }
            pixels = storage;
        }
        self.Publish(pixels);
        Ok(())
    }
}

impl RasterBufferSession {
    fn Publish(&mut self, pixels: Vec<u8, MemoryAllocator>) {
        let opaque = pixels_opaque(&pixels);
        let pixels = Arc::new(HostMemoryResource {
            resource: self.allocation.resource,
            size: self.allocation.size,
            format: self.allocation.format,
            color_space: self.allocation.color_space.clone(),
            row_bytes: self.allocation.size.width() as usize * 4,
            pixels,
            opaque,
            tile_content: true,
        });
        let mut state = self
            .allocation
            .state
            .lock()
            .expect("raster allocation lock poisoned");
        state.pixels = Some(pixels);
        state.rasterizing = false;
        let point = self
            .allocation
            .release_counter
            .fetch_add(1, Ordering::Relaxed);
        self.allocation.completed.store(point, Ordering::Release);
        self.finished = true;
    }
}
// The cc::RasterBufferProvider operations of the software raster engine
// (cc/raster/zero_copy_raster_buffer_provider.cc).
impl RasterEngine {
    fn AcquireBufferForRaster(
        &self,
        id: ResourceId,
        size: Size,
        format: &SharedImageFormat,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> io::Result<RasterBufferSession> {
        let allocation = self.allocation(id)?;
        validate_pixel_format(format)?;
        if allocation.size != size || allocation.format != *format {
            return Err(io::Error::other(
                "raster metadata does not match shared image allocation",
            ));
        }
        let previous = {
            let mut state = allocation
                .state
                .lock()
                .expect("raster allocation lock poisoned");
            let previous = state.TakePixelsForWrite()?;
            state.rasterizing = true;
            previous
        };
        // cc/raster/zero_copy_raster_buffer_provider.cc:181-187. The pool
        // advances content IDs and accumulates damage even for busy resources.
        // Only the selected backing can supply pixels for the unchanged area.
        let has_previous = resource_content_id != 0
            && resource_content_id == previous_content_id
            && previous.as_ref().is_some_and(|pixels| pixels.tile_content);
        Ok(RasterBufferSession {
            allocation,
            previous,
            resource_content_id: if has_previous { resource_content_id } else { 0 },
            finished: false,
        })
    }

    fn Shutdown(&self) -> io::Result<()> {
        let mut allocations = self
            .0
            .allocations
            .lock()
            .expect("raster allocation index poisoned");
        if allocations
            .values()
            .filter_map(Weak::upgrade)
            .any(|allocation| {
                allocation
                    .state
                    .lock()
                    .expect("raster allocation lock poisoned")
                    .rasterizing
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "raster buffers must finish before shutdown",
            ));
        }
        allocations.retain(|_, allocation| allocation.strong_count() != 0);
        Ok(())
    }
}

impl RasterQueries for RasterEngine {
    fn ImageScaler(&self) -> Arc<dyn crate::IImageScaler> {
        self.0.components.scaler.clone()
    }
    fn CanPartialRasterIntoProvidedResource(&self) -> bool {
        true
    }

    fn IsResourceReadyToDraw(&self, id: ResourceId) -> bool {
        self.allocation(id).is_ok_and(|allocation| {
            let state = allocation
                .state
                .lock()
                .expect("raster allocation lock poisoned");
            !state.rasterizing && state.pixels.is_some()
        })
    }

    fn ImageDrag(&self) -> Arc<dyn crate::IImageDragEngine> {
        self.0.components.drag.ImageDrag()
    }
}

impl IRasterEngine for RasterEngine {
    fn Raster<'a>(&self, request: RasterRequest<'a, '_>) -> io::Result<RasterOutput<'a>> {
        let surfaces = &self.0.components.surfaces;
        let bitmap = match request {
            RasterRequest::AllocateTile {
                resource,
                size,
                format,
                color,
            } => {
                return self
                    .CreateSharedImage(resource, size, format, color)
                    .map(RasterOutput::SharedImage);
            }
            RasterRequest::AcquireTile {
                resource,
                size,
                format,
                resource_content_id,
                previous_content_id,
            } => {
                let writer = self.AcquireBufferForRaster(
                    resource,
                    size,
                    format,
                    resource_content_id,
                    previous_content_id,
                )?;
                return Ok(RasterOutput::TileBuffer(Box::new(writer)));
            }
            RasterRequest::Tile { buffer, playback } => {
                buffer.Playback(self.0.components.playback.as_ref(), playback)?;
                return Ok(RasterOutput::Complete);
            }
            // Software playback publishes synchronously. No GPU queue to flush.
            RasterRequest::WorkSubmitted => return Ok(RasterOutput::Complete),
            RasterRequest::Shutdown => {
                self.Shutdown()?;
                return Ok(RasterOutput::Complete);
            }
            RasterRequest::UiInfo(size) => {
                return Ok(RasterOutput::UiInfo(surfaces.MakeN32Premul(size)))
            }
            RasterRequest::UiBitmap => {
                return Ok(RasterOutput::UiBitmap(surfaces.NewSourceBitmap()))
            }
            RasterRequest::UiSurface { info, pixels } => {
                let surface = match pixels {
                    Some((pixels, row_bytes)) => surfaces.WrapPixels(info, pixels, row_bytes),
                    None => surfaces.RasterSurface(info),
                };
                return Ok(RasterOutput::UiSurface(surface));
            }
            RasterRequest::UiSharedImage {
                format,
                size,
                color,
                pixels,
                ..
            } => {
                return self
                    .CreateUiSharedImage(size, &format, color, pixels)
                    .map(RasterOutput::SharedImage);
            }
            RasterRequest::Bitmap(image) => {
                paint_canvas::ImageBitmapRespectingOrientation(image).map(Some)
            }
            RasterRequest::Document {
                record,
                width,
                height,
            } => paint_canvas::RasterizeDocumentImageBitmap(record, width, height).map(Some),
            RasterRequest::Resize {
                bitmap,
                width,
                height,
            } => paint_canvas::ResizeImageBitmap(bitmap, width, height).map(Some),
            RasterRequest::ImageDrag {
                source,
                scale,
                opacity,
            } => self
                .0
                .components
                .drag
                .RasterizeImageDrag(source, scale, opacity),
            RasterRequest::LinkDrag { size, scale, text } => self
                .0
                .components
                .drag
                .RasterizeLinkDragImage(size, scale, text),
            RasterRequest::RecordDrag {
                record,
                layout_size,
                paint_offset,
                scale,
                opacity,
                snapshots,
            } => self.0.components.drag.RasterizeDragImageRecord(
                record,
                layout_size,
                paint_offset,
                scale,
                opacity,
                snapshots,
            ),
        }?;
        Ok(RasterOutput::Bitmap(bitmap))
    }

    fn Query(&self) -> &dyn RasterQueries {
        self
    }

    /// VideoResourceUpdater's immutable export boundary. The Viz resource id
    /// names the actual multiplanar SharedImage allocation; no RGBA tile or
    /// second resource table is introduced for video frames.
    fn CreateImmutableVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<RasterTransferableResource> {
        let shared_image = self.CreateImmutableVideoSharedImage(frame)?;
        Ok(RasterTransferableResource {
            id: shared_image.RasterAllocationId(),
            sync_token: shared_image.creation_sync_token(),
            shared_image,
            source: RasterResourceSource::Video,
            synchronization_type: RasterSynchronizationType::SyncToken,
        })
    }
}

#[cfg(test)]
mod video_tests {
    use super::*;
    use image_resource::{
        ImageOrientation, VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace,
        VideoFrameResource, VideoPixelFormat, VideoTransferFunction,
    };

    fn frame(width: u32, height: u32) -> VideoFrameResource {
        let y_stride = width as usize;
        let uv_stride = (width as usize).div_ceil(2) * 2;
        VideoFrameResource {
            width,
            height,
            orientation: ImageOrientation::kDefault,
            format: VideoPixelFormat::Nv12,
            color_space: VideoColorSpace {
                primaries: VideoColorPrimaries::Bt709,
                transfer: VideoTransferFunction::Bt709Apple,
                matrix: VideoColorMatrix::Bt709,
                range: VideoColorRange::Limited,
            },
            y_stride,
            uv_stride,
            y_plane: Arc::new(vec![16; y_stride * height as usize]),
            uv_plane: Arc::new(vec![128; uv_stride * (height as usize).div_ceil(2)]),
        }
    }

    #[test]
    fn partial_raster_reuses_only_the_selected_backing() {
        let engine = RasterEngine::new(91, Default::default(), Default::default());
        let size = Size::new(2, 2);
        let format = SinglePlaneFormat::RGBA_8888;
        let create = |id| {
            engine
                .CreateSharedImage(
                    ResourceId(id),
                    size,
                    &format,
                    &RasterColorSpace::CreateSRGB(),
                )
                .unwrap()
        };
        let first = create(1);
        let second = create(2);
        let acquire = |image: &RasterSharedImage, content, previous| {
            engine.AcquireBufferForRaster(
                image.RasterAllocationId(),
                size,
                &format,
                content,
                previous,
            )
        };
        let bytes = [7; 16].to_vec_in(MemoryAllocator::default());
        let ptr = bytes.as_ptr();
        acquire(&first, 0, 0).unwrap().Publish(bytes);

        let reader = first.RasterReadLease().unwrap();
        assert!(matches!(acquire(&first, 4, 4), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
        let fresh = acquire(&second, 0, 4).unwrap();
        assert_eq!(fresh.resource_content_id, 0);
        assert!(fresh.previous.is_none());
        drop(fresh);
        drop(reader);

        let partial = acquire(&first, 4, 4).unwrap();
        assert_eq!(partial.resource_content_id, 4);
        assert_eq!(partial.previous.as_ref().unwrap().pixels.as_ptr(), ptr);
        drop(partial);
        // Abandoning a full raster must restore the prior publication too.
        assert_eq!(acquire(&first, 0, 5).unwrap().resource_content_id, 0);
        assert!(first.RasterReadLease().is_some());
        drop(first.MapRasterWrite().unwrap());
        assert_eq!(acquire(&first, 4, 4).unwrap().resource_content_id, 0);
    }

    #[test]
    fn raster_pixels_live_only_as_long_as_the_image_or_its_readers() {
        let engine = RasterEngine::new(92, Default::default(), Default::default());
        let size = Size::new(1, 1);
        let format = SinglePlaneFormat::RGBA_8888;
        let image = engine
            .CreateSharedImage(
                ResourceId(1),
                size,
                &format,
                &RasterColorSpace::CreateSRGB(),
            )
            .unwrap();
        let id = image.RasterAllocationId();
        engine
            .AcquireBufferForRaster(id, size, &format, 0, 0)
            .unwrap()
            .Publish([9; 4].to_vec_in(MemoryAllocator::default()));
        let reader = image.RasterReadLease().unwrap();
        let weak = Arc::downgrade(&reader);
        drop(image);
        assert!(engine.allocation(id).is_err());
        assert_eq!(weak.strong_count(), 1);
        drop(reader);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn partial_copy_changes_only_playback_pixels() {
        let size = Size::new(4, 3);
        let mut destination = vec![7; pixel_len(size).unwrap()];
        let source = (0..destination.len())
            .map(|byte| byte as u8)
            .collect::<Vec<_>>();
        CopyPlaybackRect(
            &mut destination,
            &source,
            size,
            &Rect::FromXYWH(10, 20, 4, 3),
            &Rect::FromXYWH(11, 21, 2, 1),
        )
        .unwrap();

        for pixel in 0..12 {
            let bytes = pixel * 4..pixel * 4 + 4;
            if pixel == 5 || pixel == 6 {
                assert_eq!(destination[bytes.clone()], source[bytes]);
            } else {
                assert_eq!(destination[bytes], [7; 4]);
            }
        }
    }

    #[test]
    fn immutable_video_shared_image_preserves_odd_nv12_planes_and_color() {
        let engine = RasterEngine::new(91, Default::default(), Default::default());
        let frame = frame(3, 3);
        let image = engine.CreateImmutableVideoSharedImage(&frame).unwrap();
        let lease = image.RasterReadLease().unwrap();
        assert_eq!(lease.format().plane_config(), PlaneConfig::kY_UV);
        assert_eq!(lease.format().subsampling(), Subsampling::k420);
        assert_eq!(lease.color_space().transfer, ColorTransferId::Bt709Apple);
        let mapped = MapVideoResourceForRead(lease.as_ref()).unwrap();
        assert_eq!(mapped.size, Size::new(3, 3));
        assert_eq!(mapped.y_stride, 3);
        assert_eq!(mapped.uv_stride, 4);
        assert_eq!(mapped.y_plane.as_ptr(), frame.y_plane.as_ptr());
        assert_eq!(mapped.uv_plane.as_ptr(), frame.uv_plane.as_ptr());
    }

    #[test]
    fn invalid_video_plane_lengths_are_rejected() {
        let engine = RasterEngine::new(92, Default::default(), Default::default());
        let mut frame = frame(2, 2);
        frame.uv_plane = Arc::new(vec![128]);
        assert!(engine.CreateImmutableVideoSharedImage(&frame).is_err());
    }

    #[test]
    fn immutable_video_export_is_one_video_transferable_resource() {
        let engine = RasterEngine::new(93, Default::default(), Default::default());
        let resource = engine
            .CreateImmutableVideoTransferableResource(&frame(4, 2))
            .unwrap();
        assert_ne!(resource.id, ResourceId::default());
        assert_eq!(resource.id, resource.shared_image.RasterAllocationId());
        assert_eq!(resource.source, RasterResourceSource::Video);
        assert_eq!(
            resource.synchronization_type,
            RasterSynchronizationType::SyncToken
        );
        assert!(resource.sync_token.verified_flush);
    }

    #[test]
    fn ordinary_shared_image_preserves_descriptor_color_space_in_read_lease() {
        let engine = RasterEngine::new(94, Default::default(), Default::default());
        let color_space = RasterColorSpace::CreateDisplayP3();
        let image = engine
            .CreateSharedImage(
                ResourceId(7),
                Size::new(2, 2),
                &SinglePlaneFormat::RGBA_8888,
                &color_space,
            )
            .unwrap();
        let mut mapping = image.clone().MapRasterWrite().unwrap();
        mapping.bytes_mut().fill(255);
        drop(mapping);
        assert_eq!(image.RasterReadLease().unwrap().color_space(), color_space);
    }

    #[test]
    fn ui_shared_image_preserves_requested_color_space() {
        let engine = RasterEngine::new(95, Default::default(), Default::default());
        let color_space = RasterColorSpace::CreateDisplayP3();
        let image = engine
            .CreateUiSharedImage(
                Size::new(1, 1),
                &SinglePlaneFormat::BGRA_8888,
                &color_space,
                None,
            )
            .unwrap();
        let mapping = image.clone().MapRasterWrite().unwrap();
        drop(mapping);
        assert_eq!(image.RasterReadLease().unwrap().color_space(), color_space);
    }
}
