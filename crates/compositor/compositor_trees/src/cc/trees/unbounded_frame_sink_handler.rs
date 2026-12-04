// Translation status: complete
// Copyright 2026 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/unbounded_frame_sink_handler.h:1-73;
//         cc/trees/unbounded_frame_sink_handler.cc:1-15.
use crate::cc::trees::layer_tree_frame_sink::LayerTreeFrameSink;
use crate::cc::trees::layer_tree_host_impl::services::HostHitTestRegionList;
use crate::cc::trees::layer_tree_host_impl::HostUnboundedResourceReturn;
use crate::runtime::frame_sink::FrameSink;
use crate::runtime::host_types::{CpuFrame, UnboundedClientIdentity};
use crate::runtime::resources::RasterReturnedResource;
use crate::runtime::types::LocalSurfaceId;
use compositor_tree::geometry::{Rect, Size};
use compositor_values::local_surface_id::LocalSurfaceId as _;
use compositor_values::managed_memory_policy::ManagedMemoryPolicy;
use viz_common::transferable_resource::RasterTransferableResource;
// Source: cc/trees/unbounded_frame_sink_handler.h:27-69.
pub struct UnboundedFrameSinkHandler {
    frame_sink_: Option<Box<FrameSink>>,
    local_surface_id_: LocalSurfaceId,
    last_submitted_local_surface_id_: LocalSurfaceId,
    last_submitted_size_in_pixels_: Size,
    // Rust's stable identity for the C++ `this` used when binding callbacks.
    client_identity_: UnboundedClientIdentity,
}
impl UnboundedFrameSinkHandler {
    // Source: cc/trees/unbounded_frame_sink_handler.cc:17-21.
    // The caller keeps the source enable_unbounded_element assertion at the
    // owning HostImpl boundary; host-dependent calls receive a live borrow.
    pub fn new(client_identity: UnboundedClientIdentity) -> Self {
        Self {
            frame_sink_: None,
            local_surface_id_: LocalSurfaceId::default(),
            last_submitted_local_surface_id_: LocalSurfaceId::default(),
            last_submitted_size_in_pixels_: Size::default(),
            client_identity_: client_identity,
        }
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:27-36.
    pub fn SetFrameSink(&mut self, sink: Option<Box<FrameSink>>, id: &LocalSurfaceId) {
        self.frame_sink_ = sink;
        self.local_surface_id_ = id.clone();
        if let Some(sink) = &mut self.frame_sink_ {
            let _ = sink.BindToClient(self.client_identity_);
            sink.SetLocalSurfaceId(id);
        }
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:38-46.
    pub fn DismissFrameSink(&mut self) {
        if let Some(sink) = &mut self.frame_sink_ {
            sink.DetachFromClient();
            self.frame_sink_ = None;
        }
        self.local_surface_id_ = LocalSurfaceId::default();
        self.last_submitted_local_surface_id_ = LocalSurfaceId::default();
        self.last_submitted_size_in_pixels_ = Size::default();
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:48-54.
    pub fn SetLocalSurfaceId(&mut self, id: &LocalSurfaceId) {
        self.local_surface_id_ = id.clone();
        if let Some(sink) = &mut self.frame_sink_ {
            sink.SetLocalSurfaceId(id);
        }
    }
    // Source: cc/trees/unbounded_frame_sink_handler.h:37-40.
    pub fn HasUnsubmittedLocalSurfaceId(&self) -> bool {
        self.local_surface_id_.is_valid()
            && self.local_surface_id_ != self.last_submitted_local_surface_id_
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:56-77.
    pub fn SubmitFrame(&mut self, mut frame: CpuFrame, host: &mut HostUnboundedResourceReturn<'_>) {
        if self.frame_sink_.is_some() && self.local_surface_id_.is_valid() {
            if self.local_surface_id_ == self.last_submitted_local_surface_id_
                && !self.last_submitted_size_in_pixels_.IsEmpty()
                && !frame.render_pass_list.is_empty()
            {
                let size = self.last_submitted_size_in_pixels_;
                let last = frame
                    .render_pass_list
                    .last_mut()
                    .expect("native nonempty render pass list");
                last.output_rect.set_width(size.width());
                last.output_rect.set_height(size.height());
            }
            self.last_submitted_size_in_pixels_ = frame
                .render_pass_list
                .last()
                .expect("native nonempty render pass list")
                .output_rect
                .size();
            self.last_submitted_local_surface_id_ = self.local_surface_id_.clone();
            self.frame_sink_
                .as_mut()
                .unwrap()
                .SubmitCompositorFrame(frame, false);
        } else {
            // Source dependency: components/viz/common/resources/
            // transferable_resource.cc:44-50. Each actual transfer's
            // EndImport is used.
            let resources: Vec<RasterReturnedResource> = frame
                .resource_list
                .iter()
                .map(RasterTransferableResource::ToReturnedResource)
                .collect();
            if !resources.is_empty() {
                self.ReclaimResources(resources, host);
            }
        }
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:79-82.
    pub fn BuildHitTestData(&self) -> Option<HostHitTestRegionList> {
        None
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:84-88.
    pub fn ReclaimResources(
        &mut self,
        resources: Vec<RasterReturnedResource>,
        host: &mut HostUnboundedResourceReturn<'_>,
    ) {
        host.ReceiveReturnsFromParent(resources);
    }
    // Source: cc/trees/unbounded_frame_sink_handler.cc:90-92 forwards
    // DidLoseLayerTreeFrameSink to host_impl_->DismissUnboundedFrameSink();
    // the owner calls LayerTreeHostImpl::DismissUnboundedFrameSink directly.
    // Source: cc/trees/unbounded_frame_sink_handler.h:45,48-60.
    // Empty virtual overrides still drop their by-value callback arguments.
    pub fn SetBeginFrameSource(
        &mut self,
        _source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
    ) {
    }
    pub fn SetTreeActivationCallback(&mut self, _callback: compositor_values::task_runner::RepeatingClosure) {}
    pub fn DidReceiveCompositorFrameAck(&mut self) {}
    pub fn DidPresentCompositorFrame(
        &mut self,
        _frame_token: u32,
        _details: &crate::runtime::metadata::FrameTimingDetails,
    ) {
    }
    pub fn OnDraw(
        &mut self,
        _transform: &crate::runtime::geometry::Transform<crate::runtime::skia::SkRegion>,
        _viewport: &Rect,
        _resourceless_software_draw: bool,
        _skip_draw: bool,
    ) {
    }
    pub fn SetMemoryPolicy(&mut self, _policy: &ManagedMemoryPolicy) {}
    pub fn SetExternalTilePriorityConstraints(
        &mut self,
        _viewport: &Rect,
        _transform: &crate::runtime::geometry::Transform<crate::runtime::skia::SkRegion>,
    ) {
    }
}
// Source: cc/trees/unbounded_frame_sink_handler.cc:23-25.
impl Drop for UnboundedFrameSinkHandler {
    fn drop(&mut self) {
        self.DismissFrameSink();
    }
}
