//! The cc/trees/layer_tree_impl.h values and the facets a LayerImpl calls on
//! its owning tree (Chromium's LayerImpl::layer_tree_impl() returns the
//! concrete LayerTreeImpl; here the tree lives in the package above, so each
//! call LayerImpls make on it is one small trait the tree implements).
#![allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use compositor_input::input_types::ElementId;
use layerize_commit::property_tree_services::PropertyTreeCopyOutputRequest;
use layerize_commit::property_tree_services::PropertyTreeRenderSurface;
use layerize_commit::property_types::PropertyPath;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::cc::{
    input::scrollbar::ScrollbarOrientation,
    trees::property_tree::PropertyTrees,
};

pub use compositor_draw::Color4f;
pub use compositor_tree::LayerTreeHostId;
pub use compositor_tree::LayerTreeId;
pub use layerize_commit::values::{
    OverlayTransform, PropertyChangeForcesCommitCriteria, UIResourceId, UnguessableToken,
};
pub use compositor_input::layer_selection_bound::{Selection, SelectionBoundType};

pub use crate::cc::layers::picture_layer_impl::ImageInvalidationResult;

/// The main LayerTreeHost's PropertyTrees (no render surfaces), as carried by
/// CommitState and read by the main layers during the commit.
pub use layerize_commit::MainPropertyTrees as MainPropertyTreesFor;
/// The impl LayerTreeImpl's cc::PropertyTrees: the shared trees plus the
/// EffectTree::render_surfaces_ only the impl side owns
/// (cc/trees/property_tree.h; EffectTree::operator= does not copy them,
/// property_tree.cc:1716-1723).
pub type PropertyTreesFor = PropertyTrees<
    layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>,
    paint_artifact::cc::paint::filter_operations::FilterOperations,
    layerize_commit::skia_region::SkPath,
    crate::cc::layers::render_surface_impl::RenderSurfaceImpl,
    viz_common::copy_output_request::CopyOutputRequest,
>;

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreePictureContext:
    crate::cc::layers::picture_layer_impl::context::PictureLayerReadContext
{
    fn WithPicture<Output>(
        &mut self,
        callback: impl FnOnce(&mut crate::cc::layers::picture_layer_impl::context::PictureLayerImplContext<'_>) -> Output,
    ) -> Output ;
}
/// Field-only, synchronous projections of the current split resident tree and
/// services. Implementations lend the real context inside the callback; they
/// never save owners, copy state, or perform LayerImpl policy here.
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeLayerContext: LayerTreePictureContext {
    fn RegisterScrollbar(&mut self, layer: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase);
    fn UnregisterScrollbar(&mut self, layer: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase);

    /// The same actual property trees used by this callback, never a cached view.
    fn WithScrollbarOpacity<Output>(
        &mut self,
        callback: impl FnOnce(
            &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarOpacityContext,
        ) -> Output,
    ) -> Output;
    fn PropertyTrees(&self) -> &PropertyTreesFor;
    fn WithBase<Output>(
        &mut self,
        callback: impl FnOnce(&mut crate::cc::layers::layer_impl::context::LayerImplContext<'_>) -> Output,
    ) -> Output ;
    fn WithScrollbar<Output>(
        &mut self,
        callback: impl FnOnce(
            &mut crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarLayerImplContext<'_>,
        ) -> Output,
    ) -> Output ;
}
/// Readonly source-tree borrows used by native pending-to-active property moves.
/// Source layer storage remains independently mutable; no tree state is copied.
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeSourceContext {
    fn WithBaseSource<Output>(
        &self,
        callback: impl FnOnce(&crate::cc::layers::layer_impl::context::LayerImplReadContext<'_>) -> Output,
    ) -> Output ;
    fn WithPictureSource<Output>(
        &self,
        callback: impl FnOnce(&crate::cc::layers::picture_layer_impl::context::PictureLayerSourceContext<'_>) -> Output,
    ) -> Output ;
}

// Source dependency: cc/layers/heads_up_display_layer.h:20-24,27-31.
#[derive(Clone, Copy, Debug)]
pub enum WebVitalMetricType {
    kLayoutShift,
    kInteractionContentfulPaint,
    kNavigationContentfulPaint,
}
#[derive(Clone, Copy, Debug)]
pub struct WebVitalsDebugRect {
    pub r#type: WebVitalMetricType,
    pub rect: Rect,
}
// Kept: stands for cc::HeadsUpDisplayLayerImpl (cc/layers/heads_up_display_layer_impl.h),
// a LayerImpl subclass that is not yet a CompositorLayer variant;
// CompositorLayer::AsHeadsUpDisplayLayer{,Mut} return None until it is
// translated. The one facet for every HUD call (LayerTreeImpl,
// LayerTreeHostImpl and DebugRectHistory).
pub trait LayerTreeHUD {
    fn IsAnimatingHUDContents(&self) -> bool;
    fn WebVitalsDebugRects(&self) -> &[WebVitalsDebugRect];
    fn ScreenSpaceTransform(
        &self,
        trees: &PropertyTreesFor,
    ) -> layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>;
    fn ClearWebVitalsDebugRects(&mut self);
}

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeScrollbarGeometry {
    fn is_overlay_scrollbar(&self) -> bool;
    fn thumb_thickness_scale_factor(&self) -> f32;
    fn SetThumbThicknessScaleFactor(
        &mut self,
        value: f32,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
    );
    fn orientation(&self) -> ScrollbarOrientation;
    fn SetCurrentPos(
        &mut self,
        value: f32,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
    );
    fn SetClipLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
    );
    fn SetScrollLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
    );
    fn SetVerticalAdjust(
        &mut self,
        value: f32,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
    );
}
// C6 (not folded yet): one impl, ScrollbarLayerImplBase (runtime/layer.rs).
// id, GetScrollbarAnimator and SetOverlayScrollbarLayerOpacityAnimated collide
// with inherent ScrollbarLayerImplBase methods of other signatures, so folding
// needs the compositor_trees call sites renamed.
pub trait LayerTreeScrollbar: LayerTreeScrollbarGeometry {
    fn id(&self) -> i32;
    fn scroll_element_id(&self) -> ElementId;

    fn GetScrollbarAnimator(
        &self,
        style: &dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle,
    ) -> ScrollbarAnimator;
    fn IsFluentOverlayScrollbarEnabled(
        &self,
        style: &dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle,
    ) -> bool;
    fn SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        opacity: f32,
        fade_out_animation: bool,
        c: &mut dyn crate::cc::layers::scrollbar_layer_impl_base::context::ScrollbarOpacityContext,
    );
    fn Opacity(&self, trees: &PropertyTreesFor) -> f32;
    fn has_find_in_page_tickmarks(&self) -> bool;
}

pub use compositor_animation::ElementListType;

<<<<<<< HEAD
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeSurfaceTransform {
    type Transform: Clone
        + Default
        + PartialEq
        + compositor_tree::geometry::Transform
        + compositor_tree::transform::PropertyTreeTransform;
}

=======
>>>>>>> main
pub use crate::cc::trees::layer_tree_settings::ScrollbarAnimator;
pub use compositor_resource::ResourceId;
pub use layerize_commit::values::UIResourceRequestType;

<<<<<<< HEAD
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeTransform:
    crate::cc::trees::draw_property_utils::draw_property::DrawTransform
    + Clone
    + Default
    + PartialEq
    + compositor_tree::geometry::Transform
{
    fn MapPoint3D(&self, point: layerize_commit::geometry::Point3F) -> layerize_commit::geometry::Point3F;
}
/// The impl-side bounds on the shared commit `CommitTypes::Transform`. Facets
/// that bind `LayerTreeTypes<Transform = T>` name this one bound so `T`
/// satisfies the impl family's supertrait requirement.
pub trait ImplTreeTransform: LayerTreeTransform {}
impl<T: LayerTreeTransform> ImplTreeTransform for T {}
=======
>>>>>>> main
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScrollbarLayerHandle {
    pub object_identity: usize,
    pub layer_id: i32,
}
pub type ScrollbarSet = std::collections::BTreeSet<ScrollbarLayerHandle>;
pub use crate::cc::layers::scroll_hit_test_rect::ScrollHitTestRect;

/// Explicit receiver of a source LayerImpl -> owning-tree synchronous callback.
/// The receiver stays in its original resident slot; the remaining-storage view
/// cannot resolve that slot without this live argument.
// C6 (not folded yet): one impl, LayerImplCurrentReceiver in layer_impl.rs.
// compositor_trees stores it as dyn in CurrentScrollStore; the concrete type
// needs a second lifetime there (&mut is invariant).
pub trait LayerTreeCurrentReceiver {
    fn id(&self) -> i32;
    fn WithScrollbarGeometry(
        &mut self,
        callback: &mut dyn FnMut(&mut dyn LayerTreeScrollbarGeometry),
    );
}

// Source: cc/trees/layer_tree_impl.h:966-969.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarLayerIds {
    pub horizontal: i32,
    pub vertical: i32,
}
impl Default for ScrollbarLayerIds {
    fn default() -> Self {
        Self {
            horizontal: -1,
            vertical: -1,
        }
    }
}
