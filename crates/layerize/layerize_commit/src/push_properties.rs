//! The push target of the main/impl commit: the LayerImpl operations that
//! main Layer::PushPropertiesTo performs during LayerTreeHostImpl::FinishCommit
//! and the values it pushes. Moved from compositor/src/adapter/main_layer.rs
//! and compositor/src/cc/layers/layer.rs, which re-export them.
//! Source: cc/layers/layer.cc:1510-1622 (PushPropertiesTo, PushDirtyProperties,
//!         CreateLayerImpl); cc/layers/layer.h:63-80 (LayerDebugInfo).
use super::{
    paint::{CpuFilterQuality, DynamicRangeLimit, NodeId},
    skia_region::SkRegion,
    viz_metadata::{RegionCaptureBounds, TrackedElementRects},
    geometry::{Rect, Size, Vector2dF},
    paint::RasterSourceStorage,
    values::UIResourceId,
};
use compositor_values::color4f::Color4f;
use compositor_values::{scrollbar::ScrollbarOrientation, surface_id::SurfaceRange};
use std::sync::Arc;
use compositor_values::{
    hit_test_opaqueness::HitTestOpaqueness, input_types::ElementId,
    scroll_hit_test_rect::ScrollHitTestRect, touch_action_region::TouchActionRegion,
};
use compositor_tree::region::Region;

// Source: cc/layers/layer.h:63-80; cc/layers/layer.cc:84-86.
#[derive(Clone)]
pub struct LayerDebugInfo<N: Copy + Default> {
    pub name: String,
    pub owner_node_id: N,
    pub paint_count: i32,
    pub compositing_reasons: Vec<&'static str>,
    pub compositing_reason_ids: Vec<&'static str>,
    pub invalidations: Vec<Invalidation>,
}
// Source: cc/layers/layer.h:73-78.
#[derive(Clone)]
pub struct Invalidation {
    pub rect: Rect,
    pub reason: &'static str,
    pub client: String,
}
impl<N: Copy + Default> Default for LayerDebugInfo<N> {
    fn default() -> Self {
        Self {
            name: String::new(),
            owner_node_id: N::default(),
            paint_count: 0,
            compositing_reasons: Vec::new(),
            compositing_reason_ids: Vec::new(),
            invalidations: Vec::new(),
        }
    }
}

/// Default is the native empty singleton value (capture/tracked rects); it
/// never copies a nonempty resident payload.
// Kept: two implementations (viz_metadata region-capture and tracked rects).
pub trait LayerValue: Clone + Default + PartialEq + Send + Sync {
    fn IsEmpty(&self) -> bool;
}

/// Exact live LayerImpl operations consumed by cc/layers/layer.cc:1510-1622.
/// This boundary owns no LayerImpl state and makes no push decisions.
/// Scoped owner facet for the target resident LayerImpl. The implementing
/// borrow excludes that target layer; no whole tree/backpointer is retained.
/// The pushed values are the concrete cc types (cc::NodeId, cc::Region,
/// viz::RegionCaptureBounds, PaintFlags::FilterQuality, ...).
// Kept: boundary-6 push target. Implemented by the compositor's pending
// LayerImpl tree contexts, in a crate above this one.
pub trait MainLayerImplTree {
    fn source_frame_number(&self) -> i32;
}
/// The push target: the impl LayerImpl that Layer::PushPropertiesTo writes
/// and Layer::CreateLayerImpl allocates. The impl layer implements it; main
/// layers are generic over it (static dispatch, no per-setter indirection).
/// Chromium pushes into the concrete `LayerImpl*` (cc/layers/layer.cc:
/// 1510-1594); the crate split inverts that call through this trait.
// Kept: boundary-6 push target. Implemented by the compositor LayerImpl, in a
// crate above this one.
pub trait MainLayerImpl: Sized {
    /// Current impl-side tree/services borrow. Native Layer::PushDirtyProperties
    /// receives the actual target tree; an implementation must split its layer
    /// owner from the remaining resident tree fields before constructing this.
    /// Never retained by either main Layer or the target LayerImpl.
    type ImplContext<'a>: MainLayerImplTree
    where
        Self: 'a;
    fn SetTransformTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>);
    fn SetHasTransformNode(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>);
    fn SetEffectTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>);
    fn SetClipTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>);
    fn SetScrollTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>);
    fn SetElementId(&mut self, element: ElementId, impl_tree: &mut Self::ImplContext<'_>);
    fn SetBackgroundColor(&mut self, color: Color4f, impl_tree: &mut Self::ImplContext<'_>);
    fn SetSafeOpaqueBackgroundColor(&mut self, color: Color4f, impl_tree: &mut Self::ImplContext<'_>);
    fn SetBounds(&mut self, bounds: &Size, impl_tree: &mut Self::ImplContext<'_>);
    fn SetOffsetToTransformParent(&mut self, offset: Vector2dF, impl_tree: &mut Self::ImplContext<'_>);
    fn SetDrawsContent(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>);
    fn SetHitTestOpaqueness(&mut self, value: HitTestOpaqueness, impl_tree: &mut Self::ImplContext<'_>);
    fn NoteLayerPropertyChanged(&mut self, impl_tree: &mut Self::ImplContext<'_>);
    fn SetTouchActionRegion(
        &mut self,
        value: &TouchActionRegion<Region<SkRegion>>,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetContentsOpaque(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>);
    fn SetContentsOpaqueForText(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>);
    fn SetShouldCheckBackfaceVisibility(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>);
    fn LifecycleAllowsPropertyTreeAccess(&self, impl_tree: &mut Self::ImplContext<'_>) -> bool;
    fn UnionUpdateRect(&mut self, rect: &Rect, impl_tree: &mut Self::ImplContext<'_>);
    fn UpdateDebugInfo(
        &mut self,
        info: Option<&mut LayerDebugInfo<NodeId>>,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetFilterQuality(&mut self, value: CpuFilterQuality, impl_tree: &mut Self::ImplContext<'_>);
    fn SetDynamicRangeLimit(
        &mut self,
        value: DynamicRangeLimit,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetMainThreadScrollHitTestRegion(
        &mut self,
        value: &Region<SkRegion>,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetNonCompositedScrollHitTestRects(
        &mut self,
        value: &[ScrollHitTestRect],
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetCaptureBounds(
        &mut self,
        value: &RegionCaptureBounds,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetTrackedElementRects(
        &mut self,
        value: &TrackedElementRects,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetWheelEventHandlerRegion(
        &mut self,
        value: &Region<SkRegion>,
        impl_tree: &mut Self::ImplContext<'_>,
    );
    fn SetCanvasChildId(&mut self, value: ElementId, impl_tree: &mut Self::ImplContext<'_>);
    fn ResetRareProperties(&mut self, impl_tree: &mut Self::ImplContext<'_>);
    fn SetNeedsPushProperties(&mut self, value: u8, impl_tree: &mut Self::ImplContext<'_>);
}

// Push-target facets of the derived impl layers. Chromium's
// PushPropertiesTo overrides static_cast the `LayerImpl*` to their impl
// class; the compositor's one LayerImpl owner implements every facet.

/// The PictureLayerImpl setters PictureLayer::PushPropertiesTo calls
/// (cc/layers/picture_layer.cc:43-74).
// Kept: boundary-6 push target the compositor's LayerImpl implements.
pub trait PictureLayerImplTarget: MainLayerImpl {
    fn set_has_non_animated_image_update_rect(&mut self);
    fn set_gpu_raster_max_texture_size(&mut self, size: Size, tree: &mut Self::ImplContext<'_>);
    fn SetIsBackdropFilterMask(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: Arc<RasterSourceStorage<SkRegion>>,
        invalidation: Region<SkRegion>,
    );
    fn set_should_batch_updated_tiles(&mut self);
}
/// The ScrollbarLayerImplBase setters ScrollbarLayerBase::PushPropertiesTo
/// calls (cc/layers/scrollbar_layer_base.cc:82-96) on the resident push target.
// Kept: boundary-6 push target the compositor's LayerImpl implements.
pub trait ScrollbarLayerImplTarget: MainLayerImpl {
    fn scrollbar_orientation(&self) -> ScrollbarOrientation;
    fn scrollbar_is_left_side_vertical(&self) -> bool;
    fn scrollbar_SetHasFindInPageTickmarks(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn scrollbar_SetScrollElementId(&mut self, value: ElementId, tree: &mut Self::ImplContext<'_>);
}
/// The PaintedScrollbarLayerImpl setters that
/// PaintedScrollbarLayer::PushPropertiesTo calls
/// (cc/layers/painted_scrollbar_layer.cc:62-121 PushDirtyPropertiesTo), on the resident
/// push target. Implementors forward each call to the native setter.
// Kept: boundary-6 push target the compositor's LayerImpl implements.
pub trait PaintedScrollbarLayerImplTarget: ScrollbarLayerImplTarget {
    fn painted_SetInternalContentsScaleAndBounds(&mut self, scale: f32, bounds: Size);
    fn painted_SetThumbUIResourceId(&mut self, id: UIResourceId);
    fn painted_SetScrollbarPaintedOpacity(&mut self, opacity: f32);
    fn painted_SetTrackRect(&mut self, rect: Rect);
    fn painted_SetMinimumThumbLength(&mut self, length: i32);
    fn painted_SetThumbThickness(&mut self, thickness: i32);
    fn painted_set_is_overlay_scrollbar(&mut self, is_overlay: bool);
}
/// The SolidColorScrollbarLayerImpl setter
/// SolidColorScrollbarLayer::PushPropertiesTo calls
/// (cc/layers/solid_color_scrollbar_layer.cc:94-103).
// Kept: boundary-6 push target the compositor's LayerImpl implements.
pub trait SolidColorScrollbarLayerImplTarget: ScrollbarLayerImplTarget {
    fn scrollbar_set_color(&mut self, color: Color4f, tree: &mut Self::ImplContext<'_>);
}
/// The SurfaceLayerImpl setters SurfaceLayer::PushPropertiesTo calls
/// (cc/layers/surface_layer.cc:184-215 PushDirtyPropertiesTo).
// Kept: boundary-6 push target the compositor's LayerImpl implements.
pub trait SurfaceLayerImplTarget: MainLayerImpl {
    fn SurfaceSetRange(
        &mut self,
        range: SurfaceRange,
        deadline: Option<u32>,
        tree: &mut Self::ImplContext<'_>,
    );
    fn SurfaceSetStretchContentToFillBounds(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn SurfaceSetIsReflection(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
}
/// The LayerImpl a main Layer pushes into: every setter the Layer
/// PushPropertiesTo overrides call (cc/layers/layer.cc:1510-1594,
/// picture_layer.cc:43-74, painted_scrollbar_layer.cc:62-121, solid_color_scrollbar_layer.cc:94-103,
/// surface_layer.cc:184-215, scrollbar_layer_base.cc:82-96 PushDirtyPropertiesTo). Chromium's
/// overrides static_cast the `LayerImpl*` to their impl class; the impl
/// layer implements every facet.
// Kept: the union of the push-target facets the compositor's LayerImpl
// implements (one blanket impl); each facet is a separate cc class.
pub trait MainLayerPushTarget:
    PictureLayerImplTarget
    + PaintedScrollbarLayerImplTarget
    + SolidColorScrollbarLayerImplTarget
    + SurfaceLayerImplTarget
{
}
impl<T> MainLayerPushTarget for T where
    T: PictureLayerImplTarget
        + PaintedScrollbarLayerImplTarget
        + SolidColorScrollbarLayerImplTarget
        + SurfaceLayerImplTarget
{
}
