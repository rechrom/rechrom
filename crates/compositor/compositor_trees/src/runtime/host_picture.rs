//! Pure CPU-family entry points into canonical HostImpl's live field factory.
//! All native queries, mutation and release control flow remain in that stem.
use crate::runtime::skia::SkRegion;
use super::types::{CpuCompositorTypes, CpuSkiaBackend};
use crate::adapter::{
    host_picture::{HostPictureFields, HostPictureRegistrationOwnerFields},
    layer_tree_impl::LayerTreeScrollbarRegistrationHost,
    picture_layer_impl::{
        PictureLayerImplServices, PictureLayerImplTilingEnvironment, PictureLayerReadHost,
        PictureLayerTreeHost,
    },
};
pub fn WithPictureContextParts(
    fields: HostPictureFields<'_>,
    callback: &mut dyn FnMut(
        &dyn PictureLayerReadHost,
        &mut dyn PictureLayerTreeHost,
        &mut dyn PictureLayerImplServices,
        &mut dyn PictureLayerImplTilingEnvironment,
    ),
) {
    crate::cc::trees::layer_tree_host_impl::WithHostPictureContextParts(fields, callback)
}
pub fn WithLayerContextParts(
    fields: HostPictureFields<'_>,
    registration: HostPictureRegistrationOwnerFields<'_>,
    callback: &mut dyn FnMut(
        &dyn PictureLayerReadHost,
        &mut dyn PictureLayerTreeHost,
        &mut dyn PictureLayerImplServices,
        &mut dyn PictureLayerImplTilingEnvironment,
        &mut dyn LayerTreeScrollbarRegistrationHost,
    ),
) {
    crate::cc::trees::layer_tree_host_impl::WithHostLayerContextParts(
        fields,
        registration,
        callback,
    )
}
