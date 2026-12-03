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
    fields: HostPictureFields<'_, CpuCompositorTypes<SkRegion>>,
    callback: &mut dyn FnMut(
        &dyn PictureLayerReadHost<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerTreeHost<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerImplServices<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerImplTilingEnvironment<CpuCompositorTypes<SkRegion>>,
    ),
) {
    crate::cc::trees::layer_tree_host_impl::WithHostPictureContextParts(fields, callback)
}
pub fn WithLayerContextParts(
    fields: HostPictureFields<'_, CpuCompositorTypes<SkRegion>>,
    registration: HostPictureRegistrationOwnerFields<'_, CpuCompositorTypes<SkRegion>>,
    callback: &mut dyn FnMut(
        &dyn PictureLayerReadHost<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerTreeHost<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerImplServices<CpuCompositorTypes<SkRegion>>,
        &mut dyn PictureLayerImplTilingEnvironment<CpuCompositorTypes<SkRegion>>,
        &mut dyn LayerTreeScrollbarRegistrationHost<CpuCompositorTypes<SkRegion>>,
    ),
) {
    crate::cc::trees::layer_tree_host_impl::WithHostLayerContextParts(
        fields,
        registration,
        callback,
    )
}
