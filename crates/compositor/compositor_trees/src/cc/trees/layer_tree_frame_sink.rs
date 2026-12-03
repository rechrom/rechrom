//! cc::LayerTreeFrameSink (cc/trees/layer_tree_frame_sink.h): the frame
//! transport UnboundedFrameSinkHandler submits into. The client identity
//! replaces the source implicit `this` address, registered by the owner and
//! stable across Rust moves.
use crate::runtime::host_types::{CpuFrame, UnboundedClientIdentity};
use crate::runtime::types::LocalSurfaceId;

// Kept: embedder service (cc::LayerTreeFrameSink transport injected by the
// embedding; impls: runtime::frame_sink::{FrameSink, OutputFrameSink}).
pub trait LayerTreeFrameSink {
    fn BindToClient(&mut self, client: UnboundedClientIdentity) -> bool;
    fn SetLocalSurfaceId(&mut self, id: &LocalSurfaceId);
    fn DetachFromClient(&mut self);
    fn SubmitCompositorFrame(&mut self, frame: CpuFrame, hit_test_data_changed: bool);
}
