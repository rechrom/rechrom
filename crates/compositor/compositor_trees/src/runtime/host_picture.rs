//! Pure CPU-family entry points into canonical HostImpl's live field factory.
//! All native queries, mutation and release control flow remain in that stem.
use crate::runtime::skia::SkRegion;
use super::types::{CpuCompositorTypes, CpuSkiaBackend};
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields;
use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationOwnerFields;
use crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarRegistrationHost;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost;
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
