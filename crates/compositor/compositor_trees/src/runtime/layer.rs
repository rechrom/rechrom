//! The LayerTreeImpl / LayerTreeHostImpl facets of the resident most-derived
//! LayerImpl owner. The CompositorLayer enum itself, its virtual dispatch and
//! its boundary-6 push targets live in compositor_layers.
#![allow(unused_imports)]
pub use compositor_layers::runtime::layer::*;
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use crate::{
    adapter::layer_impl::LayerImplOwner,
    cc::layers::{
        layer_impl::LayerImpl,
        painted_scrollbar_layer_impl::PaintedScrollbarLayerImpl,
        picture_layer_impl::PictureLayerImpl,
        scrollbar_layer_impl_base::{ScrollbarLayerImplBase, ScrollbarLayerImplOwner},
        solid_color_layer_impl::SolidColorLayerImpl,
        solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl,
        surface_layer_impl::SurfaceLayerImpl,
    },
};
use crate::adapter::{
    geometry::{Rect, Vector2dF},
    input_types::ElementId,
};
use crate::adapter::layer_tree_impl::{
    LayerTreeLayerContext, LayerTreePictureContext, LayerTreePictureLayer,
};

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
        context: &dyn crate::adapter::picture_layer_impl::PictureLayerReadContext,
    ) -> bool {
        self.HasValidTilePrioritiesWithReadContext(context)
    }
    fn AnnotateAnimatedImages(
        &self,
        map: &mut cc_types::AnimatedImageDriverMap,
        context: &dyn crate::adapter::picture_layer_impl::PictureLayerReadContext,
    ) {
        self.AnnotateAnimatedImagesWithReadContext(map, context)
    }
    fn ResetRasterScale(&mut self) {
        PictureLayerImpl::ResetRasterScale(self)
    }
    fn UpdateTiles(&mut self, context: &mut cc_types::PictureLayerContext<'_>) -> bool {
        context.WithPicture(|c| PictureLayerImpl::UpdateTiles(self, c))
    }
    fn ReleaseResources(&mut self, context: &mut cc_types::PictureLayerContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::ReleaseResources(self, c))
    }
    fn CommitPendingRasterSource(
        &mut self,
        updates: &mut Vec<i32>,
        context: &mut cc_types::PictureLayerContext<'_>,
    ) {
        context.WithPicture(|c| PictureLayerImpl::CommitPendingRasterSource(self, updates, c))
    }
    fn RegenerateDiscardableImageMap(&mut self, context: &mut cc_types::PictureLayerContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::RegenerateDiscardableImageMap(self, c))
    }
    fn InvalidateRegionForImages(
        &mut self,
        images: &std::collections::BTreeSet<cc_types::PaintImageId>,
        context: &mut cc_types::PictureLayerContext<'_>,
    ) -> crate::adapter::layer_tree_impl::ImageInvalidationResult {
        context.WithPicture(|c| PictureLayerImpl::InvalidateRegionForImages(self, images, c))
    }
    fn InvalidateRasterInducingScrolls(
        &mut self,
        scrolls: &std::collections::BTreeSet<ElementId>,
        context: &mut cc_types::PictureLayerContext<'_>,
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
    use crate::adapter::layer_tree_impl::LayerTreePictureContext;
    if let CompositorLayer::Picture(picture) = layer {
        cc_types::WithPictureLayersContext(tree, c.host, |_, ctx| {
            ctx.WithPicture(|pc| picture.CreateLayerImpl(pc))
        })
    } else {
        cc_types::WithLayerImplContext(tree, c, |id, ctx| match layer {
            CompositorLayer::Base(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::SolidColor(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::Surface(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::SolidColorScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::PaintedScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
            CompositorLayer::Picture(_) => unreachable!("picture handled by native constructor above"),
        })
    }
}

impl crate::adapter::layer_tree_host_impl::HostTilePictureLayer
    for crate::cc::layers::picture_layer_impl::PictureLayerImpl
{
    fn ResidentDisplayTiling(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> Option<&dyn crate::adapter::layer_tree_host_impl::HostDisplayTileTiling> {
        self.picture_layer_tiling_set()
            .TilingByIdIfPresent(id)
            .map(|tiling| {
                &**tiling as &dyn crate::adapter::layer_tree_host_impl::HostDisplayTileTiling
            })
    }
    fn should_batch_updated_tiles(&self) -> bool {
        self.should_batch_updated_tiles()
    }
    fn ResidentTilingTree(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> Option<crate::cc::tiles::tile_priority::WhichTree> {
        self.picture_layer_tiling_set()
            .TilingByIdIfPresent(id)
            .map(|tiling| tiling.tree())
    }
}
impl crate::adapter::layer_tree_host_impl::HostTileLayer for CompositorLayer {
    fn NotifyTileStateChanged(
        &mut self,
        tile: &cc_types::Tile,
        damage: bool,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => c.WithPicture(|context| {
                layer.NotifyTileStateChanged(tile, damage, &mut context.BaseContext())
            }),
            // Source cc/layers/layer_impl.h:169 base virtual is empty.
            _ => {}
        }
    }
}

use super::metadata::{
    RegionCaptureBounds, TrackedElementFeature, TrackedElementRect, TrackedElementRects,
};
use crate::adapter::layer_tree_host_impl::{
    HostDrawLayer,   HostMetadataLayer,
};

type TrackedFlagIter<'a> =
    std::iter::Map<std::slice::Iter<'a, TrackedElementRect>, fn(&TrackedElementRect) -> bool>;
type TrackedListIter<'a> = std::iter::Flatten<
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

impl HostDrawLayer for CompositorLayer {
    type TrackedRectLists<'a>
        = TrackedListIter<'a>
    where
        Self: 'a;
    type TrackedRectList<'a>
        = TrackedFlagIter<'a>
    where
        Self: 'a;
    fn tracked_element_rects_empty(&self) -> Option<bool> {
        self.impl_base()
            .tracked_element_rects()
            .map(|rects| rects.0.is_empty())
    }
    fn tracked_element_rects(&self) -> Self::TrackedRectLists<'_> {
        self.impl_base()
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
    fn WillDraw(
        &mut self,
        mode: crate::cc::layers::draw_mode::DrawMode,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| self.impl_base().WillDraw(mode, &context.BaseContext()))
    }
    fn layer_tree_impl_id(&self) -> crate::adapter::layer_tree_impl::LayerTreeId {
        self.impl_base().tree_id()
    }
    fn NotifyKnownResourceIdsBeforeAppendQuads(
        &mut self,
        ids: &std::collections::BTreeSet<
            crate::adapter::property_types::ViewTransitionElementResourceId,
        >,
    ) {
        use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
        LayerImplBaseVirtual.NotifyKnownResourceIdsBeforeAppendQuads(self.impl_base_mut(), ids);
    }
    fn AppendQuads(
        &mut self,
        append: &crate::cc::layers::append_quads_context::AppendQuadsContext,
        pass: &mut cc_types::RenderPass,
        data: &mut crate::cc::layers::append_quads_data::AppendQuadsData<cc_types::SurfaceId>,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| match self {
            Self::Picture(layer) => layer.AppendQuads(append, pass, data, context),
            Self::SolidColor(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::Surface(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::SolidColorScrollbar(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::PaintedScrollbar(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::Base(layer) => {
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
    fn HasMissingTiles(&self, c: &mut cc_types::PictureLayerContext<'_>) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => {
                c.WithPicture(|context| layer.HasMissingTiles(&context.BaseContext()))
            }
            _ => self.impl_base().HasMissingTiles(),
        }
    }
    fn screen_space_transform_is_animating(&self) -> bool {
        self.impl_base().screen_space_transform_is_animating()
    }
    fn ComputeCheckerboardedNeedsRecord(&mut self, c: &mut cc_types::PictureLayerContext<'_>) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => {
                c.WithPicture(|context| layer.ComputeCheckerboardedNeedsRecord(context))
            }
            _ => self.impl_base_mut().ComputeCheckerboardedNeedsRecord(),
        }
    }
}
impl HostMetadataLayer for CompositorLayer {
    fn tracked_element_rects_value(&self) -> Option<&TrackedElementRects> {
        self.impl_base().tracked_element_rects()
    }
    fn capture_bounds(&self) -> Option<&RegionCaptureBounds> {
        self.impl_base().capture_bounds()
    }
    fn draw_opacity(&self) -> f32 {
        self.impl_base().draw_opacity()
    }
    fn DidBeginTracing(&mut self) {
        match self {
            Self::Picture(layer) => layer.DidBeginTracing(),
            _ => self.impl_base_mut().DidBeginTracing(),
        }
    }
    fn DidDraw(&mut self, c: &mut cc_types::PictureLayerContext<'_>) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| match self {
            Self::Picture(layer) => layer.DidDraw(context),
            _ => {
                use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
                LayerImplBaseVirtual.DidDraw(self.impl_base_mut(), &mut context.BaseContext());
            }
        });
    }
}
