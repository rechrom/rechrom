//! The concrete cc impl-side types. Chromium names one class per value
//! (cc::LayerImpl, cc::LayerTreeImpl, cc::RenderSurfaceImpl, gfx::Transform,
//! ...); these aliases name the one Rust type for each, so the translated
//! layers and LayerTreeImpl work on concrete classes with no type family.
//! The commit values are the main family's (cc/trees/commit_state.h names one
//! concrete type per value); the impl side adds only the LayerImpl owners.
use super::{
    geometry,
    layer::CompositorLayer,
    paint,
    types::CpuCompositorTypes,
};
use crate::runtime::skia::SkRegion;
use crate::{
    adapter::layer_impl::LayerImplContext,
    cc::{
        layers::{
            layer::LayerBorrow,
            layer_collections::{self, LayerStorageRemaining, OwnedLayerImplList},
            layer_impl::LayerImpl,
            painted_scrollbar_layer_impl::PaintedScrollbarLayerImpl,
            picture_layer_impl::PictureLayerImpl,
            scrollbar_layer_impl_base::{ScrollbarLayerImplBase, ScrollbarLayerImplOwner},
            solid_color_layer_impl::SolidColorLayerImpl,
            solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl,
            surface_layer_impl::SurfaceLayerImpl,
        },
        trees::{
            commit_state::ThreadUnsafeCommitState,
            layer_tree_impl::{LayerTreeContext, LayerTreeImpl},
        },
    },
};
use layerize_commit::{push_properties::PushPropertiesTypes, CommitTypes, MainFamily};

/// The CPU/Skia marker the not-yet-concrete families of the other compositor
/// packages (frame data, tiles, host) are still implemented on.
type Cpu = CpuCompositorTypes<SkRegion>;

/// The facet traits the deleted type-family bounds used to bring into scope
/// for method calls on the concrete types above. Underscore imports only: no
/// names are introduced, so glob-importing this module cannot shadow types.
pub mod traits {
    pub use crate::adapter::layer_impl::{
        LayerImplDeletionTrace as _, LayerImplDrawQuad as _, LayerImplNodeId as _,
        LayerImplOwner as _, LayerImplPushContext as _, LayerImplRenderPass as _,
        LayerImplSharedQuadState as _, LayerImplTraceValue as _, LayerImplTransform as _,
    };
    pub use crate::adapter::layer_tree_impl::{
        LayerTreeCommitState as _, LayerTreeLayerContext as _, LayerTreeLayerList as _,
        LayerTreeLayerStorage as _, LayerTreeMutatorHost as _, LayerTreePictureContext as _,
        LayerTreePictureLayer as _, LayerTreeRemainingStorage as _, LayerTreeRenderSurface as _,
        LayerTreeScrollbar as _, LayerTreeScrollbarGeometry as _, LayerTreeSelectionBound as _,
        LayerTreeSourceContext as _, LayerTreeSurfaceTransform as _,
        LayerTreeSynchronizer as _, LayerTreeTransform as _, LayerTreeUIResourceRequest as _,
        LayerTreeUnsafeCommitState as _, LayerTreeViewTransitionRequest as _,
        SwapPromise as _,
    };
    pub use crate::adapter::picture_layer_impl::{
        PictureDiscardableImageMap as _, PictureDisplayItemList as _,
        PictureDisplayItemListFor as _, PicturePaintWorkletInput as _, PictureRasterSource as _,
        PictureRenderPass as _,
    };
    pub use crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryStyle as _;
    pub use crate::adapter::solid_color_layer_impl::SolidColorRenderPass as _;
    pub use crate::adapter::surface_layer_impl::SurfaceRenderPass as _;
    pub use crate::adapter::tile_based_layer_impl::{
        TileBasedLayerContext as _, TileBasedRenderPass as _, TileBasedSharedQuadState as _,
    };
    pub use crate::adapter::{
        draw_property::{DrawFilters as _, DrawSurface as _, DrawTransform as _},
        occlusion::OcclusionTransform as _,
        paint_worklet::PaintWorkletInput as _,
        property_tree::PropertyTreeRenderSurface as _,
        region_backend::SkRegionBackend as _,
        scrollbar::ScrollbarTransform as _,
    };
    pub use compositor_tile::picture_layer_tiling_types::TilingRasterSource as _;
    pub use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner as _;
}
// --- Commit values (layerize_commit::CommitFamily). ---------------------------
pub type Main = MainFamily;
pub type Transform = <MainFamily as CommitTypes>::Transform;
pub type RegionBackend = <MainFamily as CommitTypes>::RegionBackend;
pub type UIResourceBitmap = <MainFamily as CommitTypes>::UIResourceBitmap;
pub type Filters = <MainFamily as CommitTypes>::Filters;
pub type Path = <MainFamily as CommitTypes>::Path;
pub type CopyOutputRequest = <MainFamily as CommitTypes>::CopyOutputRequest;
pub type DisplayColorSpaces = <MainFamily as CommitTypes>::DisplayColorSpaces;
pub type LocalSurfaceId = <MainFamily as CommitTypes>::LocalSurfaceId;
pub type SurfaceRange = <MainFamily as CommitTypes>::SurfaceRange;
pub type SwapPromise = <MainFamily as CommitTypes>::SwapPromise;
pub type CompositorFrameMetadata = <MainFamily as CommitTypes>::CompositorFrameMetadata;
pub type UIResourceRequest = <MainFamily as CommitTypes>::UIResourceRequest;
pub type PresentationCallback = <MainFamily as CommitTypes>::PresentationCallback;
pub type SuccessfulPresentationCallback =
    <MainFamily as CommitTypes>::SuccessfulPresentationCallback;
pub type EventMetrics = <MainFamily as CommitTypes>::EventMetrics;
pub type DelegatedInkMetadata = <MainFamily as CommitTypes>::DelegatedInkMetadata;
pub type ViewTransitionRequest = <MainFamily as CommitTypes>::ViewTransitionRequest;
pub type CommitState = crate::cc::trees::commit_state::CommitState<MainFamily>;
pub type UnsafeCommitState = ThreadUnsafeCommitState<MainFamily>;

// --- Values main Layer::PushPropertiesTo pushes. ------------------------------
pub type NodeId = <MainFamily as PushPropertiesTypes>::NodeId;
pub type RegionCaptureBounds = <MainFamily as PushPropertiesTypes>::RegionCaptureBounds;
pub type TrackedElementRects = <MainFamily as PushPropertiesTypes>::TrackedElementRects;
pub type FilterQuality = <MainFamily as PushPropertiesTypes>::FilterQuality;
pub type DynamicRangeLimit = <MainFamily as PushPropertiesTypes>::DynamicRangeLimit;

// --- Resident LayerImpl owners (cc/layers, cc/trees/layer_tree_impl.h). -------
/// The most-derived resident LayerImpl (a closed set of cc subclasses).
pub type Layer = CompositorLayer;
pub type PictureLayer = PictureLayerImpl;
pub type ScrollbarLayer = ScrollbarLayerImplBase;
/// cc::RenderSurfaceImpl, owned by the impl EffectTree::render_surfaces_.
pub type RenderSurface = crate::cc::layers::render_surface_impl::RenderSurfaceImpl;
/// cc::LayerTreeImpl::layer_list_ (OwnedLayerImplList).
pub type LayerList = OwnedLayerImplList<CompositorLayer>;
pub type LayerStorage<'a> = layer_collections::LayerStorage<'a, CompositorLayer>;
pub type LayerRemaining<'a> = LayerStorageRemaining<'a, CompositorLayer>;
pub type LayerContext<'a> = super::layer_context::FullLayerContext<'a>;
pub type PictureLayerContext<'a> = super::layer_context::PictureContext<'a>;
pub type LayerSourceContext<'a> = super::layer_context::SourceContext<'a>;
pub type Synchronizer = crate::cc::trees::tree_synchronizer::TreeSynchronizer;
pub type LayerTraceValue = super::host::TraceValue;
pub type SharedQuadState = super::frame::SharedQuadState<geometry::Transform<SkRegion>>;
pub type DrawQuad = super::frame::DrawQuad<paint::ContentDisplayItemList<SkRegion>>;
pub type DeletionTrace = super::types::DeletionTrace;

// --- Owners LayerTreeImpl reaches through LayerTreeHostImpl. ------------------
pub type DamageContext<'a> = super::draw::DamageContext<'a>;
pub type DrawContext<'a> = super::draw::DrawContext<'a>;
pub type OcclusionContext<'a> = super::draw::OcclusionContext<'a>;
pub type BeginMainFrameReason = super::input::BeginMainFrameReason;
pub type SelectionBound = super::metadata::SelectionBound;
pub type DecodingMode = crate::adapter::picture_layer_impl::PictureImageDecodingMode;
pub type Settings = crate::cc::trees::layer_tree_settings::LayerTreeSettings;
pub type DebugState = crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState;
pub type LayerTreeFrameSink = super::frame_sink::FrameSink;
pub type RasterContextProvider = super::host_owners::RasterContextProvider;
pub type ClientResourceProvider = super::host_owners::ClientResourceProvider;
pub type TileManager = crate::cc::tiles::tile_manager::TileManager;
pub type ImageDecodeCache = super::host_owners::ImageDecodeCache;
pub type ImageAnimationController =
    crate::cc::trees::image_animation_controller::ImageAnimationController;
pub type FrameSorter = super::host_owners::FrameSorter;
pub type MemoryHistory = crate::cc::resources::memory_history::MemoryHistory;
pub type DebugRectHistory = crate::cc::trees::debug_rect_history::DebugRectHistory;
pub type GlobalTileState = crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority;
pub type VideoFrameControllerClient = super::host_owners::VideoFrameControllerClient;
pub type MutatorHost = super::input::MutatorHost;
pub type TaskRunnerProvider = super::host_owners::TaskRunnerProvider;
pub type PaintWorkletTracker =
    crate::cc::trees::animated_paint_worklet_tracker::AnimatedPaintWorkletTracker;
pub type PaintImageId = crate::adapter::image_animation::PaintImageId;
pub type PrioritizedTile = crate::cc::tiles::prioritized_tile::PrioritizedTile;
pub type AnimatedImageDriverMap = crate::adapter::image_animation::AnimatedImageDriverMap;
pub type DisplayItemList = paint::ContentDisplayItemList<SkRegion>;
pub type ContentColorUsage = crate::adapter::layer_tree_host_impl::ContentColorUsage;
pub type TargetColorParams =
    crate::adapter::layer_tree_host_impl::HostTargetColorParams<super::resources::RasterColorSpace>;
pub type Tile = crate::cc::tiles::tile::Tile;

// --- cc/paint and cc/tiles values PictureLayerImpl names. ---------------------
pub type PaintRecord = paint::CpuPaintRecord<SkRegion>;
pub type PictureTargetColorParams = paint::TargetColorParams;
pub type DiscardableImageMap = paint::CpuDiscardableImageMap;
pub type RasterSource = paint::RasterSourceStorage<SkRegion>;
pub type RasterTransform = paint::RasterTransform;
pub type DrawImage = paint::CpuDrawImage;
pub type PropertyKey = paint::WorkletPropertyKey;
pub type PropertyValue = paint::WorkletPropertyValue;
pub type Input = paint::CpuWorkletInput;
pub type PaintWorkletRecordMap = crate::adapter::picture_layer_impl::PaintWorkletRecordMap<
    paint::CpuWorkletInput,
    paint::CpuPaintRecord<SkRegion>,
>;
pub type ResourceId = crate::adapter::layer_tree_impl::ResourceId;

// --- viz frame values the layers append quads into. ---------------------------
pub type RenderPass = <Cpu as crate::adapter::frame_data::FrameDataTypes>::RenderPass;
pub type RenderPassId = <Cpu as crate::adapter::frame_data::FrameDataTypes>::RenderPassId;
pub type SurfaceId = <Cpu as crate::adapter::frame_data::FrameDataTypes>::SurfaceId;
pub type SharedQuadStateHandle =
    <Cpu as crate::adapter::frame_data::FrameDataTypes>::SharedQuadStateHandle;
pub type DrawQuadHandle = <Cpu as crate::adapter::frame_data::FrameDataTypes>::DrawQuadHandle;

// --- Most-derived construction (the C++ `new XLayerImpl` result is the
// owning LayerImpl pointer; here it is the closed CompositorLayer enum). ------
pub fn WrapLayerImpl(layer: LayerImpl) -> Layer {
    CompositorLayer::Base(layer)
}
pub fn WrapSolidColorLayerImpl(layer: SolidColorLayerImpl) -> Layer {
    CompositorLayer::SolidColor(layer)
}
pub fn WrapSurfaceLayerImpl(layer: SurfaceLayerImpl) -> Layer {
    CompositorLayer::Surface(layer)
}
pub fn WrapPictureLayerImpl(layer: PictureLayerImpl) -> Layer {
    CompositorLayer::Picture(layer)
}
pub fn WrapSolidColorScrollbarLayerImpl(layer: SolidColorScrollbarLayerImpl) -> Layer {
    CompositorLayer::SolidColorScrollbar(layer)
}
pub fn WrapPaintedScrollbarLayerImpl(layer: PaintedScrollbarLayerImpl) -> Layer {
    CompositorLayer::PaintedScrollbar(layer)
}

// viz::SurfaceRange's operations (components/viz/common/surfaces/surface_range.cc),
// one definition shared with the main half.
pub fn SurfaceRangeEnd(range: &SurfaceRange) -> SurfaceId {
    range.end
}
pub fn DefaultSurfaceRange() -> SurfaceRange {
    <MainFamily as layerize_commit::surface_range::SurfaceRangeTypes>::DefaultSurfaceRange()
}
pub fn SurfaceRangesEqual(a: &SurfaceRange, b: &SurfaceRange) -> bool {
    <MainFamily as layerize_commit::surface_range::SurfaceRangeTypes>::SurfaceRangesEqual(a, b)
}
pub fn SurfaceRangeIsValid(range: &SurfaceRange) -> bool {
    <MainFamily as layerize_commit::surface_range::SurfaceRangeTypes>::SurfaceRangeIsValid(range)
}

// --- Field splits of the resident LayerTreeImpl (layer_context.rs). ----------
pub use super::layer_context::{
    WithDetachedLayerContext, WithLayerContext, WithLayerImplContext, WithLayerSyncContext,
    WithPictureLayersContext,
};

pub fn MakeDamageContext<'a>(
    tree: &'a LayerTreeImpl,
    host: &'a dyn crate::adapter::layer_tree_impl::LayerTreeHost,
) -> DamageContext<'a> {
    super::draw::DamageContext::new(tree, host)
}
pub fn MakeDrawContext<'a>(
    state: crate::adapter::layer_tree_impl::LayerTreeDrawState<'a>,
    host: &'a mut dyn crate::adapter::layer_tree_impl::draw_host::LayerTreeDrawHost,
) -> DrawContext<'a> {
    super::draw::DrawContext::new(state, host)
}
pub fn MakeOcclusionContext<'a>(
    layers: &'a LayerList,
    trees: &'a crate::adapter::layer_tree_impl::PropertyTreesFor,
    surfaces: &'a [i32],
) -> OcclusionContext<'a> {
    super::draw::OcclusionContext::new(layers, trees, surfaces)
}

// The impl side reads the commit values the main family carries in their own
// types. Kept while the other compositor families still name these traits.
impl CommitTypes for Cpu {
    type Transform = <MainFamily as CommitTypes>::Transform;
    type RegionBackend = <MainFamily as CommitTypes>::RegionBackend;
    type UIResourceBitmap = <MainFamily as CommitTypes>::UIResourceBitmap;
    type Filters = <MainFamily as CommitTypes>::Filters;
    type Path = <MainFamily as CommitTypes>::Path;
    type CopyOutputRequest = <MainFamily as CommitTypes>::CopyOutputRequest;
    type DisplayColorSpaces = <MainFamily as CommitTypes>::DisplayColorSpaces;
    type LocalSurfaceId = <MainFamily as CommitTypes>::LocalSurfaceId;
    type SurfaceRange = <MainFamily as CommitTypes>::SurfaceRange;
    type SwapPromise = <MainFamily as CommitTypes>::SwapPromise;
    type CompositorFrameMetadata = <MainFamily as CommitTypes>::CompositorFrameMetadata;
    type UIResourceRequest = <MainFamily as CommitTypes>::UIResourceRequest;
    type PresentationCallback = <MainFamily as CommitTypes>::PresentationCallback;
    type SuccessfulPresentationCallback =
        <MainFamily as CommitTypes>::SuccessfulPresentationCallback;
    type EventMetrics = <MainFamily as CommitTypes>::EventMetrics;
    type DelegatedInkMetadata = <MainFamily as CommitTypes>::DelegatedInkMetadata;
    type ViewTransitionRequest = <MainFamily as CommitTypes>::ViewTransitionRequest;
}
impl PushPropertiesTypes for Cpu {
    type NodeId = <MainFamily as PushPropertiesTypes>::NodeId;
    type RegionCaptureBounds = <MainFamily as PushPropertiesTypes>::RegionCaptureBounds;
    type TrackedElementRects = <MainFamily as PushPropertiesTypes>::TrackedElementRects;
    type FilterQuality = <MainFamily as PushPropertiesTypes>::FilterQuality;
    type DynamicRangeLimit = <MainFamily as PushPropertiesTypes>::DynamicRangeLimit;
}
impl layerize_commit::surface_range::SurfaceRangeTypes for Cpu {
    fn DefaultSurfaceRange() -> Self::SurfaceRange {
        DefaultSurfaceRange()
    }
    fn SurfaceRangesEqual(a: &Self::SurfaceRange, b: &Self::SurfaceRange) -> bool {
        SurfaceRangesEqual(a, b)
    }
    fn SurfaceRangeIsValid(range: &Self::SurfaceRange) -> bool {
        SurfaceRangeIsValid(range)
    }
}
impl crate::adapter::render_surface_impl::RenderSurfaceTypes for Cpu {}

// --- Boundary 6 push targets: main Layer::PushPropertiesTo pushes into the
// most-derived LayerImpl (cc/layers/*_layer.cc PushPropertiesTo). ------------
impl layerize_commit::layers::scrollbar_layer_base::ScrollbarLayerImplTarget for CompositorLayer {
    fn scrollbar_orientation(&self) -> crate::cc::input::scrollbar::ScrollbarOrientation {
        self.AsScrollbarBase()
            .expect("native scrollbar target subtype")
            .orientation()
    }

    fn scrollbar_is_left_side_vertical(&self) -> bool {
        self.AsScrollbarBase()
            .expect("native scrollbar target subtype")
            .is_left_side_vertical_scrollbar()
    }

    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool, tree: &mut LayerImplContext<'_>) {
        self.AsScrollbarBaseMutable()
            .expect("native scrollbar target subtype")
            .SetHasFindInPageTickmarks(value, tree);
    }

    fn scrollbar_SetScrollElementId(
        &mut self,
        value: crate::adapter::input_types::ElementId,
        _tree: &mut LayerImplContext<'_>,
    ) {
        self.AsScrollbarBaseMutable()
            .expect("native scrollbar target subtype")
            .SetScrollElementIdForPropertyPush(value);
    }
}
impl layerize_commit::layers::painted_scrollbar_layer::PaintedScrollbarLayerImplTarget for CompositorLayer {
    fn painted_SetInternalContentsScaleAndBounds(
        &mut self,
        scale: f32,
        bounds: crate::adapter::geometry::Size,
    ) {
        painted_scrollbar(self).SetInternalContentsScaleAndBounds(scale, bounds);
    }
    fn painted_SetThumbUIResourceId(&mut self, id: crate::adapter::layer_tree_impl::UIResourceId) {
        painted_scrollbar(self).SetThumbUIResourceId(id);
    }
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32) {
        painted_scrollbar(self).SetScrollbarPaintedOpacity(opacity);
    }
    fn painted_SetTrackRect(&mut self, rect: crate::adapter::geometry::Rect) {
        painted_scrollbar(self).SetTrackRect(rect);
    }
    fn painted_SetMinimumThumbLength(&mut self, length: i32) {
        painted_scrollbar(self).SetMinimumThumbLength(length);
    }
    fn painted_SetThumbThickness(&mut self, thickness: i32) {
        painted_scrollbar(self).SetThumbThickness(thickness);
    }
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool) {
        painted_scrollbar(self)
            .scrollbar_base_mut()
            .set_is_overlay_scrollbar(is_overlay);
    }
}
/// Native static_cast to the PaintedScrollbarLayerImpl push target.
fn painted_scrollbar(layer: &mut CompositorLayer) -> &mut PaintedScrollbarLayerImpl {
    let CompositorLayer::PaintedScrollbar(layer) = layer else {
        panic!("native PaintedScrollbarLayerImpl target subtype")
    };
    layer
}
impl layerize_commit::layers::solid_color_scrollbar_layer::SolidColorScrollbarLayerImplTarget
    for CompositorLayer
{
    fn scrollbar_set_color(
        &mut self,
        color: crate::adapter::layer_tree_impl::Color4f,
        _tree: &mut LayerImplContext<'_>,
    ) {
        let CompositorLayer::SolidColorScrollbar(layer) = self else {
            panic!("native solid-color scrollbar target subtype")
        };
        layer.set_color(color);
    }
}
impl layerize_commit::layers::surface_layer::SurfaceLayerImplTarget for CompositorLayer {
    fn SurfaceSetRange(
        &mut self,
        range: SurfaceRange,
        deadline: Option<u32>,
        tree: &mut LayerImplContext<'_>,
    ) {
        let CompositorLayer::Surface(layer) = self else {
            panic!("native SurfaceLayerImpl target subtype")
        };
        layer.SetRange(range, deadline, tree);
    }

    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool, tree: &mut LayerImplContext<'_>) {
        let CompositorLayer::Surface(layer) = self else {
            panic!("native SurfaceLayerImpl target subtype")
        };
        layer.SetStretchContentToFillBounds(value, tree);
    }

    fn SurfaceSetIsReflection(&mut self, value: bool, tree: &mut LayerImplContext<'_>) {
        let CompositorLayer::Surface(layer) = self else {
            panic!("native SurfaceLayerImpl target subtype")
        };
        layer.SetIsReflection(value, tree);
    }
}

impl crate::adapter::tree_sync::SyncTypes for Cpu {
    type MainLayer = LayerBorrow;
    fn WithLayerImplFactory<Output>(
        tree: &mut LayerTreeImpl,
        context: &mut LayerTreeContext<'_>,
        callback: impl FnOnce(&mut dyn layerize_commit::layer_impl_factory::LayerImplFactory<CompositorLayer>) -> Output,
    ) -> Output {
        callback(&mut CpuLayerImplFactory { tree, context })
    }
}

/// The pending LayerTreeImpl lent to main Layer::CreateLayerImpl. Each method
/// runs the canonical most-derived LayerImpl::Create inside the tree's scoped
/// impl context, exactly as the source overrides call it.
pub(crate) struct CpuLayerImplFactory<'a, 'c> {
    pub(crate) tree: &'a mut LayerTreeImpl,
    pub(crate) context: &'a mut LayerTreeContext<'c>,
}
impl layerize_commit::layer_impl_factory::LayerImplFactory<CompositorLayer> for CpuLayerImplFactory<'_, '_> {
    // Source: cc/layers/layer.cc:1619-1622.
    fn CreateLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| LayerImpl::Create(tree_id, id, c))
    }
    // Source: cc/layers/picture_layer.cc:38-41.
    fn CreatePictureLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        CreateCpuPictureLayer(self.tree, self.context, id)
    }
    // Source: cc/layers/solid_color_layer.cc:14-17.
    fn CreateSolidColorLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SolidColorLayerImpl::Create(tree_id, id, c)
        })
    }
    // Source: cc/layers/surface_layer.cc SurfaceLayer::CreateLayerImpl.
    fn CreateSurfaceLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SurfaceLayerImpl::Create(tree_id, id, c)
        })
    }
    // Source: cc/layers/painted_scrollbar_layer.cc
    //         PaintedScrollbarLayer::CreateLayerImpl.
    fn CreatePaintedScrollbarLayer(
        &mut self,
        id: i32,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        left: bool,
    ) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            PaintedScrollbarLayerImpl::Create(tree_id, id, orientation, left, c)
        })
    }
    // Source: cc/layers/solid_color_scrollbar_layer.cc:16-21.
    fn CreateSolidColorScrollbarLayer(
        &mut self,
        id: i32,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        thumb_thickness: i32,
        track_start: i32,
        left: bool,
    ) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SolidColorScrollbarLayerImpl::Create(
                tree_id,
                id,
                orientation,
                thumb_thickness,
                track_start,
                left,
                c,
            )
        })
    }
}

/// Assembly entry to the canonical most-derived PictureLayerImpl constructor.
/// The current resident tree is field-split by the same source-backed factory
/// used during synchronization; no parallel layer owner or plan is produced.
pub fn CreateCpuPictureLayer(
    tree: &mut LayerTreeImpl,
    context: &mut LayerTreeContext<'_>,
    id: i32,
) -> Box<CompositorLayer> {
    let tree_id = tree.id;
    WithPictureLayersContext(tree, context.host, |_, context| {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        context.WithPicture(|context| PictureLayerImpl::Create(tree_id, id, context))
    })
}

/// Concrete native LayerImpl scroll entry with the same scoped current/rest
/// projection as property synchronization. Assembly lends the host callbacks
/// and diagnostics from its actual independent resident fields.
pub(crate) fn ScrollCpuLayer(
    tree: &mut LayerTreeImpl,
    host: &mut dyn crate::adapter::layer_tree_impl::mutation::LayerTreeScrollHost,
    debug: &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
    id: i32,
    delta: crate::adapter::geometry::Vector2dF,
) -> crate::adapter::geometry::Vector2dF {
    super::layer_context::WithLayerScrollContext(tree, host, debug, caps, id, |layer, c| {
        layer.ScrollBy(delta, c)
    })
}
pub(crate) fn SetCpuLayerScrollOffset(
    tree: &mut LayerTreeImpl,
    host: &mut dyn crate::adapter::layer_tree_impl::mutation::LayerTreeScrollHost,
    debug: &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
    id: i32,
    offset: crate::adapter::geometry::PointF,
) {
    super::layer_context::WithLayerScrollContext(tree, host, debug, caps, id, |layer, c| {
        layer.SetCurrentScrollOffset(offset, c)
    });
}
