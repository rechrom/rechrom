//! Page-local compositor command/effect boundary.
//!
//! The assembly owns PAC, main/impl trees, scheduling and tile resources. The
//! embedding supplies execution placement and actual raster storage/replay;
//! neither capability receives a Page, compositor owner or retained tree.
pub use crate::cc::{
    input::scroll_snap_data::TargetSnapAreaElementIds, trees::scroll_source_type::ScrollSourceType,
};
pub use crate::runtime::host_metrics::CustomTrackerResults;
pub use layerize_commit::main_effects::CompositorScrollState;
pub use layerize_commit::paint_holding::{
    CommitDeferralReason, FrameLifecycleMutation, PaintHoldingReason,
};
pub use crate::runtime::metadata::FrameTimingDetails as CompositorFrameTimingDetails;
pub use layerize_commit::proxy::CompositorEmbedderNotification;
use compositor_scheduler::begin_frame::BeginFrameArgs;
use compositor_scheduler::begin_frame::BeginFrameId;
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use compositor_scheduler::TimeDelta;
use compositor_scheduler::TimeTicks;
use crate::runtime::resources::RasterReturnedResource;
use crate::CompositorFrameSubmission;
pub use compositor_animation::compositor_mutation::PropertyAnimationMutation;
pub use compositor_animation::keyframe_model::{
    CompositorAnimationCurve, Direction as AnimationDirection, FillMode as AnimationFillMode,
};
pub use compositor_animation::keyframed_animation_curve::{
    KeyframedFloatAnimationCurve, KeyframedTransformAnimationCurve,
    TimingFunction as AnimationTimingFunction,
};
pub use compositor_tree::target_property::Type as AnimationTargetProperty;
use crate::frame::assembly::{
    HostEngines, ILayerTreeHostEngine, IProxyImpl, LayerTreeHostEngine, LayerTreeHostInit, MutatorHost,
};
use crate::frame::{
    DrawEngine, FrameEngine, IDrawEngine, IFrameEngine, ISchedulerEngine, ITreeSyncEngine,
    ITileEngine, RenderPassEngine, SchedulerEngine, TileEngine, TreeSyncEngine,
};
use std::{fmt, io, rc::Rc, sync::Arc};

/// Independent sequenced execution capability (an embedder service, defined
/// next to the task runners that use it in `compositor_trees`).
pub use compositor_trees::CompositorExecutor;

/// Resource allocation and replay primitives, implemented by the raster
/// package. Selection, dependency graphs and completion accounting stay inside
/// the compositor. Frame resources directly retain this backend's read lease.
pub use cc_raster::raster_buffer_provider::CompositorRasterProvider;

/// The services the embedding injects at `Initialize`: the impl
/// sequence's task runner and clock, the raster worker executor and the
/// raster/UI resource backends (Chromium's LayerTreeHostImpl receives its
/// TaskRunnerProvider, RasterContextProvider and TaskGraphRunner the same
/// way, cc/trees/layer_tree_host_impl.cc Create). Presentation stays with
/// the embedding: it receives the move-only frames of `CompositorOutput`
/// and returns acknowledgements, presentation feedback and resources.
#[derive(Clone)]
pub struct CompositorServices {
    pub compositor: Arc<dyn CompositorExecutor>,
    pub raster: Arc<dyn CompositorExecutor>,
    pub discardable_memory: Option<discardable_memory::DiscardableMemoryAllocator>,
    pub raster_provider: Arc<dyn CompositorRasterProvider>,
    /// UI bitmap/surface drawing is an independent capability even when the
    /// embedding supplies the same RasterEngine for both roles.
    pub ui_raster: Arc<dyn crate::runtime::ui::UiRasterServices>,
}

/// The Page compositor configuration and widget viewport values are shared
/// with the main half (compositor_values::compositor_config).
pub use compositor_values::compositor_config::{CompositorConfig, CompositorViewportState};

/// The cc gesture-scroll phase lives with the input-queue values.
pub use compositor_values::input_to_impl::ScrollPhase;
/// Platform-neutral InputHandlerProxy gesture values. Deltas retain Blink's
/// gesture signs until conversion by the impl input owner.
#[derive(Clone, Copy, Debug)]
pub struct CompositorScrollGesture {
    /// Opaque input-owner dispatch identity, preserved through hit-test continuation.
    pub dispatch_id: u64,
    pub position: PointF,
    pub delta: Vector2dF,
    pub unconstrained_delta: Vector2dF,
    pub granularity: compositor_input::ScrollGranularity,
    pub input_type: compositor_input::input_handler_types::ScrollInputType,
    pub is_inertial: bool,
    pub fling_step: Option<compositor_input::TouchFlingStep>,
    pub host_pan: bool,
    pub widget_scale: f32,
    pub synthetic: bool,
    pub target_viewport: bool,
    pub scroll_element_id: ElementId,
    pub main_thread_hit_tested_reasons: compositor_input::input_types::MainThreadHitTestReasons,
    pub event_timestamp: TimeTicks,
    pub phase: ScrollPhase,
}
#[derive(Clone, Copy, Debug)]
pub enum CompositorInput {
    SetPageScaleFactorAndLimits {
        scale: f32,
        minimum: f32,
        maximum: f32,
    },
    /// A finger can catch a returning viewport before a pan passes slop.
    TouchContact {
        down: bool,
        time: TimeTicks,
        /// DIP to compositor grid conversion for host-sampled gestures only.
        widget_scale: Option<f32>,
    },
    ScrollGesture(CompositorScrollGesture),
    PinchGesture {
        dispatch_id: u64,
        anchor: PointF,
        scale: f32,
        input_type: compositor_input::input_handler_types::ScrollInputType,
        phase: ScrollPhase,
    },
    /// ChromeClient -> WebFrameWidget -> LayerTreeHost pending commit state.
    SetHaveScrollEventHandlers(bool),
    SetEventListenerProperties {
        class: crate::cc::input::event_listener_properties::EventListenerClass,
        properties: crate::cc::input::event_listener_properties::EventListenerProperties,
    },
    /// Original wheel remains with its impl owner until canonical DOM dispatch
    /// acknowledges it; this value contains no DOM/renderer state.
    WheelDOMAcknowledgement {
        request: u64,
        default_prevented: bool,
    },
    /// InputHandlerProxy::ContinueScrollBeginAfterMainThreadHitTest. The id is
    /// returned by the source main-frame hit test, never selected by Page.
    ContinueWheelScroll {
        request: u64,
        scroll_element_id: Option<ElementId>,
    },
    Wheel {
        position: PointF,
        delta: Vector2dF,
        unconstrained_delta: Vector2dF,
        granularity: compositor_input::ScrollGranularity,
        is_inertial: bool,
        phase_source: compositor_input::input_handler_types::ScrollPhaseSource,
        event_timestamp: compositor_scheduler::TimeTicks,
        phase: ScrollPhase,
    },
    /// WebFrameWidgetImpl's generated kScrollbar gesture. Values carry the
    /// original gesture signs; InputHandlerProxy performs cc state conversion.
    ScrollbarGesture {
        scroll_element_id: ElementId,
        delta: Vector2dF,
        granularity: compositor_input::ScrollGranularity,
        event_timestamp: compositor_scheduler::TimeTicks,
        phase: ScrollPhase,
    },
    PinchBegin {
        anchor: PointF,
    },
    PinchUpdate {
        anchor: PointF,
        scale: f32,
    },
    PinchEnd {
        anchor: PointF,
    },
}

/// Every outside input of the impl half that is not a Proxy task
/// (`CompositorEngine::RunMainThreadTask`) or a BeginFrame
/// (`CompositorEngine::BeginFrame`): impl input, LayerTreeFrameSink
/// feedback and embedder redraw requests. Visibility, viewport, device
/// scale, page scale and event-listener state reach the impl half only as
/// ProxyMain tasks or inside the commit, never here. PAC direct property
/// and scrollbar-layer updates and the main AnimationHost's KeyframeModels
/// are synchronous calls on the Page's own LayerizeEngine (S1b-8).
#[derive(Clone, Debug)]
pub enum CompositorMutation {
    /// An impl input event or input-queue continuation:
    /// InputHandlerProxy::HandleInputEventWithLatencyInfo
    /// (third_party/blink/renderer/platform/widget/input/input_handler_proxy.cc:327-495)
    /// and InputHandlerProxy::ContinueScrollBeginAfterMainThreadHitTest
    /// (input_handler_proxy.cc:497-560). Main-thread setters
    /// (`SetPageScaleFactorAndLimits`, `SetHaveScrollEventHandlers`,
    /// `SetEventListenerProperties`) belong to LayerTreeHost and are rejected.
    Input(CompositorInput),
    /// LayerTreeFrameSinkClient::DidReceiveCompositorFrameAck:
    /// LayerTreeHostImpl::DidReceiveCompositorFrameAck
    /// (cc/trees/layer_tree_host_impl.cc:2192-2194) ->
    /// ProxyImpl::DidReceiveCompositorFrameAckOnImplThread
    /// (cc/trees/proxy_impl.cc:514-519).
    DidReceiveCompositorFrameAck,
    /// Viz presentation feedback: LayerTreeHostImpl::DidPresentCompositorFrame
    /// (cc/trees/layer_tree_host_impl.cc:2196-2214) ->
    /// ProxyImpl::DidPresentCompositorFrameOnImplThread
    /// (cc/trees/proxy_impl.cc:720-737).
    DidPresentCompositorFrame {
        frame_token: u32,
        details: CompositorFrameTimingDetails,
    },
    /// Resources Viz returned: LayerTreeHostImpl::ReclaimResources
    /// (cc/trees/layer_tree_host_impl.cc:2233-2263).
    ReclaimResources(Vec<RasterReturnedResource>),
    /// An embedder full redraw of the resident active tree without a main
    /// frame: ProxyImpl::SetNeedsRedrawOnImpl with full viewport damage
    /// (cc/trees/proxy_impl.cc:288-292; LayerTreeHostImpl::
    /// SetFullViewportDamage, cc/trees/layer_tree_host_impl.cc:5228-5237).
    SetNeedsRedraw,
}
/// The InputHandlerProxy results of one impl input call, returned to the
/// input owner that made it (content/renderer/input/input_handler_proxy.cc:
/// the event disposition callback, DidHandleInputEventAndOverscroll, and
/// the main-thread hit-test / blocking-wheel continuations). They are
/// produced synchronously by the input call and are not ProxyMain tasks.
#[derive(Clone, Copy, Debug)]
pub enum CompositorInputEffect {
    /// The elastic controller has taken over all moving fling axes.
    TouchFlingTransferred { dispatch_id: u64 },
    /// A newly resolved direct manipulation targets a different scroll node.
    TouchTargetChanged,
    TouchPanEnded(compositor_input::input_handler::TouchPanEnd),
    TouchReturnInterrupted { time: TimeTicks },
    /// A gesture's InputHandlerProxy disposition (consumed or not).
    GestureDisposition { dispatch_id: u64, handled: bool },
    /// The raw wheel's disposition: the impl InputHandler owns its scroll.
    WheelDisposition { compositor_owned: bool },
    /// A blocking wheel waits for the canonical DOM dispatch's
    /// acknowledgement (`CompositorInput::WheelDOMAcknowledgement`).
    WheelRequiresDOMAcknowledgement { request: u64 },
    /// ScrollBegin needs the main thread's hit test
    /// (InputHandlerProxy::ContinueScrollBeginAfterMainThreadHitTest).
    WheelRequiresMainThreadHitTest { request: u64, position: PointF },
}

/// Move-only frame output: no separate raster bundle or resource snapshot.
/// Impl -> main notifications are not part of it: they are ProxyImpl ->
/// ProxyMain tasks on the `to_main` queue, except the synchronous results
/// of an input call (`input_effects`).
pub struct CompositorOutput {
    pub frame: Option<CompositorFrameSubmission>,
    /// The other half of the LayerTreeFrameSink: the BeginFrame that cc's
    /// Scheduler acknowledged without a frame
    /// (cc/scheduler/scheduler.cc SendDidNotProduceFrame ->
    /// LayerTreeHostImpl::DidNotProduceFrame ->
    /// LayerTreeFrameSink::DidNotProduceFrame). The frame sink lives on the
    /// impl thread in Chromium, so the ack goes straight to Viz
    /// (CompositorFrameSinkSupport::DidNotProduceFrame), where it ends the
    /// surface's pending state for that BeginFrame
    /// (DisplayDamageTracker::ProcessSurfaceDamage).
    pub did_not_produce_frame: Option<BeginFrameId>,
    /// The frame was drawn from the source frame consumed by the most recent
    /// Scheduler COMMIT. This is false for an old active-tree frame submitted
    /// just before a newly committed pending tree activates in the same turn.
    pub frame_matches_latest_commit: bool,
    pub input_effects: Vec<CompositorInputEffect>,
    pub needs_begin_frames: bool,
    /// Typed impl tasks remain queued and require another owner-sequence turn.
    pub work_pending: bool,
    /// ProxyImpl holds a ready commit (DataForCommit) that has not yet
    /// reached Scheduler's COMMIT action.
    pub main_commit_pending: bool,
}

/// Producer input diagnostics contain only values. In particular an error
/// cannot expose/retain PAC, layer/property-tree or tile owners through Page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositorPaintInputKind {
    MissingImageResource,
    ImageMetadata,
    ImagePlayback,
    MissingViewportMetadata,
    InvalidViewportMetadata,
    MissingStickyConstraint,
    UnsupportedCanvasChild,
    InvalidRecordRange,
    InvalidDomNodeId,
    MissingScrollCompositorData,
    MissingChunkCompositorData,
    UnsupportedDisplayItem,
    EffectFilter,
    ClipPath,
    InvalidChunkRange,
}

#[derive(Debug)]
pub enum CompositorError {
    InvalidViewport,
    UnsupportedExecutionConfiguration {
        reason: &'static str,
    },
    PaintInput {
        kind: CompositorPaintInputKind,
        detail: String,
    },
    NotReady {
        stage: &'static str,
    },
    Backend(io::Error),
}
impl fmt::Display for CompositorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidViewport => f.write_str("invalid compositor viewport"),
            Self::UnsupportedExecutionConfiguration { reason } => f.write_str(reason),
            Self::PaintInput { detail, .. } => f.write_str(detail),
            Self::NotReady { stage } => write!(f, "compositor assembly is not ready: {stage}"),
            Self::Backend(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for CompositorError {}
impl From<io::Error> for CompositorError {
    fn from(error: io::Error) -> Self {
        Self::Backend(error)
    }
}

impl From<layerize_commit::layerize_error::LayerizeError> for CompositorError {
    fn from(error: layerize_commit::layerize_error::LayerizeError) -> Self {
        use layerize_commit::layerize_error::LayerizeErrorKind as E;
        let kind = match error.kind {
            E::MissingImageResource => CompositorPaintInputKind::MissingImageResource,
            E::ImageMetadata => CompositorPaintInputKind::ImageMetadata,
            E::ImagePlayback => CompositorPaintInputKind::ImagePlayback,
            E::MissingViewportMetadata => CompositorPaintInputKind::MissingViewportMetadata,
            E::InvalidViewportMetadata => CompositorPaintInputKind::InvalidViewportMetadata,
            E::MissingStickyConstraint => CompositorPaintInputKind::MissingStickyConstraint,
            E::InvalidCanvasChild => CompositorPaintInputKind::UnsupportedCanvasChild,
            E::InvalidRecordRange => CompositorPaintInputKind::InvalidRecordRange,
            E::MissingScrollCompositorData => CompositorPaintInputKind::MissingScrollCompositorData,
            E::MissingChunkCompositorData => CompositorPaintInputKind::MissingChunkCompositorData,
            E::UnsupportedDisplayItem => CompositorPaintInputKind::UnsupportedDisplayItem,
            E::EffectFilter => CompositorPaintInputKind::EffectFilter,
            E::ClipPath => CompositorPaintInputKind::ClipPath,
            E::InvalidChunkRange => CompositorPaintInputKind::InvalidChunkRange,
            E::InvalidDomNodeId => CompositorPaintInputKind::InvalidDomNodeId,
            E::MissingCanvasDocument => CompositorPaintInputKind::UnsupportedCanvasChild,
        };
        Self::PaintInput {
            kind,
            detail: error.detail,
        }
    }
}

/// ProxyMain -> ProxyImpl task of this family.
pub type MainToImplTask = layerize_commit::proxy::MainToImpl;
/// ProxyImpl -> ProxyMain task of this family.
pub type ImplToMainTask = layerize_commit::proxy::ImplToMain;
/// The posted BeginMainFrameAndCommitState of this family.
pub type BeginMainFrameState = layerize_commit::proxy::BeginMainFrameAndCommitState;
pub type ProxyImplInit = layerize_commit::proxy::ProxyImplInit;

// Compile-time thread-safety of the commit values that cross to, or are read
// by, the impl thread during the commit: the main
// LayerTreeHost's ThreadUnsafeCommitState (read by FinishCommit), the moved
// CommitState and the posted Proxy tasks. The lent main LayerTreeHost itself
// is asserted where the Page constructs it (browser `page::main_compositor`).
#[allow(dead_code)]
const _: () = {
    fn assert_send<T: Send>() {}
    fn assert_sync<T: Sync>() {}
    fn assertions() {
        assert_sync::<layerize_commit::commit_state::ThreadUnsafeCommitState>();
        assert_send::<layerize_commit::commit_state::CommitState>();
        assert_send::<MainToImplTask>();
        assert_send::<ImplToMainTask>();
    }
};

/// The impl half of one Page compositor (cc LayerTreeHostImpl, Scheduler,
/// ProxyImpl) on the compositor thread. It receives the main thread's
/// commits only as `CommitState` values with their protected lease; its
/// outputs carry the ProxyImpl -> ProxyMain tasks.
pub struct CompositorEngine {
    host: Box<dyn ILayerTreeHostEngine>,
    animations: MutatorHost,
    // Moved to the host between Initialize and Shutdown.
    host_engines: Option<HostEngines>,
    input: Option<Box<dyn crate::input::ICompositorInputEngine>>,
    scheduler: Rc<dyn ISchedulerEngine>,
    image_decode: Rc<dyn crate::frame::IImageDecodeCacheEngine>,
    pools: Rc<dyn crate::frame::IResourcePoolEngine>,
    shared_images: Rc<dyn crate::frame::ISharedImageEngine>,
    buffers: Rc<dyn crate::frame::IRasterBufferProviderEngine>,
    tiles: Rc<dyn ITileEngine>,
    engines: ImplEngines,
    proxy: Option<Box<dyn IProxyImpl>>,
}

/// The same sequence-local instances are retained across host reattachment.
/// Only Initialize clones the handles. Every scheduled action borrows them.
pub(crate) struct ImplEngines {
    pub(crate) tree_sync: Rc<dyn ITreeSyncEngine>,
    pub(crate) draw: Rc<dyn IDrawEngine>,
    pub(crate) frame: Rc<dyn IFrameEngine>,
}

impl Default for CompositorEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(SchedulerEngine),
            Rc::new(TreeSyncEngine),
            Some(Box::new(crate::input::CompositorInputEngine::default())),
            Some(Box::new(crate::frame::CompositorAnimationEngine::default())),
            Some(Box::new(crate::frame::ImageAnimationEngine::default())),
            Some(Box::new(crate::frame::ScrollbarAnimationEngine)),
            Some(Box::new(crate::frame::BrowserControlsEngine::default())),
            Box::new(crate::frame::ViewportEngine::default()),
            Some(Box::new(crate::frame::PageScaleAnimationEngine::default())),
            Rc::new(crate::frame::ImageDecodeCacheEngine),
            Rc::new(crate::frame::ResourcePoolEngine),
            Rc::new(crate::frame::SharedImageEngine),
            Rc::new(crate::frame::RasterBufferProviderEngine),
            Rc::new(TileEngine::default()),
            Rc::new(DrawEngine::new(
                Rc::new(crate::frame::TreeDrawEngines::default()),
                Box::new(RenderPassEngine::default()),
            )),
            Rc::new(FrameEngine),
            Box::new(LayerTreeHostEngine),
        )
    }
}

/// Impl-sequence owner of the scheduler, input handler and submitted frames.
// Kept: cc::ProxyImpl, the embedding supplies one engine per compositor sequence.
pub trait IImplCompositorEngine {
    fn Initialize(
        &mut self,
        services: CompositorServices,
        init: Box<ProxyImplInit>,
        to_main: layerize_commit::proxy::ProxyTaskQueue<ImplToMainTask>,
    ) -> Result<(), CompositorError>;
    fn NoTouchHandlerAt(&mut self, x: f64, y: f64) -> bool;
    fn Shutdown(&mut self);
    fn RunMainThreadTask(
        &mut self,
        task: MainToImplTask,
    ) -> Result<CompositorOutput, CompositorError>;
    fn BeginFrame(&mut self, args: BeginFrameArgs) -> Result<CompositorOutput, CompositorError>;
    fn HasLateDeadline(&self, id: BeginFrameId) -> bool;
    fn Apply(&mut self, mutation: CompositorMutation) -> Result<CompositorOutput, CompositorError>;
    fn Poll(&mut self) -> Result<CompositorOutput, CompositorError>;
}

impl CompositorEngine {
    /// Keep the chosen instances across ProxyImpl shutdown and reattachment.
    /// Only Initialize shares ownership with the active scheduler client.
    pub fn new(
        scheduler: Rc<dyn ISchedulerEngine>,
        tree_sync: Rc<dyn ITreeSyncEngine>,
        input: Option<Box<dyn crate::input::ICompositorInputEngine>>,
        animations: Option<Box<dyn crate::frame::ICompositorAnimationEngine>>,
        image_animations: Option<Box<dyn crate::frame::IImageAnimationEngine>>,
        scrollbars: Option<Box<dyn crate::frame::IScrollbarAnimationEngine>>,
        controls: Option<Box<dyn crate::frame::IBrowserControlsEngine>>,
        viewport: Box<dyn crate::frame::IViewportEngine>,
        page_scale: Option<Box<dyn crate::frame::IPageScaleAnimationEngine>>,
        image_decode: Rc<dyn crate::frame::IImageDecodeCacheEngine>,
        pools: Rc<dyn crate::frame::IResourcePoolEngine>,
        shared_images: Rc<dyn crate::frame::ISharedImageEngine>,
        buffers: Rc<dyn crate::frame::IRasterBufferProviderEngine>,
        tiles: Rc<dyn ITileEngine>,
        draw: Rc<dyn IDrawEngine>,
        frame: Rc<dyn IFrameEngine>,
        host: Box<dyn ILayerTreeHostEngine>,
    ) -> Self {
        Self {
            host,
            scheduler,
            input,
            animations: MutatorHost::new(animations),
            host_engines: Some(HostEngines {
                draw: draw.tree_engines(),
                images: image_animations,
                scrollbars,
                controls,
                viewport,
                page_scale,
            }),
            image_decode,
            pools,
            shared_images,
            buffers,
            tiles,
            engines: ImplEngines { tree_sync, draw, frame },
            proxy: None,
        }
    }

    fn active(&mut self) -> Result<&mut (dyn IProxyImpl + 'static), CompositorError> {
        self.proxy.as_deref_mut().ok_or(CompositorError::NotReady {
            stage: "impl not initialized",
        })
    }
}

impl IImplCompositorEngine for CompositorEngine {
    fn Initialize(
        &mut self,
        services: CompositorServices,
        init: Box<ProxyImplInit>,
        to_main: layerize_commit::proxy::ProxyTaskQueue<ImplToMainTask>,
    ) -> Result<(), CompositorError> {
        if self.proxy.is_some() {
            return Err(CompositorError::NotReady {
                stage: "impl already initialized",
            });
        }
        if init.config.thread {
            return Err(CompositorError::UnsupportedExecutionConfiguration {
                reason: "CompositorConfig::thread is not a supported mode",
            });
        }
        // ProxyMain creates one ProxyImpl per start. Bind the impl mutator
        // before the host, and input before the scheduler can issue actions.
        // Source: cc/trees/proxy_main.cc:80-89, cc/trees/proxy_impl.cc:123-155.
        let ProxyImplInit { config, owner, animation_init, paint_values } = *init;
        self.animations.Attach(animation_init);
        let init = LayerTreeHostInit {
            config,
            owner,
            services,
            to_main,
            paint_values,
            animations: self.animations.clone(),
            host_engines: self.host_engines.take().expect("detached host engines"),
            image_decode: Rc::clone(&self.image_decode),
            pools: Rc::clone(&self.pools),
            shared_images: Rc::clone(&self.shared_images),
            buffers: Rc::clone(&self.buffers),
            tiles: Rc::clone(&self.tiles),
            tree_sync: Rc::clone(&self.engines.tree_sync),
            draw: Rc::clone(&self.engines.draw),
            frame: Rc::clone(&self.engines.frame),
        };
        let mut host = match self.host.CreateLayerTreeHostImpl(init) {
            Ok(host) => host,
            Err((error, engines)) => {
                self.host_engines = Some(engines);
                self.animations.Detach();
                return Err(error);
            }
        };
        if let Some(input) = self.input.as_deref_mut() {
            host.BindInput(input);
        }
        // ProxyImpl permits a new BeginMainFrame while a prior commit is pending.
        // Source: cc/trees/proxy_impl.cc:143-152.
        let mut settings = host.ToSchedulerSettings();
        settings.main_frame_before_commit_enabled = true;
        self.proxy = Some(host.CreateScheduler(Rc::clone(&self.scheduler), &settings));
        Ok(())
    }
    /// InputHandlerProxy::HitTestTouchEvent on the impl sequence.
    fn NoTouchHandlerAt(&mut self, x: f64, y: f64) -> bool {
        let (Some(input), Some(proxy)) = (&mut self.input, &mut self.proxy) else {
            return false;
        };
        proxy.NoTouchHandlerAt(&mut **input, x, y)
    }
    /// ProxyMain::Stop -> DestroyProxyImplOnImplThread.
    fn Shutdown(&mut self) {
        if let Some(proxy) = self.proxy.take() {
            self.host_engines = Some(proxy.Shutdown());
            self.animations.Detach();
            if let Some(input) = self.input.as_mut() {
                input.Detach();
            }
        }
    }
    /// The ProxyMain -> ProxyImpl tasks (boundary 6). ProxyMain posts each
    /// ProxyImpl::*OnImpl method as a bound task on the impl task runner
    /// (cc/trees/proxy_main.cc); `MainToImplTask` is the value of those
    /// bound calls and this is the impl runner running one of them:
    /// NotifyReadyToCommitOnImpl (cc/trees/proxy_impl.cc:425-493),
    /// BeginMainFrameAbortedOnImpl (proxy_impl.cc:306-323),
    /// SetNeedsCommitOnImpl (proxy_impl.cc:294-298), SetNeedsRedrawOnImpl
    /// (proxy_impl.cc:288-292), SetVisibleOnImpl (proxy_impl.cc:325-335),
    /// SetDeferBeginMainFrameFromMain (proxy_impl.cc:232-243), ...
    /// Initialize and Stop belong to the embedder that owns this engine's
    /// lifetime (`Initialize`, `Shutdown`).
    fn RunMainThreadTask(
        &mut self,
        task: MainToImplTask,
    ) -> Result<CompositorOutput, CompositorError> {
        let proxy = self.active()?;
        proxy.RunMainThreadTask(task);
        proxy.Poll()
    }
    /// viz::BeginFrameObserver::OnBeginFrame on the impl Scheduler:
    /// Scheduler::OnBeginFrameDerivedImpl (cc/scheduler/scheduler.cc:450-531).
    fn BeginFrame(&mut self, args: BeginFrameArgs) -> Result<CompositorOutput, CompositorError> {
        let proxy = self.active()?;
        proxy.BeginFrame(args);
        proxy.Poll()
    }
    /// The current active tree has no draw scheduled for this frame.
    /// A later main-thread commit may still produce a submission.
    fn HasLateDeadline(&self, id: BeginFrameId) -> bool {
        self.proxy
            .as_ref()
            .is_some_and(|a| a.HasLateDeadline(id))
    }
    /// Every other outside input (see `CompositorMutation`; each variant
    /// cites its Chromium call).
    fn Apply(&mut self, mutation: CompositorMutation) -> Result<CompositorOutput, CompositorError> {
        if matches!(&mutation, CompositorMutation::Input(input) if mutation_is_main_input(input)) {
            return Err(CompositorError::NotReady {
                stage: "main-thread compositor mutation reached the impl half",
            });
        }
        let proxy = self.proxy.as_deref_mut().ok_or(CompositorError::NotReady {
            stage: "impl not initialized",
        })?;
        match mutation {
            CompositorMutation::Input(input) => return proxy.Input(self.input.as_deref_mut(), input),
            CompositorMutation::DidReceiveCompositorFrameAck => proxy.DidReceiveFrameAck(),
            CompositorMutation::DidPresentCompositorFrame {
                frame_token,
                details,
            } => proxy.DidPresentFrame(frame_token, details),
            CompositorMutation::ReclaimResources(resources) => {
                proxy.ReclaimResources(resources)
            }
            CompositorMutation::SetNeedsRedraw => proxy.RequestRedraw(),
        }
        proxy.Poll()
    }
    /// One owner-sequence turn of the work cc posted to its injected impl
    /// task runner (`CompositorExecutor`); `CompositorOutput::work_pending`
    /// asks the embedding for another turn.
    fn Poll(&mut self) -> Result<CompositorOutput, CompositorError> {
        self.active()?.Poll()
    }
}

impl Drop for CompositorEngine {
    fn drop(&mut self) {
        self.Shutdown();
    }
}

fn mutation_is_main_input(input: &CompositorInput) -> bool {
    matches!(
        input,
        CompositorInput::SetPageScaleFactorAndLimits { .. }
            | CompositorInput::SetHaveScrollEventHandlers(_)
            | CompositorInput::SetEventListenerProperties { .. }
    )
}
