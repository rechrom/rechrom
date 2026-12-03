//! The draw-property walk's content-rect borrow builders over the resident
//! RenderSurfaceImpl and the host's surface facets. The surface class and its
//! render-pass context live in compositor_layers.
#![allow(unused_imports)]
pub use compositor_layers::runtime::surface::*;
use crate::{
    adapter::{
        damage_context::DamageSurface,
        draw_property::ViewTransitionToken,
        geometry::{Rect, RectF, Size, SizeF, Vector2dF},
        input_types::ElementId,
        layer_impl::LayerImplOwner,
        layer_tree_impl::{LayerTreeId, LayerTreeLayerList, ResourceId},
        occlusion::{OcclusionRenderSurface, SkBlendMode, SkMatrix},
        property_types::ViewTransitionElementResourceId,
        render_surface_impl::RenderSurfaceServices,
    },
    cc::{
        debug::layer_tree_debug_state::LayerTreeDebugState,
        layers::{
            render_surface_impl::{
                PropertyTrees, RenderPass, RenderSurfaceImpl, SurfaceContentContext,
                SurfaceQueries, Transform,
            },
        },
        trees::layer_tree_settings::LayerTreeSettings,
    },
    CompositorTypes,
};
use std::collections::BTreeSet;


/// The impl tree's resident layer list (LayerTreeImpl::layer_list_).
pub type ImplLayerList = crate::runtime::owner_types::LayerList;

impl RenderPassLayers for ImplLayerList {
    fn LayerById(&self, id: i32) -> Option<&super::layer::CompositorLayer> {
        LayerTreeLayerList::LayerById(self, id)
    }
    fn LayerByElementId(&self, element: ElementId) -> Option<&super::layer::CompositorLayer> {
        LayerTreeLayerList::LayerByElementId(self, element)
    }
}

/// Call-scoped borrow builders for the content-rect steps of the draw-property
/// walk (cc/trees/draw_property_utils.cc:1002-1006,1043-1059). The selected
/// real Box remains resident in its slot; the rest of the effect tree is lent
/// read-only beside it. All policy executes in the canonical source.
pub fn CalculateContentRect(
    trees: &mut PropertyTrees,
    id: i32,
    maximum: i32,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableWithQueries(id)
        .expect("source resident surface");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name this actual surface"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.CalculateContentRectFromAccumulatedContentRect(maximum, &context);
}
pub fn AccumulateLayer(
    trees: &mut PropertyTrees,
    id: i32,
    layer: i32,
    tokens: &BTreeSet<ViewTransitionToken>,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableWithQueries(id)
        .expect("source resident surface");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name this actual surface"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.AccumulateContentRectFromContributingLayer(layer, tokens, &context);
}
pub fn AccumulateSurface(
    trees: &mut PropertyTrees,
    id: i32,
    contributor_id: i32,
    tokens: &BTreeSet<ViewTransitionToken>,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, contributor, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableAndOtherWithQueries(id, contributor_id)
        .expect("source resident target and contributor");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name actual target"
    );
    assert_eq!(
        contributor.EffectTreeIndex(),
        contributor_id,
        "reserved identity must name actual contributor"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.AccumulateContentRectFromContributingRenderSurface(contributor, tokens, &context);
}

// Source: cc/layers/render_surface_impl.h:188,261; cc/trees/layer_tree_impl.cc:1176-1181.
impl crate::adapter::layer_tree_impl::LayerTreeRenderSurface for RenderSurfaceImpl {
    fn SetOcclusionInContentSpace(&mut self, occlusion: crate::cc::trees::occlusion::Occlusion<Transform>) {
        self.set_occlusion_in_content_space(&occlusion);
    }
    fn AncestorPropertyChanged(&self, trees: &PropertyTrees) -> bool {
        self.AncestorPropertyChangedForPropertyTrees(trees)
    }
    fn NoteAncestorPropertyChanged(&mut self) {
        RenderSurfaceImpl::NoteAncestorPropertyChanged(self);
    }
}


impl crate::adapter::layer_tree_host_impl::HostDrawSurface for RenderSurfaceImpl {
    fn GetDamageRect(&self) -> Rect {
        RenderSurfaceImpl::GetDamageRect(self)
    }
    fn contributes_to_drawn_surface(&self) -> bool {
        RenderSurfaceImpl::contributes_to_drawn_surface(self)
    }
    fn ViewTransitionElementResourceId(&self, trees: &PropertyTrees) -> ViewTransitionElementResourceId {
        *self.ViewTransitionElementResourceIdForPropertyTrees(trees)
    }
    fn CreateViewTransitionCaptureRenderPass(
        &self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        RenderSurfaceImpl::CreateViewTransitionCaptureRenderPass(self, tokens, c)
    }
    fn CreateRenderPass(
        &self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        RenderSurfaceImpl::CreateRenderPass(self, tokens, c)
    }
    fn render_pass_id(&self) -> super::frame::RenderPassId {
        RenderSurfaceImpl::render_pass_id(self)
    }
    fn view_transition_capture_render_pass_id(&self) -> super::frame::RenderPassId {
        RenderSurfaceImpl::view_transition_capture_render_pass_id(self)
    }
    fn HasCopyRequest(&self, trees: &PropertyTrees) -> bool {
        self.HasCopyRequestForPropertyTrees(trees)
    }
    fn AppendQuads(
        &self,
        c: &crate::cc::layers::append_quads_context::AppendQuadsContext,
        target: &mut RenderPass,
        data: &mut crate::cc::layers::append_quads_data::AppendQuadsData<super::types::SurfaceId>,
        surface_context: &RenderPassContext<'_, '_>,
    ) {
        RenderSurfaceImpl::AppendQuads(self, c, target, data, surface_context)
    }
    fn draw_transform(&self) -> &Transform {
        RenderSurfaceImpl::draw_transform(self)
    }
}

impl crate::adapter::layer_tree_host_impl::HostScrollRenderSurface
    for RenderSurfaceImpl
{
    fn DrawableContentRect(&self, trees: &PropertyTrees) -> RectF {
        self.DrawableContentRectForPropertyTrees(trees)
    }
}
