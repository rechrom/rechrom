//! The cc/trees/layer_tree_impl.h values and the facets a LayerImpl calls on
//! its owning tree (Chromium's LayerImpl::layer_tree_impl() returns the
//! concrete LayerTreeImpl; here the tree lives in the package above, so each
//! call LayerImpls make on it is one small trait the tree implements).
#![allow(unused_imports)]
use crate::traits::*;
use super::{
    geometry::{PointF, Rect, RectF, Size},
    input_types::ElementId,
    property_tree::{PropertyTreeCopyOutputRequest, PropertyTreeRenderSurface},
    property_types::{PropertyPath, ViewTransitionElementResourceId},
};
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
    super::picture_layer_impl::PictureLayerReadContext
{
    fn WithPicture<Output>(
        &mut self,
        callback: impl FnOnce(&mut super::picture_layer_impl::PictureLayerImplContext<'_>) -> Output,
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
            &mut dyn super::scrollbar_layer_impl_base::ScrollbarOpacityContext,
        ) -> Output,
    ) -> Output;
    fn PropertyTrees(&self) -> &PropertyTreesFor;
    fn WithBase<Output>(
        &mut self,
        callback: impl FnOnce(&mut super::layer_impl::LayerImplContext<'_>) -> Output,
    ) -> Output ;
    fn WithScrollbar<Output>(
        &mut self,
        callback: impl FnOnce(
            &mut super::scrollbar_layer_impl_base::ScrollbarLayerImplContext<'_>,
        ) -> Output,
    ) -> Output ;
}
/// Readonly source-tree borrows used by native pending-to-active property moves.
/// Source layer storage remains independently mutable; no tree state is copied.
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeSourceContext {
    fn WithBaseSource<Output>(
        &self,
        callback: impl FnOnce(&super::layer_impl::LayerImplReadContext<'_>) -> Output,
    ) -> Output ;
    fn WithPictureSource<Output>(
        &self,
        callback: impl FnOnce(&super::picture_layer_impl::PictureLayerSourceContext<'_>) -> Output,
    ) -> Output ;
}

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeHUD {
    fn IsAnimatingHUDContents(&self) -> bool;
}

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeScrollbarGeometry {
    fn is_overlay_scrollbar(&self) -> bool;
    fn thumb_thickness_scale_factor(&self) -> f32;
    fn SetThumbThicknessScaleFactor(
        &mut self,
        value: f32,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    );
    fn orientation(&self) -> ScrollbarOrientation;
    fn SetCurrentPos(
        &mut self,
        value: f32,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    );
    fn SetClipLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    );
    fn SetScrollLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    );
    fn SetVerticalAdjust(
        &mut self,
        value: f32,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    );
}
// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeScrollbar: LayerTreeScrollbarGeometry {
    fn id(&self) -> i32;
    fn scroll_element_id(&self) -> ElementId;

    fn GetScrollbarAnimator(
        &self,
        style: &dyn super::scrollbar_layer_impl_base::ScrollbarGeometryStyle,
    ) -> ScrollbarAnimator;
    fn IsFluentOverlayScrollbarEnabled(
        &self,
        style: &dyn super::scrollbar_layer_impl_base::ScrollbarGeometryStyle,
    ) -> bool;
    fn SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        opacity: f32,
        fade_out_animation: bool,
        c: &mut dyn super::scrollbar_layer_impl_base::ScrollbarOpacityContext,
    );
    fn Opacity(&self, trees: &PropertyTreesFor) -> f32;
    fn has_find_in_page_tickmarks(&self) -> bool;
}

pub use compositor_animation::ElementListType;

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeSurfaceTransform {
    type Transform: compositor_tile::occlusion::OcclusionTransform
        + compositor_tree::geometry::Transform
        + compositor_tree::transform::PropertyTreeTransform;
}

pub use crate::cc::trees::layer_tree_settings::ScrollbarAnimator;
pub use compositor_resource::ResourceId;
pub use layerize_commit::values::UIResourceRequestType;

// Kept: LayerImpl::layer_tree_impl() upward call
pub trait LayerTreeTransform:
    super::draw_property::DrawTransform
    + compositor_tile::occlusion::OcclusionTransform
    + compositor_tree::geometry::Transform
{
    fn MapPoint3D(&self, point: super::geometry::Point3F) -> super::geometry::Point3F;
}
/// The impl-side bounds on the shared commit `CommitTypes::Transform`. Facets
/// that bind `LayerTreeTypes<Transform = T>` name this one bound so `T`
/// satisfies the impl family's supertrait requirement.
pub trait ImplTreeTransform: LayerTreeTransform + super::scrollbar::ScrollbarTransform {}
impl<T: LayerTreeTransform + super::scrollbar::ScrollbarTransform> ImplTreeTransform for T {}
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
// Kept: LayerImpl::layer_tree_impl() upward call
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
