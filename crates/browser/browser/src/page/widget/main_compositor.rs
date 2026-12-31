//! The widget injects one compositor per local root. Only the layered
//! implementation owns a cc host or a Viz surface. The synchronous output
//! contract ends at the embedder's borrowed target. Each implementation
//! submits its CompositorFrame to the sink for its render pass type.
use super::*;

/// Physical pixel dimensions and row stride. The compositor cannot retain
/// the embedder's storage after Composite returns.
pub struct FrameTarget<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub pixels: &'a mut [u32],
    pub format: PixelFormat,
    pub stride: usize,
}

type Artifact = Arc<paint::artifact::PaintArtifact>;
type ForeignLayer = Arc<dyn paint::artifact::ForeignLayer>;

pub(super) fn NoLayers() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "this Page output has no layer tree",
    )
}

/// Owns the output lifecycle for one local root. Implement Composite for a
/// standalone sink, or expose a shared cc host for layered input and updates.
pub trait ICompositorEngine {
    fn supports_interaction(&self) -> bool {
        self.Layers().is_some()
    }
    fn Attach(
        &mut self,
        _lcd: bool,
        _fonts: raster::FontRenderSettings,
        _allocator: crate::MemoryAllocator,
    ) {
    }
    fn Composite(
        &self,
        widget: &WebFrameWidget,
        artifact: &Artifact,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate>;

    // The external runtime, input bridge and resident layer queries need the
    // concrete cc protocol. Lifecycle updates dispatch through this trait.
    fn Layers(&self) -> Option<&CompositorHost> {
        None
    }

    // Stateless outputs consume the latest artifact at Composite time.
    // Rejecting a direct property update asks the document to paint it.
    fn AfterPaint(&self, _widget: &WebFrameWidget, _artifact: &Artifact) -> io::Result<()> {
        Ok(())
    }
    fn Drain(&self, _widget: &WebFrameWidget) -> io::Result<()> {
        Ok(())
    }
    fn Shutdown(&self) {}
    fn SetVisible(&self, _visible: bool) {}
    fn UpdateProperties(
        &self,
        _update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        false
    }
    fn SetScrollOffset(&self, _element: foundation::CompositorElementId, _position: Offset) {}
    fn ApplyAnimation(
        &self,
        _widget: &WebFrameWidget,
        _mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) -> io::Result<bool> {
        Ok(false)
    }
    fn Mutate(&self, _widget: &WebFrameWidget, _mutation: LayerizeMutation<'_>) -> io::Result<()> {
        Err(NoLayers())
    }
    fn PublishVideoFrame(
        &self,
        _widget: &WebFrameWidget,
        _node: u64,
        _video: &image_resource::VideoFrameResource,
    ) -> io::Result<ForeignLayer> {
        Err(NoLayers())
    }
}

pub struct MainCompositor {
    host: CompositorHost,
}

/// Shared cc state used by input, the presenter and external frame sinks.
/// A standalone compositor never needs to allocate a host.
pub struct CompositorHost {
    // Shared by the presenter, video resources and drag images. The snapshot
    // sink replays its own recording directly into the borrowed target.
    raster: Option<Arc<dyn IRasterEngine>>,
    presentation: RefCell<Option<crate::SynchronousEngines>>,
    pub(super) layer_tree: LayerTreeView,
    pub(super) presenter: RefCell<Option<SynchronousPresenter>>,
    pub(super) external: Cell<bool>,
    pub(super) videos: VideoFrameSubmitters<ForeignLayer>,
    pub(super) outbound_child_frames: RefCell<std::collections::VecDeque<PageChildCompositorFrame>>,
}

impl Default for MainCompositor {
    fn default() -> Self {
        Self {
            host: CompositorHost::new(
                Rc::new(RefCell::new(crate::LayerizeEngine::default())),
                None,
                None,
            ),
        }
    }
}

impl CompositorHost {
    /// Called by the owning CompositorEngine once the widget has its font settings.
    pub fn Attach(
        &mut self,
        lcd: bool,
        fonts: raster::FontRenderSettings,
        allocator: crate::MemoryAllocator,
    ) {
        self.layer_tree.lcd_enabled = lcd;
        self.raster.get_or_insert_with(|| {
            compositor_input::NewPageRasterEngine(raster::default_raster_components(fonts), allocator)
        });
    }

    pub fn Shutdown(&self) {
        // ProxyMain::Stop follows impl shutdown (proxy_main.cc:916-946).
        if let Some(mut presenter) = self.presenter.borrow_mut().take() {
            presenter.Shutdown();
        }
        self.layer_tree.Shutdown();
    }

    pub(super) fn Raster(&self) -> &Arc<dyn IRasterEngine> {
        self.raster
            .as_ref()
            .expect("widget attached before rendering")
    }

    pub fn new(
        layerize: Rc<RefCell<dyn crate::ILayerizeEngine>>,
        raster: Option<Arc<dyn IRasterEngine>>,
        presentation: Option<crate::SynchronousEngines>,
    ) -> Self {
        Self {
            presentation: RefCell::new(presentation),
            raster,
            layer_tree: LayerTreeView::new(layerize, false),
            presenter: RefCell::new(None),
            external: Cell::new(false),
            videos: Default::default(),
            outbound_child_frames: RefCell::new(Default::default()),
        }
    }
}

impl MainCompositor {
    /// External windows own their own impl and display sequences. Pass their
    /// engines here only for synchronous rendering on the document thread.
    pub fn new(
        layerize: Rc<RefCell<dyn crate::ILayerizeEngine>>,
        raster: Arc<dyn IRasterEngine>,
        presentation: Option<crate::SynchronousEngines>,
    ) -> Self {
        Self {
            host: CompositorHost::new(layerize, Some(raster), presentation),
        }
    }
}

impl ICompositorEngine for MainCompositor {
    fn Attach(
        &mut self,
        lcd: bool,
        fonts: raster::FontRenderSettings,
        allocator: crate::MemoryAllocator,
    ) {
        self.host.Attach(lcd, fonts, allocator);
    }

    fn Layers(&self) -> Option<&CompositorHost> {
        Some(&self.host)
    }

    fn Shutdown(&self) {
        self.host.Shutdown();
    }

    fn SetVisible(&self, visible: bool) {
        self.host.layer_tree.SetVisible(visible);
    }

    fn UpdateProperties(
        &self,
        update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        self.host
            .layer_tree
            .DirectlyUpdateCompositedAnimationProperties(update)
    }

    fn SetScrollOffset(&self, element: foundation::CompositorElementId, position: Offset) {
        self.host
            .layer_tree
            .DirectlySetScrollOffset(element, position);
    }

    fn Mutate(&self, widget: &WebFrameWidget, mutation: LayerizeMutation<'_>) -> io::Result<()> {
        self.host.EnsureCompositor(widget)?;
        self.host.layer_tree.Mutate(mutation)
    }

    fn Drain(&self, widget: &WebFrameWidget) -> io::Result<()> {
        // A presenter call in progress drains the queues itself.
        let idle_presenter = self
            .host
            .presenter
            .try_borrow()
            .is_ok_and(|presenter| presenter.is_some());
        if self.host.external.get() || !idle_presenter {
            return Ok(());
        }
        self.host
            .WithPresenter(widget, false, |presenter, host, client| {
                presenter.RunInProcessProxyTasks(host, client)
            })
    }

    fn AfterPaint(&self, widget: &WebFrameWidget, artifact: &Artifact) -> io::Result<()> {
        let layer_tree = &self.host.layer_tree;
        if layer_tree.in_main_frame.get() || !layer_tree.HasHost() {
            return Ok(());
        }
        let Some((width, height, scale)) = layer_tree.PushedViewport() else {
            return Ok(());
        };
        self.host
            .PushPaintArtifactToCompositor(widget, artifact, width, height, scale)
    }

    /// A KeyframeModel change on the main AnimationHost (`LayerTreeView::
    /// ApplyPropertyAnimation`). `false` when the external runtime has not
    /// started the main half yet: as in Blink without a compositor, the
    /// animation stays on the document thread.
    fn ApplyAnimation(
        &self,
        widget: &WebFrameWidget,
        mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) -> io::Result<bool> {
        if self.host.external.get() {
            if !self.host.layer_tree.HasHost() {
                return Ok(false);
            }
        } else {
            self.host.EnsureCompositor(widget)?;
        }
        self.host.layer_tree.ApplyPropertyAnimation(mutation);
        Ok(true)
    }

    /// WebMediaPlayerImpl -> VideoFrameCompositor -> VideoFrameSubmitter for
    /// the video element `node_id`: the frame's child Surface is published
    /// and its cc::SurfaceLayer returned for the element's paint owner.
    fn PublishVideoFrame(
        &self,
        widget: &WebFrameWidget,
        node_id: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<Arc<dyn paint::artifact::ForeignLayer>> {
        self.host.EnsureCompositor(widget)?;
        let _page = widget
            .Page()
            .ok_or_else(|| io::Error::other("the widget's Page is gone"))?;
        self.host.videos.PublishVideoFrame(
            node_id,
            video,
            &WidgetVideoClient {
                layers: &self.host,
                raster: self.host.Raster().as_ref(),
            },
        )
    }

    fn Composite(
        &self,
        widget: &WebFrameWidget,
        artifact: &Artifact,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate> {
        let FrameTarget {
            width,
            height,
            scale,
            pixels,
            format,
            stride,
        } = target;
        let profile_started = browser_tracing::profile_input().then(std::time::Instant::now);
        self.host
            .CommitArtifact(widget, artifact, width, height, scale)?;
        let committed_at = profile_started.map(|_| std::time::Instant::now());
        let mut presenter = self.host.presenter.borrow_mut();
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
}

impl CompositorHost {
    /// The test presenter creates both halves on this thread over the
    /// in-process Proxy queues (decision D1). The external runtime creates
    /// its halves on their own threads (`Page::StartExternalCompositor` and
    /// the embedding's impl runner).
    pub(super) fn EnsureCompositor(&self, widget: &WebFrameWidget) -> io::Result<()> {
        if self.external.get() {
            return if self.layer_tree.HasHost() {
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
        let init = self.layer_tree.Initialize(
            &CompositorConfigWith(
                viewport,
                &page.settings,
                !page.should_paint_base_background_color.get(),
            ),
            to_impl.clone(),
            widget.MainTaskRunner(),
            std::rc::Rc::allocator(&page),
        )?;
        self.layer_tree.Start(None);
        self.layer_tree.SetVisible(viewport.visible);
        SynchronousPresenter::new(
            page.settings.input.scroll,
            init,
            to_impl,
            to_main,
            widget.compositor_executor.clone(),
            widget.compositor_raster_executor.clone(),
            self.Raster(),
            self.presentation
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
        let result = f(presenter, &self.layer_tree, &mut client);
        let finished = client.Finish();
        let value = result?;
        finished?;
        Ok(value)
    }

    /// LocalFrameView::PushPaintArtifactToCompositor of `artifact` at the
    /// viewport; the canvas child records PAC published reach the local
    /// root's Document (HTMLCanvasElement's child paint records).
    pub(super) fn PushPaintArtifactToCompositor(
        &self,
        widget: &WebFrameWidget,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        let records = self
            .layer_tree
            .UpdatePaintArtifact(artifact, width, height, scale)?;
        if let Some(records) = records {
            if let Some(document) = widget.LocalRoot().and_then(|frame| frame.CurrentDocument()) {
                document
                    .document
                    .borrow()
                    .GetDocument()
                    .PublishCanvasChildRecords(records);
            }
        }
        // LocalFrameView::RunPaintLifecyclePhase (local_frame_view.cc:2975-2987)
        // updates scroll animations after PAC has installed this frame's nodes.
        if let Some(page) = widget.Page() {
            page.ApplyPageInteraction(
                interaction::mutation::PageInteractionMutation::UpdateCompositorScrollAnimations,
            );
        }
        Ok(())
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
        if self.external.get() {
            return Err(io::Error::other(
                "external Page artifacts are pushed by ProxyMain::BeginMainFrame",
            ));
        }
        if self
            .presenter
            .borrow()
            .as_ref()
            .is_some_and(|presenter| presenter.HasPresented(artifact, width, height, scale))
        {
            return Ok(());
        }
        self.EnsureCompositor(widget)?;
        let (viewport, _) = self
            .layer_tree
            .ViewportFor(artifact, width, height, scale)?;
        self.layer_tree.SetViewport(viewport)?;
        self.WithPresenter(widget, false, |presenter, host, client| {
            presenter.CommitArtifact(host, client, artifact, width, height, scale)
        })
    }
}

/// The VideoFrameSubmitter services the widget provides
/// (VideoResourceUpdater over the Page's raster resources, the video
/// cc::SurfaceLayer created through the main LayerTreeHost, and the child
/// CompositorFrameSink: the presenter's Viz, or the embedding's window-owned
/// Viz through the outbound queue).
struct WidgetVideoClient<'a> {
    layers: &'a CompositorHost,
    raster: &'a dyn IRasterEngine,
}

impl VideoFrameSubmitterClient for WidgetVideoClient<'_> {
    type Layer = Arc<dyn paint::artifact::ForeignLayer>;

    fn CreateVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<viz_common::TransferableResource> {
        self.raster.CreateImmutableVideoTransferableResource(frame)
    }

    fn CreateSurfaceLayer(&self, surface_id: u64) -> Self::Layer {
        let range =
            viz::adapter::VizEngine::RuntimeSurfaceRange(viz::adapter::SurfaceId(surface_id));
        self.layers
            .layer_tree
            .Host()
            .layerize
            .borrow_mut()
            .CreateVideoSurfaceForeignLayer(range)
    }

    fn SubmitCompositorFrame(
        &self,
        surface_id: u64,
        frame: viz_common::CompositorFrame,
    ) -> io::Result<()> {
        let surface_id = viz::adapter::SurfaceId(surface_id);
        if self.layers.external.get() {
            // The external runtime submits these child Surfaces immediately
            // before the parent CompositorFrame that references them; a newer
            // frame of a Surface replaces the queued one.
            let mut outbound = self.layers.outbound_child_frames.borrow_mut();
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
        let mut presenter = self.layers.presenter.borrow_mut();
        presenter
            .as_mut()
            .ok_or_else(|| io::Error::other("video frame requires the Page compositor"))?
            .SubmitChildFrame(surface_id, frame)
    }
}
