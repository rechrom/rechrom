//! The draw-property walk's content-rect borrow builders over the resident
//! RenderSurfaceImpl and the host's surface facets. The surface class and its
//! render-pass context live in compositor_layers.
#![allow(unused_imports)]
pub use compositor_layers::runtime::surface::*;
use compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
use crate::cc::trees::layer_tree_impl::services::ResourceId;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use compositor_tile::occlusion::SkMatrix;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use compositor_layers::cc::layers::render_surface_impl::services::RenderSurfaceServices;
use crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState;
use crate::cc::layers::render_surface_impl::PropertyTrees;
use crate::cc::layers::render_surface_impl::RenderPass;
use crate::cc::layers::render_surface_impl::RenderSurfaceImpl;
use crate::cc::layers::render_surface_impl::SurfaceContentContext;
use crate::cc::layers::render_surface_impl::SurfaceQueries;
use crate::cc::layers::render_surface_impl::Transform;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use crate::CompositorTypes;
use std::collections::BTreeSet;


/// The impl tree's resident layer list (LayerTreeImpl::layer_list_).
pub type ImplLayerList = crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>;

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
impl crate::cc::trees::layer_tree_impl::services::LayerTreeRenderSurface for RenderSurfaceImpl {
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


impl crate::cc::trees::layer_tree_host_impl::services::HostDrawSurface for RenderSurfaceImpl {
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

impl crate::cc::trees::layer_tree_host_impl::services::HostScrollRenderSurface
    for RenderSurfaceImpl
{
    fn DrawableContentRect(&self, trees: &PropertyTrees) -> RectF {
        self.DrawableContentRectForPropertyTrees(trees)
    }
}
