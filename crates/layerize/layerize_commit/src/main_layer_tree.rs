//! The main cc::Layer tree as LayerTreeHostImpl::FinishCommit reads it inside
//! the protected commit sequence: the calls TreeSynchronizer makes on the
//! main LayerTreeHost's layers (cc/trees/tree_synchronizer.cc:66-100,
//! 155-169) and on ThreadUnsafeCommitState (cc/trees/commit_state.h:192-214).
//!
//! The main layer tree lives in `layerize_layer_tree`, above this crate; the
//! impl tree lives in the compositor, also above it. Chromium's
//! TreeSynchronizer names both concretely and dispatches through the virtual
//! Layer::CreateLayerImpl (cc/layers/layer.h:751-752) and the virtual
//! Layer::PushDirtyPropertiesTo under Layer::PushPropertiesTo
//! (cc/layers/layer.h:759,918; cc/layers/layer.cc:1583-1594). Here the main
//! side implements the traits below and the impl side calls them; neither
//! names the other's classes. The push target crosses this boundary as an
//! object-safe view (`DynMainLayerPushTarget`) of the impl LayerImpl and its
//! tree, and the created LayerImpl crosses back through `LayerImplFactorySlot`.
//!
//! Every main-layer read happens inside one borrowed main LayerContext while
//! the main thread is parked (cc/base/protected_sequence_synchronizer.h:
//! 19-41); no handle to a main layer escapes a callback.
use crate::{
    commit_state::{CommitState, ThreadUnsafeCommitState},
    geometry::{Rect, Size, Vector2dF},
    input_types::ElementId,
    layer_impl_factory::LayerImplFactory,
    main_callbacks::SynchronizationTrace,
    paint::{CpuFilterQuality, DynamicRangeLimit, NodeId, RasterSourceStorage},
    push_properties::{
        LayerDebugInfo, MainLayerImpl, MainLayerImplTree, MainLayerPushTarget,
        PaintedScrollbarLayerImplTarget, PictureLayerImplTarget, ScrollbarLayerImplTarget,
        SolidColorScrollbarLayerImplTarget, SurfaceLayerImplTarget,
    },
    skia_region::SkRegion,
    values::UIResourceId,
    viz_metadata::{RegionCaptureBounds, TrackedElementRects},
    MainPropertyTrees,
};
use compositor_tree::region::Region;
use compositor_values::{
    color4f::Color4f, hit_test_opaqueness::HitTestOpaqueness, scroll_hit_test_rect::ScrollHitTestRect,
    scrollbar::ScrollbarOrientation, surface_id::SurfaceRange,
    touch_action_region::TouchActionRegion,
};
use std::{cell::RefCell, sync::Arc};

/// The layer members of ThreadUnsafeCommitState (cc/trees/commit_state.h:
/// 211-213 `root_layer`, `layer_id_map`) as the impl half reads them without
/// a main LayerContext.
// Kept: boundary-6 main-layer tree (tree_synchronizer.cc). One
// implementation, the main LayerTreeHost's layer list in
// `layerize_layer_tree`; the impl half names it only as `dyn`.
pub trait CommitLayerList: Send + Sync {
    /// `unsafe_state.root_layer` tested for null
    /// (cc/trees/layer_tree_impl.cc:837 PullPropertyTreesFrom).
    fn HasRootLayer(&self) -> bool;
    /// Source: cc/trees/commit_state.h:204.
    fn num_layers(&self) -> usize;
}

/// One main cc::Layer during FinishCommit: the calls TreeSynchronizer makes
/// on it (cc/trees/tree_synchronizer.cc:30-37,81-89,163-167).
// Kept: boundary-6 main-layer tree (tree_synchronizer.cc). One
// implementation over the main Layer and its borrowed LayerContext.
pub trait CommitMainLayer {
    /// Source: cc/layers/layer.h `int id() const`.
    fn id(&self) -> i32;
    /// Source: cc/layers/layer.h:682-685; cc/layers/layer.cc:1300-1415.
    fn transform_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool;
    fn clip_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool;
    fn effect_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool;
    fn scroll_tree_index_is_valid(&self, trees: &MainPropertyTrees) -> bool;
    /// Source: cc/layers/layer.h:751-752 (virtual CreateLayerImpl). The
    /// created LayerImpl stays in `tree` (see LayerImplFactorySlot).
    fn CreateLayerImpl(&mut self, tree: &mut dyn LayerImplFactory<()>);
    /// Source: cc/layers/layer.h:759; cc/layers/layer.cc:1583-1594.
    fn PushPropertiesTo(&mut self, target: &mut dyn DynMainLayerPushTarget, commit: &mut CommitState);
}

impl dyn CommitMainLayer + '_ {
    /// `sync_layer->CreateLayerImpl(pending_tree)`
    /// (cc/trees/tree_synchronizer.cc:85) for the impl tree's own LayerImpl
    /// type.
    pub fn CreateLayerImplIn<L>(&mut self, tree: &mut dyn LayerImplFactory<L>) -> Box<L> {
        let mut slot = LayerImplFactorySlot::new(tree);
        self.CreateLayerImpl(&mut slot);
        slot.Take()
    }
    /// `source_layer->PushPropertiesTo(target_layer, commit_state)`
    /// (cc/trees/tree_synchronizer.cc:167) into the impl tree's own LayerImpl.
    pub fn PushPropertiesToTarget<'x, T: MainLayerPushTarget + 'x>(
        &mut self,
        target: &mut T,
        commit: &mut CommitState,
        impl_tree: &mut T::ImplContext<'x>,
    ) {
        self.PushPropertiesTo(&mut MainLayerPushTargetWithTree { target, tree: impl_tree }, commit);
    }
}

/// The main layer list of ThreadUnsafeCommitState with the main LayerContext
/// lent for one FinishCommit.
// Kept: boundary-6 main-layer tree (tree_synchronizer.cc). One
// implementation in `layerize_layer_tree`, lent by ProtectedCommitLease.
pub trait CommitMainLayerTree: SynchronizationTrace {
    /// Source: cc/trees/commit_state.h:204.
    fn num_layers(&self) -> usize;
    /// `for (const auto* layer : unsafe_state)`: the LayerListConstIterator
    /// walk from `root_layer` (cc/trees/commit_state.h:199-203;
    /// cc/trees/tree_synchronizer.cc:72,81).
    fn ForEachLayer(&mut self, callback: &mut dyn FnMut(&mut dyn CommitMainLayer));
    /// `unsafe_state.LayerById(id)`, CHECKed non-null
    /// (cc/trees/commit_state.h:205-208; cc/trees/tree_synchronizer.cc:163-164).
    fn WithLayerById(&mut self, id: i32, callback: &mut dyn FnMut(&mut dyn CommitMainLayer));
}

/// The main LayerTreeHost as ProtectedCommitLease reaches it: lends its
/// ThreadUnsafeCommitState and layer tree to FinishCommit
/// (cc/trees/proxy_impl.cc:868-899 ScheduledActionCommit ->
/// LayerTreeHostImpl::FinishCommit(commit_state, unsafe_state)).
// Kept: boundary-6 main-layer tree (tree_synchronizer.cc). One
// implementation over the main LayerTreeHost in `layerize_layer_tree`.
pub trait CommitMainHost {
    fn WithCommitContext(
        &mut self,
        callback: &mut dyn FnMut(&ThreadUnsafeCommitState, &mut dyn CommitMainLayerTree),
    );
}

/// Takes the impl layer `Layer::CreateLayerImpl` creates through the impl
/// tree's own factory, while the main layer sees an untyped factory.
pub struct LayerImplFactorySlot<'a, L> {
    factory: &'a mut dyn LayerImplFactory<L>,
    created: Option<Box<L>>,
}
impl<'a, L> LayerImplFactorySlot<'a, L> {
    pub fn new(factory: &'a mut dyn LayerImplFactory<L>) -> Self {
        Self { factory, created: None }
    }
    pub fn Take(self) -> Box<L> {
        self.created.expect("Layer::CreateLayerImpl created no LayerImpl")
    }
    fn Store(&mut self, layer: Box<L>) -> Box<()> {
        debug_assert!(self.created.is_none());
        self.created = Some(layer);
        Box::new(())
    }
}
impl<L> LayerImplFactory<()> for LayerImplFactorySlot<'_, L> {
    fn CreateLayer(&mut self, id: i32) -> Box<()> {
        let layer = self.factory.CreateLayer(id);
        self.Store(layer)
    }
    fn CreatePictureLayer(&mut self, id: i32) -> Box<()> {
        let layer = self.factory.CreatePictureLayer(id);
        self.Store(layer)
    }
    fn CreateSolidColorLayer(&mut self, id: i32) -> Box<()> {
        let layer = self.factory.CreateSolidColorLayer(id);
        self.Store(layer)
    }
    fn CreateSurfaceLayer(&mut self, id: i32) -> Box<()> {
        let layer = self.factory.CreateSurfaceLayer(id);
        self.Store(layer)
    }
    fn CreatePaintedScrollbarLayer(
        &mut self,
        id: i32,
        orientation: ScrollbarOrientation,
        is_left_side_vertical_scrollbar: bool,
    ) -> Box<()> {
        let layer = self.factory.CreatePaintedScrollbarLayer(
            id,
            orientation,
            is_left_side_vertical_scrollbar,
        );
        self.Store(layer)
    }
    fn CreateSolidColorScrollbarLayer(
        &mut self,
        id: i32,
        orientation: ScrollbarOrientation,
        thumb_thickness: i32,
        track_start: i32,
        is_left_side_vertical_scrollbar: bool,
    ) -> Box<()> {
        let layer = self.factory.CreateSolidColorScrollbarLayer(
            id,
            orientation,
            thumb_thickness,
            track_start,
            is_left_side_vertical_scrollbar,
        );
        self.Store(layer)
    }
}

/// The impl LayerImpl and its impl tree as one object-safe push target: the
/// `LayerImpl*` (with its `layer_tree_impl()`) Layer::PushPropertiesTo writes
/// (cc/layers/layer.cc:1510-1594 and the derived PushDirtyPropertiesTo
/// overrides). Each method is one MainLayerPushTarget setter without its
/// impl-tree argument.
// Kept: boundary-6 push target. One implementation,
// MainLayerPushTargetWithTree, over the compositor's LayerImpl.
pub trait DynMainLayerPushTarget {
    // MainLayerImplTree.
    fn source_frame_number(&mut self) -> i32;
    // MainLayerImpl (cc/layers/layer.cc:1510-1594).
    fn SetTransformTreeIndex(&mut self, index: i32);
    fn SetHasTransformNode(&mut self, value: bool);
    fn SetEffectTreeIndex(&mut self, index: i32);
    fn SetClipTreeIndex(&mut self, index: i32);
    fn SetScrollTreeIndex(&mut self, index: i32);
    fn SetElementId(&mut self, element: ElementId);
    fn SetBackgroundColor(&mut self, color: Color4f);
    fn SetSafeOpaqueBackgroundColor(&mut self, color: Color4f);
    fn SetBounds(&mut self, bounds: &Size);
    fn SetOffsetToTransformParent(&mut self, offset: Vector2dF);
    fn SetDrawsContent(&mut self, value: bool);
    fn SetHitTestOpaqueness(&mut self, value: HitTestOpaqueness);
    fn NoteLayerPropertyChanged(&mut self);
    fn SetTouchActionRegion(&mut self, value: &TouchActionRegion<Region<SkRegion>>);
    fn SetContentsOpaque(&mut self, value: bool);
    fn SetContentsOpaqueForText(&mut self, value: bool);
    fn SetShouldCheckBackfaceVisibility(&mut self, value: bool);
    fn LifecycleAllowsPropertyTreeAccess(&mut self) -> bool;
    fn UnionUpdateRect(&mut self, rect: &Rect);
    fn UpdateDebugInfo(&mut self, info: Option<&mut LayerDebugInfo<NodeId>>);
    fn SetFilterQuality(&mut self, value: CpuFilterQuality);
    fn SetDynamicRangeLimit(&mut self, value: DynamicRangeLimit);
    fn SetMainThreadScrollHitTestRegion(&mut self, value: &Region<SkRegion>);
    fn SetNonCompositedScrollHitTestRects(&mut self, value: &[ScrollHitTestRect]);
    fn SetCaptureBounds(&mut self, value: &RegionCaptureBounds);
    fn SetTrackedElementRects(&mut self, value: &TrackedElementRects);
    fn SetWheelEventHandlerRegion(&mut self, value: &Region<SkRegion>);
    fn SetCanvasChildId(&mut self, value: ElementId);
    fn ResetRareProperties(&mut self);
    fn SetNeedsPushProperties(&mut self, value: u8);
    // PictureLayerImplTarget (cc/layers/picture_layer.cc:43-74).
    fn set_has_non_animated_image_update_rect(&mut self);
    fn set_gpu_raster_max_texture_size(&mut self, size: Size);
    fn SetIsBackdropFilterMask(&mut self, value: bool);
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: Arc<RasterSourceStorage<SkRegion>>,
        invalidation: Region<SkRegion>,
    );
    fn set_should_batch_updated_tiles(&mut self);
    // ScrollbarLayerImplTarget (cc/layers/scrollbar_layer_base.cc:82-96).
    fn scrollbar_orientation(&mut self) -> ScrollbarOrientation;
    fn scrollbar_is_left_side_vertical(&mut self) -> bool;
    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool);
    fn scrollbar_SetScrollElementId(&mut self, value: ElementId);
    // PaintedScrollbarLayerImplTarget (cc/layers/painted_scrollbar_layer.cc:62-121).
    fn painted_SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size);
    fn painted_SetThumbUIResourceId(&mut self, id: UIResourceId);
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32);
    fn painted_SetTrackRect(&mut self, rect: Rect);
    fn painted_SetMinimumThumbLength(&mut self, length: i32);
    fn painted_SetThumbThickness(&mut self, thickness: i32);
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool);
    // SolidColorScrollbarLayerImplTarget (cc/layers/solid_color_scrollbar_layer.cc:94-103).
    fn scrollbar_set_color(&mut self, color: Color4f);
    // SurfaceLayerImplTarget (cc/layers/surface_layer.cc:184-215).
    fn SurfaceSetRange(&mut self, range: SurfaceRange, deadline: Option<u32>);
    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool);
    fn SurfaceSetIsReflection(&mut self, value: bool);
}

/// The impl side's LayerImpl with its tree context, viewed as a
/// DynMainLayerPushTarget for one Layer::PushPropertiesTo.
pub struct MainLayerPushTargetWithTree<'t, 'x, T: MainLayerPushTarget + 'x> {
    pub target: &'t mut T,
    pub tree: &'t mut T::ImplContext<'x>,
}
impl<'x, T: MainLayerPushTarget + 'x> DynMainLayerPushTarget
    for MainLayerPushTargetWithTree<'_, 'x, T>
{
    fn source_frame_number(&mut self) -> i32 {
        self.tree.source_frame_number()
    }
    fn SetTransformTreeIndex(&mut self, index: i32) {
        self.target.SetTransformTreeIndex(index, self.tree)
    }
    fn SetHasTransformNode(&mut self, value: bool) {
        self.target.SetHasTransformNode(value, self.tree)
    }
    fn SetEffectTreeIndex(&mut self, index: i32) {
        self.target.SetEffectTreeIndex(index, self.tree)
    }
    fn SetClipTreeIndex(&mut self, index: i32) {
        self.target.SetClipTreeIndex(index, self.tree)
    }
    fn SetScrollTreeIndex(&mut self, index: i32) {
        self.target.SetScrollTreeIndex(index, self.tree)
    }
    fn SetElementId(&mut self, element: ElementId) {
        self.target.SetElementId(element, self.tree)
    }
    fn SetBackgroundColor(&mut self, color: Color4f) {
        self.target.SetBackgroundColor(color, self.tree)
    }
    fn SetSafeOpaqueBackgroundColor(&mut self, color: Color4f) {
        self.target.SetSafeOpaqueBackgroundColor(color, self.tree)
    }
    fn SetBounds(&mut self, bounds: &Size) {
        self.target.SetBounds(bounds, self.tree)
    }
    fn SetOffsetToTransformParent(&mut self, offset: Vector2dF) {
        self.target.SetOffsetToTransformParent(offset, self.tree)
    }
    fn SetDrawsContent(&mut self, value: bool) {
        self.target.SetDrawsContent(value, self.tree)
    }
    fn SetHitTestOpaqueness(&mut self, value: HitTestOpaqueness) {
        self.target.SetHitTestOpaqueness(value, self.tree)
    }
    fn NoteLayerPropertyChanged(&mut self) {
        self.target.NoteLayerPropertyChanged(self.tree)
    }
    fn SetTouchActionRegion(&mut self, value: &TouchActionRegion<Region<SkRegion>>) {
        self.target.SetTouchActionRegion(value, self.tree)
    }
    fn SetContentsOpaque(&mut self, value: bool) {
        self.target.SetContentsOpaque(value, self.tree)
    }
    fn SetContentsOpaqueForText(&mut self, value: bool) {
        self.target.SetContentsOpaqueForText(value, self.tree)
    }
    fn SetShouldCheckBackfaceVisibility(&mut self, value: bool) {
        self.target.SetShouldCheckBackfaceVisibility(value, self.tree)
    }
    fn LifecycleAllowsPropertyTreeAccess(&mut self) -> bool {
        self.target.LifecycleAllowsPropertyTreeAccess(self.tree)
    }
    fn UnionUpdateRect(&mut self, rect: &Rect) {
        self.target.UnionUpdateRect(rect, self.tree)
    }
    fn UpdateDebugInfo(&mut self, info: Option<&mut LayerDebugInfo<NodeId>>) {
        self.target.UpdateDebugInfo(info, self.tree)
    }
    fn SetFilterQuality(&mut self, value: CpuFilterQuality) {
        self.target.SetFilterQuality(value, self.tree)
    }
    fn SetDynamicRangeLimit(&mut self, value: DynamicRangeLimit) {
        self.target.SetDynamicRangeLimit(value, self.tree)
    }
    fn SetMainThreadScrollHitTestRegion(&mut self, value: &Region<SkRegion>) {
        self.target.SetMainThreadScrollHitTestRegion(value, self.tree)
    }
    fn SetNonCompositedScrollHitTestRects(&mut self, value: &[ScrollHitTestRect]) {
        self.target.SetNonCompositedScrollHitTestRects(value, self.tree)
    }
    fn SetCaptureBounds(&mut self, value: &RegionCaptureBounds) {
        self.target.SetCaptureBounds(value, self.tree)
    }
    fn SetTrackedElementRects(&mut self, value: &TrackedElementRects) {
        self.target.SetTrackedElementRects(value, self.tree)
    }
    fn SetWheelEventHandlerRegion(&mut self, value: &Region<SkRegion>) {
        self.target.SetWheelEventHandlerRegion(value, self.tree)
    }
    fn SetCanvasChildId(&mut self, value: ElementId) {
        self.target.SetCanvasChildId(value, self.tree)
    }
    fn ResetRareProperties(&mut self) {
        self.target.ResetRareProperties(self.tree)
    }
    fn SetNeedsPushProperties(&mut self, value: u8) {
        self.target.SetNeedsPushProperties(value, self.tree)
    }
    fn set_has_non_animated_image_update_rect(&mut self) {
        self.target.set_has_non_animated_image_update_rect()
    }
    fn set_gpu_raster_max_texture_size(&mut self, size: Size) {
        self.target.set_gpu_raster_max_texture_size(size, self.tree)
    }
    fn SetIsBackdropFilterMask(&mut self, value: bool) {
        self.target.SetIsBackdropFilterMask(value, self.tree)
    }
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: Arc<RasterSourceStorage<SkRegion>>,
        invalidation: Region<SkRegion>,
    ) {
        self.target.StageNewRasterSourceForCommit(source, invalidation)
    }
    fn set_should_batch_updated_tiles(&mut self) {
        self.target.set_should_batch_updated_tiles()
    }
    fn scrollbar_orientation(&mut self) -> ScrollbarOrientation {
        self.target.scrollbar_orientation()
    }
    fn scrollbar_is_left_side_vertical(&mut self) -> bool {
        self.target.scrollbar_is_left_side_vertical()
    }
    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool) {
        self.target.scrollbar_SetHasFindInPageTickmarks(value, self.tree)
    }
    fn scrollbar_SetScrollElementId(&mut self, value: ElementId) {
        self.target.scrollbar_SetScrollElementId(value, self.tree)
    }
    fn painted_SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size) {
        self.target.painted_SetInternalContentsScaleAndBounds(scale, bounds)
    }
    fn painted_SetThumbUIResourceId(&mut self, id: UIResourceId) {
        self.target.painted_SetThumbUIResourceId(id)
    }
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32) {
        self.target.painted_SetScrollbarPaintedOpacity(opacity)
    }
    fn painted_SetTrackRect(&mut self, rect: Rect) {
        self.target.painted_SetTrackRect(rect)
    }
    fn painted_SetMinimumThumbLength(&mut self, length: i32) {
        self.target.painted_SetMinimumThumbLength(length)
    }
    fn painted_SetThumbThickness(&mut self, thickness: i32) {
        self.target.painted_SetThumbThickness(thickness)
    }
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool) {
        self.target.painted_set_is_overlay_scrollbar(is_overlay)
    }
    fn scrollbar_set_color(&mut self, color: Color4f) {
        self.target.scrollbar_set_color(color, self.tree)
    }
    fn SurfaceSetRange(&mut self, range: SurfaceRange, deadline: Option<u32>) {
        self.target.SurfaceSetRange(range, deadline, self.tree)
    }
    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool) {
        self.target.SurfaceSetStretchContentToFillBounds(value, self.tree)
    }
    fn SurfaceSetIsReflection(&mut self, value: bool) {
        self.target.SurfaceSetIsReflection(value, self.tree)
    }
}

/// The push target the main Layer::PushPropertiesTo translations run on
/// (they are generic over MainLayerPushTarget): a DynMainLayerPushTarget
/// shared with its impl-tree half, `ErasedImplTree`. Each setter borrows the
/// target once; the two halves never borrow it at the same time.
pub struct ErasedPushTarget<'c, 't>(&'c ErasedPushCell<'t>);
/// The impl-tree half of ErasedPushTarget (`LayerImpl::layer_tree_impl()`).
pub struct ErasedImplTree<'c, 't>(&'c ErasedPushCell<'t>);
/// The one push target both halves share.
pub type ErasedPushCell<'t> = RefCell<&'t mut (dyn DynMainLayerPushTarget + 't)>;

impl<'c, 't> ErasedPushTarget<'c, 't> {
    /// The erased target and its tree half over one shared push target.
    pub fn new(cell: &'c ErasedPushCell<'t>) -> (Self, ErasedImplTree<'c, 't>) {
        (ErasedPushTarget(cell), ErasedImplTree(cell))
    }
    fn get(&self) -> std::cell::RefMut<'c, &'t mut (dyn DynMainLayerPushTarget + 't)> {
        self.0.borrow_mut()
    }
}
impl MainLayerImplTree for ErasedImplTree<'_, '_> {
    fn source_frame_number(&self) -> i32 {
        self.0.borrow_mut().source_frame_number()
    }
}
impl<'c, 't> MainLayerImpl for ErasedPushTarget<'c, 't> {
    type ImplContext<'b>
        = ErasedImplTree<'c, 't>
    where
        Self: 'b;
    fn SetTransformTreeIndex(&mut self, index: i32, _: &mut Self::ImplContext<'_>) {
        self.get().SetTransformTreeIndex(index)
    }
    fn SetHasTransformNode(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetHasTransformNode(value)
    }
    fn SetEffectTreeIndex(&mut self, index: i32, _: &mut Self::ImplContext<'_>) {
        self.get().SetEffectTreeIndex(index)
    }
    fn SetClipTreeIndex(&mut self, index: i32, _: &mut Self::ImplContext<'_>) {
        self.get().SetClipTreeIndex(index)
    }
    fn SetScrollTreeIndex(&mut self, index: i32, _: &mut Self::ImplContext<'_>) {
        self.get().SetScrollTreeIndex(index)
    }
    fn SetElementId(&mut self, element: ElementId, _: &mut Self::ImplContext<'_>) {
        self.get().SetElementId(element)
    }
    fn SetBackgroundColor(&mut self, color: Color4f, _: &mut Self::ImplContext<'_>) {
        self.get().SetBackgroundColor(color)
    }
    fn SetSafeOpaqueBackgroundColor(&mut self, color: Color4f, _: &mut Self::ImplContext<'_>) {
        self.get().SetSafeOpaqueBackgroundColor(color)
    }
    fn SetBounds(&mut self, bounds: &Size, _: &mut Self::ImplContext<'_>) {
        self.get().SetBounds(bounds)
    }
    fn SetOffsetToTransformParent(&mut self, offset: Vector2dF, _: &mut Self::ImplContext<'_>) {
        self.get().SetOffsetToTransformParent(offset)
    }
    fn SetDrawsContent(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetDrawsContent(value)
    }
    fn SetHitTestOpaqueness(&mut self, value: HitTestOpaqueness, _: &mut Self::ImplContext<'_>) {
        self.get().SetHitTestOpaqueness(value)
    }
    fn NoteLayerPropertyChanged(&mut self, _: &mut Self::ImplContext<'_>) {
        self.get().NoteLayerPropertyChanged()
    }
    fn SetTouchActionRegion(
        &mut self,
        value: &TouchActionRegion<Region<SkRegion>>,
        _: &mut Self::ImplContext<'_>,
    ) {
        self.get().SetTouchActionRegion(value)
    }
    fn SetContentsOpaque(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetContentsOpaque(value)
    }
    fn SetContentsOpaqueForText(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetContentsOpaqueForText(value)
    }
    fn SetShouldCheckBackfaceVisibility(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetShouldCheckBackfaceVisibility(value)
    }
    fn LifecycleAllowsPropertyTreeAccess(&self, _: &mut Self::ImplContext<'_>) -> bool {
        self.get().LifecycleAllowsPropertyTreeAccess()
    }
    fn UnionUpdateRect(&mut self, rect: &Rect, _: &mut Self::ImplContext<'_>) {
        self.get().UnionUpdateRect(rect)
    }
    fn UpdateDebugInfo(
        &mut self,
        info: Option<&mut LayerDebugInfo<NodeId>>,
        _: &mut Self::ImplContext<'_>,
    ) {
        self.get().UpdateDebugInfo(info)
    }
    fn SetFilterQuality(&mut self, value: CpuFilterQuality, _: &mut Self::ImplContext<'_>) {
        self.get().SetFilterQuality(value)
    }
    fn SetDynamicRangeLimit(&mut self, value: DynamicRangeLimit, _: &mut Self::ImplContext<'_>) {
        self.get().SetDynamicRangeLimit(value)
    }
    fn SetMainThreadScrollHitTestRegion(
        &mut self,
        value: &Region<SkRegion>,
        _: &mut Self::ImplContext<'_>,
    ) {
        self.get().SetMainThreadScrollHitTestRegion(value)
    }
    fn SetNonCompositedScrollHitTestRects(
        &mut self,
        value: &[ScrollHitTestRect],
        _: &mut Self::ImplContext<'_>,
    ) {
        self.get().SetNonCompositedScrollHitTestRects(value)
    }
    fn SetCaptureBounds(&mut self, value: &RegionCaptureBounds, _: &mut Self::ImplContext<'_>) {
        self.get().SetCaptureBounds(value)
    }
    fn SetTrackedElementRects(&mut self, value: &TrackedElementRects, _: &mut Self::ImplContext<'_>) {
        self.get().SetTrackedElementRects(value)
    }
    fn SetWheelEventHandlerRegion(&mut self, value: &Region<SkRegion>, _: &mut Self::ImplContext<'_>) {
        self.get().SetWheelEventHandlerRegion(value)
    }
    fn SetCanvasChildId(&mut self, value: ElementId, _: &mut Self::ImplContext<'_>) {
        self.get().SetCanvasChildId(value)
    }
    fn ResetRareProperties(&mut self, _: &mut Self::ImplContext<'_>) {
        self.get().ResetRareProperties()
    }
    fn SetNeedsPushProperties(&mut self, value: u8, _: &mut Self::ImplContext<'_>) {
        self.get().SetNeedsPushProperties(value)
    }
}
impl PictureLayerImplTarget for ErasedPushTarget<'_, '_> {
    fn set_has_non_animated_image_update_rect(&mut self) {
        self.get().set_has_non_animated_image_update_rect()
    }
    fn set_gpu_raster_max_texture_size(&mut self, size: Size, _: &mut Self::ImplContext<'_>) {
        self.get().set_gpu_raster_max_texture_size(size)
    }
    fn SetIsBackdropFilterMask(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SetIsBackdropFilterMask(value)
    }
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: Arc<RasterSourceStorage<SkRegion>>,
        invalidation: Region<SkRegion>,
    ) {
        self.get().StageNewRasterSourceForCommit(source, invalidation)
    }
    fn set_should_batch_updated_tiles(&mut self) {
        self.get().set_should_batch_updated_tiles()
    }
}
impl ScrollbarLayerImplTarget for ErasedPushTarget<'_, '_> {
    fn scrollbar_orientation(&self) -> ScrollbarOrientation {
        self.get().scrollbar_orientation()
    }
    fn scrollbar_is_left_side_vertical(&self) -> bool {
        self.get().scrollbar_is_left_side_vertical()
    }
    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().scrollbar_SetHasFindInPageTickmarks(value)
    }
    fn scrollbar_SetScrollElementId(&mut self, value: ElementId, _: &mut Self::ImplContext<'_>) {
        self.get().scrollbar_SetScrollElementId(value)
    }
}
impl PaintedScrollbarLayerImplTarget for ErasedPushTarget<'_, '_> {
    fn painted_SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size) {
        self.get().painted_SetInternalContentsScaleAndBounds(scale, bounds)
    }
    fn painted_SetThumbUIResourceId(&mut self, id: UIResourceId) {
        self.get().painted_SetThumbUIResourceId(id)
    }
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32) {
        self.get().painted_SetScrollbarPaintedOpacity(opacity)
    }
    fn painted_SetTrackRect(&mut self, rect: Rect) {
        self.get().painted_SetTrackRect(rect)
    }
    fn painted_SetMinimumThumbLength(&mut self, length: i32) {
        self.get().painted_SetMinimumThumbLength(length)
    }
    fn painted_SetThumbThickness(&mut self, thickness: i32) {
        self.get().painted_SetThumbThickness(thickness)
    }
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool) {
        self.get().painted_set_is_overlay_scrollbar(is_overlay)
    }
}
impl SolidColorScrollbarLayerImplTarget for ErasedPushTarget<'_, '_> {
    fn scrollbar_set_color(&mut self, color: Color4f, _: &mut Self::ImplContext<'_>) {
        self.get().scrollbar_set_color(color)
    }
}
impl SurfaceLayerImplTarget for ErasedPushTarget<'_, '_> {
    fn SurfaceSetRange(
        &mut self,
        range: SurfaceRange,
        deadline: Option<u32>,
        _: &mut Self::ImplContext<'_>,
    ) {
        self.get().SurfaceSetRange(range, deadline)
    }
    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SurfaceSetStretchContentToFillBounds(value)
    }
    fn SurfaceSetIsReflection(&mut self, value: bool, _: &mut Self::ImplContext<'_>) {
        self.get().SurfaceSetIsReflection(value)
    }
}
