//! Native OwnedLayerImplList bindings. Iterator enums select the actual source
//! vector/set/map cursor; no identity list or layer state is materialized.

#[allow(unused_imports)]
use crate::traits::*;
use super::layer::CompositorLayer;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerStorage;
use crate::cc::layers::layer_collections;
use crate::cc::layers::layer_collections::LayerCollectionEntry;
use crate::cc::layers::layer_collections::LayerCollectionPicture;
use crate::cc::layers::layer_collections::OwnedLayerImplList;
use crate::cc::layers::layer_impl::LayerImpl;
use crate::cc::layers::picture_layer_impl::PictureLayerImpl;
use std::ops::ControlFlow;
impl LayerCollectionEntry
    for CompositorLayer
{
    type Picture = PictureLayerImpl;
    fn id(&self) -> i32 {
        self.impl_base().id()
    }
    fn GetChangedAllProperties(&self) -> bool {
        self.impl_base()
            .GetChangeFlag(LayerImpl::kChangedAllProperties)
    }
    fn AsPicture(&self) -> Option<&PictureLayerImpl> {
        if let Self::Picture(layer) = self {
            Some(layer)
        } else {
            None
        }
    }
    fn AsPictureMut(&mut self) -> Option<&mut PictureLayerImpl> {
        if let Self::Picture(layer) = self {
            Some(layer)
        } else {
            None
        }
    }
}
impl LayerCollectionPicture for PictureLayerImpl {
    fn id(&self) -> i32 {
        self.base().id()
    }
    fn GetPaintWorkletRecordMapSize(&self) -> usize {
        self.GetPaintWorkletRecordMap().len()
    }
    fn HasAnimatedImages(&self) -> bool {
        PictureLayerImpl::HasAnimatedImages(self)
    }
}
pub enum LayerIterator<'a, L: LayerCollectionEntry> {
    Vector(layer_collections::LayerVectorIterator<'a, L>),
    Tracked(layer_collections::LayerSetIterator<'a, L>),
}
impl<'a, L: LayerCollectionEntry> Iterator for LayerIterator<'a, L> {
    type Item = &'a L;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Vector(it) => it.next(),
            Self::Tracked(it) => it.next(),
        }
    }
}
impl<L: LayerCollectionEntry> DoubleEndedIterator for LayerIterator<'_, L> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Vector(it) => it.next_back(),
            Self::Tracked(it) => it.next_back(),
        }
    }
}
pub enum PictureIterator<'a, L: LayerCollectionEntry> {
    Map(layer_collections::PictureMapIterator<'a, L>),
    Set(layer_collections::PictureSetIterator<'a, L>),
}
impl<'a, L: LayerCollectionEntry> Iterator for PictureIterator<'a, L> {
    type Item = &'a L::Picture;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Map(it) => it.next(),
            Self::Set(it) => it.next(),
        }
    }
}
impl LayerTreeLayerStorage for layer_collections::LayerStorage<'_, CompositorLayer> {
    type Iter<'a>
        = layer_collections::LayerVectorIterator<'a, CompositorLayer> where Self: 'a ;
    type IterMut<'a>
        = layer_collections::LayerVectorIteratorMut<'a, CompositorLayer> where Self: 'a ;
    fn iter(&self) -> Self::Iter<'_> {
        layer_collections::LayerStorage::iter(self)
    }
    fn iter_mut(&mut self) -> Self::IterMut<'_> {
        layer_collections::LayerStorage::iter_mut(self)
    }
    fn LayerByIdMut(&mut self, id: i32) -> Option<&mut crate::runtime::layer::CompositorLayer> {
        self.find_mut(id)
    }
    fn ForEachPictureLayer(
        &mut self,
        callback: &mut dyn FnMut(&mut crate::cc::layers::picture_layer_impl::PictureLayerImpl) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        layer_collections::LayerStorage::ForEachPictureLayer(self, callback)
    }
}
impl LayerTreeLayerList for OwnedLayerImplList<CompositorLayer> {
    type Iter<'a>
        = LayerIterator<'a, CompositorLayer> where Self: 'a ;
    type IterMut<'a>
        = layer_collections::LayerVectorIteratorMut<'a, CompositorLayer> where Self: 'a ;
    type PictureIter<'a>
        = PictureIterator<'a, CompositorLayer> where Self: 'a ;
    fn len(&self) -> usize {
        self.size()
    }
    fn is_empty(&self) -> bool {
        self.empty()
    }
    fn iter(&self) -> Self::Iter<'_> {
        LayerIterator::Vector(OwnedLayerImplList::iter(self))
    }
    fn iter_mut(&mut self) -> Self::IterMut<'_> {
        OwnedLayerImplList::iter_mut(self)
    }
    fn PictureLayers(&self) -> Self::PictureIter<'_> {
        PictureIterator::Map(OwnedLayerImplList::PictureLayers(self).into_iter())
    }
    fn ForEachPictureLayer(
        &mut self,
        callback: &mut dyn FnMut(&mut crate::cc::layers::picture_layer_impl::PictureLayerImpl) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        OwnedLayerImplList::ForEachPictureLayer(self, callback)
    }
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(
            &mut dyn crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarGeometry,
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
    fn LayerAt(&self, index: usize) -> &crate::runtime::layer::CompositorLayer {
        self.at(index)
    }
    fn LayerById(&self, id: i32) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.find(id)
    }
    fn LayerByIdMut(&mut self, id: i32) -> Option<&mut crate::runtime::layer::CompositorLayer> {
        self.find_mut(id)
    }
    // Source LayerTreeImpl::LayerByElementId is an intentionally linear scan
    // (cc/trees/layer_tree_impl.cc:2023-2034), rather than a second index.
    fn LayerByElementId(&self, id: ElementId) -> Option<&crate::runtime::layer::CompositorLayer> {
        OwnedLayerImplList::iter(self).find(|layer| layer.impl_base().element_id() == id)
    }
    fn AddLayer(&mut self, layer: Box<crate::runtime::layer::CompositorLayer>) {
        self.push_back(layer)
    }
    fn Reserve(&mut self, count: usize) {
        self.reserve(count)
    }
    fn ReleaseLayerForTesting(&mut self, id: i32) -> Box<crate::runtime::layer::CompositorLayer> {
        OwnedLayerImplList::ReleaseLayerForTesting(self, id).expect("source existing testing layer")
    }
    fn SetPictureLayerWithAnimatedImages(&mut self, id: i32) {
        OwnedLayerImplList::SetPictureLayerWithAnimatedImages(self, id)
    }
    fn RemovePictureLayerWithAnimatedImages(&mut self, id: i32) {
        OwnedLayerImplList::RemovePictureLayerWithAnimatedImages(self, id)
    }
    fn HasPictureLayerWithAnimatedImages(&self, id: i32) -> bool {
        OwnedLayerImplList::PictureLayersWithAnimatedImages(self)
            .into_iter()
            .any(|layer| layer.base().id() == id)
    }
    fn SetPictureLayerWithWorklet(&mut self, id: i32) {
        OwnedLayerImplList::SetPictureLayerWithWorklet(self, id)
    }
    fn RemovePictureLayerWithWorklet(&mut self, id: i32) {
        OwnedLayerImplList::RemovePictureLayerWithWorklet(self, id)
    }
    fn HasPictureLayerWithWorklet(&self, id: i32) -> bool {
        OwnedLayerImplList::PictureLayersWithWorklets(self)
            .into_iter()
            .any(|layer| layer.base().id() == id)
    }
    fn PictureLayersWithAnimatedImages(&self) -> Self::PictureIter<'_> {
        PictureIterator::Set(OwnedLayerImplList::PictureLayersWithAnimatedImages(self).into_iter())
    }
    fn PictureLayersWithWorklets(&self) -> Self::PictureIter<'_> {
        PictureIterator::Set(OwnedLayerImplList::PictureLayersWithWorklets(self).into_iter())
    }
    fn LayersThatShouldPushProperties(&self) -> Self::Iter<'_> {
        LayerIterator::Tracked(OwnedLayerImplList::LayersThatShouldPushProperties(self).into_iter())
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.SetShouldPushProperties(id)
    }
    fn ClearLayersThatShouldPushProperties(&mut self) {
        self.ClearLayersShouldPushProperties()
    }
    fn RemainingLayerIds(&self) -> Vec<i32> {
        OwnedLayerImplList::RemainingLayerIds(self)
    }
}
impl crate::cc::trees::layer_tree_impl::services::LayerTreeRemainingStorage
    for layer_collections::LayerStorageRemaining<'_, CompositorLayer> {
    fn LayerObjectIdentity(&self, id: i32) -> Option<usize> {
        self.find(id)
            .map(|layer| layer as *const super::layer::CompositorLayer as usize)
    }

    fn selected_id(&self) -> i32 {
        self.selected_id()
    }
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(
            &mut dyn crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarGeometry,
        ),
    ) {
        
        callback(
            self.find_mut(id)
                .expect("native registered scrollbar exists")
                .AsScrollbarLayerMut()
                .expect("native registered scrollbar subtype"),
        );
    }
}
