//! The LayerTreeImpl / LayerTreeHostImpl facets of the resident most-derived
//! LayerImpl owner. The CompositorLayer enum itself, its virtual dispatch and
//! its boundary-6 push targets live in compositor_layers.
#![allow(unused_imports)]
pub use compositor_layers::runtime::layer::*;

#[allow(unused_imports)]
use crate::traits::*;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::layers::layer_impl::LayerImpl;
use crate::cc::layers::painted_scrollbar_layer_impl::PaintedScrollbarLayerImpl;
use crate::cc::layers::picture_layer_impl::PictureLayerImpl;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner;
use crate::cc::layers::solid_color_layer_impl::SolidColorLayerImpl;
use crate::cc::layers::solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl;
use crate::cc::layers::surface_layer_impl::SurfaceLayerImpl;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerContext;
use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
use crate::cc::trees::layer_tree_impl::services::LayerTreePictureLayer;

impl LayerTreePictureLayer for PictureLayerImpl {
    fn IdentityForDestruction(&self) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId {
        self.identity()
    }
    fn TwinForDestruction(
        &self,
    ) -> Option<crate::cc::layers::picture_layer_impl::PictureLayerImplId> {
        PictureLayerImpl::TwinForDestruction(self)
    }
    fn ClearTwinForDestruction(
        &mut self,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId {
        PictureLayerImpl::ClearTwinForDestruction(self)
    }
    fn HasValidTilePriorities(
        &self,
        context: &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext,
    ) -> bool {
        self.HasValidTilePrioritiesWithReadContext(context)
    }
    fn AnnotateAnimatedImages(
        &self,
        map: &mut compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap,
        context: &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext,
    ) {
        self.AnnotateAnimatedImagesWithReadContext(map, context)
    }
    fn ResetRasterScale(&mut self) {
        PictureLayerImpl::ResetRasterScale(self)
    }
    fn UpdateTiles(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>) -> bool {
        context.WithPicture(|c| PictureLayerImpl::UpdateTiles(self, c))
    }
    fn ReleaseResources(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::ReleaseResources(self, c))
    }
    fn CommitPendingRasterSource(
        &mut self,
        updates: &mut Vec<i32>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    ) {
        context.WithPicture(|c| PictureLayerImpl::CommitPendingRasterSource(self, updates, c))
    }
    fn RegenerateDiscardableImageMap(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::RegenerateDiscardableImageMap(self, c))
    }
    fn InvalidateRegionForImages(
        &mut self,
        images: &std::collections::BTreeSet<compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    ) -> crate::cc::trees::layer_tree_impl::services::ImageInvalidationResult {
        context.WithPicture(|c| PictureLayerImpl::InvalidateRegionForImages(self, images, c))
    }
    fn InvalidateRasterInducingScrolls(
        &mut self,
        scrolls: &std::collections::BTreeSet<ElementId>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    ) {
        context.WithPicture(|c| PictureLayerImpl::InvalidateRasterInducingScrolls(self, scrolls, c))
    }
}

// Source: cc/layers/layer_impl.cc LayerImpl::CreateLayerImpl and its
// overrides, called by TreeSynchronizer at activation. The pending tree is
// lent to the most-derived constructor through its field-split contexts.
pub fn CreateLayerImpl(
    layer: &CompositorLayer,
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    c: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
) -> Box<CompositorLayer> {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    if let CompositorLayer::Picture(picture) = layer {
        crate::runtime::layer_context::WithPictureLayersContext(tree, c.host, |_, ctx| {
            ctx.WithPicture(|pc| picture.CreateLayerImpl(pc))
        })
    } else {
        crate::runtime::layer_context::WithLayerImplContext(tree, c, |id, ctx| match layer {
            CompositorLayer::Base(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::SolidColor(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::Surface(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::SolidColorScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::PaintedScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::Picture(_) => unreachable!("picture handled by native constructor above"),
        })
    }
}

use super::metadata::{TrackedElementFeature, TrackedElementRect};

// The LayerImpl virtuals LayerTreeHostImpl calls on the resident most-derived
// layer (cc/layers/layer_impl.h), dispatched over the CompositorLayer enum.
// The Picture subtype borrows this call's PictureContext.

pub type TrackedFlagIter<'a> =
    std::iter::Map<std::slice::Iter<'a, TrackedElementRect>, fn(&TrackedElementRect) -> bool>;
pub type TrackedListIter<'a> = std::iter::Flatten<
    std::option::IntoIter<
        std::iter::Map<
            std::collections::btree_map::Values<'a, TrackedElementFeature, Vec<TrackedElementRect>>,
            fn(&Vec<TrackedElementRect>) -> TrackedFlagIter<'_>,
        >,
    >,
>;
fn tracked_flag(rect: &TrackedElementRect) -> bool {
    rect.should_exclude_fixed_and_sticky_occlusions
}
fn tracked_flags(rects: &Vec<TrackedElementRect>) -> TrackedFlagIter<'_> {
    rects
        .iter()
        .map(tracked_flag as fn(&TrackedElementRect) -> bool)
}

// Tracked-element lists stay native; the caller iterates live borrowed flags.
pub fn tracked_element_rects_empty(layer: &CompositorLayer) -> Option<bool> {
    layer
        .impl_base()
        .tracked_element_rects()
        .map(|rects| rects.0.is_empty())
}
pub fn tracked_element_rects(layer: &CompositorLayer) -> TrackedListIter<'_> {
    layer
        .impl_base()
        .tracked_element_rects()
        .map(|rects| {
            rects
                .0
                .values()
                .map(tracked_flags as fn(&Vec<TrackedElementRect>) -> TrackedFlagIter<'_>)
        })
        .into_iter()
        .flatten()
}
// All selected resident subtypes inherit LayerImpl::WillDraw, whose source
// provider argument is unused (cc/layers/layer_impl.cc:279-301). Actual
// resource use is obtained inside the live Picture context.
pub fn WillDraw(
    layer: &mut CompositorLayer,
    mode: crate::cc::layers::draw_mode::DrawMode,
    c: &mut crate::runtime::layer_context::PictureContext<'_>,
) -> bool {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    c.WithPicture(|context| layer.impl_base().WillDraw(mode, &context.BaseContext()))
}
pub fn NotifyKnownResourceIdsBeforeAppendQuads(
    layer: &mut CompositorLayer,
    ids: &std::collections::BTreeSet<
        layerize_commit::property_types::ViewTransitionElementResourceId,
    >,
) {
    use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
    LayerImplBaseVirtual.NotifyKnownResourceIdsBeforeAppendQuads(layer.impl_base_mut(), ids);
}
pub fn AppendQuads(
    layer: &mut CompositorLayer,
    append: &crate::cc::layers::append_quads_context::AppendQuadsContext,
    pass: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
    data: &mut crate::cc::layers::append_quads_data::AppendQuadsData<crate::runtime::types::SurfaceId>,
    c: &mut crate::runtime::layer_context::PictureContext<'_>,
) {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    c.WithPicture(|context| match layer {
        CompositorLayer::Picture(layer) => layer.AppendQuads(append, pass, data, context),
        CompositorLayer::SolidColor(layer) => {
            layer.AppendQuads(append, pass, data, &mut context.BaseContext())
        }
        CompositorLayer::Surface(layer) => {
            layer.AppendQuads(append, pass, data, &mut context.BaseContext())
        }
        CompositorLayer::SolidColorScrollbar(layer) => {
            layer.AppendQuads(append, pass, data, &mut context.BaseContext())
        }
        CompositorLayer::PaintedScrollbar(layer) => {
            layer.AppendQuads(append, pass, data, &mut context.BaseContext())
        }
        CompositorLayer::Base(layer) => {
            use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
            LayerImplBaseVirtual.AppendQuads(
                layer,
                append,
                pass,
                data,
                &mut context.BaseContext(),
            );
        }
    });
}
pub fn HasMissingTiles(
    layer: &CompositorLayer,
    c: &mut crate::runtime::layer_context::PictureContext<'_>,
) -> bool {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    match layer {
        CompositorLayer::Picture(layer) => {
            c.WithPicture(|context| layer.HasMissingTiles(&context.BaseContext()))
        }
        _ => layer.impl_base().HasMissingTiles(),
    }
}
pub fn ComputeCheckerboardedNeedsRecord(
    layer: &mut CompositorLayer,
    c: &mut crate::runtime::layer_context::PictureContext<'_>,
) -> bool {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    match layer {
        CompositorLayer::Picture(layer) => {
            c.WithPicture(|context| layer.ComputeCheckerboardedNeedsRecord(context))
        }
        _ => layer.impl_base_mut().ComputeCheckerboardedNeedsRecord(),
    }
}
pub fn DidBeginTracing(layer: &mut CompositorLayer) {
    match layer {
        CompositorLayer::Picture(layer) => layer.DidBeginTracing(),
        _ => layer.impl_base_mut().DidBeginTracing(),
    }
}
// The selected-subtype chain forwards the provider only to the empty
// LayerImpl base (h152); real cleanup borrows the current PictureContext.
pub fn DidDraw(
    layer: &mut CompositorLayer,
    c: &mut crate::runtime::layer_context::PictureContext<'_>,
) {
    use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
    c.WithPicture(|context| match layer {
        CompositorLayer::Picture(layer) => layer.DidDraw(context),
        _ => {
            use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
            LayerImplBaseVirtual.DidDraw(layer.impl_base_mut(), &mut context.BaseContext());
        }
    });
}
