//! The unique private production construction site. Only independent executor,
//! paint value, diagnostics and capabilities resource capabilities enter this file;
//! every resident compositor owner remains internal to the Engine assembly.
use super::{
    activation::ActivationServices,
    input::MutatorHost,
    animation_services::{AnimationServices, ScrollbarRegistrationServices},
    begin_frame::BeginFrameServices,
    client::{ClientServices, ClientWorkletServices},
    client_resources::RasterClientResources,
    core_services::{CoreConfig, CoreServices, CpuNoGpuCapabilities, RenderingStats},
    engine_core::EngineCore,
    engine_queries::{CallScopedSchedulerQueries, FactoryPictureState},
    execution::{EngineTask, EngineTaskQueue},
    frame_build::FrameBuildServices,
    host_action::HostActionServices,
    host_core::HostCoreOwners,
    host_frame_sink::{HostFrameSinkConfig, HostFrameSinkServices},
    host_lifecycle::{HostLifecycle, HostLifecycleEffects},
    host_metadata::{HostMetadataConfig, HostMetadataServices},
    host_picture_services::{
        CpuHostPictureMutationServices, CpuHostPictureTileServices, CpuPictureLayerServices,
        HostPictureEnvironment, HostPictureFeatures,
    },
    host_services::{CpuHostServices, HostInit},
    latency_info_swap_promise_monitor::LatencyMonitorRegistry,
    layer_tree_frame_sink_endpoint::FrameSinkEndpoint,
    metrics::{MetricsConfig, MetricsServices},
    paint_services::CpuImplPaintServices,
    render::{RenderConfig, RenderServices},
    resource_events::ResourceEffects,
    resource_services::{PictureReleaseServices, ResourceServices},
    scheduler_services::{EngineSchedulerHost, SchedulerConfig, SchedulerEffects},
    scrollbar::ScrollbarLayerServices,
    services::{
        BrowserControlsServices, DiagnosticConfig, DiagnosticServices, EventSink, InputConfig,
        InputEnvironmentServices, TaskRunnerServices,
    },
    skia::SkRegion,
    tile_execution::TileExecution,
    tree_environment::{TreeEnvironmentConfig, TreeEnvironmentServices},
    types::LocalSurfaceId,
    ui::{UiRasterServices, UiResourceServices},
    worklet::WorkletServices,
};
use compositor_trees::cc::trees::layer_tree_host_impl::services::*;
use compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeHostId;
use crate::cc::metrics::compositor_timing_history::UMACategory;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use crate::engine::CompositorConfig;
use crate::engine::CompositorError;
use crate::frame::assembly::{
    HostEngines, ILayerTreeHostEngine, ILayerTreeHostImpl, IProxyImpl, LayerTreeHostInit,
};
use crate::cc::scheduler::scheduler_settings::SchedulerSettings;
use super::scheduler_services::TimingHistory;
use std::sync::{Arc, Mutex};

/// Explicit capabilities feature/configuration values. These are ownerless process
/// settings, not synthesized Layer/Host state or a Page callback registry.
pub(crate) struct FactoryOptions {
    pub settings: LayerTreeSettings,
    pub core: CoreConfig,
    pub picture: Arc<HostPictureFeatures>,
    pub frame_sink: HostFrameSinkConfig,
    pub metadata: HostMetadataConfig,
    pub render: RenderConfig,
    pub scheduler: SchedulerConfig,
    pub metrics: MetricsConfig,
    pub diagnostics: DiagnosticConfig,
    pub input: InputConfig,
    pub events: Arc<EventSink>,
    pub frame_trace_categories: std::collections::BTreeSet<String>,
    pub tree_environment: TreeEnvironmentConfig,
}

/// All shared objects here are independent external capabilities. In
/// particular this allocation cannot contain a PAC/MainHost/Host/Tree/Tile or a
/// callable owner endpoint. Thin capabilities facades clone the same capability Arc;
/// none creates a second resource table, image cache or animation state.
pub(crate) struct FactoryCapabilities {
    pub tree_environment: TreeEnvironmentConfig,
    pub rendering_stats: Arc<RenderingStats>,
    pub ui_raster: Arc<dyn UiRasterServices>,
    pub diagnostics: DiagnosticConfig,
    pub frame_trace_categories: std::collections::BTreeSet<String>,
    pub events: Arc<EventSink>,
    pub lifecycle: Arc<HostLifecycle>,
    pub frame_sink: Arc<Mutex<FrameSinkEndpoint>>,
    pub animations: MutatorHost,
    pub latency_monitors: LatencyMonitorRegistry,
    pub runners: Arc<TaskRunnerServices>,
    pub commands: EngineTaskQueue,
    pub render: RenderServices,
    pub picture: Arc<HostPictureFeatures>,
    pub resource_effects: ResourceEffects,
    pub scheduler_queries: Arc<CallScopedSchedulerQueries>,
}
struct CheckerDelivery {
    commands: EngineTaskQueue,
    // Only source routing identity. No manager/host can be recovered here.
    owner: HostImplDelegateId,
}
impl compositor_tile::tile_manager::CheckerImageClient for CheckerDelivery {
    fn NeedsInvalidationForCheckerImagedTiles(&self) {
        self.commands.Push(EngineTask::CheckerNeedsInvalidation {
            delegate: self.owner,
        });
    }
}

/// Default LayerTreeHost::CreateLayerTreeHostImpl for the software compositor.
pub struct LayerTreeHostEngine;

impl ILayerTreeHostEngine for LayerTreeHostEngine {
    fn CreateLayerTreeHostImpl(
        &mut self,
        init: LayerTreeHostInit,
    ) -> Result<Box<dyn ILayerTreeHostImpl>, (CompositorError, HostEngines)> {
        Ok(Box::new(CreateLayerTreeHostImpl(init)))
    }
}

// cc/trees/proxy_impl.cc:141-152. Keep the services and the host together
// until the facade has attached input and supplies the scheduler policy.
struct PendingScheduler {
    core: EngineCore,
    scheduler_host: Arc<EngineSchedulerHost>,
    timing: Arc<TimingHistory>,
    commands: EngineTaskQueue,
    lifecycle: HostLifecycleEffects,
    scheduler_effects: SchedulerEffects,
    resource_effects: ResourceEffects,
    latency_monitors: LatencyMonitorRegistry,
}

impl ILayerTreeHostImpl for PendingScheduler {
    fn BindInput(&mut self, input: &mut dyn crate::input::ICompositorInputEngine) {
        input.Attach(crate::input::CompositorInputInit {
            host: self.core.host.as_mut().expect("new impl host").BaseMutable(),
            services: &mut self.core.services,
        });
    }

    fn ToSchedulerSettings(&self) -> SchedulerSettings {
        let EngineCore { host, services, .. } = &self.core;
        let host = host.as_ref().expect("new impl host").Base();
        host.settings().ToSchedulerSettings(services.core.SettingsFeatures())
    }

    fn CreateScheduler(
        self: Box<Self>,
        engine: std::rc::Rc<dyn crate::frame::ISchedulerEngine>,
        settings: &SchedulerSettings,
    ) -> Box<dyn IProxyImpl> {
        Box::new(super::engine_assembly::EngineAssembly::new(
            self.core,
            engine,
            settings,
            self.scheduler_host,
            self.timing,
            self.commands,
            self.lifecycle,
            self.scheduler_effects,
            self.resource_effects,
            self.latency_monitors,
        ))
    }
}

fn CreateLayerTreeHostImpl(init: LayerTreeHostInit) -> PendingScheduler {
    let LayerTreeHostInit {
        config,
        owner,
        services: injected,
        to_main,
        paint_values,
        animations: impl_animations,
        host_engines,
        image_decode,
        pools,
        shared_images,
        buffers,
        tiles: tile_engine,
        tree_sync,
        draw,
        frame,
    } = init;
    let mut options = FactoryOptions::cpu_default(&config);
    if host_engines.scrollbars.is_none() {
        options.settings.scrollbar_animator = layerize_commit::layer_tree_settings::ScrollbarAnimator::NO_ANIMATOR;
        options.settings.scrollbar_flash_after_any_scroll_update = false;
        options.settings.scrollbar_flash_once_after_scroll_update = false;
        options.settings.scrollbar_flash_once_visible_on_viewport = false;
    }
    if !impl_animations.IsBound() {
        options.settings.enable_smooth_scroll = false;
    }
    let commands = EngineTaskQueue::default();
    let lifecycle_effects = HostLifecycleEffects::default();
    let lifecycle = Arc::new(HostLifecycle::new(lifecycle_effects.clone()));
    let queries = Arc::new(CallScopedSchedulerQueries::default());
    let resources = RasterClientResources::new();
    let sink_id = HostImplFrameSinkId(owner);
    let sink = Arc::new(Mutex::new(FrameSinkEndpoint::new(sink_id)));
    let runners = Arc::new(TaskRunnerServices::new_threaded_on_single_executor(
        injected.compositor.clone(),
    ));
    // The impl half receives only the shared paint value capability for
    // tiles and images.
    let impl_paint = CpuImplPaintServices::new(paint_values);
    let latency_monitors = LatencyMonitorRegistry::default();
    let scheduler_effects = SchedulerEffects::default();
    let scheduler_host = Arc::new(EngineSchedulerHost::new(
        owner,
        injected.compositor.clone(),
        commands.clone(),
        scheduler_effects.clone(),
        options.events.clone(),
        options.scheduler,
    ));
    let timing = Arc::new(super::scheduler_services::CreateTimingHistory(
        UMACategory::RENDERER_UMA,
        injected.compositor.clone(),
        options.events.clone(),
    ));
    let checker = Arc::new(CheckerDelivery {
        commands: commands.clone(),
        owner: HostImplDelegateId(owner),
    });
    let tile_execution = Arc::new(Mutex::new(TileExecution::new(
        checker,
        injected.compositor.clone(),
        injected.raster,
        commands.clone(),
        options.events.clone(),
        config.raster_worker_limit,
    )));
    let stats = Arc::new(RenderingStats::new(HostImplRenderingStatsId(owner)));
    let capabilities = Arc::new(FactoryCapabilities {
        tree_environment: options.tree_environment,
        rendering_stats: stats.clone(),
        ui_raster: injected.ui_raster,
        diagnostics: options.diagnostics.clone(),
        frame_trace_categories: options.frame_trace_categories.clone(),
        events: options.events.clone(),
        lifecycle: lifecycle.clone(),
        frame_sink: sink.clone(),
        animations: impl_animations.clone(),
        latency_monitors,
        runners: runners.clone(),
        commands: commands.clone(),
        render: RenderServices::new(options.render, options.events.clone()),
        picture: options.picture.clone(),
        resource_effects: ResourceEffects::default(),
        scheduler_queries: queries.clone(),
    });

    let core_owners = HostCoreOwners::new(
        MetricsServices::new(options.metrics, options.events.clone()),
        impl_animations.clone(),
        TaskRunnerServices::new_threaded_on_single_executor(injected.compositor.clone()),
        commands.clone(),
    );
    let core = CoreServices::new(
        core_owners,
        lifecycle.clone(),
        resources.clone(),
        options.picture.clone(),
        options.core,
        injected.compositor.clone(),
        options.events.clone(),
        stats,
        CpuNoGpuCapabilities { sink: sink_id },
        HostImplTaskRunnerProviderId(owner),
    );
    let services = CpuHostServices {
        client: Some(Box::new(ClientServices::new(capabilities.clone()))),
        client_worklet: Box::new(ClientWorkletServices::new(capabilities.clone())),
        picture_environment: Box::new(HostPictureEnvironment::new(
            options.picture.clone(),
            Arc::new(FactoryPictureState::new(
                sink.clone(),
                queries.clone(),
                HostImplDelegateId(owner),
            )),
        )),
        picture_services: Box::new(CpuPictureLayerServices::new(
            tile_engine.picture_layers(),
            options.picture.clone(),
            options.events.clone(),
            resources.clone(),
        )),
        picture_tile_services: Box::new(CpuHostPictureTileServices::new(options.events.clone())),
        picture_mutation_services: Box::new(CpuHostPictureMutationServices::new(
            lifecycle.clone(),
            tile_execution.clone(),
        )),
        picture_registration_services: Box::new(ScrollbarRegistrationServices {
            animations: impl_animations.clone(),
            executor: injected.compositor.clone(),
            commands: commands.clone(),
            events: options.events.clone(),
        }),
        picture_release_services: Box::new(PictureReleaseServices::new(capabilities.clone())),
        core: Box::new(core),
        debug: Box::new(DiagnosticServices::new(
            options.diagnostics,
            options.events.clone(),
        )),
        ui: Box::new(UiResourceServices::new(capabilities.clone())),
        animation: Some(Box::new(AnimationServices::new(
            impl_animations.clone(),
            capabilities.resource_effects.clone(),
            options.frame_trace_categories.clone(),
            options.events.clone(),
        ))),
        scrollbar_layer: Box::new(ScrollbarLayerServices::new(
            capabilities.clone(),
            options.settings.clone(),
        )),
        worklet: Box::new(WorkletServices::new(capabilities.clone())),
        begin_frame: Box::new(BeginFrameServices::new(capabilities.clone())),
        activation: Box::new(ActivationServices::new(
            capabilities.clone(),
            image_decode,
            shared_images,
            buffers,
            injected.raster_provider,
            injected.discardable_memory,
            Arc::new(super::raster_resources::EngineRasterFailure::new(commands.clone())),
            impl_paint.PaintValues(),
        )),
        lifecycle: Box::new(HostActionServices::new(capabilities.clone())),
        input_environment: Box::new(InputEnvironmentServices::new(
            options.input,
            options.events.clone(),
        )),
        scrollbar_registration: Box::new(ScrollbarRegistrationServices {
            animations: impl_animations.clone(),
            executor: injected.compositor.clone(),
            commands: commands.clone(),
            events: options.events.clone(),
        }),
        browser_controls: Box::new(BrowserControlsServices::new(options.events.clone())),
        frame_build: Box::new(FrameBuildServices::new(capabilities.clone())),
        resources: Box::new(ResourceServices::new(capabilities.clone())),
        frame_sink: Box::new(HostFrameSinkServices::new(
            sink.clone(),
            lifecycle.clone(),
            options.events.clone(),
            resources.clone(),
            tile_execution.clone(),
            runners.clone(),
            commands.clone(),
            options.frame_sink,
            pools,
            timing.clone(),
            impl_animations.clone(),
        )),
        tree_environment: Box::new(TreeEnvironmentServices::new(
            capabilities.clone(),
            LayerTreeHostId(owner),
            HostImplTaskRunnerProviderId(owner),
        )),
        metadata: Box::new(HostMetadataServices::new(
            sink.clone(),
            lifecycle.clone(),
            options.events.clone(),
            options.metadata,
        )),
        task_runners: Box::new(TaskRunnerServices::new_threaded_on_single_executor(
            injected.compositor.clone(),
        )),
        tile_execution,
        draw: Box::new(capabilities.render.clone()),
        surface: Box::new(capabilities.render.clone()),
    };
    let settings = options.settings;
    let image_worker_task_runner: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner> =
        Arc::new(super::execution::EngineSequencedTaskRunner::new(
            injected.compositor.clone(),
            commands.clone(),
        ));
    let init = HostInit {
        tile_engine,
        host_engines,
        owner: LayerTreeHostId(owner),
        settings,
        delegate: HostImplDelegateId(owner),
        task_runner_provider: HostImplTaskRunnerProviderId(owner),
        rendering_stats: HostImplRenderingStatsId(owner),
        mutator_host: Box::new(impl_animations),
        dark_mode_filter: None,
        id: owner as i32,
        image_worker_task_runner,
        scheduling_delegate: HostImplSchedulingDelegateId(owner),
    };
    let core = EngineCore::new(
        services,
        init,
        lifecycle,
        queries,
        sink,
        crate::engine::ImplEngines { tree_sync, draw, frame },
        to_main,
    );
    PendingScheduler {
        core,
        scheduler_host,
        timing,
        commands,
        lifecycle: lifecycle_effects,
        scheduler_effects,
        resource_effects: capabilities.resource_effects.clone(),
        latency_monitors: capabilities.latency_monitors.clone(),
    }
}

/// Default capability construction is admitted only after the capabilities Paint
/// value/tracking/recording constructors and every Host facet are closed.

impl FactoryOptions {
    /// Explicit desktop CPU embedding configuration. Optional GPU/Viz/trace
    /// capabilities are disabled here; canonical settings retain their defaults.
    pub(crate) fn cpu_default(config: &CompositorConfig) -> Self {
        let picture = Arc::new(HostPictureFeatures {
            settings:
                compositor_values::layer_tree_settings_features::LayerTreeSettingsFeatureValues::CpuDesktop(),
            low_end_device: false,
            cc_slimming: true,
            compute_raster_translate_for_external_scale: true,
            raw_draw: false,
            raw_draw_tile_size_factor: 1.,
        });
        // The renderer widget's settings, shared with the main half.
        let settings =
            layerize_commit::layer_tree_settings::GenerateLayerTreeSettings(config, picture.as_ref());
        let overscroll_effect_on_non_root_scrollers =
            picture.settings.overscroll_effect_on_non_root_scrollers;
        Self {
            settings,
            picture,
            core: CoreConfig {
                report_android_scroll_jank: false,
                scroll_snap_animation: false,
                height_change_cancel_animations: true,
                smooth_scroll: false,
                new_content_for_checkerboarded_scrolls: true,
                new_content_per_scroll: false,
                image_animation_trace_enabled: false,
            },
            frame_sink: HostFrameSinkConfig {
                send_explicit_decode_requests_immediately: true,
                new_content_per_frame: true,
                pool: super::pool_services::RasterPoolConfig {
                    prefer_exact_size_reuse: false,
                    invalidate_resources_on_size_change: false,
                },
            },
            metadata: HostMetadataConfig {
                checkerboard_mode: HostCheckerboardMode::kPerFrame,
                is_new_trace: false,
                trees_in_viz: false,
            },
            render: RenderConfig {
                size_oopif_effect_surfaces_at_external_scale:
                    layerize_commit::property_tree_services::PropertyTreeFeatureValues::CpuDesktop()
                        .size_oopif_effect_surfaces_at_external_scale,
                allow_undamaged_nonroot_render_pass_to_skip: true,
                view_transitions_new_rounding_change: true,
                trace_enabled: false,
            },
            scheduler: SchedulerConfig {
                features: compositor_scheduler::services::SchedulerFeatures {
                    is_android: config.preferences.android_frame_throttling,
                    is_desktop_android: false,
                    is_eligible_for_throttle_main_frame_to_60hz: false,
                    kThrottleMainFrameTo60HzDesktopAndroid: false,
                    kThrottleMainFrameTo60HzWebView: false,
                    kThrottleMainFrameTo60Hz: config.preferences.android_frame_throttling,
                    kThrottleRepeatedNoDamageFrames: false,
                    kThrottleRepeatedNoDamageFramesThreshold1: 90,
                    kThrottleRepeatedNoDamageFramesThreshold2: 90,
                    kThrottleRepeatedNoDamageFramesIntervalFactor1: 2,
                    kThrottleRepeatedNoDamageFramesIntervalFactor2: 2,
                    kHighFramerateRequestFromClient: false,
                    kNoCompositorFrameAcks: false,
                },
                slim_scheduler: false,
                // This Page uses Chromium's threaded renderer compositor
                // protocol with an external BeginFrame source. WebView's
                // synchronous-compositor state machine requires
                // using_synchronous_renderer_compositor and changes deadline,
                // invalidation, and activation policy; selecting it here made
                // an ordinary desktop commit miss the current frame's tile
                // preparation window.
                webview_scheduler: false,
                registered_trace_categories: Default::default(),
                enabled_trace_categories: Default::default(),
            },
            metrics: MetricsConfig {
                reporting_enabled: false,
                frame_sequence_metrics_enabled: true,
                lag_tracking_enabled: true,
                event_metrics_enabled: true,
            },
            diagnostics: DiagnosticConfig {
                maximum_vlog_level: None,
                client_name_for_metrics: Some("Renderer".into()),
                dump_compositor_frame_switch: None,
                allow_debug_file_output: false,
            },
            input: InputConfig {
                // Keep this capability in lockstep with the picture feature
                // and the queue-aware InputHandlerClient above.
                wait_for_late_scroll_events: true,
                overscroll_effect_on_non_root_scrollers,
                snap_fling_near_extremes: true,
                limit_scroll_delta_to_scroller_size: true,
                scroll_event_dispatch_mode: "DispatchScrollEventsUntilDeadline".into(),
                late_scroll_deadline_ratio: 0.333,
            },
            events: Arc::new(super::services::EventSink),
            frame_trace_categories: Default::default(),
            tree_environment: TreeEnvironmentConfig {
                selection_edge_visibility_uses_full_edge: true,
                view_transition_capture_and_display: false,
            },
        }
    }
}
