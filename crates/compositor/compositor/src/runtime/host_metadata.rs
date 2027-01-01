//! Native metadata/submission capabilities for the resident CPU HostImpl.
//!
//! Chromium correspondence:
//! - cc/trees/layer_tree_host_impl.cc:2860-2910,3098-3130
//! - cc/metrics/event_metrics.cc:997-1004
//! - cc/metrics/frame_sequence_metrics.h:63-80
//!
//! This facade owns no compositor tree and creates no frame snapshot. It
//! forwards the canonical HostImpl decisions to the Page-local native owners.

use super::{
    frame::CompositorRenderPass,
    host::TraceValue,
    host_lifecycle::HostLifecycle,
    host_owners::{
        ClientResourceProvider, LayerContext, RenderFrameMetadataObserver, ViewTransitionRequest,
    },
    input::{EventMetrics, EventMetricsSet, FrameSequenceTrackerType, LatencyInfo, MutatorHost},
    layer_tree_frame_sink_endpoint::FrameSinkEndpoint,
    metadata::{DelegatedInkMetadata, FrameDeadline, FrameTokenGenerator, TransitionDirective},
    resources::{RasterDisplayColorSpaces, RasterTransferableResource},
    services::EventSink,
    types::FrameSinkId,
};
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Vector2dF;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostCheckerboardMode;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostDrawSequence;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDelegateId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplRenderingStatsId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplVideoFrameControllerId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostSharedImageInterfaceId;
use compositor_scheduler::TimeDelta;
use compositor_scheduler::TimeTicks;
use crate::runtime::host_metrics::FrameSequenceTrackers;
use crate::runtime::layer::CompositorLayer;
use crate::runtime::skia::SkRegion;
use crate::CompositorFrame;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// Explicit policy selected by the embedding. No feature flag is sampled from
/// a hidden global while drawing a frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostMetadataConfig {
    pub checkerboard_mode: HostCheckerboardMode,
    pub is_new_trace: bool,
    pub trees_in_viz: bool,
}

pub(crate) struct HostMetadataServices {
    endpoint: Arc<Mutex<FrameSinkEndpoint>>,
    lifecycle: Arc<HostLifecycle>,
    events: Arc<EventSink>,
    config: HostMetadataConfig,
}

impl HostMetadataServices {
    pub(crate) fn new(
        endpoint: Arc<Mutex<FrameSinkEndpoint>>,
        lifecycle: Arc<HostLifecycle>,
        events: Arc<EventSink>,
        config: HostMetadataConfig,
    ) -> Self {
        Self {
            endpoint,
            lifecycle,
            events,
            config,
        }
    }

    fn WithEndpoint<T>(
        &self,
        sink: HostImplFrameSinkId,
        f: impl FnOnce(&mut FrameSinkEndpoint) -> T,
    ) -> T {
        let mut endpoint = self.endpoint.lock().expect("native frame-sink endpoint");
        assert_eq!(
            endpoint.id(),
            sink,
            "HostImpl used a different frame-sink endpoint"
        );
        f(&mut endpoint)
    }

    fn Bit(types: &u16, kind: FrameSequenceTrackerType) -> bool {
        (*types & (1u16 << kind as u8)) != 0
    }
}

impl HostImplDServices for HostMetadataServices {
    fn MakeEventMetricsSet(
        &self,
        main: Vec<EventMetrics>,
        saved: Vec<EventMetrics>,
        raster: Vec<EventMetrics>,
    ) -> EventMetricsSet {
        EventMetricsSet {
            main_event_metrics: main,
            impl_event_metrics: saved,
            raster_event_metrics: raster,
        }
    }

    fn CollectScrollEventsFromFrame(
        &mut self,
        manager: &mut super::host_owners::AverageLagTrackingManager,
        token: u32,
        events: &EventMetricsSet,
    ) {
        manager.CollectScrollEventsFromFrame(token, events)
    }

    fn FrameSinkSetSourceFrameNumber(&mut self, sink: HostImplFrameSinkId, number: i32) {
        self.WithEndpoint(sink, |endpoint| endpoint.SetSourceFrameNumber(number))
    }

    fn PostCompositorFrameDump(
        &mut self,
        frame: &CompositorFrame,
        client: bool,
        viz: bool,
        token: u32,
    ) {
        self.events.Emit(
            "compositor.frame_dump",
            format!(
                "token={token} client={client} viz={viz} passes={} resources={}",
                frame.render_pass_list.len(),
                frame.resource_list.len()
            ),
        )
    }

    fn VerboseLogCompositorFrame(&self, frame: &CompositorFrame) {
        self.events.Emit(
            "compositor.frame",
            format!(
                "passes={} resources={}",
                frame.render_pass_list.len(),
                frame.resource_list.len()
            ),
        )
    }

    fn FrameSinkExportFrameTiming(&mut self, sink: HostImplFrameSinkId) {
        assert!(
            self.config.trees_in_viz,
            "ExportFrameTiming requires the TreesInViz transport"
        );
        self.WithEndpoint(sink, |_| ());
        self.events.Emit("compositor.frame_timing", "export".into());
    }

    fn TraceSubmitCompositorFrame(&self, trace_id: i64, latency: &[LatencyInfo]) {
        self.events.Emit(
            "compositor.submit",
            format!("trace_id={trace_id} latency_events={}", latency.len()),
        )
    }

    fn FrameSinkSubmitCompositorFrame(
        &mut self,
        sink: HostImplFrameSinkId,
        frame: CompositorFrame,
        hit_test_data_changed: bool,
    ) {
        self.WithEndpoint(sink, |endpoint| {
            endpoint.SubmitCompositorFrame(frame, hit_test_data_changed)
        })
    }

    fn MutatorNextFrameHasPendingRAF(&self, host: &MutatorHost) -> bool {
        host.NextFrameHasPendingRAF()
    }
    fn MutatorHasCanvasInvalidation(&self, host: &MutatorHost) -> bool {
        host.HasCanvasInvalidation()
    }
    fn MutatorHasJSAnimation(&self, host: &MutatorHost) -> bool {
        host.HasJSAnimation()
    }
    fn MutatorMainThreadAnimationsCount(&self, host: &MutatorHost) -> usize {
        host.MainThreadAnimationsCount()
    }
    fn MutatorHasSmilAnimation(&self, host: &MutatorHost) -> bool {
        host.HasSmilAnimation()
    }

    fn StopDrawSequence(
        &mut self,
        trackers: &mut FrameSequenceTrackers,
        kind: HostDrawSequence,
    ) {
        trackers.StopDrawSequence(kind)
    }

    fn DidDrawDevtoolsFrame(&self, id: i32, sequence: u64) {
        use browser_tracing::timeline as tl;
        tl::instant(tl::FRAMES, "DrawFrame", &|| tl::json!({"layerTreeId":id,"frameSeqId":sequence}));
    }

    fn IssueImplThreadRenderingStatsEvent(&mut self, stats: HostImplRenderingStatsId) {
        self.events
            .Emit("compositor.rendering_stats", format!("stats={}", stats.0))
    }

    // Source: cc/trees/proxy_impl.cc:385-388. The threaded ProxyImpl never
    // receives this delegate call (only SingleThreadProxy throttles frame
    // sinks), so it is NOTREACHED.
    fn FrameSinksToThrottleUpdated(
        &mut self,
        _delegate: HostImplDelegateId,
        _ids: &std::collections::BTreeSet<FrameSinkId>,
    ) {
        unreachable!("ProxyImpl::FrameSinksToThrottleUpdated is NOTREACHED (proxy_impl.cc:385-388)")
    }

    fn NewContentForCheckerboardedScrollsMode(&self) -> HostCheckerboardMode {
        self.config.checkerboard_mode
    }


    fn TraceScrollDeltaThisFrame(&self, delta: Vector2dF) {
        self.events.Emit(
            "compositor.scroll_delta",
            format!("x={} y={}", delta.x(), delta.y()),
        )
    }

    fn IsNewTrace(&self) -> bool {
        self.config.is_new_trace
    }

    fn TraceFrameViewerSnapshot(&self, id: i32, value: &TraceValue) {
        self.events.Emit(
            "compositor.frame_viewer",
            format!("host={id} {}", value.ToFormattedJSON()),
        )
    }

    fn UpdateHudTexture(
        &mut self,
        _layer: &mut CompositorLayer,
        _mode: crate::cc::layers::draw_mode::DrawMode,
        _sink: HostImplFrameSinkId,
        _provider: Option<&mut ClientResourceProvider>,
        _caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
        _passes: &mut Vec<Box<CompositorRenderPass<viz_common::SoftwareFrameValues>>>,
    ) {
        panic!("CPU layer family has no HeadsUpDisplayLayerImpl owner")
    }

    fn ConstructTransitionDirective(
        &self,
        request: &ViewTransitionRequest,
        elements: &BTreeMap<
            layerize_commit::property_types::ViewTransitionElementResourceId,
            super::frame::RenderPassId,
        >,
        colors: &RasterDisplayColorSpaces,
        delay: bool,
    ) -> TransitionDirective {
        request.ConstructDirective(elements, colors, delay)
    }

    fn MakeFrameDeadline(
        &self,
        time: TimeTicks,
        frames: u32,
        interval: TimeDelta,
        lower_bound: bool,
    ) -> FrameDeadline {
        FrameDeadline::new(time, frames, interval, lower_bound)
    }

    fn DelegatedInkIsHovering(&self, metadata: &DelegatedInkMetadata) -> bool {
        metadata.is_hovering
    }

    fn ObserveRenderFrameSubmission(
        &mut self,
        observer: &mut RenderFrameMetadataObserver,
        render_metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata,
        metadata: &mut super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        force: bool,
    ) {
        observer.ObserveRenderFrameSubmission(render_metadata, metadata, force)
    }

    fn AddRendererSwapLatencyTimestamp(&self, latency: &mut LatencyInfo, time: TimeTicks) {
        latency.AddRendererSwapTimestamp(time)
    }

    fn PrepareSendResourcesToParent(
        &mut self,
        provider: &mut ClientResourceProvider,
        resources: &[compositor_trees::cc::trees::layer_tree_impl::services::ResourceId],
        output: &mut Vec<RasterTransferableResource>,
        interface: HostSharedImageInterfaceId,
    ) {
        provider.0.PrepareSendToParent(resources, output, interface)
    }

    fn RecordCompositorFrameQuadCount(&self, client: &str, count: usize) {
        self.events.Emit(
            "compositor.quad_count",
            format!("client={client} count={count}"),
        )
    }

    fn TraceNoDamageEarlyOut(&self) {
        self.events.Emit("compositor.no_damage", "early_out".into())
    }

    fn FrameSinkSetCurrentLocalSurfaceId(
        &mut self,
        sink: HostImplFrameSinkId,
        id: &super::types::LocalSurfaceId,
    ) {
        self.WithEndpoint(sink, |endpoint| endpoint.SetCurrentLocalSurfaceId(id))
    }

    fn IncrementFrameToken(&self, token: &mut FrameTokenGenerator) -> u32 {
        token.Next()
    }

    fn HasMainThreadAnimation(&self, types: &u16) -> bool {
        Self::Bit(types, FrameSequenceTrackerType::kMainThreadAnimation)
            || Self::Bit(types, FrameSequenceTrackerType::kCanvasAnimation)
            || Self::Bit(types, FrameSequenceTrackerType::kJSAnimation)
            || Self::Bit(types, FrameSequenceTrackerType::kRAF)
    }

    fn HasCompositorThreadAnimation(&self, types: &u16) -> bool {
        Self::Bit(types, FrameSequenceTrackerType::kCompositorAnimation)
            || Self::Bit(types, FrameSequenceTrackerType::kCompositorRasterAnimation)
            || Self::Bit(types, FrameSequenceTrackerType::kCompositorNativeAnimation)
    }

    fn CloneDelegatedInkMetadata(
        &self,
        metadata: &DelegatedInkMetadata,
    ) -> Box<DelegatedInkMetadata> {
        Box::new(metadata.clone())
    }
    fn SetDelegatedInkFrameTime(&self, metadata: &mut DelegatedInkMetadata, time: TimeTicks) {
        metadata.frame_time = time
    }
    fn TraceDelegatedInkOnCompositorFrame(&self, metadata: &DelegatedInkMetadata) {
        self.events.Emit(
            "compositor.delegated_ink",
            format!(
                "hovering={} frame_time={:?}",
                metadata.is_hovering, metadata.frame_time
            ),
        )
    }

    // VideoFrameController::DidDrawFrame (layer_tree_host_impl.cc:3430-3432)
    // has no controller owner here yet; the Engine reports it as not ready.
    fn VideoFrameControllerDidDrawFrame(&mut self, _controller: HostImplVideoFrameControllerId) {
        self.lifecycle.VideoFrameControllerDidDrawFrame()
    }

    fn LayerContextUpdateDisplayTreeFrom(
        &mut self,
        _layer_context: &mut LayerContext,
        _tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        _resource_provider: &mut ClientResourceProvider,
        _shared_image_interface: HostSharedImageInterfaceId,
        _damage: Rect,
        _has_damage: bool,
        _is_flush: bool,
        _latency_info: Vec<LatencyInfo>,
        _tracked: super::metadata::TrackedElementRects,
    ) -> TimeTicks {
        panic!("TreesInViz display-tree transport is not configured for the CPU compositor")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::metrics::CpuFrameSequenceTrackers;
    use compositor_trees::cc::trees::layer_tree_host_impl::services::HostAnimationSequence as Sequence;

    #[test]
    fn compositor_animation_sequences_contribute_independently_to_frame_metadata() {
        let events = Arc::new(EventSink);
        let trackers = CpuFrameSequenceTrackers::new(false, false, events.clone());
        let metadata = HostMetadataServices::new(
            Arc::new(Mutex::new(FrameSinkEndpoint::new(HostImplFrameSinkId(1)))),
            Arc::new(HostLifecycle::new(Default::default())),
            events,
            HostMetadataConfig {
                checkerboard_mode: HostCheckerboardMode::kOther,
                is_new_trace: false,
                trees_in_viz: false,
            },
        );
        // cc/metrics/frame_sequence_metrics.h:63-80. The native-property
        // sequence has its own bit, independent of the general tracker.
        for sequence in [
            Sequence::kCompositorAnimation,
            Sequence::kCompositorRasterAnimation,
            Sequence::kCompositorNativeAnimation,
        ] {
            trackers.TrackersStartSequence(sequence);
            let active = trackers.FrameSequenceTrackerActiveTypes();
            assert_eq!(active, 1u16 << sequence as u8);
            assert!(metadata.HasCompositorThreadAnimation(&active));
            assert!(!metadata.HasMainThreadAnimation(&active));
            trackers.TrackersStopSequence(sequence);
            assert!(!metadata.HasCompositorThreadAnimation(&trackers.FrameSequenceTrackerActiveTypes()));
        }
    }
}
