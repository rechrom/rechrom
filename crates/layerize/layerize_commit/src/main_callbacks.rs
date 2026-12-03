//! Main-thread callback values named by cc::Layer and viz::CopyOutputRequest.
//! Moved from compositor/src/runtime/types.rs, which re-exports them.
use crate::{
     {geometry::PointF, input_types::ElementId},
};
use std::sync::Arc;

// The CopyOutputRequest result task runner is a viz value
// (components/viz/common/frame_sinks/copy_output_request.h:77-80,175).
pub use viz_common::copy_output_request::{ResultTaskRunner, TaskRunner};

/// Native base::RepeatingCallback void(PointF,ElementId). Cloning shares only
/// the callback allocation, not any compositor tree or Layer state.
// Source: cc/layers/layer.h:1164-1165 (Inputs::did_scroll_callback).
#[derive(Clone, Default)]
pub struct DidScrollCallback(pub Option<Arc<dyn Fn(PointF, ElementId) + Send + Sync>>);
impl DidScrollCallback {
    pub fn is_null(&self) -> bool {
        self.0.is_none()
    }
    pub fn Run(&self, offset: PointF, element: ElementId) {
        (self.0.as_ref().expect("native null callback invocation"))(offset, element)
    }
}

/// TRACE_EVENT scopes of cc/trees/tree_synchronizer.cc:77,111,141,159, which
/// LayerTreeHostImpl::FinishCommit runs with the main paint services lent to
/// the commit. Moved from compositor/src/adapter/tree_sync.rs, which
/// re-exports it.
/// Kept: several implementations: the main paint
/// services, the compositor's commit MainSynchronizationContext and its
/// LayerTreeHostImpl draw services.
pub trait SynchronizationTrace {
    fn TraceScope(&self, name: &str, count: Option<usize>);
}
