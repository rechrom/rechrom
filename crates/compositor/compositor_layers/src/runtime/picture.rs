//! The PictureLayerImpl facets of the cc recording values (raster source,
//! display list, discardable image map, paint worklet input). The values live
//! in layerize_commit::paint (cc/paint); the facets live with the class that
//! reads them. The TileManager facets stay in compositor_trees.
#![allow(unused_imports)]
use crate::runtime::skia::SkRegion;
use layerize_commit::geometry::Rect;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::picture_layer_impl::context::DirectlyCompositedImageInfo;
use crate::cc::layers::picture_layer_impl::context::PictureRasterSource;
use layerize_commit::property_types::PropertyTrace;
use crate::runtime::types::CpuSkiaBackend;
use layerize_commit::paint::{
    ContentDisplayItemList, CpuDiscardableImageMap, CpuDrawImage, CpuWorkletInput,
    RasterDebugName, RasterSourceStorage, WorkletPropertyKey, WorkletPropertyValue,
};
use std::sync::Arc;

impl PictureRasterSource for RasterSourceStorage<SkRegion> {
    type DisplayItemList = ContentDisplayItemList<SkRegion>;
    fn GetDisplayItemList(&self) -> &Option<Arc<Self::DisplayItemList>> {
        &self.display_list
    }
    // Source: cc/raster/raster_source.cc:166-168.
    fn HasRecordings(&self) -> bool {
        self.display_list.is_some() && !self.recorded_bounds.IsEmpty()
    }
    fn GetSolidColor(&self) -> Color4f {
        debug_assert!(self.is_solid_color);
        self.solid_color
    }
    fn directly_composited_image_info(&self) -> Option<&DirectlyCompositedImageInfo> {
        self.directly_composited_image_info.as_ref()
    }
    fn DidBeginTracing(&self) {
        if let Some(list) = &self.display_list {
            list.EmitTraceSnapshot();
        }
    }
    fn set_debug_name(&self, name: &str) {
        *self
            .debug_name
            .write()
            .expect("native source debug name poisoned") = name.to_owned();
    }
    fn AsValueInto(&self, value: &mut impl PropertyTrace) {
        if let Some(list) = &self.display_list {
            value.BeginDictionaryUnnamed();
            value.SetString("id_ref", &format!("0x{:x}", Arc::as_ptr(list) as usize));
            value.EndDictionary();
        }
    }
}

impl
    crate::cc::layers::picture_layer_impl::context::PictureDisplayItemListFor for ContentDisplayItemList<SkRegion>
{
    fn GenerateDiscardableImageMap(
        &self,
        offsets: compositor_tile::prioritized_tile_types::ScrollOffsetMap,
        decoding: Option<&mut crate::cc::layers::picture_layer_impl::context::PictureImageDecodingModeMap>,
        worklets: Option<
            &mut crate::cc::layers::picture_layer_impl::context::PicturePaintWorkletInputs,
        >,
    ) -> Arc<CpuDiscardableImageMap> {
        Arc::new(Self::GenerateDiscardableImageMap(
            self, &offsets, decoding, worklets,
        ))
    }
}

impl
    crate::cc::layers::picture_layer_impl::context::PictureDiscardableImageMap for CpuDiscardableImageMap
{
    fn empty(&self) -> bool {
        self.0.empty()
    }
    fn animated_images_metadata(
        &self,
    ) -> &std::collections::BTreeMap<
        crate::cc::trees::image_animation_controller::image_animation::PaintImageId,
        crate::cc::trees::image_animation_controller::image_animation::AnimatedImageMetadata,
    > {
        self.0.animated_images_metadata()
    }
    fn GetRectsForImage(&self, id: crate::cc::trees::image_animation_controller::image_animation::PaintImageId) -> &[Rect] {
        self.0.GetRectsForImage(id)
    }
    fn GetDiscardableImagesInRect(&self, rect: &Rect) -> Vec<&CpuDrawImage> {
        self.0.GetDiscardableImagesInRect(rect)
    }
}

impl
    crate::cc::layers::picture_layer_impl::context::PicturePaintWorkletInput<
        WorkletPropertyKey,
        WorkletPropertyValue,
    > for CpuWorkletInput
{
    fn ValueChangeShouldCauseRepaint(
        &self,
        previous: &WorkletPropertyValue,
        next: &WorkletPropertyValue,
    ) -> bool {
        self.0.ValueChangeShouldCauseRepaint(previous, next)
    }
}
