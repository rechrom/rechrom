//! The concrete CPU/Skia values the cc owners name: viz surface ids, the
//! software frame values and the LayerImpl deletion trace.
use crate::runtime::skia::SkRegion;
use super::{frame, geometry::Transform};
use std::sync::Arc;


pub use layerize_commit::main_callbacks::{ResultTaskRunner, TaskRunner};
// viz::CopyOutputRequest is a viz value; its cc facets live with their
// traits in layerize::commit.
pub use viz_common::copy_output_request::{CopyOutputRequest, CopyOutputRequestBackend};
/// Native SurfaceId values live in compositor_frame; routing/aggregation is
/// external Viz work.
pub use compositor_draw::surface_id::{FrameSinkId, LocalSurfaceId, SurfaceId, SurfaceRange};
/// The software viz frame values (viz_common::FrameValues).
pub type CpuFrameValues = frame::FrameValues<
    Transform<SkRegion>,
    paint_artifact::cc::paint::filter_operations::FilterOperations,
    <SkRegion as layerize_commit::paint::skia_backend::RecordSkiaBackend>::Path,
    CopyOutputRequest,
    layerize_commit::paint::ContentDisplayItemList<SkRegion>,
>;


pub use layerize_commit::paint::NodeId;
impl crate::cc::layers::layer_impl::context::LayerImplNodeId for NodeId {
    fn IsNonzero(&self) -> bool {
        self.0 != 0
    }
    fn AsInteger(&self) -> i32 {
        self.0
    }
}
pub use layerize_commit::main_callbacks::DidScrollCallback;
/// Only the native global trace effect survives until LayerImpl's destructor.
/// The injected sink is forbidden from retaining a Layer, tree, host or Page.
pub struct DeletionTrace(
    pub Arc<dyn crate::cc::layers::layer_impl::context::LayerImplDeletionTrace + Send + Sync>,
);
impl crate::cc::layers::layer_impl::context::LayerImplDeletionTrace for DeletionTrace {
    fn LayerDeleted(&self, layer_id: i32, stable_id: i32) {
        self.0.LayerDeleted(layer_id, stable_id)
    }
}

/// Native ThreadUnsafeCommitState's non-owning MutatorHost* identity (shared).
pub use layerize_commit::mutator_host::MainMutatorHostIdentity;
