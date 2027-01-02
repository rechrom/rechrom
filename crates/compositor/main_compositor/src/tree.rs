//! Blink platform/widget/compositing/layer_tree_view.cc. The view owns
//! ProxyMain and the live layerizer. The embedding supplies its client
//! only for the duration of a main frame or a posted proxy task.
use super::*;
use compositor_tree::geometry::{Rect as CompositorRect, Size as CompositorSize};
use compositor_values::{
    compositor_config::{CompositorConfig, CompositorViewportState},
    surface_id::SurfaceRange,
    event_listener_properties::{EventListenerClass, EventListenerProperties},
};
use layerize::host::{LayerTreeHostClient, ProxyMain, ProxyMainState};
use layerize::mutation::{LayerizeUpdateInput, LcdTextPreference};
use std::cell::Cell;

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
    layerize: Rc<RefCell<dyn layerize::host::ILayerizeEngine>>,
    features: layerize::commit::property_tree_services::PropertyTreeFeatureValues,
}

/// Blink's LayerTreeView: the widget's main LayerTreeHost and the
/// VisualProperties it last applied.
pub(super) struct LayerTreeView {
    raster: Arc<dyn IRasterEngine>,
    layerize: Rc<RefCell<dyn layerize::host::ILayerizeEngine>>,
    pub(super) lcd_enabled: bool,
    host: std::cell::OnceCell<LayerTreeHost>,
    shut_down: Cell<bool>,
    // ProxyMain::BeginMainFrame is running (PaintArtifactCompositor::Update
    // is only admitted inside it).
    pub(super) in_main_frame: Cell<bool>,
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
    pushed_paint_artifact: RefCell<Option<frame::ArtifactKey>>,
    // ScrollingCoordinator's animation timeline, shared by this local root.
    scroll_animation_timeline: std::cell::OnceCell<i32>,
    // The layout zoom of the pushed artifact (InputRouter's widget scale).
    input_scale: Cell<f64>,
    viewport_insets: Cell<ViewportInsets>,
    // A synchronous presenter can start after the first listener was added.
    initial_touch_listeners: Cell<Option<EventListenerProperties>>,
}

/// Outside state changes on the main sequence. Presentation and ordered
/// proxy tasks have a separate lifecycle and can re-enter the document.
pub enum LayerTreeInput {
    PageScale(f32, f32, f32),
    ViewportInsets(ViewportInsets),
    TouchStartOrMoveListeners(EventListenerProperties),
    NeedsAnimate,
    NeedsCommit,
    ScrollAnimation(scroll_animation::compositor_mutation::ScrollAnimationMutation),
}

/// Main-sequence capabilities used by a layered widget. Startup hands
/// the synchronous presenter its shared raster service exactly once.
/// A snapshot output has no such protocol.
// Kept: layered compositor service, impl in main_compositor or the embedder
pub trait ILayerTreeView {
    fn Apply(&self, input: LayerTreeInput);
    fn ViewportInsets(&self) -> ViewportInsets;
    fn TraceLayerTree(&self);
    fn HasHost(&self) -> bool;
    fn StartExternal(
        &self,
        config: &CompositorConfig,
        viewport: CompositorViewportState,
        to_impl: MainToImplQueue,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
        allocator: &MemoryAllocator,
    ) -> io::Result<()>;
    fn StartInProcess(
        &self,
        config: &CompositorConfig,
        visible: bool,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
        allocator: &MemoryAllocator,
    ) -> io::Result<(
        Box<layerize::commit::proxy::ProxyImplInit>,
        MainToImplQueue,
        Arc<dyn IRasterEngine>,
    )>;
    fn AnimateRequests(&self) -> Option<Arc<dyn Fn() + Send + Sync>>;
    fn IsVisible(&self) -> bool;
    fn InputScale(&self) -> f64;
    fn HasResidentPaintArtifact(&self) -> bool;
    fn HasComposited(&self, element: foundation::CompositorElementId) -> bool;
    fn SetViewport(&self, viewport: CompositorViewportState) -> io::Result<()>;
    fn ApplyScrollbarPaint(
        &self,
        element: compositor_values::input_types::ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> bool;
    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<paint::artifact::PaintArtifact>,
        state: &paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> Option<cc_paint::CpuPaintRecord>;
    fn BeginMainFrame(
        &self,
        state: Box<BeginMainFrameState>,
        client: &mut dyn LayerTreeHostClient,
    ) -> MainFrameResult;
    fn RunImplTask(&self, task: ImplToMainTask, client: &mut dyn LayerTreeHostClient);
    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32>;
    fn RestoreEvictedSurface(&self) -> io::Result<()>;
    fn CreateEmbeddedSurfaceLayer(&self, range: SurfaceRange) -> ForeignLayer;
    fn CreateVideoSurfaceForeignLayer(&self, range: SurfaceRange) -> ForeignLayer;
    fn RasterEngine(&self) -> Arc<dyn IRasterEngine>;
    fn PushPaintArtifactToCompositor(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()>;
}

impl LayerTreeView {
    pub(super) fn new(
        layerize: Rc<RefCell<dyn layerize::host::ILayerizeEngine>>,
        raster: Arc<dyn IRasterEngine>,
    ) -> Self {
        Self {
            layerize,
            lcd_enabled: false,
            raster,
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
            initial_touch_listeners: Cell::new(None),
        }
    }

    fn Host(&self) -> &LayerTreeHost {
        self.host.get().expect("created main compositor half")
    }

    /// LayerTreeView::Initialize -> LayerTreeHost::CreateThreaded
    /// (cc/trees/layer_tree_host.cc:115-128) with ProxyMain posting to
    /// `to_impl`. Returns the ProxyImpl construction values that
    /// ProxyMain::Start posts with Initialize (proxy_main.cc:80-89,898-914).
    fn Initialize(
        &self,
        config: &CompositorConfig,
        to_impl: MainToImplQueue,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
        page_allocator: &crate::MemoryAllocator,
    ) -> io::Result<Box<layerize::commit::proxy::ProxyImplInit>> {
        assert!(!self.HasHost(), "one main compositor half per widget");
        let threaded = self.layerize.borrow_mut().Initialize(
            config,
            to_impl,
            main_task_runner,
            page_allocator.child("CompositorPaint"),
        )?;
        let endpoint = threaded.proxy.Endpoint().clone();
        let _ = self.host.set(LayerTreeHost {
            proxy: RefCell::new(threaded.proxy),
            endpoint,
            layerize: self.layerize.clone(),
            features: threaded.property_tree_features,
        });
        self.local_surface_id.set(Some(threaded.local_surface_id));
        if let Some(properties) = self.initial_touch_listeners.take() {
            self.Apply(LayerTreeInput::TouchStartOrMoveListeners(properties));
        }
        Ok(threaded.init)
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

    /// WidgetBase::SetHidden -> SetCompositorVisible (widget_base.cc:1557-1567,
    /// 1129-1134) -> LayerTreeView::SetVisible (layer_tree_view.cc:185-187).
    /// Hiding a widget need not produce another paint or viewport update.
    pub(super) fn SetVisible(&self, visible: bool) {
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
        let mut id = self
            .local_surface_id
            .get()
            .expect("created main compositor half");
        if allocate {
            id.parent_sequence_number = id
                .parent_sequence_number
                .checked_add(1)
                .ok_or_else(|| io::Error::other("parent LocalSurfaceId sequence exhausted"))?;
            self.local_surface_id.set(Some(id));
        }
        self.surface_parameters.set(Some((size, scale.to_bits())));
        self.Host()
            .layerize
            .borrow_mut()
            .Apply(LayerizeMutation::SetViewportRectAndScale {
                device_viewport_rect: CompositorRect::FromXYWH(0, 0, size.width(), size.height()),
                device_scale_factor: scale,
                local_surface_id_from_parent: id,
            });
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
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "raster scale must be positive",
            ));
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
    pub(super) fn UpdatePaintArtifact(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<Option<Arc<canvas::CanvasChildRecordPublication>>> {
        if self
            .pushed_paint_artifact
            .borrow()
            .as_ref()
            .is_some_and(|pushed| pushed.matches(artifact, width, height, scale))
        {
            return Ok(None);
        }
        let (viewport, layout_zoom) = self.ViewportFor(artifact, width, height, scale)?;
        self.SetViewport(viewport)?;
        let mut trace = browser_tracing::timeline::page_span("Layerize");
        trace.set(
            "display_items",
            artifact
                .display_items
                .get(&paint::artifact::artifact_access())
                .len() as f64,
        );
        trace.set(
            "chunks",
            artifact
                .chunks
                .get(&paint::artifact::artifact_access())
                .len() as f64,
        );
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
            Some(frame::ArtifactKey::new(artifact, width, height, scale));
        Ok(result.canvas_child_records)
    }

    /// The viewport the last artifact was pushed with.
    pub(super) fn PushedViewport(&self) -> Option<(u32, u32, f64)> {
        self.pushed_paint_artifact
            .borrow()
            .as_ref()
            .map(frame::ArtifactKey::viewport)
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
    pub(super) fn ApplyPropertyAnimation(
        &self,
        mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) {
        self.Host()
            .layerize
            .borrow_mut()
            .Apply(LayerizeMutation::PropertyAnimation(mutation));
    }
}

impl ILayerTreeView for LayerTreeView {
    fn Apply(&self, input: LayerTreeInput) {
        match input {
            LayerTreeInput::PageScale(scale, minimum, maximum) => {
                self.page_scale.set((scale, minimum, maximum));
            }
            LayerTreeInput::ViewportInsets(insets) => self.viewport_insets.set(insets),
            LayerTreeInput::TouchStartOrMoveListeners(properties) => {
                // WebFrameWidgetImpl::SetEventListenerProperties, web_frame_widget_impl.cc:2224-2233.
                if !self.shut_down.get() {
                    if let Some(host) = self.host.get() {
                        host.layerize.borrow_mut().Apply(LayerizeMutation::SetEventListenerProperties {
                            class: EventListenerClass::kTouchStartOrMove,
                            properties,
                        });
                    } else {
                        self.initial_touch_listeners.set(Some(properties));
                    }
                }
            }
            LayerTreeInput::NeedsAnimate => {
                if let Some(host) = self.host.get() {
                    host.endpoint.SetNeedsAnimate(false);
                }
            }
            LayerTreeInput::NeedsCommit => self.Host().endpoint.SetNeedsCommit(false),
            LayerTreeInput::ScrollAnimation(mutation) => {
                if self.HasHost() && !self.shut_down.get() {
                    self.Host()
                        .layerize
                        .borrow_mut()
                        .Apply(LayerizeMutation::ScrollAnimation(mutation));
                }
            }
        }
    }

    fn ViewportInsets(&self) -> ViewportInsets {
        self.viewport_insets.get()
    }

    fn TraceLayerTree(&self) {
        if let Some(host) = self.host.get() {
            use browser_tracing::timeline as tl;
            tl::instant(
                tl::DETAIL,
                "SetLayerTreeId",
                &|| tl::json!({"data":{"frame":tl::frame().id.to_string(), "layerTreeId":host.layerize.borrow().LayerTreeId()}}),
            );
        }
    }

    fn HasHost(&self) -> bool {
        self.host.get().is_some()
    }

    /// ProxyMain::Start (proxy_main.cc:898-914) sends construction values
    /// to the impl thread and waits before publishing visual properties.
    fn StartExternal(
        &self,
        config: &CompositorConfig,
        viewport: CompositorViewportState,
        to_impl: MainToImplQueue,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
        allocator: &MemoryAllocator,
    ) -> io::Result<()> {
        if to_impl.IsInProcess() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "external compositor requires a posting queue",
            ));
        }
        let init = self.Initialize(config, to_impl, main_task_runner, allocator)?;
        self.Host().proxy.borrow_mut().Start(Some(init));
        self.SetViewport(viewport)?;
        self.SetVisible(viewport.visible);
        Ok(())
    }

    /// In-process presentation constructs ProxyImpl on the same sequence.
    /// Its first real viewport comes from the first artifact.
    fn StartInProcess(
        &self,
        config: &CompositorConfig,
        visible: bool,
        main_task_runner: layerize::commit::main_callbacks::TaskRunner,
        allocator: &MemoryAllocator,
    ) -> io::Result<(
        Box<layerize::commit::proxy::ProxyImplInit>,
        MainToImplQueue,
        Arc<dyn IRasterEngine>,
    )> {
        let to_impl = MainToImplQueue::default();
        let init = self.Initialize(config, to_impl.clone(), main_task_runner, allocator)?;
        self.Host().proxy.borrow_mut().Start(None);
        self.SetVisible(visible);
        Ok((init, to_impl, self.raster.clone()))
    }

    /// The Send + Sync request side of ProxyMain, for frame sources.
    fn AnimateRequests(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let endpoint = self.host.get()?.endpoint.clone();
        Some(Arc::new(move || endpoint.SetNeedsAnimate(false)))
    }

    fn IsVisible(&self) -> bool {
        self.host
            .get()
            .is_some_and(|host| host.endpoint.IsVisible())
    }

    /// The layout zoom of the artifact last pushed to the main half (the
    /// impl side's InputRouter widget scale).
    fn InputScale(&self) -> f64 {
        self.input_scale.get()
    }

    /// A direct PaintArtifactCompositor property update is admissible only
    /// after the main half has installed at least one PaintArtifact.
    fn HasResidentPaintArtifact(&self) -> bool {
        self.host
            .get()
            .is_some_and(|host| host.layerize.borrow().Query().HasResidentPaintArtifact())
    }

    fn HasComposited(&self, element: foundation::CompositorElementId) -> bool {
        let id = compositor_values::input_types::ElementId::new(element.GetInternalValue());
        self.host.get().is_some_and(|host| host.layerize.borrow().Query().HasComposited(id))
    }

    /// LayerTreeHost::SetViewportRectAndScale with the parent LocalSurfaceId
    /// and page scale limits (Blink applies VisualProperties on
    /// the main thread; layer_tree_host.cc:1477-1530).
    fn SetViewport(&self, viewport: CompositorViewportState) -> io::Result<()> {
        let parameters = (viewport.size, viewport.device_scale_factor.to_bits());
        let changed = self
            .surface_parameters
            .get()
            .is_some_and(|old| old != parameters);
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
            layerize.Apply(LayerizeMutation::SetVisualDeviceViewportSize(
                CompositorSize::new(
                    (viewport.size.width() as f32 * dsf).ceil() as i32,
                    (visible_height as f32 * dsf).ceil() as i32,
                ),
            ));
            layerize.Apply(LayerizeMutation::SetPageScaleFactorAndLimits {
                page_scale_factor: viewport.page_scale_factor,
                min_page_scale_factor: viewport.min_page_scale_factor,
                max_page_scale_factor: viewport.max_page_scale_factor,
            });
        }
        Ok(())
    }

    /// Blink's live WebScrollbar values on the resident composited
    /// PaintedScrollbarLayer (PaintArtifactCompositor's scrollbar layer for
    /// `element`; scrollbar_display_item.h:93-106,
    /// painted_scrollbar_layer.cc:185-283), synchronously on the main half;
    /// the layer asks LayerTreeHost for a commit. `false` when the scrollbar
    /// has no resident composited layer: the caller falls back to Blink's
    /// ordinary targeted scrollbar paint invalidation.
    fn ApplyScrollbarPaint(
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

    fn ConvertPaintArtifactSubsetToRecord(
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
    fn BeginMainFrame(
        &self,
        state: Box<BeginMainFrameState>,
        client: &mut dyn LayerTreeHostClient,
    ) -> MainFrameResult {
        let host = self.Host();
        self.in_main_frame.set(true);
        let result =
            host.proxy
                .borrow_mut()
                .BeginMainFrame(state, &host.layerize, &host.features, client);
        self.in_main_frame.set(false);
        result
    }

    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame
    /// (proxy_main.cc:98-146,582-643), with the widget as its
    /// LayerTreeHostClient.
    fn RunImplTask(&self, task: ImplToMainTask, client: &mut dyn LayerTreeHostClient) {
        let host = self.Host();
        host.proxy
            .borrow_mut()
            .RunImplTask(task, &host.layerize, client);
    }

    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32> {
        if self.shut_down.get()
            || !foundation::CompositorElementId::IsValidInternalValue(element.GetInternalValue())
        {
            return None;
        }
        let id = compositor_values::input_types::ElementId::new(element.GetInternalValue());
        if self
            .host
            .get()?
            .layerize
            .borrow()
            .Query()
            .ShouldScrollOnMainThread(id)
        {
            return None;
        }
        Some(*self.scroll_animation_timeline.get_or_init(
            scroll_animation::animation_id_provider::AnimationIdProvider::NextTimelineId,
        ))
    }

    /// RenderWidgetHostViewAura::ShowWithVisibility (render_widget_host_view_aura.cc:
    /// 1064-1077,3726-3728). An evicted surface needs a fresh parent sequence.
    fn RestoreEvictedSurface(&self) -> io::Result<()> {
        if let Some((size, scale)) = self.surface_parameters.get() {
            self.SetSurfaceParameters(size, f32::from_bits(scale), true)?;
        }
        Ok(())
    }

    fn CreateEmbeddedSurfaceLayer(&self, range: SurfaceRange) -> ForeignLayer {
        self.Host()
            .layerize
            .borrow_mut()
            .CreateEmbeddedSurfaceLayer(range)
    }

    fn CreateVideoSurfaceForeignLayer(&self, range: SurfaceRange) -> ForeignLayer {
        self.Host()
            .layerize
            .borrow_mut()
            .CreateVideoSurfaceForeignLayer(range)
    }

    fn RasterEngine(&self) -> Arc<dyn IRasterEngine> {
        self.raster.clone()
    }

    /// LocalFrameView::PushPaintArtifactToCompositor of `artifact` at the
    /// viewport; the canvas child records PAC published reach the local
    /// root's Document (HTMLCanvasElement's child paint records).
    fn PushPaintArtifactToCompositor(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        let records = self.UpdatePaintArtifact(artifact, width, height, scale)?;
        client.DidUpdatePaintArtifact(records)
    }
}
