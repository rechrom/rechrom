//! Live tree siblings and external Viz/gfx/tracing capabilities for LayerImpl.
//! The resident base stores only LayerTreeId. These borrows never escape a call.
#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId;
use crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use layerize_commit::property_types::MaskFilterInfo;
use layerize_commit::push_properties::MainLayerImplTree;
use crate::cc::{
    debug::layer_tree_debug_state::LayerTreeDebugState, layers::layer_impl::LayerImpl,
    trees::layer_tree_settings::LayerTreeSettings,
};
/// Native generated cc::mojom::LayerType identity (cc/mojom/layer_type.mojom:8-24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerType {
    kLayer,
    kSolidColor,
    kTexture,
    kSurface,
    kPicture,
    kTileDisplay,
    kMirror,
    kHeadsUpDisplay,
    kUIResource,
    kNinePatch,
    kSolidColorScrollbar,
    kPaintedScrollbar,
    kNinePatchThumbScrollbar,
    kVideo,
    kViewTransitionContent,
}
/// Source cc/layers/layer_impl.cc:133-137 TRACE_EVENT_INSTANT/TerminatingFlow.
/// This capability may retain only the external trace sink and native IDs. It
/// must not hold Layer/tree/host or expose a general logger/owner lookup.
// Kept: embedder service (two impls: the layer DeletionTrace and the facade sink).
pub trait LayerImplDeletionTrace {
    fn LayerDeleted(&self, layer_id: i32, stable_id: i32);
}
// Kept: LayerImpl::layer_tree_impl() upward call; four impls in compositor_trees.
pub trait LayerImplReadTree: MainLayerImplTree {
    fn id(&self) -> LayerTreeId;
    fn IsActiveTree(&self) -> bool;
    fn TreesInVizInClientProcess(&self) -> bool;
    fn IsCCSlimmingEnabled(&self) -> bool;
    fn property_trees(&self) -> &PropertyTreesFor;
    fn settings(&self) -> &LayerTreeSettings;
    fn debug_state(&self) -> &LayerTreeDebugState;
    fn device_scale_factor(&self) -> f32;
    fn max_texture_size(&self) -> i32;
    fn current_page_scale_factor(&self) -> f32;
    fn LifecycleAllowsPropertyTreeAccess(&self) -> bool;
}
// Kept: LayerImpl::layer_tree_impl() upward call; two impls in compositor_trees.
pub trait LayerImplTree: LayerImplReadTree {
    fn ResourceIdForUIResource(&self, _id: crate::cc::layers::layer_impl::layer_tree_impl::UIResourceId) -> ResourceId {
        ResourceId::default()
    }
    fn GetUIResourceSize(&self, _id: crate::cc::layers::layer_impl::layer_tree_impl::UIResourceId) -> Size {
        Size::default()
    }
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor;
    fn AddLayerShouldPushProperties(&mut self, layer_id: i32);
    fn set_needs_update_draw_properties(&mut self);
}
/// ScrollTree callbacks also need the actual selected receiver and remaining
/// storage. Picture/property-only contexts do not claim this unrelated ability.
// Kept: LayerImpl::layer_tree_impl() upward call (ScrollTree callbacks into
// LayerTreeImpl, implemented in compositor_trees).
pub trait LayerImplScrollTree: LayerImplTree {
    fn ScrollTreeScrollBy(
        &mut self,
        current: &mut dyn crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeCurrentReceiver,
        node_id: i32,
        scroll: Vector2dF,
    ) -> Vector2dF;
    fn DidUpdateScrollOffset(
        &mut self,
        current: &mut dyn crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeCurrentReceiver,
        element: ElementId,
        pushed: bool,
    );
}
pub struct LayerImplScrollContext<'a> {
    pub tree: &'a mut dyn LayerImplScrollTree,
}
/// Only the source's live readonly tree queries. No service or mutable owner
/// is lent when native CopyPropertiesTo reads its source allocation.
pub struct LayerImplReadContext<'a> {
    pub tree: &'a dyn LayerImplReadTree,
}
// Kept: embedder service. The process-global sequence numbers, trace and
// histogram sinks, resource validation and gfx helpers every LayerImpl class
// (LayerImpl, TileBasedLayerImpl, PictureLayerImpl) calls; the compositor
// facade injects its one implementation (CpuPictureLayerServices).
pub trait LayerImplServices {
    // TileBasedLayerImpl: UMA_HISTOGRAM_COUNTS_100(
    // "Compositing.Renderer.CheckerboardedTiles").
    fn CheckerboardTrace(&self, missing_tile_count: i32);
    // PictureLayerImpl services.
    fn AllocateTilingSetId(
        &mut self,
    ) -> crate::cc::tiles::raster_tile_priority_queue::PictureLayerTilingSetId;
    fn ComputeRasterTranslateForExternalScale(&self) -> bool;
    fn MissedLCPCandidateImageDeadline(&self, missed: bool);
    fn SetTileIDRef(
        &self,
        tile: compositor_tile::tile_types::TileTraceId,
        value: &mut crate::runtime::host::TraceValue,
        name: &str,
    );
    fn IsUsingRawDraw(&self) -> bool;
    fn RawDrawTileSizeFactor(&self) -> f64;
    // LayerImpl services.
    fn NextStableIdSequenceValue(&self) -> i32;
    fn DeletionTrace(&self) -> crate::runtime::types::DeletionTrace;
    fn TraceElement(&self, event: &str, element: ElementId);
    fn ValidateResource(&self, resource: ResourceId);
    fn NewTracedValueJSON(&self) -> crate::runtime::host::TraceValue;
    fn ScaleToCeiledSize(&self, size: Size, scale: f32) -> Size;
    fn TryComputeTransform2dScaleComponents(&self, transform: &layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>) -> Option<Vector2dF>;
    fn ComputeApproximateMaxScale(&self, transform: &layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>) -> f32;
}
pub struct LayerImplContext<'a> {
    pub tree: &'a mut dyn LayerImplTree,
    pub services: &'a mut dyn LayerImplServices,
}
// Kept: two impls (the layer TraceValue and the facade trace value).
pub trait LayerImplTraceValue: layerize_commit::property_types::PropertyTrace {
    fn MakeDictIntoImplicitSnapshotWithCategory(
        &mut self,
        category: &str,
        base_type: &str,
        layer_type: &str,
        stable_id: i32,
    );
    fn ElementIdInto(&mut self, element: ElementId);
    fn ToFormattedJSON(&self) -> String;
}


/// Native LayerImpl* points to the actual most-derived owned layer. This pure
/// same-package projection exposes its resident base without an owner lookup.
// Kept: four impls (LayerImpl and its most-derived owners).
pub trait LayerImplOwner {
    fn impl_base(&self) -> &LayerImpl;
    fn impl_base_mut(&mut self) -> &mut LayerImpl;
}
impl LayerImplOwner for LayerImpl {
    fn impl_base(&self) -> &LayerImpl {
        self
    }
    fn impl_base_mut(&mut self) -> &mut LayerImpl {
        self
    }
}

// The concrete PushDirtyProperties target context is only the current live
// tree/services split. This projection returns the source frame number directly
// from the same resident target tree, without retaining an owner reference.
impl LayerImplContext<'_> {
    pub fn ReadContext(&self) -> LayerImplReadContext<'_> {
        LayerImplReadContext { tree: self.tree }
    }
}
impl MainLayerImplTree for LayerImplContext<'_> {
    fn source_frame_number(&self) -> i32 {
        self.tree.source_frame_number()
    }
}

/// Only the resident bookkeeping touched by source SetNeedsPushProperties and
/// NoteLayerPropertyChanged. ScrollTree callbacks can borrow these disjoint
/// leaves while the same property's ScrollTree itself is executing.
// Kept: split-borrow facet of the selected tree (several impls: LayerImplContext,
// ScrollbarLayerImplContext, GeometryContext, LayerTreeGeometryContext,
// PictureTilePushContext, ResourcePush).
pub trait LayerImplPushContext {
    fn id(&self) -> LayerTreeId;
    fn IsActiveTree(&self) -> bool;
    fn TreesInVizInClientProcess(&self) -> bool;
    fn IsCCSlimmingEnabled(&self) -> bool;
    fn AddLayerShouldPushProperties(&mut self, id: i32);
    fn set_needs_update_draw_properties(&mut self);
}
impl LayerImplPushContext for LayerImplContext<'_> {
    fn id(&self) -> LayerTreeId {
        self.tree.id()
    }
    fn IsActiveTree(&self) -> bool {
        self.tree.IsActiveTree()
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.tree.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.tree.IsCCSlimmingEnabled()
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.tree.AddLayerShouldPushProperties(id)
    }
    fn set_needs_update_draw_properties(&mut self) {
        self.tree.set_needs_update_draw_properties()
    }
}
