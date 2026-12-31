#![allow(non_snake_case)]
//! Main-thread layer list algorithms. The host owns frame order and the
//! commit lease. A single call borrows the resident tree or layer context.
use layerize_commit::{
    cc::{
        layers::{
            layer::{LayerBorrow, LayerContext, MainLayerHostId},
            layer_list_iterator::LayerListConstIterator,
        },
        trees::viewport_property_ids::ViewportPropertyIds,
    },
    property_tree_services::PropertyTreeFeatures,
    MainPropertyTrees,
};

// Kept: cc::LayerTreeHost::DoUpdateLayers, cc/trees/layer_tree_host.cc:1093-1125.
pub trait ILayerUpdateEngine {
    fn UpdatePropertyTrees(
        &self,
        trees: &mut MainPropertyTrees,
        viewport: &ViewportPropertyIds,
        features: &dyn PropertyTreeFeatures,
    );
    /// Return live layer IDs in paint order. The host dispatches PaintContent
    /// after the selection borrow ends.
    fn FindLayersThatNeedUpdates(
        &self,
        root: LayerBorrow,
        host_id: MainLayerHostId,
        context: &LayerContext<'_>,
    ) -> Vec<i32>;
}

pub struct LayerUpdateEngine;
impl ILayerUpdateEngine for LayerUpdateEngine {
    // Source: cc/trees/draw_property_utils.cc:1590-1605.
    fn UpdatePropertyTrees(
        &self,
        trees: &mut MainPropertyTrees,
        viewport: &ViewportPropertyIds,
        features: &dyn PropertyTreeFeatures,
    ) {
        layerize_commit::draw_property_utils::UpdatePropertyTrees(trees, viewport, features);
    }

    fn FindLayersThatNeedUpdates(
        &self,
        root: LayerBorrow,
        host_id: MainLayerHostId,
        context: &LayerContext<'_>,
    ) -> Vec<i32> {
        let root_id = root.id();
        let mut updates = Vec::new();
        let mut iterator = LayerListConstIterator::new(Some(root), context);
        while let Some(layer) = iterator.Dereference() {
            layer.WithSourceRef(context, |object, context| {
                let layer = object.base();
                let trees = context.Host(host_id).property_trees();
                let effect_id = layer.effect_tree_index(context);
                let transform_id = layer.transform_tree_index(context);
                let clip_id = layer.clip_tree_index(context);
                let scroll_id = layer.scroll_tree_index(context);
                trees.effect_tree().Node(effect_id);
                trees.transform_tree().Node(transform_id);
                trees.clip_tree().Node(clip_id);
                trees.scroll_tree().Node(scroll_id);
                let effect = trees.effect_tree().Node(effect_id);
                let skip = layer.id() != root_id
                    && !(effect.HasRenderSurface() && effect.subtree_has_copy_request)
                    && (!trees
                        .transform_tree()
                        .Node(transform_id)
                        .node_and_ancestors_are_animated_or_invertible
                        || !effect.is_drawn);
                if skip || !effect.is_drawn || !layer.draws_content(context) {
                    return;
                }
                if layer.bounds(context).IsEmpty() && !effect.filters.HasReferenceFilter() {
                    return;
                }
                // Source IsLayerBackFaceVisible returns false unconditionally
                // for the main-thread path (draw_property_utils.cc:465-469).
                updates.push(layer.id());
            });
            iterator.Increment(context);
        }
        updates
    }
}
