//! The construction values of one Page compositor's main half: Blink's
//! LayerTreeView::Initialize inputs (GenerateLayerTreeSettings,
//! third_party/blink/renderer/platform/widget/compositing/
//! layer_tree_settings.cc:196-583; the main AnimationHost::CreateMainInstance,
//! cc/animation/animation_host.cc:55-57) and the Blink paint feature state of
//! its PaintArtifactCompositor. These are plain values: the Page constructs
//! the main LayerTreeHost (`LayerizeEngine`) and its ProxyMain from them
//! itself (LayerTreeHost::CreateThreaded, cc/trees/layer_tree_host.cc:115-128), and
//! ProxyMain::Start posts the `ProxyImplInit` made from them with Initialize
//! (cc/trees/proxy_main.cc:80-89,898-914). Moved from compositor/src/engine.rs
//! and compositor/src/runtime/engine_factory.rs (MainHostParamsFor): the
//! main half reads only main-side values, never the impl factory's options.
use crate::commit::{
    animation_host::AnimationHostOwner,
    layer_tree_settings::{GenerateLayerTreeSettings, LayerTreeSettings},
    property_tree_services::PropertyTreeFeatureValues,
};
use crate::runtime::main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics};
use compositor_values::{
    color4f::Color4f, compositor_config::CompositorConfig,
    layer_tree_settings_features::LayerTreeSettingsFeatureValues,
};
use std::sync::Arc;

pub struct MainHostParams {
    /// LayerTreeHost::id_; also the PropertyTrees owner and the ProxyImpl
    /// identity. This constructor owns identity generation; Page never
    /// invents IDs.
    pub id: u64,
    /// The first property-tree owner value ProxyMain allocates (the identity
    /// reserved after `id`).
    pub first_property_owner: u64,
    /// LayerTreeHost::InitParams::settings.
    pub settings: LayerTreeSettings,
    pub paint_features: PaintFeatureValues,
    pub paint_diagnostics: SkiaPaintDiagnostics,
    /// LayerTreeHost::InitParams::mutator_host: the main AnimationHost
    /// instance. ProxyImpl's impl instance is created from it
    /// (`ProxyImplInit::new`).
    pub animation_host: AnimationHostOwner,
    /// Chromium's WebLayerTreeView forwards the embedder background color to
    /// LayerTreeHost. An alpha-zero root keeps popup Pages compositable over
    /// the document.
    pub background_color: Option<Color4f>,
    /// The feature values LayerTreeHost::UpdateLayers' property-tree
    /// computation reads.
    pub property_tree_features: PropertyTreeFeatureValues,
    /// The `compositor.main` SetNeedsCommit trace of the ProxyMain state.
    pub commit_request_trace: Arc<dyn Fn(bool) + Send + Sync>,
}

/// The main-half construction values of one Page compositor for `config`.
pub fn CreateMainHostParams(config: &CompositorConfig) -> std::io::Result<MainHostParams> {
    if config.thread {
        return Err(std::io::Error::other(
            "CompositorConfig::thread is not a supported mode",
        ));
    }
    // One identity per main half; the ProxyImpl receives it in its init.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let owner = NEXT.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    assert!(
        owner < i32::MAX as u64,
        "capabilities engine identity exhausted"
    );
    Ok(MainHostParams {
        id: owner,
        first_property_owner: owner + 1,
        settings: GenerateLayerTreeSettings(config, &LayerTreeSettingsFeatureValues::CpuDesktop()),
        paint_features: DefaultPaintFeatures(config),
        paint_diagnostics: DefaultPaintDiagnostics(),
        // Source: cc/animation/animation_host.cc:55-57. The main instance
        // is owned by the main half (LayerizeEngine).
        animation_host: AnimationHostOwner::CreateMainInstance(
            config.preferences.short_scroll_animations,
        ),
        background_color: config.transparent_background.then_some(Color4f {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 0.0,
        }),
        property_tree_features: PropertyTreeFeatureValues::CpuDesktop(),
        // The CPU embedding's compositor event sink is the no-op sink
        // (the impl factory's NoopEventSink): the trace records nothing.
        commit_request_trace: Arc::new(|_urgent| {}),
    })
}

/// The Blink paint feature state of the main half's PAC/conversion owner.
fn DefaultPaintFeatures(config: &CompositorConfig) -> PaintFeatureValues {
    PaintFeatureValues {
        cc_slimming: true,
        singular_transform_fix: true,
        merge_fixed_layers: true,
        merge_sticky_layers: true,
        xr_hit_testing: config.preferences.xr_hit_testing,
        opaque_solid_color_layers_only: config.preferences.opaque_solid_color_layers_only,
        raster_inducing_scroll: config.preferences.raster_inducing_scroll,
        scrolling_contents_cull_rect: true,
        remove_scroll_node_workaround: true,
        selection_edge_visibility_uses_full_edge: true,
        canvas_draw_element: false,
        expensive_dchecks: cfg!(debug_assertions),
        paint_under_invalidation_checking: false,
        layer_merge_distance_limit: 0x10000000,
    }
}
fn DefaultPaintDiagnostics() -> SkiaPaintDiagnostics {
    SkiaPaintDiagnostics {
        trace: std::env::var_os("RECHROM_DIAG_STACKING").is_some(),
        verbose_level: 0,
        histogram: false,
    }
}

/// The main half LayerTreeHost::CreateThreaded builds
/// (cc/trees/layer_tree_host.cc:115-128): the main LayerTreeHost with its
/// PaintArtifactCompositor (`LayerizeEngine`), its ProxyMain and the
/// construction values the embedder keeps beside them, as Blink's
/// LayerTreeView::Initialize holds `layer_tree_host_`
/// (third_party/blink/renderer/platform/widget/compositing/
/// layer_tree_view.cc). The impl half is not part of it: `init` is what
/// ProxyMain::Start posts with Initialize (proxy_main.cc:80-89,898-914).
pub struct ThreadedLayerTreeHost {
    pub proxy: super::proxy_main::ProxyMain,
    /// The feature values LayerTreeHost::UpdateLayers reads
    /// (`ProxyMain::BeginMainFrame`'s `features`).
    pub property_tree_features: PropertyTreeFeatureValues,
    /// The widget's first parent LocalSurfaceId
    /// (ParentLocalSurfaceIdAllocator::GenerateId), which
    /// LayerTreeHost::SetViewportRectAndScale carries.
    pub local_surface_id: crate::commit::main_effects::LocalSurfaceId,
    /// The ProxyImpl construction values for ProxyMain::Start.
    pub init: Box<crate::commit::proxy::ProxyImplInit>,
}

/// LayerTreeHost::CreateThreaded (cc/trees/layer_tree_host.cc:115-128) with
/// the settings Blink's LayerTreeView::Initialize supplies
/// (`CreateMainHostParams`): the main LayerTreeHost on this thread with its
/// ProxyMain posting to `to_impl`, and the ProxyImplInit for Start. An
/// in-process `to_impl` queue (a single-sequence embedding) makes the
/// protected-sequence waits return immediately (layer_tree_host.cc:
/// 521-522). `main_task_runner` is the main thread's task runner
/// (copy-output results, view-transition callbacks).
pub(crate) fn CreateThreaded(
    paint_engine: std::rc::Rc<dyn crate::host::assembly::IMainPaintEngine>,
    host: &mut dyn crate::host::assembly::IMainLayerTreeHostEngine,
    compositor: &mut dyn crate::host::assembly::IPaintArtifactCompositorEngine,
    config: &CompositorConfig,
    to_impl: crate::commit::proxy::ProxyTaskQueue<crate::commit::proxy::MainToImpl>,
    main_task_runner: crate::commit::main_callbacks::TaskRunner,
    allocator: memory_allocator::MemoryAllocator,
) -> std::io::Result<(crate::LayerizeEngine, ThreadedLayerTreeHost)> {
    let params = CreateMainHostParams(config)?;
    let paint = paint_engine
        .CreatePaintServices(crate::host::assembly::MainPaintInit {
            features: params.paint_features,
            diagnostics: params.paint_diagnostics,
            allocator,
        })
        .map_err(std::io::Error::other)?;
    let in_process = to_impl.IsInProcess();
    let endpoint = super::proxy_main::ProxyMainState::new(
        to_impl,
        main_task_runner,
        params.commit_request_trace,
    );
    let layerize = crate::LayerizeEngine::Attach(
        paint_engine,
        paint,
        crate::commit::main_effects::MainHostInit {
            id: params.id,
            owner: crate::commit::property_tree_services::PropertyTreesOwnerId::FromOwnerValue(
                params.id,
            ),
            mutator: params.animation_host.clone(),
            settings: params.settings,
            threaded: false,
            background_color: params.background_color,
            impl_on_owner_sequence: in_process,
            sink: endpoint.clone(),
        },
        host,
        compositor,
    );
    let proxy = super::proxy_main::ProxyMain::new(endpoint, params.first_property_owner);
    let init = Box::new(crate::commit::proxy::ProxyImplInit::new(
        config.clone(),
        params.id,
        &params.animation_host,
        layerize.Query().PaintValues(),
    ));
    Ok((
        layerize,
        ThreadedLayerTreeHost {
            proxy,
            property_tree_features: params.property_tree_features,
            local_surface_id: crate::commit::main_effects::NewParentLocalSurfaceId(),
            init,
        },
    ))
}
