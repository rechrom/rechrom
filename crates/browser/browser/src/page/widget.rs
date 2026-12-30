//! The local root's WebFrameWidget (WebFrameWidgetImpl + WidgetBase,
//! third_party/blink/renderer/core/frame/web_frame_widget_impl.cc and
//! platform/widget/widget_base.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) with its LayerTreeView
//! (platform/widget/compositing/layer_tree_view.cc).
//!
//! The LayerTreeView holds cc's main half on the document thread, as
//! LayerTreeHost::CreateThreaded builds it (`layerize::host::CreateThreaded`:
//! the main LayerTreeHost with its PaintArtifactCompositor, the
//! `layerize::LayerizeEngine`, and its ProxyMain), with the parent
//! LocalSurfaceId allocator and the surface parameters the widget's
//! VisualProperties carry. The impl half (`compositor::CompositorEngine`) is
//! an independent instance on the compositor thread, owned by the
//! embedding's impl runner, or, for the test presenter, on this thread
//! (`synchronous_presenter`). The halves are connected only by the Proxy
//! task queues (decision D1).
//!
//! ProxyMain calls the widget as its cc::LayerTreeHostClient
//! (`WidgetClient`): each LayerTreeHost / ProxyMain notification is handled
//! in the task that produced it, as LayerTreeView forwards it to its
//! LayerTreeViewDelegate. The widget also owns the BeginFrame request the
//! Page's owners make through it (WidgetBase::RequestAnimationAfterDelay,
//! LayerTreeView::SetNeedsBeginFrame), the compositor thread's task runners
//! (WidgetInputHandlerManager::InputThreadTaskRunner) and the media
//! elements' VideoFrameSubmitters.
use super::*;
use compositor_values::compositor_config::{CompositorConfig, CompositorViewportState};
use document_resources::video_frame_submitter::{VideoFrameSubmitterClient, VideoFrameSubmitters};
use foundation::begin_frame::BeginFrameSource;
use layerize::host::{LayerTreeHostClient, ProxyMain, ProxyMainState};
use layerize::mutation::{LayerizeMutation, LayerizeUpdateInput, LcdTextPreference};
use super::synchronous_presenter::SynchronousPresenter;

/// WidgetBase::ComputeLCDTextPreference (widget_base.cc:1986-2007), which
/// WebFrameWidgetImpl::DidUpdateSurfaceAndScreen stores in the page's
/// Settings (web_frame_widget_impl.cc:5494-5504). Platform::IsLcdTextEnabled
/// is the renderer preferences' subpixel rendering, the platform system font
/// settings' LCD flag; kPreferCompositingToLCDText is disabled by default on
/// desktop (features.cc:1752-1760) and Rechrom has neither command-line
/// switch.
fn ComputeLCDTextPreference(device_scale_factor: f64, lcd_enabled: bool) -> LcdTextPreference {
    if !lcd_enabled {
        return LcdTextPreference::kIgnored;
    }
    if device_scale_factor >= 1.5 {
        return LcdTextPreference::kIgnored;
    }
    LcdTextPreference::kStronglyPreferred
}
pub use layerize::host::MainFrameResult;

/// The ProxyMain -> ProxyImpl and ProxyImpl -> ProxyMain tasks and the posted
/// BeginMainFrameAndCommitState of the main family.
pub(crate) type MainToImplTask = layerize::commit::proxy::MainToImpl;
pub(crate) type ImplToMainTask = layerize::commit::proxy::ImplToMain;
pub(crate) type BeginMainFrameState = layerize::commit::proxy::BeginMainFrameAndCommitState;

pub type MainToImplQueue = layerize::commit::proxy::ProxyTaskQueue<MainToImplTask>;
pub type ImplToMainQueue = layerize::commit::proxy::ProxyTaskQueue<ImplToMainTask>;

type PaintArtifactPush = (Arc<paint::artifact::PaintArtifact>, u32, u32, f64);

#[derive(Default)]
pub(super) struct PageBeginFrame {
    pub(super) source: Option<Arc<dyn BeginFrameSource>>,
    pub(super) dispatched: Vec<DispatchedFrameInput>,
    pub(super) requested: bool,
    pub(super) executing: bool,
    pub(super) last_frame: Option<(u64, u64)>,
}

/// The widget state of a `width`x`height`@`scale` viewport before the first
/// artifact (Blink's initial VisualProperties). A value, independent of any
/// Page.
pub(super) fn InitialCompositorViewport(
    width: u32,
    height: u32,
    scale: f64,
    visible: bool,
) -> io::Result<CompositorViewportState> {
    if !scale.is_finite() || scale <= 0.0 || scale > f32::MAX as f64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "viewport scale must be positive",
        ));
    }
    Ok(CompositorViewportState {
        size: CompositorSize::new(
            i32::try_from(width).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "viewport width is too large")
            })?,
            i32::try_from(height).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "viewport height is too large")
            })?,
        ),
        device_scale_factor: scale as f32,
        page_scale_factor: 1.0,
        min_page_scale_factor: 1.0,
        max_page_scale_factor: 1.0,
        visible,
    })
}

/// The compositor configuration of a widget (LayerTreeView::Initialize's
/// LayerTreeSettings, shared with the impl half). LayerTreeHost's background
/// color is the view's background (WebViewImpl::BackgroundColor ->
/// LayerTreeHost::set_background_color): a view whose embedder disabled the
/// base background (LocalFrameView::ShouldPaintBaseBackgroundColor) has a
/// transparent one, so cc does not fill its root opaque over the parent's
/// backdrop.
fn CompositorConfigWith(
    viewport: CompositorViewportState,
    settings: &PageSettings,
    transparent_background: bool,
) -> CompositorConfig {
    CompositorConfig {
        preferences: settings.compositor,
        page_overlap_limit: settings.input.scroll.page_overlap_limit,
        transparent_background,
        initial_viewport_size: viewport.size,
        initial_device_scale_factor: viewport.device_scale_factor,
        ..Default::default()
    }
}

/// The main half LayerTreeHost::CreateThreaded built.
struct LayerTreeHost {
    // ProxyMain (stopped before the LayerTreeHost shuts down) and its
    // Send + Sync request state.
    proxy: RefCell<ProxyMain>,
    endpoint: Arc<ProxyMainState>,
    // The LayerizeEngine is a RefCell: ProxyMain::BeginMainFrame calls back
    // into the Page lifecycle (LayerTreeHost::BeginMainFrame +
    // RequestMainFrameUpdate, proxy_main.cc:357-367), whose Paint borrows it
    // for its Update door (PaintArtifactCompositor::Update), video
    // ForeignLayers and direct animation updates.
    layerize: RefCell<layerize::LayerizeEngine>,
    features: layerize::commit::property_tree_services::PropertyTreeFeatureValues,
}

/// Blink's LayerTreeView: the widget's main LayerTreeHost and the
/// VisualProperties it last applied.
pub(super) struct LayerTreeView {
    lcd_enabled: bool,
    host: std::cell::OnceCell<LayerTreeHost>,
    shut_down: Cell<bool>,
    // ProxyMain::BeginMainFrame is running (PaintArtifactCompositor::Update
    // is only admitted inside it).
    in_main_frame: Cell<bool>,
    // Blink's ParentLocalSurfaceIdAllocator: the parent sequence advances
    // whenever the surface parameters change
    // (components/viz/common/surfaces/parent_local_surface_id_allocator.cc:
    // 74-96; cc/trees/unbounded_frame_sink_handler.cc:56-77).
    local_surface_id: Cell<Option<layerize::commit::main_effects::LocalSurfaceId>>,
    surface_parameters: Cell<Option<(CompositorSize, u32)>>,
    // LayerTreeHost page scale factor and limits (WebViewImpl ->
    // LayerTreeHost::SetPageScaleFactorAndLimits).
    page_scale: Cell<(f32, f32, f32)>,
    // The last artifact pushed to PAC and its viewport
    // (LocalFrameView::PushPaintArtifactToCompositor), so an unchanged Page
    // frame does not run PaintArtifactCompositor::Update again.
    pushed_paint_artifact:
        RefCell<Option<(std::sync::Weak<paint::artifact::PaintArtifact>, u64, (u32, u32, u64))>>,
    // The layout zoom of the pushed artifact (InputRouter's widget scale).
    // ScrollingCoordinator's animation timeline, shared by this local root.
    scroll_animation_timeline: std::cell::OnceCell<i32>,
    input_scale: Cell<f64>,
    pub(super) viewport_insets: Cell<ViewportInsets>,
}

impl LayerTreeView {
    fn new(lcd_enabled: bool) -> Self {
        Self {
            lcd_enabled,
            host: Default::default(),
            shut_down: Cell::new(false),
            in_main_frame: Cell::new(false),
            local_surface_id: Cell::new(None),
            surface_parameters: Cell::new(None),
            page_scale: Cell::new((1.0, 1.0, 1.0)),
            pushed_paint_artifact: RefCell::new(None),
            scroll_animation_timeline: Default::default(),
            input_scale: Cell::new(1.0),
            viewport_insets: Cell::new(Default::default()),
        }
    }

    fn Host(&self) -> &LayerTreeHost {
        self.host.get().expect("created main compositor half")
    }

    // WebViewImpl updates the main frame widget with the same limits and
    // scale as the VisualViewport, including after an impl-side pinch.
    pub(super) fn UpdatePageScale(&self, zoom: &interaction::embedder::timing::WebViewZoom) {
        let settings = zoom.Settings();
        self.page_scale.set((zoom.Scale(), settings.minimum_scale, settings.maximum_scale));
    }

    pub(super) fn TraceLayerTree(&self) {
        if let Some(host) = self.host.get() {
            use browser_tracing::timeline as tl;
            tl::instant(tl::DETAIL, "SetLayerTreeId", &|| {
                tl::json!({"data":{"frame":tl::frame().id.to_string(), "layerTreeId":host.layerize.borrow().LayerTreeId()}})
            });
        }
    }

    pub(super) fn HasHost(&self) -> bool {
        self.host.get().is_some()
    }

    /// LayerTreeView::Initialize -> LayerTreeHost::CreateThreaded
    /// (cc/trees/layer_tree_host.cc:115-128) with ProxyMain posting to
    /// `to_impl`. Returns the ProxyImpl construction values that
    /// ProxyMain::Start posts with Initialize (proxy_main.cc:80-89,898-914).
    pub(super) fn Initialize(
        &self,
        config: &CompositorConfig,
        to_impl: MainToImplQueue,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
    ) -> io::Result<Box<layerize::commit::proxy::ProxyImplInit>> {
        assert!(!self.HasHost(), "one main compositor half per widget");
        let threaded = layerize::host::CreateThreaded(config, to_impl, main_task_runner)?;
        let endpoint = threaded.proxy.Endpoint().clone();
        let _ = self.host.set(LayerTreeHost {
            proxy: RefCell::new(threaded.proxy),
            endpoint,
            layerize: RefCell::new(threaded.layerize),
            features: threaded.property_tree_features,
        });
        self.local_surface_id.set(Some(threaded.local_surface_id));
        Ok(threaded.init)
    }

    /// ProxyMain::Start (proxy_main.cc:898-914). `init` is posted with
    /// Initialize and waited for; an in-process embedding passes `None`.
    pub(super) fn Start(&self, init: Option<Box<layerize::commit::proxy::ProxyImplInit>>) {
        self.Host().proxy.borrow_mut().Start(init);
    }

    /// ProxyMain::Stop, then PAC destruction and root detach.
    pub(super) fn Shutdown(&self) {
        let Some(host) = self.host.get() else {
            return;
        };
        if self.shut_down.replace(true) {
            return;
        }
        host.proxy.borrow_mut().Stop();
        host.layerize.borrow_mut().Shutdown();
    }

    /// The Send + Sync request side of ProxyMain, for frame sources.
    pub(super) fn Requests(&self) -> Option<Arc<ProxyMainState>> {
        Some(self.host.get()?.endpoint.clone())
    }

    /// ProxyMain::SetNeedsAnimate (Blink ScheduleAnimation).
    pub(super) fn SetNeedsAnimate(&self) {
        if let Some(host) = self.host.get() {
            host.endpoint.SetNeedsAnimate(false);
        }
    }

    /// ProxyMain::SetNeedsCommit.
    pub(super) fn SetNeedsCommit(&self) {
        self.Host().endpoint.SetNeedsCommit(false);
    }

    /// The layout zoom of the artifact last pushed to the main half (the
    /// impl side's InputRouter widget scale).
    pub(super) fn InputScale(&self) -> f64 {
        self.input_scale.get()
    }

    /// A direct PaintArtifactCompositor property update is admissible only
    /// after the main half has installed at least one PaintArtifact.
    pub(super) fn HasResidentPaintArtifact(&self) -> bool {
        self.host
            .get()
            .is_some_and(|host| host.layerize.borrow().Query().HasResidentPaintArtifact())
    }

    /// WidgetBase::SetHidden -> SetCompositorVisible (widget_base.cc:1557-1567,
    /// 1129-1134) -> LayerTreeView::SetVisible (layer_tree_view.cc:185-187).
    /// Hiding a widget need not produce another paint or viewport update.
    fn SetVisible(&self, visible: bool) {
        if let Some(host) = self.host.get() {
            host.endpoint.SetVisible(visible);
        }
    }

    fn SetSurfaceParameters(
        &self,
        size: CompositorSize,
        scale: f32,
        allocate: bool,
    ) -> io::Result<()> {
        let mut id = self.local_surface_id.get().expect("created main compositor half");
        if allocate {
            id.parent_sequence_number = id
                .parent_sequence_number
                .checked_add(1)
                .ok_or_else(|| io::Error::other("parent LocalSurfaceId sequence exhausted"))?;
            self.local_surface_id.set(Some(id));
        }
        self.surface_parameters.set(Some((size, scale.to_bits())));
        self.Host().layerize.borrow_mut().Apply(LayerizeMutation::SetViewportRectAndScale {
            device_viewport_rect: CompositorRect::FromXYWH(0, 0, size.width(), size.height()),
            device_scale_factor: scale,
            local_surface_id_from_parent: id,
        });
        Ok(())
    }

    /// LayerTreeHost::SetViewportRectAndScale with the parent LocalSurfaceId
    /// and page scale limits (Blink applies VisualProperties on
    /// the main thread; layer_tree_host.cc:1477-1530).
    pub(super) fn SetViewport(&self, viewport: CompositorViewportState) -> io::Result<()> {
        let parameters = (viewport.size, viewport.device_scale_factor.to_bits());
        let changed = self.surface_parameters.get().is_some_and(|old| old != parameters);
        self.SetSurfaceParameters(viewport.size, viewport.device_scale_factor, changed)?;
        let host = self.Host();
        {
            let mut layerize = host.layerize.borrow_mut();
            // WidgetBase::UpdateVisualProperties (widget_base.cc:564-566):
            // LayerTreeHost::SetVisualDeviceViewportSize(ScaleToCeiledSize(
            // visible_viewport_size_device_px, device_scale_factor)). The
            // output surface stays full size even when an input view occludes it.
            let insets = self.viewport_insets.get();
            let layout_height = insets.layout_height(viewport.size.height() as u32);
            let visible_height = insets.visible_height(layout_height as i32);
            let dsf = viewport.device_scale_factor;
            layerize.Apply(LayerizeMutation::SetVisualDeviceViewportSize(CompositorSize::new(
                (viewport.size.width() as f32 * dsf).ceil() as i32,
                (visible_height as f32 * dsf).ceil() as i32,
            )));
            layerize.Apply(LayerizeMutation::SetPageScaleFactorAndLimits {
                page_scale_factor: viewport.page_scale_factor,
                min_page_scale_factor: viewport.min_page_scale_factor,
                max_page_scale_factor: viewport.max_page_scale_factor,
            });
        }
        Ok(())
    }

    /// The viewport of an artifact rendered at `width`x`height` device
    /// pixels with `scale` device pixels per CSS pixel, and its layout zoom.
    pub(super) fn ViewportFor(
        &self,
        artifact: &paint::artifact::PaintArtifact,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<(CompositorViewportState, f64)> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "raster scale must be positive"));
        }
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "render target exceeds compositor geometry range",
            ));
        }
        let layout_zoom = artifact
            .resources
            .as_ref()
            .map_or(1.0, |resources| resources.layout_zoom_factor)
            .max(f64::MIN_POSITIVE);
        let raster_scale = scale / layout_zoom;
        if !raster_scale.is_finite() || raster_scale <= 0.0 || raster_scale > f32::MAX as f64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact-to-device scale is outside compositor range",
            ));
        }
        let (page_scale, min, max) = self.page_scale.get();
        Ok((
            CompositorViewportState {
                size: CompositorSize::new(width as i32, height as i32),
                device_scale_factor: raster_scale as f32,
                page_scale_factor: page_scale,
                min_page_scale_factor: min,
                max_page_scale_factor: max,
                visible: self.Host().endpoint.IsVisible(),
            },
            layout_zoom,
        ))
    }

    /// LocalFrameView::PushPaintArtifactToCompositor (local_frame_view.cc:
    /// 2965-2975,3348): PaintArtifactCompositor::Update with the viewport. An
    /// artifact already pushed with the same viewport is not updated again.
    /// Returns the canvas child records the update published.
    fn UpdatePaintArtifact(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<Option<Arc<canvas::CanvasChildRecordPublication>>> {
        let key = (width, height, scale.to_bits());
        if self
            .pushed_paint_artifact
            .borrow()
            .as_ref()
            .is_some_and(|(pushed, revision, viewport)| {
                *viewport == key
                    && *revision == artifact.recording_revision
                    && pushed
                        .upgrade()
                        .is_some_and(|pushed| Arc::ptr_eq(&pushed, artifact))
            })
        {
            return Ok(None);
        }
        let (viewport, layout_zoom) = self.ViewportFor(artifact, width, height, scale)?;
        self.SetViewport(viewport)?;
        let mut trace = browser_tracing::timeline::page_span("Layerize");
        trace.set("display_items", artifact.display_items.get(&paint::artifact::artifact_access()).len() as f64);
        trace.set("chunks", artifact.chunks.get(&paint::artifact::artifact_access()).len() as f64);
        let result = self
            .Host()
            .layerize
            .borrow_mut()
            .Update(LayerizeUpdateInput {
                artifact,
                lcd_text_preference: ComputeLCDTextPreference(scale, self.lcd_enabled),
            })
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.input_scale.set(layout_zoom);
        *self.pushed_paint_artifact.borrow_mut() =
            Some((Arc::downgrade(artifact), artifact.recording_revision, key));
        Ok(result.canvas_child_records)
    }

    /// The viewport the last artifact was pushed with.
    fn PushedViewport(&self) -> Option<(u32, u32, f64)> {
        self.pushed_paint_artifact
            .borrow()
            .as_ref()
            .map(|(_, _, (width, height, scale))| (*width, *height, f64::from_bits(*scale)))
    }

    /// A WebFrameWidget -> LayerTreeHost setter routed by input handling
    /// (page scale, page-scale animation, scroll event handlers, event
    /// listener properties), through the engine's Apply door. The widget
    /// only rejects invalid host values and keeps the page-scale state its
    /// viewport carries.
    pub(super) fn Mutate(&self, mutation: LayerizeMutation<'_>) -> io::Result<()> {
        match &mutation {
            LayerizeMutation::SetPageScaleFactorAndLimits {
                page_scale_factor: scale,
                min_page_scale_factor: minimum,
                max_page_scale_factor: maximum,
            } => {
                let (scale, minimum, maximum) = (*scale, *minimum, *maximum);
                if !scale.is_finite()
                    || !minimum.is_finite()
                    || !maximum.is_finite()
                    || minimum <= 0.
                    || scale < minimum
                    || scale > maximum
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid page scale limits",
                    ));
                }
                self.page_scale.set((scale, minimum, maximum));
            }
            LayerizeMutation::StartPageScaleAnimation {
                scale, duration, ..
            } => {
                if !scale.is_finite() || *scale <= 0. || duration.InMicroseconds() < 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid page scale animation",
                    ));
                }
            }
            _ => {}
        }
        let invalidation = self.Host().layerize.borrow_mut().Apply(mutation);
        // LayerTreeHost setters request a commit only; no document phase.
        debug_assert!(invalidation.is_empty());
        Ok(())
    }

    /// PaintArtifactCompositor::DirectlyUpdateTransform /
    /// DirectlyUpdateCompositedOpacityValue on the main half, synchronously
    /// in the lifecycle task (paint_property_tree_builder.cc; PAC
    /// paint_artifact_compositor.cc:1458-1469,1479-1495). Each accepted node
    /// calls LayerTreeHost::SetNeedsCommit (property_tree_manager.cc:
    /// 120-136,179-206), which inside ProxyMain::BeginMainFrame only raises
    /// the final pipeline stage to COMMIT (proxy_main.cc:741-756), so this
    /// main frame's own commit carries the values. `false` when a node was
    /// rejected: the caller runs the full Paint, as Blink does.
    pub(super) fn DirectlyUpdateCompositedAnimationProperties(
        &self,
        update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        self.HasResidentPaintArtifact()
            && !self
                .Host()
                .layerize
                .borrow_mut()
                .Apply(LayerizeMutation::CompositedAnimationProperties(update))
                .paint
    }

    /// ScrollingCoordinator::UpdateCompositorScrollOffset
    /// (scrolling_coordinator.cc:103-112), run by PaintLayerScrollableArea::
    /// UpdateScrollOffset for every offset change of a local frame's area
    /// (paint_layer_scrollable_area.cc:478-482): the local root's
    /// PaintArtifactCompositor writes `position` into the main cc ScrollTree
    /// at once (DirectlySetScrollOffset, paint_artifact_compositor.cc:
    /// 1520-1533). The next BeginMainFrame's LayerTreeHost::
    /// ApplyCompositorChanges then adds an impl delta to this offset, not to
    /// the one before the main-thread scroll. Skipped when the main half is
    /// not built yet or is itself the caller (its PAC update pushes the
    /// offset from the scroll translation instead).
    pub(super) fn DirectlySetScrollOffset(
        &self,
        element: foundation::CompositorElementId,
        position: Offset,
    ) {
        let Some(host) = self.host.get() else {
            return;
        };
        if self.shut_down.get() || !position.x.is_finite() || !position.y.is_finite() {
            return;
        }
        let Ok(mut layerize) = host.layerize.try_borrow_mut() else {
            return;
        };
        layerize.Apply(LayerizeMutation::DirectlySetScrollOffset {
            element: compositor_values::input_types::ElementId::new(element.GetInternalValue()),
            offset: layerize::commit::geometry::PointF::new(position.x as f32, position.y as f32),
        });
    }

    /// cc::Animation::AddKeyframeModel / RemoveKeyframeModel on the main
    /// AnimationHost (CompositorAnimations::StartAnimationOnCompositor and
    /// CancelAnimationOnCompositor), then MutatorHostClient::
    /// SetMutatorsNeedCommit -> LayerTreeHost::SetNeedsCommit; the
    /// KeyframeModels reach the impl instance in the same commit as the
    /// property-tree element ids (animation_host.cc:485-518).
    fn ApplyPropertyAnimation(&self, mutation: layerize::commit::animation::PropertyAnimationMutation) {
        self.Host()
            .layerize
            .borrow_mut()
            .Apply(LayerizeMutation::PropertyAnimation(mutation));
    }

    /// Blink's live WebScrollbar values on the resident composited
    /// PaintedScrollbarLayer (PaintArtifactCompositor's scrollbar layer for
    /// `element`; scrollbar_display_item.h:93-106,
    /// painted_scrollbar_layer.cc:185-283), synchronously on the main half;
    /// the layer asks LayerTreeHost for a commit. `false` when the scrollbar
    /// has no resident composited layer: the caller falls back to Blink's
    /// ordinary targeted scrollbar paint invalidation.
    pub(super) fn ApplyScrollbarPaint(
        &self,
        element: compositor_values::input_types::ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> bool {
        self.host.get().is_some_and(|host| {
            !host
                .layerize
                .borrow_mut()
                .Apply(LayerizeMutation::ScrollbarPaint {
                    element,
                    opacity,
                    thumb_width,
                    needs_repaint,
                })
                .paint
        })
    }

    pub(super) fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<paint::artifact::PaintArtifact>,
        state: &paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> Option<cc_paint::CpuPaintRecord> {
        Some(
            self.host
                .get()?
                .layerize
                .borrow()
                .Query()
                .ConvertPaintArtifactSubsetToRecord(artifact, state),
        )
    }

    /// ProxyMain::BeginMainFrame (proxy_main.cc:174-580) with the widget as
    /// its LayerTreeHostClient.
    pub(super) fn BeginMainFrame(
        &self,
        state: Box<BeginMainFrameState>,
        client: &mut WidgetClient<'_>,
    ) -> MainFrameResult {
        let host = self.Host();
        self.in_main_frame.set(true);
        let result = host
            .proxy
            .borrow_mut()
            .BeginMainFrame(state, &host.layerize, &host.features, client);
        self.in_main_frame.set(false);
        result
    }

    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame
    /// (proxy_main.cc:98-146,582-643), with the widget as its
    /// LayerTreeHostClient.
    pub(super) fn RunImplTask(&self, task: ImplToMainTask, client: &mut WidgetClient<'_>) {
        let host = self.Host();
        host.proxy
            .borrow_mut()
            .RunImplTask(task, &host.layerize, client);
    }
}

/// WebFrameWidgetImpl / WidgetBase of the Page's local root.
pub(super) struct WebFrameWidget {
    /// WidgetBase::RequestAnimationAfterDelay / LayerTreeHost::
    /// SetNeedsAnimate: an owner changed something the next main frame must
    /// render (ChromeClient::ScheduleAnimation).
    needs_begin_main_frame: Cell<bool>,
    /// WebFrameWidgetImpl::local_root_: the widget's local root LocalFrame
    /// (the main frame), bound when the Page creates it.
    local_root: RefCell<Weak<local_frame::LocalFrame>>,
    // The compositor clock and the raster workers WidgetBase hands cc
    // (WidgetBase::InitializeCompositing's task runners).
    compositor_executor: Arc<PageCompositorExecutor>,
    compositor_raster_executor: Arc<PageCompositorExecutor>,
    pub(super) layer_tree: LayerTreeView,
    // The compositor thread's task runner (input-queue posts).
    task_runner: RefCell<CompositorTaskRunner>,
    // Its input-blocking runner. Absent (single-thread compositing), the
    // hit-test reply runs in place where the main-thread runner would run it
    // (InputThreadTaskRunner(kInputBlocking) falls back to the main-thread
    // runner, widget_input_handler_manager.cc:1250-1258).
    input_blocking_task_runner: RefCell<Option<CompositorInputBlockingTaskRunner>>,
    // The embedding presents this widget's CompositorFrames (the impl half
    // runs on its compositor thread); otherwise the test presenter owns the
    // impl half (`synchronous_presenter`).
    external: Cell<bool>,
    // The impl half's clock when it runs on the embedding's compositor
    // thread.
    external_clock: RefCell<Option<PageCompositorClockMapping>>,
    presenter: RefCell<Option<SynchronousPresenter>>,
    // The media elements' VideoFrameSubmitters and the child frames queued
    // for the external runtime's Viz.
    videos: VideoFrameSubmitters<Arc<dyn paint::artifact::ForeignLayer>>,
    outbound_child_frames: RefCell<std::collections::VecDeque<PageChildCompositorFrame>>,
    // The impl scroll sequence ScrollingCoordinator last reflected.
    pub(super) processed_compositor_scroll_sequence: Cell<u64>,
    // A compositor-owned wheel or gesture scroll is in progress
    // (LayerTreeHostClient::UpdateCompositorScrollState).
    wheel_scroll_active: Cell<bool>,
    // ScrollableArea::OnScrollFinished of a compositor scroll marked the
    // local root's hover state dirty (EventHandler::MarkHoverStateDirty); the
    // Page recomputes it at its next BeginMainFrame.
    scroll_finished_hover_dirty: Cell<bool>,
    // The host has applied the widget's activation at least once
    // (WebFrameWidgetImpl::SetFocus -> WebViewImpl::SetPageFocus); until
    // then the Page counts as active and focused.
    focus_published: Cell<bool>,
    // The UI receives text state at the end of the document task. Never
    // carry a request across a change of document or focused control.
    show_ime_for: Cell<Option<([u64; 2], u64)>>,
    // WebFrameWidgetImpl::doing_drag_and_drop_ (web_frame_widget_impl.h):
    // set by StartDragging once the host runs a drag session, cleared by
    // DragSourceSystemDragEnded; while set, HandleInputEvent ignores input
    // except PointerCancel and GestureLongPress (web_frame_widget_impl.cc:
    // 3473-3479).
    doing_drag_and_drop: Cell<bool>,
}

impl WebFrameWidget {
    pub(super) fn new(
        compositor_executor: Arc<PageCompositorExecutor>,
        compositor_raster_executor: Arc<PageCompositorExecutor>,
        lcd_enabled: bool,
    ) -> Self {
        Self {
            needs_begin_main_frame: Cell::new(true),
            local_root: RefCell::new(Weak::new()),
            compositor_executor,
            compositor_raster_executor,
            layer_tree: LayerTreeView::new(lcd_enabled),
            task_runner: RefCell::new(CompositorTaskRunner::default()),
            input_blocking_task_runner: RefCell::new(None),
            external: Cell::new(false),
            external_clock: RefCell::new(None),
            presenter: RefCell::new(None),
            videos: Default::default(),
            outbound_child_frames: RefCell::new(Default::default()),
            processed_compositor_scroll_sequence: Cell::new(0),
            wheel_scroll_active: Cell::new(false),
            scroll_finished_hover_dirty: Cell::new(false),
            focus_published: Cell::new(false),
            show_ime_for: Cell::new(None),
            doing_drag_and_drop: Cell::new(false),
        }
    }

    pub(super) fn TextInputInfo(&self) -> Option<interaction::queries::TextInputState> {
        let doc = self.LocalRoot()?.CurrentDocument()?;
        doc.Interaction()?.Query().TextInputState(&doc.document.Handle())
    }

    // WebFrameWidgetImpl::DidHandleGestureEvent (web_frame_widget_impl.cc:4484-4496).
    // A long press in an empty field only updates state.
    pub(super) fn DidHandleGestureEvent(&self, event: &interaction::input_events::WebGestureEvent) {
        use interaction::input_events::web::Type;
        match event.GetType() {
            Type::kGestureTap => self.ShowVirtualKeyboard(),
            Type::kGestureLongPress if self.TextInputInfo().is_some_and(|s| !s.text.is_empty()) => {
                self.ShowVirtualKeyboard();
            }
            _ => {}
        }
    }

    // WidgetBase::ShowVirtualKeyboard / UpdateTextInputStateInternal
    // (widget_base.cc:1233-1236,1300-1310,1353-1355).
    pub(super) fn ShowVirtualKeyboard(&self) {
        let target = self.LocalRoot().and_then(|root| {
            let doc = root.CurrentDocument()?;
            let node = doc.Interaction()?.Query().State().focused_element?;
            let token = doc.document.borrow().GetDocument().Token();
            Some((token, node.Id()))
        });
        self.show_ime_for.set(target);
    }

    pub(super) fn TakeTextInputState(&self) -> Option<interaction::queries::TextInputState> {
        let target = self.show_ime_for.take();
        let mut state = self.TextInputInfo()?;
        // ImeAdapterImpl.java:832-852,529-531. Apply the focused control's
        // policy before handing an automatic show request to any host.
        state.show_ime_if_needed = target == Some((state.document_token, state.node_id))
            && state.mode != interaction::queries::TextInputMode::None
            && !state.virtual_keyboard_manual;
        // A tap can focus a control before its widget becomes the active
        // IME client. The host republishes its state on activation.
        if state.show_ime_if_needed && !self.Page()?.IsPageActive() {
            self.show_ime_for.set(target);
            state.show_ime_if_needed = false;
        }
        Some(state)
    }

    pub(super) fn CancelVirtualKeyboardRequest(&self) {
        self.show_ime_for.set(None);
    }

    /// WebFrameWidgetImpl::doing_drag_and_drop_.
    pub(super) fn DoingDragAndDrop(&self) -> bool {
        self.doing_drag_and_drop.get()
    }

    /// WebFrameWidgetImpl::StartDragging sets doing_drag_and_drop_
    /// (web_frame_widget_impl.cc:1482); DragSourceSystemDragEnded clears it
    /// (:787-791).
    pub(super) fn SetDoingDragAndDrop(&self, doing: bool) {
        self.doing_drag_and_drop.set(doing);
    }

    /// Whether the host has applied the widget's activation yet.
    pub(super) fn FocusPublished(&self) -> bool {
        self.focus_published.get()
    }

    /// WebFrameWidgetImpl::SetFocus: the host applied the activation.
    pub(super) fn DidPublishFocus(&self) {
        self.focus_published.set(true);
    }

    /// WebFrameWidgetImpl's local root, bound once its LocalFrame exists
    /// (WebFrameWidgetImpl::BindLocalRoot).
    pub(super) fn BindLocalRoot(&self, local_root: &Rc<local_frame::LocalFrame>) {
        *self.local_root.borrow_mut() = Rc::downgrade(local_root);
    }

    /// WebFrameWidgetImpl::LocalRootImpl()->GetFrame().
    pub(super) fn LocalRoot(&self) -> Option<Rc<local_frame::LocalFrame>> {
        self.local_root.borrow().upgrade()
    }

    /// The Page compositor clock (the injected executor's TimeTicks domain).
    pub(super) fn CompositorClock(&self) -> PageCompositorClockMapping {
        self.compositor_executor.clock
    }

    /// Whether the embedding runs the impl half on its compositor thread.
    pub(super) fn IsExternal(&self) -> bool {
        self.external.get()
    }

    /// PostTask on the compositor thread's task runner. A stopped compositor
    /// thread drops the task, as a deleted task runner does.
    pub(super) fn PostCompositorTask(&self, task: CompositorThreadTask) {
        let _ = self.task_runner.borrow().PostTask(task);
    }

    /// The compositor thread's input-blocking runner, when the embedding
    /// runs the impl half on its compositor thread.
    pub(super) fn InputBlockingTaskRunner(&self) -> Option<CompositorInputBlockingTaskRunner> {
        self.input_blocking_task_runner.borrow().clone()
    }

    /// A new main Document was committed: the compositor-owned scroll of the
    /// old one ended with it.
    pub(super) fn DidCommitNavigation(&self) {
        self.wheel_scroll_active.set(false);
    }

    /// The impl half is destroyed before the main half (ProxyMain::Stop,
    /// proxy_main.cc:916-946).
    pub(super) fn Shutdown(&self) {
        if let Some(mut presenter) = self.presenter.borrow_mut().take() {
            presenter.Shutdown();
        }
        self.layer_tree.Shutdown();
    }

    fn PresenterNeedsBeginFrames(&self) -> bool {
        self.presenter
            .borrow()
            .as_ref()
            .is_some_and(|presenter| presenter.NeedsBeginFrames())
    }

    /// The delegated media frames queued for the external runtime.
    fn TakeChildFrames(&self) -> Vec<PageChildCompositorFrame> {
        self.outbound_child_frames.borrow_mut().drain(..).collect()
    }
}

/// The VideoFrameSubmitter services the widget provides
/// (VideoResourceUpdater over the Page's raster resources, the video
/// cc::SurfaceLayer created through the main LayerTreeHost, and the child
/// CompositorFrameSink: the presenter's Viz, or the embedding's window-owned
/// Viz through the outbound queue).
struct WidgetVideoClient<'a> {
    widget: &'a WebFrameWidget,
    raster: &'a RasterEngine,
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
        self.widget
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
        if self.widget.IsExternal() {
            // The external runtime submits these child Surfaces immediately
            // before the parent CompositorFrame that references them; a newer
            // frame of a Surface replaces the queued one.
            let mut outbound = self.widget.outbound_child_frames.borrow_mut();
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
        let mut presenter = self.widget.presenter.borrow_mut();
        presenter
            .as_mut()
            .ok_or_else(|| io::Error::other("video frame requires the Page compositor"))?
            .SubmitChildFrame(surface_id, frame)
    }
}

/// Blink's LayerTreeView as the main LayerTreeHost's cc::LayerTreeHostClient
/// (layer_tree_view.cc), forwarding each call to its LayerTreeViewDelegate,
/// the local root's WebFrameWidgetImpl / WidgetBase. A short-lived borrow
/// of the Page for one ProxyMain call: every notification is handled in the
/// task that produced it.
pub(super) struct WidgetClient<'a> {
    widget: &'a WebFrameWidget,
    // WidgetBase::BeginMainFrame + UpdateVisualState of the embedding's main
    // frame: the Page lifecycle, returning the artifact the frame painted,
    // and the viewport it is pushed with. None for the test presenter, which
    // commits an already painted artifact (`PushArtifact`).
    update_rendering: Option<(
        &'a mut dyn FnMut() -> io::Result<Option<Arc<paint::artifact::PaintArtifact>>>,
        (u32, u32, f64),
    )>,
    // The clock of DidCommit's timestamps (the impl half's).
    commit_clock: Option<PageCompositorClockMapping>,
    push: Option<PaintArtifactPush>,
    // Impl deltas changed retained scroll state this main frame
    // (ProxyMain::BeginMainFrame): the property-tree commit of the same
    // main-frame transaction runs before the lifecycle.
    commit_scroll_offsets: bool,
    failure: Option<io::Error>,
}

impl<'a> WidgetClient<'a> {
    pub(super) fn new(widget: &'a WebFrameWidget) -> Self {
        Self {
            widget,
            update_rendering: None,
            commit_clock: Some(widget.CompositorClock()),
            push: None,
            commit_scroll_offsets: false,
            failure: None,
        }
    }

    /// The artifact the test presenter commits with the next main frame.
    pub(super) fn PushArtifact(&mut self, push: Option<PaintArtifactPush>) {
        self.push = push;
    }

    fn Fail(&mut self, error: io::Error) {
        if self.failure.is_none() {
            self.failure = Some(error);
        }
    }

    /// The first failure of a client call since the last check.
    pub(super) fn TakeFailure(&mut self) -> io::Result<()> {
        self.failure.take().map_or(Ok(()), Err)
    }

    fn CommitCompositorScrollOffsets(&mut self) {
        if std::mem::take(&mut self.commit_scroll_offsets) {
            if let Some(tree) = self.widget.LocalRoot().and_then(|frame| frame.Tree()) {
                tree.CommitCompositorScrollOffsets();
            }
        }
    }

    /// Ends the client's ProxyMain call.
    pub(super) fn Finish(mut self) -> io::Result<()> {
        self.CommitCompositorScrollOffsets();
        self.TakeFailure()
    }

    fn IsVisualViewportScrollElement(
        &self,
        element: compositor_values::input_types::ElementId,
    ) -> bool {
        let Some(page) = self.widget.Page() else {
            return false;
        };
        let artifact = page.CurrentPaintArtifact();
        artifact.is_some_and(|artifact| {
            artifact.compositor_viewport.as_ref().is_some_and(|viewport| {
                paint::artifact::property_cell::with_access(|access| {
                    viewport
                        .visual_scroll_translation
                        .ScrollNode(access)
                        .is_some_and(|scroll| {
                            scroll.GetCompositorElementId(access).GetInternalValue()
                                == element.GetInternalValue()
                        })
                })
            })
        })
    }

    /// ScrollingCoordinator's reflection of an impl-thread offset into the
    /// resident ScrollableArea that owns `element`, in the local root's
    /// Document or one of its frames' (scrolling_coordinator.cc
    /// DidCompositorScroll -> ScrollableArea::DidCompositorScroll).
    fn ApplyCompositorScrollOffset(
        &mut self,
        sequence: u64,
        element: compositor_values::input_types::ElementId,
        offset: Offset,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) -> io::Result<Option<u64>> {
        let processed = &self.widget.processed_compositor_scroll_sequence;
        if sequence <= processed.get() {
            return Ok(None);
        }
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return Err(io::Error::other("nonfinite compositor scroll offset"));
        }
        let Some((local_root, root_document)) = self
            .widget
            .LocalRoot()
            .and_then(|frame| {
                let document = frame.CurrentDocument()?;
                Some((frame, document))
            })
            .filter(|(_, document)| document.document.HasRenderableRoot())
        else {
            processed.set(sequence);
            return Ok(None);
        };
        // ScrollingCoordinator reflects an impl-thread offset against the
        // already committed layout state. It must not enter the document
        // lifecycle from input dispatch: a dirty style tree is serviced by
        // the next normal lifecycle update.
        let native_element = foundation::CompositorElementId::new(element.GetInternalValue());
        // Paint's resident scroll nodes and cc's scroll tree share Layout's
        // zoomed coordinate space. InputRouter scales pixel wheel deltas into
        // that space before cc consumes them, so the absolute impl offset is
        // already the value ScrollingCoordinator must reflect. Multiplying it
        // again here made every main-thread commit reset the active tree to a
        // different offset, observed as a jump or rebound at DPR != 1.
        let local = root_document
            .layout
            .borrow_mut()
            .ScrollMut()
            .DidCompositorScroll(native_element, offset, source_type);
        // ScrollableArea::DidCompositorScroll -> UpdateScrollOffset also runs
        // ScrollingCoordinator::UpdateCompositorScrollOffset
        // (paint_layer_scrollable_area.cc:478-482); the main cc ScrollTree
        // already holds the impl offset unless Blink clamped it.
        root_document.UpdateCompositorScrollOffsets();
        let Some(update) = local else {
            // The other frames' areas share the same cc scroll tree.
            let target = local_root.Tree().and_then(|tree| {
                tree.ReflectCompositorScrollElement(native_element, offset, source_type)
            });
            processed.set(sequence);
            return Ok(target);
        };
        local_root.ApplyAnimationMutation(animation::AnimationMutation::InvalidatePaintBatch);
        // DidCompositorScroll has already committed the resident native area,
        // the offset's only owner; the Document enqueues the scroll event and
        // queues the compositor acknowledgement for the retained
        // fragment/property state.
        let invalidation = root_document.document.DidCompositorScroll(
            update.target_node_id,
            update.before,
            update.offset,
        );
        local_root.ApplyInvalidation(invalidation);
        processed.set(sequence);
        Ok(Some(update.target_node_id))
    }
}

impl LayerTreeHostClient for WidgetClient<'_> {
    fn Now(&self) -> CompositorTimeTicks {
        self.widget.compositor_executor.Now()
    }

    /// WidgetBase::BeginMainFrame (widget_base.cc), run by
    /// LayerTreeView::BeginMainFrame: the Page's rendering opportunity.
    fn BeginMainFrame(&mut self, _args: &compositor_values::begin_frame::BeginFrameArgs) {
        // The applied impl deltas and their property-tree commit belong to
        // this main frame; they land before the lifecycle runs.
        self.CommitCompositorScrollOffsets();
        let Some((update_rendering, (width, height, scale))) = self.update_rendering.as_mut() else {
            // The test presenter's Page schedules its own lifecycle; the
            // offsets this frame applied commit with it.
            self.commit_scroll_offsets = true;
            return;
        };
        let (width, height, scale) = (*width, *height, *scale);
        match update_rendering() {
            Ok(artifact) => {
                self.push = artifact.map(|artifact| (artifact, width, height, scale));
            }
            Err(error) => self.Fail(error),
        }
    }

    /// WidgetBase::UpdateVisualState ends with
    /// LocalFrameView::PushPaintArtifactToCompositor (local_frame_view.cc:
    /// 3253,3348-3351), which hands PaintArtifactCompositor::Update the
    /// PaintController's artifact; Layerize retains that same Arc.
    fn UpdateLayerTreeHost(&mut self) {
        let Some((artifact, width, height, scale)) = self.push.take() else {
            return;
        };
        let _trace = browser_tracing::span("lifecycle", "Page.PushPaintArtifactToCompositor");
        if let Err(error) = self.widget.PushPaintArtifactToCompositor(&artifact, width, height, scale) {
            self.Fail(error);
        }
    }

    // LayerTreeView::BeginMainFrameNotExpectedSoon / Until: Blink's
    // WidgetBase uses them for idle-period scheduling, which the Page's
    // event loop does not take from the compositor.
    fn BeginMainFrameNotExpectedSoon(&mut self) {}
    fn BeginMainFrameNotExpectedUntil(&mut self, _time: CompositorTimeTicks) {}

    /// LayerTreeView::ApplyViewportChanges -> WebFrameWidgetImpl::
    /// ApplyViewportChanges -> WebViewImpl::ApplyViewportChanges: the page
    /// scale delta and the inner viewport scroll reach the VisualViewport
    /// (web_view_impl.cc ApplyViewportChanges, visual_viewport.cc
    /// SetScaleAndLocation).
    fn ApplyViewportChanges(
        &mut self,
        _page_scale_factor: f32,
        data: &layerize::commit::compositor_commit_data::CompositorCommitData,
    ) {
        let Some((page, local_root)) = self.widget.Page().zip(self.widget.LocalRoot()) else {
            return;
        };
        page.visual_viewport.ApplyCompositorChanges(
            data.page_scale_delta,
            gfx::Vector2dF::new(
                data.inner_viewport_scroll.scroll_delta.x(),
                data.inner_viewport_scroll.scroll_delta.y(),
            ),
        );
        self.widget.layer_tree.UpdatePageScale(&page.visual_viewport.zoom.borrow());
        page.visual_viewport.UpdatePaintPropertyNodesIfNeeded(&local_root);
        page.ScheduleFrame();
        self.commit_scroll_offsets = true;
    }

    /// LayerTreeView::UpdateCompositorScrollState ->
    /// WebFrameWidgetImpl::UpdateCompositorScrollState: the scroll
    /// containers whose compositor scroll finished.
    fn UpdateCompositorScrollState(
        &mut self,
        scroll: layerize::commit::main_effects::CompositorScrollState,
    ) {
        let widget = self.widget;
        let gesture_ended = widget.wheel_scroll_active.get() && !scroll.is_scroll_active;
        widget.wheel_scroll_active.set(scroll.is_scroll_active);
        if gesture_ended || !scroll.done_containers.is_empty() {
            // The final native offsets precede completion; active commits
            // keep their compositor-only route.
            if let Some(tree) = widget.LocalRoot().and_then(|frame| frame.Tree()) {
                tree.CommitCompositorScrollOffsets();
            }
        }
        // ScrollableArea::OnScrollFinished (scrollable_area.cc:1162-1188)
        // marks the local root's hover state dirty for every scroller whose
        // scroll finished. cc reports those scrollers as
        // scroll_end_data.done_containers (WebFrameWidgetImpl::
        // SendEndOfScrollEvents, web_frame_widget_impl.cc:1527-1557); a
        // gesture whose begin and end reach main in the same commit never
        // shows an active state, so the done containers, not only the
        // active -> inactive transition, mark it.
        if gesture_ended || !scroll.done_containers.is_empty() {
            widget.scroll_finished_hover_dirty.set(true);
        }
    }

    /// cc::ScrollCallbacks::DidCompositorScroll ->
    /// PaintArtifactCompositor::DidCompositorScroll ->
    /// ScrollingCoordinator (paint_artifact_compositor.cc,
    /// scrolling_coordinator.cc).
    fn DidCompositorScroll(
        &mut self,
        sequence: u64,
        element: layerize::commit::input_types::ElementId,
        offset: layerize::commit::geometry::PointF,
        source: layerize::commit::scroll_source_type::ScrollSourceType,
        _snap: Option<layerize::commit::scroll_snap_data::TargetSnapAreaElementIds>,
    ) {
        // ApplyViewportChanges already took the inner viewport delta. Its PAC
        // callback carries the same synthetic VisualViewport element, which
        // has no DOM/Layout owner: acknowledge it without reflecting it
        // through ScrollingCoordinator's DOM path.
        if self.IsVisualViewportScrollElement(element) {
            let processed = &self.widget.processed_compositor_scroll_sequence;
            processed.set(processed.get().max(sequence));
            browser_tracing::instant(
                "input",
                "Page.VisualViewportScrollOffsetApplied",
                &[
                    ("sequence", sequence as f64),
                    ("element", element.GetInternalValue() as f64),
                    ("offset_x", f64::from(offset.x())),
                    ("offset_y", f64::from(offset.y())),
                ],
            );
            return;
        }
        let target = match self.ApplyCompositorScrollOffset(
            sequence,
            element,
            Offset {
                x: f64::from(offset.x()),
                y: f64::from(offset.y()),
            },
            source,
        ) {
            Ok(target) => target,
            Err(error) => return self.Fail(error),
        };
        let Some(target) = target else {
            browser_tracing::instant(
                "input",
                "Page.CompositorScrollOwnerMissing",
                &[
                    ("sequence", sequence as f64),
                    ("element", element.GetInternalValue() as f64),
                ],
            );
            return;
        };
        browser_tracing::instant(
            "input",
            "Page.CompositorScrollOffsetApplied",
            &[
                ("sequence", sequence as f64),
                ("element", element.GetInternalValue() as f64),
                ("target", target as f64),
            ],
        );
    }

    /// cc::ScrollCallbacks::DidChangeScrollbarsHidden ->
    /// ScrollingCoordinator::DidChangeScrollbarsHidden
    /// (core/page/scrolling/scrolling_coordinator.cc:88-100). The element-id
    /// lookup is shared with compositor scroll offsets; the native
    /// PaintLayerScrollableArea retains the visibility.
    fn DidChangeScrollbarsHidden(
        &mut self,
        element: layerize::commit::input_types::ElementId,
        hidden: bool,
    ) {
        let native_element = foundation::CompositorElementId::new(element.GetInternalValue());
        let Some(page) = self.widget.Page() else {
            return;
        };
        if page
            .FrameTree()
            .UpdateCompositorScrollbarsHiddenElement(native_element, hidden)
        {
            self.commit_scroll_offsets = true;
            return;
        }
        let Some(main) = self.widget.LocalRoot().and_then(|frame| frame.CurrentDocument()) else {
            return;
        };
        let target = main
            .layout
            .borrow()
            .Query()
            .CompositorScrollArea(native_element)
            .map(|area| area.target_node_id);
        if target.is_some_and(|target| {
            !main
                .layout
                .borrow_mut()
                .Apply(
                    main.document.borrow().GetDocument(),
                    layout::mutation::LayoutMutation::Scroll(
                        layout::mutation::ScrollMutation::UpdateScrollbarsHiddenIfOverlay {
                            node_id: target,
                            hidden,
                        },
                    ),
                )
                .is_empty()
        }) {
            page.InvalidateLayoutOutput();
            page.ScheduleFrame();
            self.commit_scroll_offsets = true;
        }
    }

    /// cc::AnimationDelegate -> ScrollAnimatorCompositorCoordinator.
    fn NotifyScrollAnimationFinished(
        &mut self,
        completion: scroll_animation::compositor_mutation::ScrollAnimationCompletion,
    ) {
        if let Some(page) = self.widget.Page() {
            page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::NotifyScrollAnimationFinished(completion));
        }
    }

    // LayerTreeView::OnDeferMainFrameUpdatesChanged / OnDeferCommitsChanged:
    // WidgetBase records paint-holding metrics only.
    fn OnDeferMainFrameUpdatesChanged(&mut self, _deferred: bool) {}
    fn OnDeferCommitsChanged(
        &mut self,
        _deferred: bool,
        _reason: layerize::commit::paint_holding::PaintHoldingReason,
    ) {
    }

    /// LayerTreeView::DidCommit -> WidgetBase::DidCommit ->
    /// WebFrameWidgetImpl::DidCommit: the commit finish time of the pending
    /// Event Timing entries (WindowPerformance::
    /// SetCommitFinishTimeStampForPendingEvents).
    fn DidCommit(
        &mut self,
        _source_frame_number: i32,
        timestamps: layerize::commit::commit_state::CommitTimestamps,
    ) {
        let Some(time) = self
            .commit_clock
            .and_then(|clock| clock.Instant(timestamps.finish))
        else {
            return;
        };
        let time = self.widget.CompositorClock().InputTime(time);
        // The local root's LocalDOMWindow WindowPerformance.
        if let Some(timing) = self
            .widget
            .LocalRoot()
            .and_then(|frame| frame.WindowPerformanceTiming())
        {
            timing
                .EventTimingSource()
                .SetCommitFinishTimeStampForPendingEvents(time);
        }
    }

    /// WebViewImpl::DidCompletePageScaleAnimation.
    fn DidCompletePageScaleAnimation(&mut self, _source_frame_number: i32) {
        if let Some(page) = self.widget.Page() {
            page.visual_viewport.DidCompletePageScaleAnimation();
        }
    }

    fn DidCommitAndDrawFrame(&mut self, _source_frame_number: i32) {}

    // The Event Timing presentation callbacks reach the widget from the
    // embedding's own presentation feedback (`Page::EventTimingDidPresent`,
    // `EventTimingDidSwap`); the cc presentation notifications carry nothing
    // else the Page records.
    fn DidPresentCompositorFrame(
        &mut self,
        _frame_token: u32,
        _details: &layerize::commit::presentation_time_callback::FrameTimingDetails,
    ) {
    }
    fn PresentationPromiseSwapped(&mut self, _request: u64, _frame_token: u32, _swap_time: CompositorTimeTicks) {}
    fn PresentationPromiseDidNotSwap(&mut self, _request: u64, _failure_time: CompositorTimeTicks) {}

    // WidgetBase::DidLoseLayerTreeFrameSink requests a new frame sink; the
    // embedding owns the frame sink's lifetime.
    fn DidLoseLayerTreeFrameSink(&mut self) {}
    fn NotifyCompositorMetricsTrackerResults(
        &mut self,
        _results: compositor_values::frame_sequence_metrics::CustomTrackerResults,
    ) {
    }
    fn DidNotProduceFrame(
        &mut self,
        _ack: compositor_values::begin_frame::BeginFrameAck,
        _reason: compositor_values::frame_skipped_reason::FrameSkippedReason,
    ) {
    }
    // VideoFrameSubmitter frames are submitted with each new video frame
    // (`PublishVideoFrame`), not on the video BeginFrame.
    fn VideoBeginFrame(&mut self, _controller: u64, _args: compositor_values::begin_frame::BeginFrameArgs) {}
    fn VideoNeedsBeginFrames(&mut self, _needs: bool) {}
}

// The widget entry points the Page's lifecycle, frames and resources reach
// (LocalFrameView / ChromeClient -> WebFrameWidgetImpl / LayerTreeView).
impl WebFrameWidget {
    fn MainTaskRunner(&self) -> layerize::commit::main_callbacks::TaskRunner {
        Arc::new(PageMainTaskRunner(self.compositor_executor.clone()))
    }

    /// The test presenter creates both halves on this thread over the
    /// in-process Proxy queues (decision D1). The external runtime creates
    /// its halves on their own threads (`Page::StartExternalCompositor` and
    /// the embedding's impl runner).
    pub(super) fn EnsureCompositor(&self) -> io::Result<()> {
        if self.IsExternal() {
            return if self.layer_tree.HasHost() {
                Ok(())
            } else {
                Err(io::Error::other("external Page compositor is not started"))
            };
        }
        if self.presenter.borrow().is_some() {
            return Ok(());
        }
        let page = self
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
                viewport, &page.settings, !page.should_paint_base_background_color.get(),
            ),
            to_impl.clone(),
            self.MainTaskRunner(),
        )?;
        self.layer_tree.Start(None);
        self.layer_tree.SetVisible(viewport.visible);
        let presenter = SynchronousPresenter::new(
            page.settings.input.scroll,
            init,
            to_impl,
            to_main,
            self.compositor_executor.clone(),
            self.compositor_raster_executor.clone(),
            &page.raster_engine,
            page.font_render,
        )?;
        *self.presenter.borrow_mut() = Some(presenter);
        Ok(())
    }

    /// Runs `f` on the test presenter with the widget as LayerTreeHostClient,
    /// creating both halves first when `create`.
    pub(super) fn WithPresenter<T>(
        &self,
        create: bool,
        f: impl FnOnce(&mut SynchronousPresenter, &LayerTreeView, &mut WidgetClient<'_>) -> io::Result<T>,
    ) -> io::Result<T> {
        if create {
            self.EnsureCompositor()?;
        }
        let mut presenter = self.presenter.borrow_mut();
        let presenter = presenter.as_mut().ok_or_else(|| {
            if self.IsExternal() {
                io::Error::other("Page compositor is externally presented")
            } else {
                io::Error::other("wheel input requires a committed resident compositor")
            }
        })?;
        let mut client = WidgetClient::new(self);
        let result = f(presenter, &self.layer_tree, &mut client);
        let finished = client.Finish();
        let value = result?;
        finished?;
        Ok(value)
    }

    /// The test presenter runs the in-process Proxy tasks the main half
    /// posted (SetNeedsCommitOnImpl, ...) like SingleThreadProxy, after
    /// synchronous main-half calls (LayerTreeHost setters, PAC direct
    /// updates, the main AnimationHost, scrollbar layers). The external
    /// runtime's ProxyMain posts to the compositor thread itself.
    pub(super) fn RunInProcessProxyTasks(&self) -> io::Result<()> {
        // A presenter call in progress drains the queues itself.
        let idle_presenter = self
            .presenter
            .try_borrow()
            .is_ok_and(|presenter| presenter.is_some());
        if self.IsExternal() || !idle_presenter {
            return Ok(());
        }
        self.WithPresenter(false, |presenter, host, client| {
            presenter.RunInProcessProxyTasks(host, client)
        })
    }

    /// LocalFrameView::PushPaintArtifactToCompositor of `artifact` at the
    /// viewport; the canvas child records PAC published reach the local
    /// root's Document (HTMLCanvasElement's child paint records).
    fn PushPaintArtifactToCompositor(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        let records = self
            .layer_tree
            .UpdatePaintArtifact(artifact, width, height, scale)?;
        if let Some(records) = records {
            if let Some(document) = self.LocalRoot().and_then(|frame| frame.CurrentDocument()) {
                document
                    .document
                    .borrow()
                    .GetDocument()
                    .PublishCanvasChildRecords(records);
            }
        }
        // LocalFrameView::RunPaintLifecyclePhase (local_frame_view.cc:2975-2987)
        // updates scroll animations after PAC has installed this frame's nodes.
        if let Some(page) = self.Page() {
            page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::UpdateCompositorScrollAnimations);
        }
        Ok(())
    }

    /// LocalFrameView::RunPaintLifecyclePhase (local_frame_view.cc:3253,
    /// 3348-3351) ends every lifecycle update that reached Paint with
    /// PushPaintArtifactToCompositor, not only the update ProxyMain::
    /// BeginMainFrame runs. PaintArtifactCompositor::Update turns each
    /// display item's paint invalidation reason into cc
    /// Layer::SetNeedsDisplayRect, which accumulates in the layer's
    /// update_rect_ and requests the next commit (layer.cc:1485-1500). A
    /// later Paint moves that item from the cache with reason kNone, so an
    /// unpushed intermediate artifact loses its raster invalidation and the
    /// tiles outside the next dirty rect keep stale pixels. Outside a main
    /// frame the LayerTreeHost keeps its current viewport, the one last
    /// pushed; before the first push there is no earlier artifact to lose.
    pub(super) fn PushPaintArtifactAfterLifecycle(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
    ) -> io::Result<()> {
        let layer_tree = &self.layer_tree;
        if layer_tree.in_main_frame.get() || !layer_tree.HasHost() {
            return Ok(());
        }
        let Some((width, height, scale)) = layer_tree.PushedViewport() else {
            return Ok(());
        };
        self.PushPaintArtifactToCompositor(artifact, width, height, scale)
    }

    pub(super) fn ScrollAnimationTimeline(
        &self,
        element: foundation::CompositorElementId,
    ) -> Option<i32> {
        let tree = &self.layer_tree;
        if tree.shut_down.get()
            || !foundation::CompositorElementId::IsValidInternalValue(element.GetInternalValue())
        {
            return None;
        }
        let id = compositor_values::input_types::ElementId::new(element.GetInternalValue());
        if tree.host.get()?.layerize.borrow().Query().ShouldScrollOnMainThread(id) {
            return None;
        }
        Some(*tree.scroll_animation_timeline.get_or_init(
            scroll_animation::animation_id_provider::AnimationIdProvider::NextTimelineId,
        ))
    }

    pub(super) fn ApplyScrollAnimation(
        &self,
        mutation: scroll_animation::compositor_mutation::ScrollAnimationMutation,
    ) {
        if !self.layer_tree.shut_down.get() {
            self.layer_tree.Host().layerize.borrow_mut()
                .Apply(LayerizeMutation::ScrollAnimation(mutation));
        }
    }

    /// A KeyframeModel change on the main AnimationHost (`LayerTreeView::
    /// ApplyPropertyAnimation`). `false` when the external runtime has not
    /// started the main half yet: as in Blink without a compositor, the
    /// animation stays on the document thread.
    pub(super) fn ApplySourcePropertyAnimation(
        &self,
        mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) -> io::Result<bool> {
        if self.IsExternal() {
            if !self.layer_tree.HasHost() {
                return Ok(false);
            }
        } else {
            self.EnsureCompositor()?;
        }
        self.layer_tree.ApplyPropertyAnimation(mutation);
        Ok(true)
    }

    /// WebMediaPlayerImpl -> VideoFrameCompositor -> VideoFrameSubmitter for
    /// the video element `node_id`: the frame's child Surface is published
    /// and its cc::SurfaceLayer returned for the element's paint owner.
    pub(super) fn PublishVideoFrame(
        &self,
        node_id: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<Arc<dyn paint::artifact::ForeignLayer>> {
        self.EnsureCompositor()?;
        let page = self
            .Page()
            .ok_or_else(|| io::Error::other("the widget's Page is gone"))?;
        self.videos.PublishVideoFrame(
            node_id,
            video,
            &WidgetVideoClient {
                widget: self,
                raster: &page.raster_engine,
            },
        )
    }

    /// The test presenter's PaintInto fast path forgets the presented
    /// artifact: the next Render commits again.
    pub(super) fn InvalidatePreparedArtifact(&self) {
        // A presenter call in progress records its own presented artifact
        // when it finishes.
        if let Ok(mut presenter) = self.presenter.try_borrow_mut() {
            if let Some(presenter) = presenter.as_mut() {
                presenter.InvalidatePresented();
            }
        }
    }

    /// ChromeClientImpl::InjectScrollbarGestureScroll, cc:442-449, and
    /// WebFrameWidgetImpl::InjectScrollbarGestureScroll, cc:4326-4355.
    ///
    /// Interaction has already selected the ScrollableArea and applied the
    /// local-root input scale. The generated event retains that opaque scroll
    /// identity and is posted at once to the compositor thread's task runner
    /// (WidgetInputHandlerManager::DispatchScrollGestureToCompositor,
    /// widget_input_handler_manager.cc:626-638), whose input handler
    /// (HandleInputEventWithLatencyOnInputHandlingThread, cc:640-647) runs
    /// it; neither this callback nor a scrollbar timer mutates DOM scroll
    /// offsets. With single-thread compositing the in-process runner runs it
    /// as a main-thread task (cc:1257-1258).
    pub(super) fn InjectScrollbarGesture(
        &self,
        request: interaction::embedder::scroll::ScrollbarGesture,
    ) -> io::Result<()> {
        use compositor_values::input_types::{ElementId, ScrollGranularity};
        use interaction::{
            events::TimeTicks,
            input_events::web::{ScrollGranularity as SourceGranularity, Type, WebGestureEvent},
        };

        let element = request.scroll_element_id.GetInternalValue();
        if !ElementId::IsValidInternalValue(element)
            || !request.delta.x().is_finite()
            || !request.delta.y().is_finite()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid injected scrollbar gesture",
            ));
        }
        let phase = match request.gesture_type {
            Type::kGestureScrollBegin => ScrollPhase::Begin,
            Type::kGestureScrollUpdate => ScrollPhase::Update,
            Type::kGestureScrollEnd => ScrollPhase::End,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "scrollbar injection requires a scroll gesture",
                ));
            }
        };
        // The external compositor supplies its own absolute clock domain.
        // Local pipelines use the identical mapping owned by their executor.
        let now = std::time::Instant::now();
        let timestamp = self.external_clock.borrow().map_or_else(
            || self.compositor_executor.TimeTicks(now),
            |mapping| mapping.TimeTicks(now),
        );
        let mut gesture = WebGestureEvent::GenerateInjectedScrollbarGestureScroll(
            request.gesture_type,
            TimeTicks::FromInternalValue(timestamp.since_origin().InMicroseconds()),
            gfx::PointF::default(),
            request.delta,
            request.granularity,
        );
        if phase == ScrollPhase::Begin {
            gesture.data.scroll_begin.scrollable_area_element_id = element;
        }
        let delta = match phase {
            ScrollPhase::Begin => Vector2dF::new(
                gesture.data.scroll_begin.delta_x_hint,
                gesture.data.scroll_begin.delta_y_hint,
            ),
            ScrollPhase::Update => Vector2dF::new(
                gesture.data.scroll_update.delta_x,
                gesture.data.scroll_update.delta_y,
            ),
            ScrollPhase::End => Vector2dF::default(),
        };
        let granularity = match request.granularity {
            SourceGranularity::kScrollByPrecisePixel => ScrollGranularity::kScrollByPrecisePixel,
            SourceGranularity::kScrollByPixel => ScrollGranularity::kScrollByPixel,
            SourceGranularity::kScrollByLine => ScrollGranularity::kScrollByLine,
            SourceGranularity::kScrollByPage => ScrollGranularity::kScrollByPage,
            SourceGranularity::kScrollByDocument => ScrollGranularity::kScrollByDocument,
        };
        self.PostCompositorTask(CompositorThreadTask::ImplInput(InputToImpl::ScrollbarGesture {
            scroll_element_id: ElementId::new(element),
            delta,
            granularity,
            event_timestamp: timestamp,
            phase,
        }));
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
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        if self.IsExternal() {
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
        self.EnsureCompositor()?;
        let (viewport, _) = self.layer_tree.ViewportFor(artifact, width, height, scale)?;
        self.layer_tree.SetViewport(viewport)?;
        self.WithPresenter(false, |presenter, host, client| {
            presenter.CommitArtifact(host, client, artifact, width, height, scale)
        })
    }

    /// The test presenter's PaintInto: commits `artifact`, then aggregates
    /// and renders the widget's Surface into `target`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn Render(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
        target: &mut [u32],
        format: PixelFormat,
        stride: usize,
    ) -> io::Result<RenderUpdate> {
        let profile_started = browser_tracing::profile_input().then(std::time::Instant::now);
        self.CommitArtifact(artifact, width, height, scale)?;
        let committed_at = profile_started.map(|_| std::time::Instant::now());
        let mut presenter = self.presenter.borrow_mut();
        presenter
            .as_mut()
            .ok_or_else(|| io::Error::other("Page compositor is externally presented"))?
            .RenderToTarget(
                width,
                height,
                target,
                format,
                stride,
                false,
                profile_started.zip(committed_at),
            )
    }
}

impl Page {
    /// Attach a browser-owned remote view to a local layout box. Only the
    /// Surface identity crosses this boundary. The producer retains its Page,
    /// resources and frame clock.
    pub fn SetEmbeddedSurface(
        &mut self,
        element: dom::Element,
        surface: Option<viz::adapter::SurfaceId>,
    ) -> io::Result<()> {
        {
            let owner = self.Document();
            let document = owner.GetDocument();
            if !element.Index(document).is_some_and(|index| document.IsConnectedToDocument(index)) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid embedding element"));
            }
        }
        let node_id = element.Id();
        let layer = surface.map(|id| {
            let range = viz::adapter::VizEngine::RuntimeSurfaceRange(id);
            self.state.widget.layer_tree.Host().layerize.borrow_mut()
                .CreateEmbeddedSurfaceLayer(range)
        });
        self.state.ApplyPaintMutation(paint::PaintMutation::SetCcLayer { node_id, layer });
        self.state.ApplyPaintMutation(paint::PaintMutation::SetPaintArtifactCompositorNeedsUpdate);
        self.state.MainFrame().ApplyInvalidation(foundation::LifecycleInvalidation::PAINT);
        Ok(())
    }

    pub(crate) fn SetBeginFrameSource(&mut self, source: Option<Arc<dyn BeginFrameSource>>) {
        *self.state.begin_frame_source.borrow_mut() = source.clone();
        self.state.has_begin_frame_source.set(source.is_some());
        if let Some(scripts) = self.MainWindow() {
            scripts.SetBeginFrameSource(source.clone());
        }
        self.begin_frame.source = source;
        self.begin_frame.requested = false;
        self.begin_frame.last_frame = None;
        self.Lifecycle().RequestBeginFrameIfNeeded();
    }
}

impl super::lifecycle::PageLifecycle<'_> {
    pub(super) fn RequestBeginFrameIfNeeded(&mut self) {
        self.state.widget.TakeScrollFinishedHoverDirty();
        if self.begin_frame.executing {
            return;
        }
        // Render-blocking styles/parser readiness is advanced by ordinary
        // loading tasks. Re-requesting an unrenderable dirty page each tick
        // cannot advance that work and must not compete with its task queue.
        // Once readiness changes, the next task reaches UpdateFrameIfNeeded.
        // Before the first PaintArtifact exists, cc has no active tree to
        // animate. Page readiness owns that first BeginMainFrame; admitting
        // cc's internal demand earlier can leave this owner-side request bit
        // attached to a no-update bootstrap transaction.
        // An external compositor owns its physical BeginFrame demand on the
        // impl sequence.  Routing that demand back through Page's source would
        // turn a compositor-only animation into ProxyMain::SetNeedsCommit:
        // Scheduler would wait for an empty BeginMainFrame before drawing the
        // active tree.  The embedding already keeps the physical source armed
        // while its resident compositor reports NeedsBeginFrames().  Only the
        // in-Page compositor needs this document-side forwarding path.
        let compositor_demand = !self.state.widget.IsExternal()
            && self.presentation.CurrentSequence().is_some()
            && self.state.widget.PresenterNeedsBeginFrames();
        // A dirty hover state is no demand of its own: MouseEventManager::
        // MarkHoverStateDirty only sets the bit (mouse_event_manager.cc:
        // 432-435) and the next BeginMainFrame that something else requests
        // recomputes it (web_frame_widget_impl.cc:3050-3055).
        let demand = compositor_demand
            || (self.presentation.IsRenderingReady(self.state)
                && (self.state.InteractionEngine().is_some_and(|engine| engine.WidgetInput().NeedsBeginFrame())
                    || self.state.widget.NeedsBeginMainFrame()
                    || (self.state.MainFrame().DomWindow().is_some()
                        && self.state.HasPendingScrollEvents())))
            || self.state.animation_begin_frame_requested.get()
            // Every frame's Document schedules its own SVGImage animations
            // (SVGImageChromeClient::ScheduleAnimation per image,
            // svg_image_chrome_client.cc:102-125); BeginMainFrame samples them
            // frame by frame.
            || self
                .state
                .FrameTree()
                .FramesInTreeOrder()
                .into_iter()
                .any(|frame| {
                    frame
                        .CurrentDocument()
                        .and_then(|doc| doc.Resources())
                        .is_some_and(|resources| resources.HasAnimatedImages())
                })
            || self.state.MainFrame().DomWindow()
                .is_some_and(|scripts| scripts.HasPendingAnimationFrames());
        if demand {
            if let Some(source) = &self.begin_frame.source {
                // The source owns request coalescing. A SetNeedsCommit request
                // can be absorbed by an already-pending compositor transaction
                // without delivering a BeginMainFrame to this Page; in that
                // case the local bit remains set, but later dirty work must be
                // allowed to restate its demand. Real sources are idempotent
                // while a physical pulse is pending.
                self.begin_frame.requested = true;
                source.request_begin_frame();
            }
        }
    }
    /// Whether this call is outside the rendering opportunity of a Page with
    /// a BeginFrameSource, so `DeferLifecycleForBeginFrame` will defer it.
    pub(super) fn LifecycleDeferredForBeginFrame(&self) -> bool {
        self.begin_frame.source.is_some() && !self.begin_frame.executing
    }
    pub(super) fn DeferLifecycleForBeginFrame(&mut self) -> bool {
        if self.LifecycleDeferredForBeginFrame() {
            self.RequestBeginFrameIfNeeded();
            true
        } else {
            false
        }
    }
}

impl WebFrameWidget {
    /// A compositor scroll that finished marked the local root's hover state
    /// dirty (`WidgetClient::UpdateCompositorScrollState`); the next
    /// BeginMainFrame recomputes it from the last mouse position
    /// (MouseEventManager::MarkHoverStateDirty).
    pub(super) fn TakeScrollFinishedHoverDirty(&self) {
        if self.scroll_finished_hover_dirty.take() {
            let Some(page) = self.Page() else { return };
            if let Some(engine) = page.InteractionEngine() {
                engine.MayUpdateHoverWhenContentUnderMouseChanged(page.FrameTree().root);
            }
        }
    }

    /// Delivers scroll completion feedback after a widget call.
    fn FinishWidgetCall<T>(&self, result: io::Result<T>) -> io::Result<T> {
        self.TakeScrollFinishedHoverDirty();
        result
    }

    /// The tail of synchronous main-half calls made by the Page (PAC direct
    /// updates, main AnimationHost KeyframeModels, scrollbar layers): the test
    /// presenter runs the in-process Proxy tasks they posted. The external
    /// runtime's ProxyMain posts to the compositor thread itself.
    pub(super) fn DidMutateMainCompositor(&self) -> io::Result<()> {
        let result = self.RunInProcessProxyTasks();
        self.FinishWidgetCall(result)
    }
}

impl super::lifecycle::PageLifecycle<'_> {
    /// Single-thread compositing: the tasks posted to the in-process
    /// compositor task runner run as main-thread tasks
    /// (widget_input_handler_manager.cc:1257-1258), then the test presenter
    /// runs the Proxy tasks the main half posted since (scrollbar layers
    /// changed by scrollbar animations outside the Page's own tasks
    /// included). The external runtime's compositor thread runs both.
    pub(super) fn RunInProcessCompositorTasks(&mut self) -> io::Result<()> {
        if self.state.widget.IsExternal() {
            return Ok(());
        }
        loop {
            let task = self.state.widget.task_runner.borrow().TakeTask();
            match task {
                Some(CompositorThreadTask::ImplInput(request)) => {
                    self.Input()?.Service(input::ScheduledInput::Impl(request))?;
                }
                Some(_) => unreachable!("only input-handler requests run in process"),
                None => break,
            }
        }
        self.state.widget.DidMutateMainCompositor()
    }
}

impl Page {
    /// Select the native Page runtime's impl-executor compositor. The runtime
    /// routes compositor disposition back through the same InputEvent, while
    /// direct embedders continue using Page's inline PaintInto pipeline.
    pub(crate) fn SetExternalCompositor(&mut self, external: bool) {
        // Media: webmediaplayer_impl.cc / video_frame_submitter.cc select the
        // embedder-owned Viz boundary before this producer creates cc state.
        let widget = &self.state.widget;
        assert!(
            !widget.layer_tree.HasHost()
                && widget.presenter.borrow().is_none()
                && widget.outbound_child_frames.borrow().is_empty()
                && widget.videos.IsEmpty(),
            "presentation ownership must be selected before compositor initialization"
        );
        widget.external.set(external);
    }

    /// Creates the Page's main compositor half on this (document) thread and
    /// starts its impl half on the compositor thread through `to_impl`
    /// (ProxyMain::Start, proxy_main.cc:898-914: posts Initialize with the
    /// ProxyImpl construction values and waits for it).
    pub fn StartExternalCompositor(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        to_impl: MainToImplQueue,
        compositor_task_runner: CompositorTaskRunner,
        compositor_input_blocking_task_runner: CompositorInputBlockingTaskRunner,
    ) -> io::Result<()> {
        let state = self.state.clone();
        let widget = &state.widget;
        assert!(widget.IsExternal());
        assert!(
            !compositor_task_runner.IsInProcess()
                && !compositor_input_blocking_task_runner.IsInProcess(),
            "the embedding posts to its compositor thread"
        );
        *widget.input_blocking_task_runner.borrow_mut() = Some(compositor_input_blocking_task_runner);
        // WidgetInputHandlerManager posts each main-thread acknowledgement
        // from the event's callback (DidHandleInputEventSentToMain,
        // widget_input_handler_manager.cc:1171-1230).
        if let Some(input) = self.MainThreadEventQueue() {
            let acks = compositor_task_runner.clone();
            input.SetDidHandleInputEventSentToMain(Arc::new(move |ack| {
                PostMainThreadEventAck(&acks, ack)
            }));
        }
        let in_process = std::mem::replace(&mut *widget.task_runner.borrow_mut(), compositor_task_runner);
        while let Some(task) = in_process.TakeTask() {
            widget.PostCompositorTask(task);
        }
        let viewport = InitialCompositorViewport(width, height, scale, state.page_visible.get())?;
        let init = widget.layer_tree.Initialize(
            &CompositorConfigWith(
                viewport, &state.settings, !state.should_paint_base_background_color.get(),
            ),
            to_impl,
            widget.MainTaskRunner(),
        )?;
        widget.layer_tree.Start(Some(init));
        widget.layer_tree.SetViewport(viewport)?;
        widget.layer_tree.SetVisible(viewport.visible);
        Ok(())
    }

    /// ProxyMain::SetNeedsAnimate (Blink's ChromeClient::ScheduleAnimation
    /// -> LayerTreeHost::SetNeedsAnimate).
    pub fn SetNeedsCompositorAnimate(&self) {
        self.state.widget.layer_tree.SetNeedsAnimate();
    }

    /// The Send + Sync ProxyMain request side, for the embedding's frame
    /// source (ScheduleAnimation from any document task).
    pub fn CompositorAnimateRequests(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let requests = self.state.widget.layer_tree.Requests()?;
        Some(Arc::new(move || requests.SetNeedsAnimate(false)))
    }

    /// ProxyMain::BeginMainFrame of the external runtime, one synchronous
    /// call (proxy_main.cc:174-580): the impl deltas and mutator events
    /// reach the widget, `before_lifecycle` and the Page lifecycle run
    /// (WidgetBase::BeginMainFrame), the resulting PaintArtifact is pushed
    /// (LocalFrameView::PushPaintArtifactToCompositor) at
    /// `width`x`height`@`scale`, and the commit or abort is posted to the
    /// impl thread.
    pub fn RunExternalBeginMainFrame(
        &mut self,
        state: Box<BeginMainFrameState>,
        args: foundation::begin_frame::BeginFrameArgs,
        width: u32,
        height: u32,
        scale: f64,
        before_lifecycle: &mut dyn FnMut(&mut Page),
    ) -> io::Result<MainFrameResult> {
        // The Page outlives a document replacement inside the lifecycle.
        let page = self.state.clone();
        if !page.widget.layer_tree.HasHost() {
            return Err(io::Error::other("external compositor is not started"));
        }
        let mut update_rendering = || -> io::Result<Option<Arc<paint::artifact::PaintArtifact>>> {
            self.state.widget.TakeScrollFinishedHoverDirty();
            {
                let _trace = browser_tracing::span("lifecycle", "Page.BeforeLifecycle");
                before_lifecycle(self);
            }
            self.UpdateRendering(args)?;
            // LocalFrameView::PushPaintArtifactToCompositor hands
            // PaintArtifactCompositor::Update the PaintController's artifact.
            let artifact = self.CurrentPaintArtifact().map(|artifact| Arc::clone(&artifact));
            Ok(artifact)
        };
        let update_rendering: &mut dyn FnMut() -> io::Result<Option<Arc<paint::artifact::PaintArtifact>>> =
            &mut update_rendering;
        let mut client = WidgetClient::new(&page.widget);
        client.update_rendering = Some((update_rendering, (width, height, scale)));
        let result = page.widget.layer_tree.BeginMainFrame(state, &mut client);
        let finished = client.Finish();
        self.state.widget.FinishWidgetCall(finished)?;
        Ok(result)
    }

    /// The layout zoom of the artifact last pushed to the main half (the
    /// impl side's InputRouter widget scale).
    pub fn CompositorInputScale(&self) -> f64 {
        self.state.widget.layer_tree.InputScale()
    }

    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame. Its commit
    /// timestamps are in the impl half's clock.
    pub fn RunCompositorImplTask(&mut self, task: ImplToMainTask) -> io::Result<()> {
        let page = self.state.clone();
        if !page.widget.layer_tree.HasHost() {
            return Ok(());
        }
        let mut client = WidgetClient::new(&page.widget);
        client.commit_clock = *page.widget.external_clock.borrow();
        page.widget.layer_tree.RunImplTask(task, &mut client);
        let finished = client.Finish();
        self.state.widget.FinishWidgetCall(finished)
    }

    pub fn BindExternalCompositorPresentationClock(&self, clock: PageCompositorClockMapping) {
        *self.state.widget.external_clock.borrow_mut() = Some(clock);
    }

    /// RenderWidgetHostViewAura::ShowWithVisibility (render_widget_host_view_aura.cc:
    /// 1064-1077,3726-3728). Resynchronize an evicted surface even when the
    /// viewport and PaintArtifact have not changed. The new parent sequence
    /// requests a normal cc commit via SetLocalSurfaceIdFromParent.
    pub fn RestoreEvictedSurface(&self) -> io::Result<()> {
        let tree = &self.state.widget.layer_tree;
        if let Some((size, scale)) = tree.surface_parameters.get() {
            tree.SetSurfaceParameters(size, f32::from_bits(scale), true)?;
        }
        Ok(())
    }

    pub fn NotifyPageVisibilityChanged(
        &self,
        visible: bool,
        changed_at: std::time::Instant,
    ) {
        if self.state.page_visible.replace(visible) == visible {
            return;
        }
        self.state.widget.layer_tree.SetVisible(visible);
        self.state
            .performance_visibility_changed_at
            .set(Some(changed_at));
        let time = self.state.widget.CompositorClock().InputTime(changed_at);
        if !visible {
            self.state
                .FrameTree()
                .ForEachWindowPerformance(|performance| performance.PageHidden(time));
        }
        // WindowPerformance::PageVisibilityChangedWithTimestamp's
        // AddVisibilityStateEntry (window_performance.cc:1636-1650), every
        // local frame's Window.
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(window) = frame.DomWindow() {
                if window.web_api.HasPerformanceTimeline() {
                    window.web_api.ReportPerformanceTimelineEntry(
                        webapi::realm_global::PerformanceTimelineReport::VisibilityState {
                            visible,
                            time,
                        },
                    );
                }
                window.DispatchVisibilityChange();
            }
        }
    }

    /// Transfers delegated media frames produced while applying document
    /// resource mutations. The external runtime submits these child Surfaces
    /// immediately before the parent CompositorFrame that references them.
    pub fn TakeChildCompositorFrames(&self) -> Vec<PageChildCompositorFrame> {
        self.state.widget.TakeChildFrames()
    }
}

#[allow(non_snake_case)]
impl WebFrameWidget {
    /// Whether the next main frame has work (WidgetBase's
    /// SetNeedsAnimate / ScheduleAnimation request is pending).
    pub(super) fn NeedsBeginMainFrame(&self) -> bool {
        self.needs_begin_main_frame.get()
    }
    /// ChromeClient::ScheduleAnimation: the next main frame must run the
    /// lifecycle.
    pub(super) fn SetNeedsBeginMainFrame(&self) {
        self.needs_begin_main_frame.set(true);
    }
    /// The main frame's lifecycle ran: the request is satisfied.
    pub(super) fn ClearNeedsBeginMainFrame(&self) {
        self.needs_begin_main_frame.set(false);
    }
}

#[test]
fn external_widget_publishes_the_input_router_scale() {
    let executor = Arc::new(PageCompositorExecutor::new(Arc::new(executor::InlineExecutor)));
    let widget = WebFrameWidget::new(executor.clone(), executor, false);
    widget.external.set(true);
    // No synchronous presenter exists when the embedder owns the impl thread.
    widget.layer_tree.input_scale.set(2.0);
    assert_eq!(widget.layer_tree.InputScale(), 2.0);
    widget.layer_tree.input_scale.set(1.0);
    assert_eq!(widget.layer_tree.InputScale(), 1.0);
}

#[test]
fn widget_visibility_reaches_compositor_without_a_paint() {
    crate::test_thread::run(|| {
        let page = Page::ForTesting(crate::CreatePageHostEnvironment(320, 200));
        let tree = &page.state.widget.layer_tree;
        let notify = |visible| page.NotifyPageVisibilityChanged(visible, std::time::Instant::now());
        notify(false);
        page.state.widget.EnsureCompositor().unwrap();
        let endpoint = tree.Requests().unwrap();
        assert!(!endpoint.IsVisible());
        notify(true);
        assert!(endpoint.IsVisible());
        notify(false);
        assert!(!endpoint.IsVisible());
        // An in-flight visual properties update cannot show a background tab.
        tree.SetViewport(InitialCompositorViewport(640, 400, 2.0, true).unwrap()).unwrap();
        assert!(!endpoint.IsVisible());
        notify(true);
        assert!(endpoint.IsVisible());
    });
}
