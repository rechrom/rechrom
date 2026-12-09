//! The LayerTreeImpl reads over its resident OwnedLayerImplList
//! (cc/trees/layer_tree_impl.h LayerById / LayerByElementId and the picture
//! tracking sets). No identity list or layer state is materialized.

#[allow(unused_imports)]
use crate::traits::*;
use super::layer::CompositorLayer;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::layers::layer_collections;
use crate::cc::layers::layer_collections::OwnedLayerImplList;
use crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarGeometry;
// Source: cc/trees/layer_tree_impl.h LayerById over the split storage.
impl layer_collections::LayerStorage<'_> {
    pub fn LayerByIdMut(&mut self, id: i32) -> Option<&mut CompositorLayer> {
        self.find_mut(id)
    }
}
// Source: cc/trees/layer_tree_impl.h (the layer_list_ reads LayerTreeImpl
// makes on its owned LayerImpls).
impl OwnedLayerImplList {
    pub fn len(&self) -> usize {
        self.size()
    }
    pub fn is_empty(&self) -> bool {
        self.empty()
    }
    pub fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(
            &mut dyn LayerTreeScrollbarGeometry,
            &mut std::collections::BTreeSet<i32>,
        ),
    ) {
        self.WithStorageAndTracking(|storage, tracking| {
            let scrollbar = storage
                .find_mut(id)
                .expect("registered scrollbar exists")
                .AsScrollbarLayerMut()
                .expect("registered layer is a scrollbar");
            callback(scrollbar, tracking.should_push_properties);
        });
    }
    pub fn LayerAt(&self, index: usize) -> &CompositorLayer {
        self.at(index)
    }
    pub fn LayerById(&self, id: i32) -> Option<&CompositorLayer> {
        self.find(id)
    }
    pub fn LayerByIdMut(&mut self, id: i32) -> Option<&mut CompositorLayer> {
        self.find_mut(id)
    }
    // Source LayerTreeImpl::LayerByElementId is an intentionally linear scan
    // (cc/trees/layer_tree_impl.cc:2023-2034), rather than a second index.
    pub fn LayerByElementId(&self, id: ElementId) -> Option<&CompositorLayer> {
        self.iter().find(|layer| layer.impl_base().element_id() == id)
    }
    pub fn AddLayer(&mut self, layer: Box<CompositorLayer>) {
        self.push_back(layer)
    }
    pub fn Reserve(&mut self, count: usize) {
        self.reserve(count)
    }
    pub fn HasPictureLayerWithAnimatedImages(&self, id: i32) -> bool {
        self.PictureLayersWithAnimatedImages()
            .into_iter()
            .any(|layer| layer.base().id() == id)
    }
    pub fn HasPictureLayerWithWorklet(&self, id: i32) -> bool {
        self.PictureLayersWithWorklets()
            .into_iter()
            .any(|layer| layer.base().id() == id)
    }
    pub fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.SetShouldPushProperties(id)
    }
    pub fn ClearLayersThatShouldPushProperties(&mut self) {
        self.ClearLayersShouldPushProperties()
    }
}
// The rest of the owner's vector while one LayerImpl runs a LayerTreeImpl
// callback (the source raw-pointer lookups of the other layers).
impl layer_collections::LayerStorageRemaining<'_> {
    pub fn LayerObjectIdentity(&self, id: i32) -> Option<usize> {
        self.find(id)
            .map(|layer| layer as *const CompositorLayer as usize)
    }
    pub fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(&mut dyn LayerTreeScrollbarGeometry),
    ) {
        callback(
            self.find_mut(id)
                .expect("native registered scrollbar exists")
                .AsScrollbarLayerMut()
                .expect("native registered scrollbar subtype"),
        );
    }
}
