#![allow(non_snake_case)]
//! Consume dirty rectangles while the main thread still owns the layers.
use layerize_commit::{
    cc::layers::{
        layer::{Layer, LayerBorrow, LayerContext},
        layer_list_iterator::LayerListConstIterator,
    },
    geometry::Rect,
};
// Kept: cc::LayerTreeHost::WillCommit, cc/trees/layer_tree_host.cc:424-440.
pub trait ICommitPreparationEngine {
    /// Mark dirty layers for push and consume their update rects once.
    /// Activation, unwind and the protected sequence stay with the host.
    fn CollectLayerUpdateRects(
        &self,
        root: LayerBorrow,
        context: &mut LayerContext<'_>,
    ) -> Vec<(i32, Rect)>;
}

pub struct CommitPreparationEngine;
impl ICommitPreparationEngine for CommitPreparationEngine {
    fn CollectLayerUpdateRects(
        &self,
        root: LayerBorrow,
        context: &mut LayerContext<'_>,
    ) -> Vec<(i32, Rect)> {
        let mut update_rects = Vec::new();
        let mut iterator = LayerListConstIterator::new(Some(root), context);
        while let Some(layer) = iterator.Dereference() {
            layer.WithSource(context, |object, context| {
                let layer = object.base();
                let rect = *layer.update_rect(context);
                if rect.IsEmpty() {
                    return;
                }
                layer.SetNeedsPushProperties(Layer::kChangedGeneralProperty, context);
                update_rects.push((layer.id(), rect));
                layer.ResetUpdateRect(context);
            });
            iterator.Increment(context);
        }
        update_rects
    }
}
