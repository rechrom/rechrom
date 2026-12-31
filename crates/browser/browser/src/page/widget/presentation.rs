//! The widget keeps the display and child surfaces on the embedding's side
//! of the LayerTreeView boundary. Only layered output needs these services.
use super::*;

type Artifact = Arc<paint::artifact::PaintArtifact>;
type ForeignLayer = Arc<dyn paint::artifact::ForeignLayer>;

pub(super) struct WidgetPresentation {
    engines: RefCell<Option<crate::SynchronousEngines>>,
    pub(super) presenter: RefCell<Option<SynchronousPresenter>>,
    pub(super) external: Cell<bool>,
    videos: VideoFrameSubmitters<ForeignLayer>,
    pub(super) outbound_child_frames: RefCell<std::collections::VecDeque<PageChildCompositorFrame>>,
}

impl WidgetPresentation {
    pub(super) fn new(engines: Option<crate::SynchronousEngines>) -> Self {
        Self {
            engines: RefCell::new(engines),
            presenter: RefCell::new(None),
            external: Cell::new(false),
            videos: Default::default(),
            outbound_child_frames: RefCell::new(Default::default()),
        }
    }

    pub(super) fn SelectExternal(&self, external: bool, tree: &LayerTreeView) -> io::Result<()> {
        if external && self.engines.borrow().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an external compositor cannot use synchronous engines",
            ));
        }
        assert!(
            !tree.HasHost()
                && self.presenter.borrow().is_none()
                && self.outbound_child_frames.borrow().is_empty()
                && self.videos.IsEmpty(),
            "presentation ownership must be selected before compositor initialization"
        );
        self.external.set(external);
        Ok(())
    }

    pub(super) fn Shutdown(&self) {
        // Stop the in-process impl before ProxyMain::Stop (proxy_main.cc:916-946).
        if let Some(mut presenter) = self.presenter.borrow_mut().take() {
            presenter.Shutdown();
        }
    }

    /// The test presenter creates both halves on this thread over the
    /// in-process Proxy queues (decision D1). The external runtime creates
    /// its halves on their own threads (`Page::StartExternalCompositor` and
    /// the embedding's impl runner).
    fn EnsureCompositor(&self, widget: &WebFrameWidget) -> io::Result<()> {
        if self.external.get() {
            return if widget.Layers()?.layer_tree.HasHost() {
                Ok(())
            } else {
                Err(io::Error::other("external Page compositor is not started"))
            };
        }
        if self.presenter.borrow().is_some() {
            return Ok(());
        }
        let presenter = self.CreatePresenter(widget)?;
        *self.presenter.borrow_mut() = Some(presenter);
        Ok(())
    }

    fn CreatePresenter(&self, widget: &WebFrameWidget) -> io::Result<SynchronousPresenter> {
        let page = widget
            .Page()
            .ok_or_else(|| io::Error::other("the widget's Page is gone"))?;
        let viewport = CompositorViewportState {
            size: CompositorSize::default(),
            device_scale_factor: 1.0,
            page_scale_factor: 1.0,
            min_page_scale_factor: 1.0,
            max_page_scale_factor: 1.0,
            visible: page.page_visible.get(),
        };
        let to_impl = MainToImplQueue::default();
        let to_main = ImplToMainQueue::default();
        let layers = widget.Layers()?;
        let init = layers.layer_tree.Initialize(
            &CompositorConfigWith(
                viewport,
                &page.settings,
                !page.should_paint_base_background_color.get(),
            ),
            to_impl.clone(),
            widget.MainTaskRunner(),
            std::rc::Rc::allocator(&page),
        )?;
        layers.layer_tree.Start(None);
        layers.layer_tree.SetVisible(viewport.visible);
        SynchronousPresenter::new(
            page.settings.input.scroll,
            init,
            to_impl,
            to_main,
            widget.compositor_executor.clone(),
            widget.compositor_raster_executor.clone(),
            layers.Raster(),
            self.engines
                .borrow_mut()
                .take()
                .unwrap_or_else(|| crate::SynchronousEngines::new(page.font_render)),
        )
    }

    /// Runs `f` on the test presenter with the widget as LayerTreeHostClient,
    /// creating both halves first when `create`.
    pub(super) fn WithPresenter<T>(
        &self,
        widget: &WebFrameWidget,
        create: bool,
        f: impl FnOnce(
            &mut SynchronousPresenter,
            &LayerTreeView,
            &mut WidgetClient<'_>,
        ) -> io::Result<T>,
    ) -> io::Result<T> {
        if create {
            self.EnsureCompositor(widget)?;
        }
        let mut presenter = self.presenter.borrow_mut();
        let presenter = presenter.as_mut().ok_or_else(|| {
            if self.external.get() {
                io::Error::other("Page compositor is externally presented")
            } else {
                io::Error::other("wheel input requires a committed resident compositor")
            }
        })?;
        let mut client = WidgetClient::new(widget);
        let result = f(presenter, &widget.Layers()?.layer_tree, &mut client);
        let finished = client.Finish();
        let value = result?;
        finished?;
        Ok(value)
    }

    /// The test presenter's synchronous composite
    /// (SingleThreadProxy::CompositeImmediately shape over ProxyMain /
    /// ProxyImpl, decision D1): the widget applies VisualProperties (size,
    /// scale, visibility) before it asks for a frame
    /// (WebFrameWidgetImpl::ApplyVisualProperties -> LayerTreeHost::
    /// SetViewportRectAndScale / SetVisible), then the presenter drives
    /// manual BeginFrames until the BeginMainFrame that pushes `artifact`
    /// has committed and its frame was drawn. ProxyMain starts invisible
    /// (layer_tree_host.h:1109), and the impl Scheduler sends no
    /// BeginMainFrame while invisible, so this cannot wait for the commit.
    fn CommitArtifact(
        &self,
        widget: &WebFrameWidget,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        if self
            .presenter
            .borrow()
            .as_ref()
            .is_some_and(|presenter| presenter.HasPresented(artifact, width, height, scale))
        {
            return Ok(());
        }
        self.EnsureCompositor(widget)?;
        let tree = &widget.Layers()?.layer_tree;
        let (viewport, _) = tree.ViewportFor(artifact, width, height, scale)?;
        tree.SetViewport(viewport)?;
        self.WithPresenter(widget, false, |presenter, host, client| {
            presenter.CommitArtifact(host, client, artifact, width, height, scale)
        })
    }
}

impl LayerTreeViewDelegate for WebFrameWidget {
    fn IsExternal(&self) -> bool {
        WebFrameWidget::IsExternal(self)
    }

    fn EnsureCompositor(&self) -> io::Result<()> {
        self.Presentation()?.EnsureCompositor(self)
    }

    fn DrainPresenter(&self) -> io::Result<()> {
        // A presenter call in progress drains the queues itself.
        let idle = self
            .Presentation()?
            .presenter
            .try_borrow()
            .is_ok_and(|presenter| presenter.is_some());
        if !idle {
            return Ok(());
        }
        self.WithPresenter(false, |presenter, host, client| {
            presenter.RunInProcessProxyTasks(host, client)
        })
    }

    fn Present(&self, artifact: &Artifact, target: FrameTarget<'_>) -> io::Result<RenderUpdate> {
        let presentation = self.Presentation()?;
        let FrameTarget {
            width,
            height,
            scale,
            pixels,
            format,
            stride,
        } = target;
        let profile_started = browser_tracing::profile_input().then(std::time::Instant::now);
        presentation.CommitArtifact(self, artifact, width, height, scale)?;
        let committed_at = profile_started.map(|_| std::time::Instant::now());
        let mut presenter = presentation.presenter.borrow_mut();
        presenter
            .as_mut()
            .ok_or_else(|| io::Error::other("Page compositor is externally presented"))?
            .RenderToTarget(
                width,
                height,
                pixels,
                format,
                stride,
                false,
                profile_started.zip(committed_at),
            )
    }

    fn DidUpdatePaintArtifact(&self, records: Option<Arc<canvas::CanvasChildRecordPublication>>) {
        if let Some(records) = records {
            if let Some(document) = self.LocalRoot().and_then(|frame| frame.CurrentDocument()) {
                document
                    .engines
                    .document
                    .borrow()
                    .GetDocument()
                    .PublishCanvasChildRecords(records);
            }
        }
        // LocalFrameView::RunPaintLifecyclePhase (local_frame_view.cc:2975-2987)
        // updates scroll animations after PAC has installed this frame's nodes.
        if let Some(page) = self.Page() {
            page.ApplyPageInteraction(
                interaction::mutation::PageInteractionMutation::UpdateCompositorScrollAnimations,
            );
        }
    }

    fn SubmitVideoFrame(
        &self,
        node_id: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<ForeignLayer> {
        let _page = self
            .Page()
            .ok_or_else(|| io::Error::other("the widget's Page is gone"))?;
        let presentation = self.Presentation()?;
        presentation.videos.PublishVideoFrame(
            node_id,
            video,
            &WidgetVideoClient {
                layers: self.Layers()?,
                presentation,
            },
        )
    }
}

/// The VideoFrameSubmitter services the widget provides
/// (VideoResourceUpdater over the Page's raster resources, the video
/// cc::SurfaceLayer created through the main LayerTreeHost, and the child
/// CompositorFrameSink: the presenter's Viz, or the embedding's window-owned
/// Viz through the outbound queue).
struct WidgetVideoClient<'a> {
    layers: &'a CompositorHost,
    presentation: &'a WidgetPresentation,
}

impl VideoFrameSubmitterClient for WidgetVideoClient<'_> {
    type Layer = Arc<dyn paint::artifact::ForeignLayer>;

    fn CreateVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<viz_common::TransferableResource> {
        self.layers
            .Raster()
            .CreateImmutableVideoTransferableResource(frame)
    }

    fn CreateSurfaceLayer(&self, surface_id: u64) -> Self::Layer {
        let range =
            viz::adapter::VizEngine::RuntimeSurfaceRange(viz::adapter::SurfaceId(surface_id));
        self.layers.layer_tree.CreateVideoSurfaceForeignLayer(range)
    }

    fn SubmitCompositorFrame(
        &self,
        surface_id: u64,
        frame: viz_common::CompositorFrame,
    ) -> io::Result<()> {
        let surface_id = viz::adapter::SurfaceId(surface_id);
        if self.presentation.external.get() {
            // The external runtime submits these child Surfaces immediately
            // before the parent CompositorFrame that references them; a newer
            // frame of a Surface replaces the queued one.
            let mut outbound = self.presentation.outbound_child_frames.borrow_mut();
            if let Some(pending) = outbound
                .iter_mut()
                .find(|pending| pending.surface_id == surface_id)
            {
                pending.frame = frame;
            } else {
                outbound.push_back(PageChildCompositorFrame { surface_id, frame });
            }
            return Ok(());
        }
        let mut presenter = self.presentation.presenter.borrow_mut();
        presenter
            .as_mut()
            .ok_or_else(|| io::Error::other("video frame requires the Page compositor"))?
            .SubmitChildFrame(surface_id, frame)
    }
}
