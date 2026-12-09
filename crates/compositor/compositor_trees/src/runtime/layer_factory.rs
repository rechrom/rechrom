//! The most-derived LayerImpl construction and scroll entries of the resident
//! LayerTreeImpl: the C++ `new XLayerImpl` result is the owning LayerImpl
//! pointer; here it is the closed CompositorLayer enum. Also viz::SurfaceRange's
//! operations and the LayerTreeImpl field-split constructors of the draw,
//! damage and occlusion borrow contexts.
use super::{
    draw::{DamageContext, DrawContext, OcclusionContext},
    layer::CompositorLayer,
    layer_context::{WithLayerImplContext, WithPictureLayersContext},
    types::SurfaceId,
};
use crate::cc::layers::layer_collections::OwnedLayerImplList;
use crate::cc::layers::layer_impl::LayerImpl;
use crate::cc::layers::painted_scrollbar_layer_impl::PaintedScrollbarLayerImpl;
use crate::cc::layers::picture_layer_impl::PictureLayerImpl;
use crate::cc::layers::solid_color_layer_impl::SolidColorLayerImpl;
use crate::cc::layers::solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl;
use crate::cc::layers::surface_layer_impl::SurfaceLayerImpl;
use crate::cc::trees::layer_tree_impl::LayerTreeContext;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;
use compositor_values::surface_id::SurfaceRange;
#[allow(unused_imports)]
use crate::traits::*;

pub fn WrapLayerImpl(layer: LayerImpl) -> CompositorLayer {
    CompositorLayer::Base(layer)
}
pub fn WrapSolidColorLayerImpl(layer: SolidColorLayerImpl) -> CompositorLayer {
    CompositorLayer::SolidColor(layer)
}
pub fn WrapSurfaceLayerImpl(layer: SurfaceLayerImpl) -> CompositorLayer {
    CompositorLayer::Surface(layer)
}
pub fn WrapPictureLayerImpl(layer: PictureLayerImpl) -> CompositorLayer {
    CompositorLayer::Picture(layer)
}
pub fn WrapSolidColorScrollbarLayerImpl(layer: SolidColorScrollbarLayerImpl) -> CompositorLayer {
    CompositorLayer::SolidColorScrollbar(layer)
}
pub fn WrapPaintedScrollbarLayerImpl(layer: PaintedScrollbarLayerImpl) -> CompositorLayer {
    CompositorLayer::PaintedScrollbar(layer)
}

// viz::SurfaceRange's operations (components/viz/common/surfaces/surface_range.cc),
// one definition shared with the main half.
pub fn SurfaceRangeEnd(range: &SurfaceRange) -> SurfaceId {
    range.end
}
pub fn DefaultSurfaceRange() -> SurfaceRange {
    SurfaceRange::default()
}
pub fn SurfaceRangesEqual(a: &SurfaceRange, b: &SurfaceRange) -> bool {
    a == b
}
pub fn SurfaceRangeIsValid(range: &SurfaceRange) -> bool {
    range.IsValid()
}

pub fn MakeDamageContext<'a>(
    tree: &'a LayerTreeImpl,
    host: &'a crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'_, '_>,
) -> DamageContext<'a> {
    super::draw::DamageContext::new(tree, host)
}
pub fn MakeDrawContext<'a>(
    state: crate::cc::trees::layer_tree_impl::services::LayerTreeDrawState<'a>,
    host: &'a mut dyn crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawHost,
) -> DrawContext<'a> {
    super::draw::DrawContext::new(state, host)
}
pub fn MakeOcclusionContext<'a>(
    layers: &'a OwnedLayerImplList,
    trees: &'a crate::cc::trees::layer_tree_impl::services::PropertyTreesFor,
    surfaces: &'a [i32],
) -> OcclusionContext<'a> {
    super::draw::OcclusionContext::new(layers, trees, surfaces)
}

/// Layer::CreateLayerImpl(LayerTreeImpl*) during
/// TreeSynchronizer::SynchronizeTrees (cc/trees/tree_synchronizer.cc:78-89):
/// lends the pending tree to the main layer as its LayerImplFactory.
pub fn WithLayerImplFactory<Output>(
    tree: &mut LayerTreeImpl,
    context: &mut LayerTreeContext<'_, '_, '_>,
    callback: impl FnOnce(
        &mut dyn layerize_commit::layer_impl_factory::LayerImplFactory<CompositorLayer>,
    ) -> Output,
) -> Output {
    callback(&mut CpuLayerImplFactory { tree, context })
}

/// The pending LayerTreeImpl lent to main Layer::CreateLayerImpl. Each method
/// runs the canonical most-derived LayerImpl::Create inside the tree's scoped
/// impl context, exactly as the source overrides call it.
pub struct CpuLayerImplFactory<'a, 'c, 'hf, 'hc> {
    pub tree: &'a mut LayerTreeImpl,
    pub context: &'a mut LayerTreeContext<'c, 'hf, 'hc>,
}
impl layerize_commit::layer_impl_factory::LayerImplFactory<CompositorLayer> for CpuLayerImplFactory<'_, '_, '_, '_> {
    // Source: cc/layers/layer.cc:1619-1622.
    fn CreateLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| LayerImpl::Create(tree_id, id, c))
    }
    // Source: cc/layers/picture_layer.cc:38-41.
    fn CreatePictureLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        CreateCpuPictureLayer(self.tree, self.context, id)
    }
    // Source: cc/layers/solid_color_layer.cc:14-17.
    fn CreateSolidColorLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SolidColorLayerImpl::Create(tree_id, id, c)
        })
    }
    // Source: cc/layers/surface_layer.cc SurfaceLayer::CreateLayerImpl.
    fn CreateSurfaceLayer(&mut self, id: i32) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SurfaceLayerImpl::Create(tree_id, id, c)
        })
    }
    // Source: cc/layers/painted_scrollbar_layer.cc
    //         PaintedScrollbarLayer::CreateLayerImpl.
    fn CreatePaintedScrollbarLayer(
        &mut self,
        id: i32,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        left: bool,
    ) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            PaintedScrollbarLayerImpl::Create(tree_id, id, orientation, left, c)
        })
    }
    // Source: cc/layers/solid_color_scrollbar_layer.cc:16-21.
    fn CreateSolidColorScrollbarLayer(
        &mut self,
        id: i32,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        thumb_thickness: i32,
        track_start: i32,
        left: bool,
    ) -> Box<CompositorLayer> {
        WithLayerImplContext(self.tree, self.context, |tree_id, c| {
            SolidColorScrollbarLayerImpl::Create(
                tree_id,
                id,
                orientation,
                thumb_thickness,
                track_start,
                left,
                c,
            )
        })
    }
}

/// Assembly entry to the canonical most-derived PictureLayerImpl constructor.
/// The current resident tree is field-split by the same source-backed factory
/// used during synchronization; no parallel layer owner or plan is produced.
pub fn CreateCpuPictureLayer(
    tree: &mut LayerTreeImpl,
    context: &mut LayerTreeContext<'_, '_, '_>,
    id: i32,
) -> Box<CompositorLayer> {
    let tree_id = tree.id;
    WithPictureLayersContext(tree, context.host, |_, context| {
        use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
        context.WithPicture(|context| PictureLayerImpl::Create(tree_id, id, context))
    })
}

/// Concrete native LayerImpl scroll entry with the same scoped current/rest
/// projection as property synchronization. Assembly lends the host callbacks
/// and diagnostics from its actual independent resident fields.
pub fn ScrollCpuLayer(
    tree: &mut LayerTreeImpl,
    host: &mut dyn crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScrollHost,
    debug: &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
    id: i32,
    delta: layerize_commit::geometry::Vector2dF,
) -> layerize_commit::geometry::Vector2dF {
    super::layer_context::WithLayerScrollContext(tree, host, debug, caps, id, |layer, c| {
        layer.ScrollBy(delta, c)
    })
}
pub fn SetCpuLayerScrollOffset(
    tree: &mut LayerTreeImpl,
    host: &mut dyn crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScrollHost,
    debug: &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
    id: i32,
    offset: layerize_commit::geometry::PointF,
) {
    super::layer_context::WithLayerScrollContext(tree, host, debug, caps, id, |layer, c| {
        layer.SetCurrentScrollOffset(offset, c)
    });
}
