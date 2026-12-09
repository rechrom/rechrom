//! cc::LayerTreeHostClient: the calls the main LayerTreeHost and ProxyMain
//! make into their embedder, one method per Chromium call
//! (cc/trees/layer_tree_host_client.h, LayerTreeHostDelegate at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; the callers are cited per
//! method in cc/trees/layer_tree_host.cc and cc/trees/proxy_main.cc).
//!
//! Blink's LayerTreeView implements it and forwards to its
//! LayerTreeViewDelegate, WebFrameWidgetImpl / WidgetBase
//! (third_party/blink/renderer/platform/widget/compositing/layer_tree_view.cc).
//! ProxyMain calls these methods directly, in the task that produced them,
//! as cc does: nothing is queued for a later drain.
use crate::commit::{
    commit_state::CommitTimestamps,
    compositor_commit_data::CompositorCommitData,
    geometry::PointF,
    input_types::ElementId,
    main_effects::CompositorScrollState,
    paint_holding::PaintHoldingReason,
    presentation_time_callback::FrameTimingDetails,
    scroll_snap_data::TargetSnapAreaElementIds,
    scroll_source_type::ScrollSourceType,
};
use compositor_values::{
    begin_frame::{BeginFrameAck, BeginFrameArgs},
    frame_sequence_metrics::CustomTrackerResults,
    frame_skipped_reason::FrameSkippedReason,
};
use scroll_animation::{compositor_mutation::ScrollAnimationCompletion, TimeTicks};

// Kept: embedder service (cc::LayerTreeHostClient), implemented by Blink's
// LayerTreeView / WebFrameWidgetImpl.
pub trait LayerTreeHostClient {
    /// base::TimeTicks::Now on the main thread (the embedder's clock domain).
    fn Now(&self) -> TimeTicks;

    // -- The main frame (proxy_main.cc:174-580). --

    /// LayerTreeHost::BeginMainFrame -> LayerTreeHostClient::BeginMainFrame
    /// (layer_tree_host.cc:394-397; proxy_main.cc:355-357): Blink's
    /// WidgetBase::BeginMainFrame (animations, rAF-aligned input, rAF).
    fn BeginMainFrame(&mut self, args: &BeginFrameArgs);
    /// LayerTreeHost::RequestMainFrameUpdate ->
    /// LayerTreeHostClient::UpdateLayerTreeHost (layer_tree_host.cc:399-411;
    /// proxy_main.cc:375-377): Blink's WidgetBase::UpdateVisualState, the
    /// document lifecycle up to Paint and PushPaintArtifactToCompositor
    /// (the `LayerizeEngine::Update` door).
    fn UpdateLayerTreeHost(&mut self);
    /// ProxyMain::BeginMainFrameNotExpectedSoon -> LayerTreeHost ->
    /// LayerTreeHostClient (proxy_main.cc:98-102; layer_tree_host.cc:384-387).
    fn BeginMainFrameNotExpectedSoon(&mut self);
    /// ProxyMain::BeginMainFrameNotExpectedUntil (proxy_main.cc:104-109;
    /// layer_tree_host.cc:389-392).
    fn BeginMainFrameNotExpectedUntil(&mut self, time: TimeTicks);

    // -- LayerTreeHost::ApplyCompositorChanges (layer_tree_host.cc:1170-1246). --

    /// LayerTreeHostClient::ApplyViewportChanges (layer_tree_host.cc:1189):
    /// the page scale delta and the inner viewport scroll of this commit.
    fn ApplyViewportChanges(&mut self, page_scale_factor: f32, data: &CompositorCommitData);
    /// LayerTreeHostClient::UpdateCompositorScrollState
    /// (layer_tree_host.cc:1245).
    fn UpdateCompositorScrollState(&mut self, state: CompositorScrollState);
    /// cc::ScrollCallbacks::DidCompositorScroll, installed by Blink's
    /// PaintArtifactCompositor (property_tree.cc ScrollTree::
    /// NotifyDidCompositorScroll; paint_artifact_compositor.cc
    /// DidCompositorScroll -> ScrollingCoordinator).
    fn DidCompositorScroll(
        &mut self,
        sequence: u64,
        element: ElementId,
        offset: PointF,
        source: ScrollSourceType,
        snap: Option<TargetSnapAreaElementIds>,
    );
    /// cc::ScrollCallbacks::DidChangeScrollbarsHidden
    /// (ScrollingCoordinator::DidChangeScrollbarsHidden).
    fn DidChangeScrollbarsHidden(&mut self, element: ElementId, hidden: bool);
    /// cc::AnimationDelegate::NotifyAnimationFinished of a source scroll
    /// animation, from LayerTreeHost::ApplyMutatorEvents
    /// (layer_tree_host.cc:1254-1266; animation_host.cc:795-822).
    fn NotifyScrollAnimationFinished(&mut self, completion: ScrollAnimationCompletion);

    // -- Deferral (proxy_main.cc:792-879). --

    /// LayerTreeHost::OnDeferMainFrameUpdatesChanged ->
    /// LayerTreeHostClient (layer_tree_host.cc:766-769), from
    /// ProxyMain::SetDeferMainFrameUpdate (proxy_main.cc:792-815).
    fn OnDeferMainFrameUpdatesChanged(&mut self, deferred: bool);
    /// LayerTreeHost::OnDeferCommitsChanged -> LayerTreeHostClient
    /// (layer_tree_host.cc:791-795), from ProxyMain::StartDeferringCommits /
    /// StopDeferringCommits (proxy_main.cc:848-879).
    fn OnDeferCommitsChanged(&mut self, deferred: bool, reason: PaintHoldingReason);

    // -- Commit and presentation. --

    /// LayerTreeHost::CommitComplete -> LayerTreeHostClient::DidCommit
    /// (layer_tree_host.cc:552-576), from ProxyMain::DidCompleteCommit
    /// (proxy_main.cc:597-604) or the no-update early-out
    /// (proxy_main.cc:513-515).
    fn DidCommit(&mut self, source_frame_number: i32, timestamps: CommitTimestamps);
    /// LayerTreeHostClient::DidCompletePageScaleAnimation, delivered by
    /// CommitComplete after DidCommit (layer_tree_host.cc:573-576) once
    /// ProxyMain::DidCompletePageScaleAnimation flagged it
    /// (proxy_main.cc:143-146; layer_tree_host.cc:1007-1010).
    fn DidCompletePageScaleAnimation(&mut self, source_frame_number: i32);
    /// ProxyMain::DidCommitAndDrawFrame -> LayerTreeHost ->
    /// LayerTreeHostClient (proxy_main.cc:111-119).
    fn DidCommitAndDrawFrame(&mut self, source_frame_number: i32);
    /// LayerTreeHost::DidPresentCompositorFrame -> LayerTreeHostClient
    /// (layer_tree_host.cc:992-1005), after the main presentation
    /// callbacks of the frame ran (`LayerizeMutation::
    /// RequestPresentationTimeForNextFrame`).
    fn DidPresentCompositorFrame(&mut self, frame_token: u32, details: &FrameTimingDetails);
    /// ProxyMain::DidLoseLayerTreeFrameSink -> LayerTreeHost ->
    /// LayerTreeHostClient (proxy_main.cc:121-125).
    fn DidLoseLayerTreeFrameSink(&mut self);
    /// LayerTreeHost::NotifyCompositorMetricsTrackerResults ->
    /// LayerTreeHostClient (proxy_main.cc:619-622; layer_tree_host.cc:
    /// 1272-1276).
    fn NotifyCompositorMetricsTrackerResults(&mut self, results: CustomTrackerResults);

    // -- Impl-side notifications Rechrom carries on the ProxyImpl -> ProxyMain
    //    queue (`proxy::CompositorEmbedderNotification`). --

    /// LayerTreeFrameSink::DidNotProduceFrame of the widget's frame sink.
    fn DidNotProduceFrame(&mut self, ack: BeginFrameAck, reason: FrameSkippedReason);
    /// ReportTimeSwapPromise::DidSwap posted to the main thread
    /// (cc/trees/swap_promise.h:66).
    fn PresentationPromiseSwapped(&mut self, request: u64, frame_token: u32, swap_time: TimeTicks);
    /// ReportTimeSwapPromise::DidNotSwap posted to the main thread.
    fn PresentationPromiseDidNotSwap(&mut self, request: u64, failure_time: TimeTicks);
    /// The video frame provider's BeginFrame (VideoFrameSubmitter::
    /// OnBeginFrame, third_party/blink/renderer/platform/graphics/
    /// video_frame_submitter.cc).
    fn VideoBeginFrame(&mut self, controller: u64, args: BeginFrameArgs);
    /// VideoFrameSubmitter::SetNeedsBeginFrames.
    fn VideoNeedsBeginFrames(&mut self, needs: bool);
}
