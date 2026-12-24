//! The widget's input routes to the compositor thread
//! (WidgetInputHandlerManager): the impl input handler's requests, its
//! main-thread hit tests and the LayerTreeHost setters input handling
//! makes. The embedding's compositor thread runs the posted tasks; the test
//! presenter runs them here, where its compositor task runner would.
//! Interaction calculates main-thread updates from the resident fragments;
//! the compositor's scroll reflection is the widget's LayerTreeHostClient
//! (`widget::WidgetClient`).
use super::*;
use super::compositor_input::FindScrollTargetRequest;
use interaction::input_events::WheelEvent;

impl Page {
    /// TreeScope::HitTestPoint (tree_scope.cc:246-261). Resolve a widget's
    /// target before dispatch can transfer focus and report a blur target.
    pub fn HitTestNode(&mut self, point: Offset) -> io::Result<Option<u64>> {
        let binding = self.Lifecycle().Input().LocalRootHitTestBinding()?;
        let nodes = self
            .state
            .interaction_engine
            .HitTesting()
            .NodesAtPoint(&binding, point, false)
            .map_err(|error| io::Error::other(format!("widget hit test: {error:?}")))?;
        Ok(nodes.into_iter().next())
    }

    pub fn FindScrollTargetsOnMainThread(
        &mut self,
        requests: Vec<FindScrollTargetRequest>,
    ) -> io::Result<()> {
        self.Lifecycle().Input().FindScrollTargetsOnMainThread(requests)
    }
}

impl super::input::WidgetInputHandler<'_, '_> {
    /// The widget's main-thread hit test over the local root (WebFrameWidgetImpl::
    /// GetScrollableContainerIdAt, ComputeBlockBound), run by Interaction.
    /// WidgetInputHandlerManager runs it only after UpdateLifecycle: a newly
    /// committed navigation can already retain a LayoutResult while its
    /// fragment-local PrePaint state is not yet current, so the same
    /// synchronous lifecycle barrier as ordinary EventHandler input runs
    /// before the hit test borrows fragments.
    fn LocalRootHitTestBinding(&mut self) -> io::Result<interaction::mutation::FrameHostBinding> {
        self.lifecycle.CompleteLifecycleForImmediateInput()?;
        super::frame_view_host::FrameViewHost::Binding(&self.lifecycle.state.FrameTree().main_frame)
            .ok_or_else(|| io::Error::other("widget hit test requires the local root"))
    }

    /// WidgetInputHandlerManager's main-thread hit test for the compositor's
    /// scroll (FindScrollTargetOnMainThread → WebFrameWidgetImpl::
    /// GetScrollableContainerIdAt): Interaction hit-tests the local root into
    /// child frame content and returns the scroller of the hit node's frame.
    fn ScrollableContainerAt(
        &mut self,
        point: Offset,
    ) -> io::Result<Option<compositor_values::input_types::ElementId>> {
        let binding = self.LocalRootHitTestBinding()?;
        let id = self.lifecycle.state
            .interaction_engine
            .HitTesting()
            .ScrollableContainerAt(&binding, point)
            .map_err(|error| io::Error::other(format!("widget hit test: {error:?}")))?;
        Ok(id.map(|id| compositor_values::input_types::ElementId::new(id.GetInternalValue())))
    }

    /// WebFrameWidgetImpl::ComputeBlockBound for double-tap zoom.
    pub(super) fn BlockBoundsAt(&mut self, point: Offset) -> io::Result<gfx::Rect> {
        let binding = self.LocalRootHitTestBinding()?;
        self.lifecycle.state
            .interaction_engine
            .HitTesting()
            .BlockBoundsAt(&binding, point)
            .map_err(|error| io::Error::other(format!("widget hit test: {error:?}")))
    }

    /// WidgetInputHandlerManager::FindScrollTargetOnMainThread for each
    /// request InputHandlerProxy made (widget_input_handler_manager.cc:
    /// 504-520,989-1015): the reply (FindScrollTargetReply ->
    /// ContinueScrollBeginAfterMainThreadHitTest) goes to the compositor
    /// thread's input-blocking runner.
    pub(super) fn FindScrollTargetsOnMainThread(
        &mut self,
        requests: Vec<FindScrollTargetRequest>,
    ) -> io::Result<()> {
        for FindScrollTargetRequest { request, position } in requests {
            let mut trace = browser_tracing::span("input", "Page.FindScrollTargetOnMainThread");
            trace.set("request", request as f64);
            trace.set("x", f64::from(position.x()));
            trace.set("y", f64::from(position.y()));
            if browser_tracing::profile_input() {
                eprintln!("page-find-scroll-target request={request} position={position:?}");
            }
            // InputRouter hands cc a root-widget point after applying the
            // layout zoom. WidgetInputHandlerManager performs its fallback
            // hit test in Blink's CSS viewport coordinates, so cross back
            // through the same current active-artifact scale before
            // borrowing Interaction's resident cursor.
            let widget_scale = f64::from(super::compositor_input::InputWidgetScale(
                self.lifecycle.state.widget.PresenterInputScale(),
            ));
            let scroll_element_id = self.ScrollableContainerAt(Offset {
                x: f64::from(position.x()) / widget_scale,
                y: f64::from(position.y()) / widget_scale,
            })?;
            trace.set("widget_scale", widget_scale);
            trace.set("element", scroll_element_id.map_or(0, |id| id.GetInternalValue()) as f64);
            let reply = InputToImpl::ContinueWheelScroll {
                request,
                scroll_element_id,
            };
            let runner = self.lifecycle.state.widget.InputBlockingTaskRunner();
            match runner {
                Some(runner) if self.lifecycle.state.widget.IsExternal() => {
                    let _ = runner.PostTask(CompositorThreadTask::ImplInput(reply));
                }
                _ => self.RouteImplInput(reply)?,
            }
        }
        Ok(())
    }

    /// An impl-only draw presents the active compositor tree; it does not
    /// publish a new main-thread PaintArtifact. Keep the content sequence
    /// stable so PaintArtifactCompositor's direct property updates remain
    /// admissible while scrolling. The independently acknowledged scroll
    /// generation below is the only PageFrame provenance changed here.
    ///
    /// Source: cc/trees/layer_tree_host_impl.cc::DrawLayers and
    /// cc/trees/layer_tree_host.cc::FinishCommitOnImplThread. A compositor
    /// draw advances frame-token/submission state, not the source-frame
    /// number owned by the last main-thread commit.
    pub(super) fn PresentCompositorOnlyFrame(&mut self) {
        // The presented frame reflects the widget's processed compositor
        // scroll generation (PresentedFrame reads it).
        let Some(frame) = self.lifecycle.presentation.PresentedFrame(self.lifecycle.state) else {
            return;
        };
        let Some(artifact) = self.lifecycle.state.CurrentPaintArtifact() else {
            return;
        };
        self.lifecycle.state.view_client.borrow_mut().DidPresentFrame(&frame, &artifact);
    }

    /// The test presenter's InputHandlerProxy::HandleInputEventWithLatencyInfo
    /// for a wheel the document dispatches inline; its impl results return
    /// with the call, as the compositor thread's synchronous disposition.
    pub(super) fn SynchronousCompositorWheel(
        &mut self,
        wheel: &WheelEvent,
    ) -> io::Result<CompositorWheelResult> {
        let result = self.lifecycle.state
            .widget
            .WithPresenter(false, |presenter, host, client| presenter.Wheel(host, client, wheel));
        self.lifecycle.state.widget.TakeScrollFinishedHoverDirty();
        result
    }

    /// Posts `input` to the impl input handler on the compositor thread's
    /// task runner at once (WidgetInputHandlerManager::FindScrollTargetReply
    /// and DidHandleInputEventSentToMain, widget_input_handler_manager.cc:
    /// 504-520,1171-1230); the test presenter runs it here, where its
    /// compositor task runner would.
    pub(super) fn RouteImplInput(&mut self, input: InputToImpl) -> io::Result<()> {
        if self.lifecycle.state.widget.IsExternal() {
            self.lifecycle.state.widget.PostCompositorTask(CompositorThreadTask::ImplInput(input));
            return Ok(());
        }
        let result = self.lifecycle.state.widget.WithPresenter(true, |presenter, host, client| {
            presenter.ImplInput(host, client, input)
        });
        self.FinishSynchronousContinuation(result)
    }

    /// A browser-dispatched scroll or pinch gesture for the impl input
    /// handler, through the same ordered ingress.
    pub(super) fn RouteGestureScrollToImpl(
        &mut self,
        gesture: &interaction::input_events::WebGestureEvent,
    ) -> io::Result<()> {
        compositor_input::ValidateGestureCompositorInput(gesture)?;
        if self.lifecycle.state.widget.IsExternal() {
            self.lifecycle.state
                .widget.PostCompositorTask(CompositorThreadTask::GestureScroll(gesture.clone()));
            return Ok(());
        }
        let result = self.lifecycle.state.widget.WithPresenter(true, |presenter, host, client| {
            presenter.GestureScroll(host, client, gesture)
        });
        self.FinishSynchronousContinuation(result)
    }

    /// A LayerTreeHost setter on this Page's own main half, applied at the
    /// call as Blink calls LayerTreeHost (web_frame_widget_impl.cc:1738-1744,
    /// 2220-2232). ProxyMain posts what it needs to the compositor thread
    /// itself; the test presenter also runs the Proxy tasks it posted.
    pub(super) fn RouteMainCompositorMutation(
        &mut self,
        mutation: layerize::mutation::LayerizeMutation<'_>,
    ) -> io::Result<()> {
        if self.lifecycle.state.widget.IsExternal() {
            if !self.lifecycle.state.widget.layer_tree.HasHost() {
                return Err(io::Error::other("external compositor is not started"));
            }
            return self.lifecycle.state.widget.layer_tree.Mutate(mutation);
        }
        self.lifecycle.state.widget.EnsureCompositor()?;
        self.lifecycle.state.widget.layer_tree.Mutate(mutation)?;
        self.lifecycle.state.widget.DidMutateMainCompositor()
    }

    /// Ends a test-presenter call of a continued input (main-thread hit-test
    /// reply, DOM acknowledgement, injected scrollbar gesture, browser
    /// gesture); the presenter creates the impl half if needed.
    fn FinishSynchronousContinuation(
        &mut self,
        result: io::Result<CompositorWheelResult>,
    ) -> io::Result<()> {
        self.lifecycle.state.widget.TakeScrollFinishedHoverDirty();
        let result = result?;
        assert!(
            result.dom_ack.is_none(),
            "continuation cannot dispatch the original DOM wheel twice"
        );
        self.FindScrollTargetsOnMainThread(result.effects)?;
        if result.submitted {
            self.PresentCompositorOnlyFrame();
        }
        Ok(())
    }
}
