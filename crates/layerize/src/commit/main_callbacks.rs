//! Main-thread callback values named by cc::Layer and viz::CopyOutputRequest.
//! Moved from compositor/src/runtime/types.rs, which re-exports them.
use crate::{
    adapter::main_layer::LayerDidScrollCallback,
    commit::{geometry::PointF, input_types::ElementId},
};
use std::sync::Arc;

// The CopyOutputRequest result task runner is a viz value
// (components/viz/common/frame_sinks/copy_output_request.h).
pub use viz_common::copy_output_request::{ResultTaskRunner, TaskRunner};

/// Native base::RepeatingCallback void(PointF,ElementId). Cloning shares only
/// the callback allocation, not any compositor tree or Layer state.
// Source: cc/layers/layer.h did_scroll_callback_.
#[derive(Clone, Default)]
pub struct DidScrollCallback(pub Option<Arc<dyn Fn(PointF, ElementId) + Send + Sync>>);
impl LayerDidScrollCallback for DidScrollCallback {
    fn is_null(&self) -> bool {
        self.0.is_none()
    }
    fn Run(&self, offset: PointF, element: ElementId) {
        (self.0.as_ref().expect("native null callback invocation"))(offset, element)
    }
}

/// TRACE_EVENT scopes of cc/trees/tree_synchronizer.cc, which
/// LayerTreeHostImpl::FinishCommit runs with the main paint services lent to
/// the commit. Moved from compositor/src/adapter/tree_sync.rs, which
/// re-exports it.
/// Kept: impl family (compositor plan). Implemented by the main paint
/// services and by the compositor's two synchronization contexts.
pub trait SynchronizationTrace {
    fn TraceScope(&self, name: &str, count: Option<usize>);
}
