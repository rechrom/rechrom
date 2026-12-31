// Translation status: complete
// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/layer_tree_settings.h:1-253; cc/trees/layer_tree_settings.cc:1-14.
use compositor_values::managed_memory_policy::ManagedMemoryPolicy;
use compositor_values::gpu_memory_allocation::PriorityCutoff;
use compositor_values::{
    layer_tree_settings_features::LayerTreeSettingsFeatures, scheduler_settings::SchedulerSettings,
};
use compositor_values::tile_manager_settings::TileManagerSettings;
use super::{geometry::Size, layer_tree_debug_state::LayerTreeDebugState};
use scroll_animation::TimeDelta;
// Source: cc/trees/layer_tree_settings.h:68-73.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarAnimator {
    NO_ANIMATOR,
    ANDROID_OVERLAY,
    AURA_OVERLAY,
}
// Source: cc/trees/layer_tree_settings.h:24-249.
// Source: cc/trees/layer_tree_settings.cc:27-28 (defaulted copy/destruction).
#[derive(Clone, Debug)]
pub struct LayerTreeSettings {
    pub browser_controls: compositor_values::compositor_config::BrowserControlsMode,
    pub stretch_overscroll: bool,
    pub bgra_output: bool,
    pub uniform_corner_radii_only: bool,
    // Source: cc/trees/layer_tree_settings.h:50.
    pub trees_in_viz_in_viz_process: bool,
    // Source: cc/trees/layer_tree_settings.h:53.
    pub display_tree_draw_mode_is_gpu: bool,
    // Source: cc/trees/layer_tree_settings.h:55.
    pub single_thread_proxy_scheduler: bool,
    // Source: cc/trees/layer_tree_settings.h:56.
    pub main_frame_before_activation_enabled: bool,
    // Source: cc/trees/layer_tree_settings.h:57.
    pub using_synchronous_renderer_compositor: bool,
    // Source: cc/trees/layer_tree_settings.h:58.
    pub enable_early_damage_check: bool,
    // Source: cc/trees/layer_tree_settings.h:61.
    pub damaged_frame_limit: i32,
    // Source: cc/trees/layer_tree_settings.h:62.
    pub can_use_lcd_text: bool,
    // Source: cc/trees/layer_tree_settings.h:63.
    pub gpu_rasterization_disabled: bool,
    // Source: cc/trees/layer_tree_settings.h:64.
    pub gpu_rasterization_msaa_sample_count: i32,
    // Source: cc/trees/layer_tree_settings.h:65.
    pub gpu_rasterization_skewport_target_time_in_seconds: f32,
    // Source: cc/trees/layer_tree_settings.h:66.
    pub use_gpu_memory_buffer_resources: bool,
    // Source: cc/trees/layer_tree_settings.h:73.
    pub scrollbar_animator: ScrollbarAnimator,
    // Source: cc/trees/layer_tree_settings.h:74.
    pub scrollbar_fade_delay: TimeDelta,
    // Source: cc/trees/layer_tree_settings.h:75.
    pub scrollbar_fade_duration: TimeDelta,
    // Source: cc/trees/layer_tree_settings.h:76.
    pub scrollbar_thinning_duration: TimeDelta,
    // Source: cc/trees/layer_tree_settings.h:77.
    pub idle_thickness_scale: f32,
    // Source: cc/trees/layer_tree_settings.h:78.
    pub scrollbar_flash_after_any_scroll_update: bool,
    // Source: cc/trees/layer_tree_settings.h:79.
    pub scrollbar_flash_once_after_scroll_update: bool,
    // Source: cc/trees/layer_tree_settings.h:80.
    pub scrollbar_flash_once_visible_on_viewport: bool,
    // Source: cc/trees/layer_tree_settings.h:81.
    pub scrollbar_flash_when_mouse_enter: bool,
    // Source: cc/trees/layer_tree_settings.h:82.
    pub scroll_animation_duration_for_testing: TimeDelta,
    // Source: cc/trees/layer_tree_settings.h:83.
    pub layers_always_allowed_lcd_text: bool,
    // Source: cc/trees/layer_tree_settings.h:84.
    pub top_controls_show_threshold: f32,
    // Source: cc/trees/layer_tree_settings.h:85.
    pub top_controls_hide_threshold: f32,
    // Source: cc/trees/layer_tree_settings.h:86.
    pub default_tile_size: Size,
    // Source: cc/trees/layer_tree_settings.h:87.
    pub max_untiled_layer_size: Size,
    // Source: cc/trees/layer_tree_settings.h:90.
    pub max_gpu_raster_tile_size: Size,
    // Source: cc/trees/layer_tree_settings.h:94.
    pub min_height_for_gpu_raster_tile: i32,
    // Source: cc/trees/layer_tree_settings.h:95.
    pub minimum_occlusion_tracking_size: Size,
    // Source: cc/trees/layer_tree_settings.h:100.
    pub tiling_interest_area_padding: i32,
    // Source: cc/trees/layer_tree_settings.h:103.
    pub skewport_target_time_in_seconds: f32,
    // Source: cc/trees/layer_tree_settings.h:104.
    pub skewport_extrapolation_limit_in_screen_pixels: i32,
    // Source: cc/trees/layer_tree_settings.h:110.
    pub max_memory_for_prepaint_percentage: usize,
    // Source: cc/trees/layer_tree_settings.h:111.
    pub use_zero_copy: bool,
    // Source: cc/trees/layer_tree_settings.h:112.
    pub use_partial_raster: bool,
    /// Widget preference used by ScrollUtils::CalculatePageStep.
    pub page_overlap_limit: Option<u32>,
    // Source: cc/trees/layer_tree_settings.h:115.
    pub enable_elastic_overscroll_on_root: bool,
    // Source: cc/trees/layer_tree_settings.h:118.
    pub enable_elastic_overscroll_for_subscroll: bool,
    // Source: cc/trees/layer_tree_settings.h:120.
    pub scheduled_raster_task_limit: usize,
    // Source: cc/trees/layer_tree_settings.h:121.
    pub use_occlusion_for_tile_prioritization: bool,
    // Source: cc/trees/layer_tree_settings.h:122.
    pub use_layer_lists: bool,
    // Source: cc/trees/layer_tree_settings.h:123.
    pub max_staging_buffer_usage_in_bytes: i32,
    // Source: cc/trees/layer_tree_settings.h:124.
    pub memory_policy: ManagedMemoryPolicy,
    // Source: cc/trees/layer_tree_settings.h:125.
    pub decoded_image_working_set_budget_bytes: usize,
    // Source: cc/trees/layer_tree_settings.h:128.
    pub max_preraster_distance_in_screen_pixels: i32,
    // Source: cc/trees/layer_tree_settings.h:129.
    pub prefer_rgba_4444: bool,
    // Source: cc/trees/layer_tree_settings.h:134.
    pub enable_checker_imaging: bool,
    // Source: cc/trees/layer_tree_settings.h:138.
    pub min_image_bytes_to_checker: usize,
    // Source: cc/trees/layer_tree_settings.h:141.
    pub only_checker_images_with_gpu_raster: bool,
    // Source: cc/trees/layer_tree_settings.h:143.
    pub initial_debug_state: LayerTreeDebugState,
    // Source: cc/trees/layer_tree_settings.h:147.
    pub is_for_embedded_frame: bool,
    // Source: cc/trees/layer_tree_settings.h:151.
    pub is_for_scalable_page: bool,
    // Source: cc/trees/layer_tree_settings.h:156.
    pub disallow_non_exact_resource_reuse: bool,
    // Source: cc/trees/layer_tree_settings.h:162.
    pub wait_for_all_pipeline_stages_before_draw: bool,
    // Source: cc/trees/layer_tree_settings.h:169.
    pub enable_smooth_scroll: bool,
    // Source: cc/trees/layer_tree_settings.h:176.
    pub commit_to_active_tree: bool,
    // Source: cc/trees/layer_tree_settings.h:180.
    pub enable_image_animation_resync: bool,
    // Source: cc/trees/layer_tree_settings.h:183.
    pub enable_edge_anti_aliasing: bool,
    // Source: cc/trees/layer_tree_settings.h:187.
    pub use_painted_device_scale_factor: bool,
    // Source: cc/trees/layer_tree_settings.h:193.
    pub commit_fractional_scroll_deltas: bool,
    #[cfg(debug_assertions)]
    // Source: cc/trees/layer_tree_settings.h:197.
    pub log_on_ui_double_background_blur: bool,
    // Source: cc/trees/layer_tree_settings.h:202.
    pub enable_backface_visibility_interop: bool,
    // Source: cc/trees/layer_tree_settings.h:208.
    pub enable_compositing_based_throttling: bool,
    // Source: cc/trees/layer_tree_settings.h:211.
    pub is_layer_tree_for_ui: bool,
    // Source: cc/trees/layer_tree_settings.h:217.
    pub release_tile_resources_for_hidden_layers: bool,
    // Source: cc/trees/layer_tree_settings.h:221.
    pub enable_fluent_scrollbar: bool,
    // Source: cc/trees/layer_tree_settings.h:226.
    pub enable_fluent_overlay_scrollbar: bool,
    // Source: cc/trees/layer_tree_settings.h:229.
    pub disable_frame_rate_limit: bool,
    // Source: cc/trees/layer_tree_settings.h:234.
    pub max_render_buffer_bounds_for_sw: i32,
    // Source: cc/trees/layer_tree_settings.h:238.
    pub enable_hit_test_opaqueness: bool,
    // Source: cc/trees/layer_tree_settings.h:241.
    pub enable_variable_refresh_rate: bool,
    // Source: cc/trees/layer_tree_settings.h:244.
    pub enable_unbounded_element: bool,
    // Source: cc/trees/layer_tree_settings.h:248.
    pub enable_scroll_performance_timing: bool,
}
impl LayerTreeSettings {
    // Source: cc/trees/layer_tree_settings.h:99.
    pub const kDefaultSkewportExtrapolationLimitInScrenPixels: i32 = 2000;
    // Source: cc/trees/layer_tree_settings.cc:16-24; cc/trees/layer_tree_settings.h:50-248.
    pub fn new(features: &(impl LayerTreeSettingsFeatures + ?Sized)) -> Self {
        Self {
            trees_in_viz_in_viz_process: false,
            display_tree_draw_mode_is_gpu: false,
            single_thread_proxy_scheduler: true,
            main_frame_before_activation_enabled: false,
            using_synchronous_renderer_compositor: false,
            enable_early_damage_check: false,
            damaged_frame_limit: 3,
            can_use_lcd_text: true,
            gpu_rasterization_disabled: false,
            gpu_rasterization_msaa_sample_count: -1,
            gpu_rasterization_skewport_target_time_in_seconds: 0.2,
            use_gpu_memory_buffer_resources: false,
            scrollbar_animator: ScrollbarAnimator::NO_ANIMATOR,
            scrollbar_fade_delay: TimeDelta::default(),
            scrollbar_fade_duration: TimeDelta::default(),
            scrollbar_thinning_duration: TimeDelta::default(),
            idle_thickness_scale: 0.4,
            scrollbar_flash_after_any_scroll_update: false,
            scrollbar_flash_once_after_scroll_update: false,
            scrollbar_flash_once_visible_on_viewport: false,
            scrollbar_flash_when_mouse_enter: false,
            scroll_animation_duration_for_testing: TimeDelta::default(),
            layers_always_allowed_lcd_text: false,
            top_controls_show_threshold: 0.5,
            top_controls_hide_threshold: 0.5,
            default_tile_size: Size::new(256, 256),
            max_untiled_layer_size: Size::new(512, 512),
            max_gpu_raster_tile_size: Size::default(),
            min_height_for_gpu_raster_tile: 256,
            minimum_occlusion_tracking_size: Size::new(160, 160),
            tiling_interest_area_padding: 3000,
            skewport_target_time_in_seconds: 1.0,
            skewport_extrapolation_limit_in_screen_pixels:
                Self::kDefaultSkewportExtrapolationLimitInScrenPixels,
            max_memory_for_prepaint_percentage: 100,
            use_zero_copy: false,
            use_partial_raster: false,
            browser_controls: Default::default(),
            stretch_overscroll: false,
            bgra_output: false,
            uniform_corner_radii_only: false,
            page_overlap_limit: None,
            enable_elastic_overscroll_on_root: false,
            enable_elastic_overscroll_for_subscroll: false,
            scheduled_raster_task_limit: 32,
            use_occlusion_for_tile_prioritization: false,
            use_layer_lists: features.UseLayerListsByDefault(),
            max_staging_buffer_usage_in_bytes: 32 * 1024 * 1024,
            memory_policy: ManagedMemoryPolicy::WithLimits(
                64 * 1024 * 1024,
                PriorityCutoff::CUTOFF_ALLOW_EVERYTHING,
                ManagedMemoryPolicy::kDefaultNumResourcesLimit,
            ),
            decoded_image_working_set_budget_bytes: features.ImageDecodeWorkingSetBytes(false),
            max_preraster_distance_in_screen_pixels: 1000,
            prefer_rgba_4444: false,
            enable_checker_imaging: false,
            min_image_bytes_to_checker: 1 * 1024 * 1024,
            only_checker_images_with_gpu_raster: false,
            initial_debug_state: LayerTreeDebugState::default(),
            is_for_embedded_frame: false,
            is_for_scalable_page: true,
            disallow_non_exact_resource_reuse: false,
            wait_for_all_pipeline_stages_before_draw: false,
            enable_smooth_scroll: false,
            commit_to_active_tree: true,
            enable_image_animation_resync: true,
            enable_edge_anti_aliasing: true,
            use_painted_device_scale_factor: false,
            commit_fractional_scroll_deltas: false,
            #[cfg(debug_assertions)]
            log_on_ui_double_background_blur: false,
            enable_backface_visibility_interop: false,
            enable_compositing_based_throttling: false,
            is_layer_tree_for_ui: false,
            release_tile_resources_for_hidden_layers: false,
            enable_fluent_scrollbar: false,
            enable_fluent_overlay_scrollbar: false,
            disable_frame_rate_limit: false,
            max_render_buffer_bounds_for_sw: 16 * 1024,
            enable_hit_test_opaqueness: false,
            enable_variable_refresh_rate: false,
            enable_unbounded_element: false,
            enable_scroll_performance_timing: false,
        }
    }
    // Source: cc/trees/layer_tree_settings.cc:29-32.
    pub fn TreesInVizInClientProcess(
        &self,
        features: &(impl LayerTreeSettingsFeatures + ?Sized),
    ) -> bool {
        !self.is_layer_tree_for_ui && !self.trees_in_viz_in_viz_process && features.TreesInViz()
    }
    // Source: cc/trees/layer_tree_settings.cc:34-37.
    pub fn TreeAnimationsInVizInClientProcess(
        &self,
        features: &(impl LayerTreeSettingsFeatures + ?Sized),
    ) -> bool {
        self.TreesInVizInClientProcess(features) && features.TreeAnimationsInViz()
    }
    // Source: cc/trees/layer_tree_settings.cc:39-42.
    pub fn TreeAnimationsInVizInVizProcess(
        &self,
        features: &(impl LayerTreeSettingsFeatures + ?Sized),
    ) -> bool {
        self.trees_in_viz_in_viz_process && features.TreeAnimationsInViz()
    }
    // Source: cc/trees/layer_tree_settings.cc:44-80.
    pub fn ToSchedulerSettings(
        &self,
        features: &(impl LayerTreeSettingsFeatures + ?Sized),
    ) -> SchedulerSettings {
        let mut settings = SchedulerSettings::default();
        settings.main_frame_before_activation_enabled = self.main_frame_before_activation_enabled;
        settings.using_synchronous_renderer_compositor = self.using_synchronous_renderer_compositor;
        settings.wait_for_all_pipeline_stages_before_draw =
            self.wait_for_all_pipeline_stages_before_draw;
        settings.disable_frame_rate_limit = self.disable_frame_rate_limit;
        if features.DeferImplInvalidation() {
            settings.delay_impl_invalidation_frames = features.DeferImplInvalidationFrames();
        }
        if !self.single_thread_proxy_scheduler {
            let mode = features.ScrollEventDispatchMode();
            settings.scroll_deadline_mode_enabled = features.WaitForLateScrollEvents()
                && (mode == "DispatchScrollEventsImmediately"
                    || mode == "UseScrollPredictorForDeadline"
                    || mode == "DispatchScrollEventsUntilDeadline");
            if settings.scroll_deadline_mode_enabled {
                settings.scroll_deadline_ratio = features.WaitForLateScrollEventsDeadlineRatio();
            }
        }
        settings.single_threaded_proxy = self.single_thread_proxy_scheduler;
        settings
    }
    // Source: cc/trees/layer_tree_settings.cc:82-90.
    pub fn ToTileManagerSettings(&self) -> TileManagerSettings {
        let mut settings = TileManagerSettings::default();
        settings.use_partial_raster = self.use_partial_raster;
        settings.enable_checker_imaging = self.enable_checker_imaging;
        settings.min_image_bytes_to_checker = self.min_image_bytes_to_checker;
        settings.needs_notify_ready_to_draw =
            self.commit_to_active_tree | self.wait_for_all_pipeline_stages_before_draw;
        settings
    }
}
// Source: cc/trees/layer_tree_settings.h:106-109.
const _: () = assert!(LayerTreeSettings::kDefaultSkewportExtrapolationLimitInScrenPixels <= 3000);

/// The renderer widget's LayerTreeSettings for this desktop CPU embedding
/// (Blink GenerateLayerTreeSettings, third_party/blink/renderer/platform/
/// widget/compositing/layer_tree_settings.cc:196-583). The main LayerTreeHost is
/// created with them (LayerTreeView::Initialize) and the impl
/// LayerTreeHostImpl reads the same settings (LayerTreeHost::
/// CreateLayerTreeHostImpl passes settings_,
/// cc/trees/layer_tree_host.cc:668-681).
/// Moved from compositor/src/runtime/engine_factory.rs
/// FactoryOptions::cpu_default.
pub fn GenerateLayerTreeSettings(
    config: &compositor_values::compositor_config::CompositorConfig,
    features: &(impl LayerTreeSettingsFeatures + ?Sized),
) -> LayerTreeSettings {
    let mut settings = LayerTreeSettings::new(features);
    settings.browser_controls = config.preferences.browser_controls;
    settings.stretch_overscroll = config.preferences.stretch_overscroll;
    settings.bgra_output = config.preferences.bgra_output;
    settings.uniform_corner_radii_only = config.preferences.uniform_corner_radii_only;
    settings.page_overlap_limit = config.page_overlap_limit;
    // Source: ui/base/ui_base_switches_util.cc:18-40 and Blink's
    // layer_tree_settings.cc:331-338. Mobile and Apple desktops enable root elastic
    // overscroll; the compositor keeps the live helper/controller state.
    settings.enable_elastic_overscroll_on_root = config.preferences.elastic_overscroll_on_root;
    settings.enable_elastic_overscroll_for_subscroll =
        features.OverscrollEffectOnNonRootScrollers() && config.preferences.elastic_overscroll_supported;
    // Source: layer_tree_settings.cc:456 enable_fluent_scrollbar =
    // ui::IsFluentScrollbarEnabled(), true on Windows and Linux
    // (native_theme_features.cc:68-75). PaintedScrollbarLayerImpl rounds the
    // solid-color Fluent thumb with it (painted_scrollbar_layer_impl.cc:
    // 134-147).
    settings.enable_fluent_scrollbar = config.preferences.fluent_scrollbars;
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:245-274. macOS uses 512 px tiles on
    // high-DPI displays. This is selected from the initial DSF, independent
    // of whether the tile buffer is GPU- or CPU-backed.
    if config.initial_device_scale_factor >= 2.0 {
        if let Some(size) = config.preferences.high_dpi_tile_size.filter(|size| *size > 0) {
            settings.default_tile_size = Size::new(i32::from(size), i32::from(size));
        }
    }
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:135-204,559-561. Desktop renderers
    // admit nice-to-have prepaint tiles and retain at least 512 MiB. The
    // old generic 64 MiB default repeatedly evicted the skewport during
    // fast back-and-forth scrolling.
    let width = config.initial_viewport_size.width().max(0) as f64;
    let height = config.initial_viewport_size.height().max(0) as f64;
    let scale = f64::from(config.initial_device_scale_factor.max(1.0));
    let display_pixels = width * scale * height * scale;
    let large_resolution_pixels = 2056.0 * 1329.0 * 2.0 * 2.0;
    let memory_mebibytes = (1152.0 * display_pixels / large_resolution_pixels)
        .round()
        .max(512.0) as usize;
    settings.memory_policy = ManagedMemoryPolicy::WithLimits(
        memory_mebibytes.saturating_mul(1024 * 1024),
        PriorityCutoff::CUTOFF_ALLOW_NICE_TO_HAVE,
        ManagedMemoryPolicy::kDefaultNumResourcesLimit,
    );
    // Source: third_party/blink/renderer/platform/widget/compositing/layer_tree_settings.cc:364.
    settings.use_layer_lists = true;
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:573. Renderer widgets enable hit-test
    // opaqueness together with recorded-bounds tiling. RecordingSource
    // then intersects a sparse layer with its display-list bounds instead
    // of allocating tiles across the layer's full layout bounds.
    settings.enable_hit_test_opaqueness = true;
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:374-379. Production renderer widgets
    // use ProxyImpl scheduling, including the late-scroll deadline mode.
    settings.single_thread_proxy_scheduler = false;
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:326-328. Renderer widgets enable partial
    // raster whenever the selected platform raster backend supports it.
    // The injected host-memory backend supports preserved-pixel replay;
    // leaving the generic cc default disabled changes rounded clip pixels
    // after asynchronous image invalidations and defeats tile reuse.
    settings.use_partial_raster = true;
    // Chromium enables fractional commit deltas only when the experimental
    // FractionalScrollOffsets runtime feature is enabled. That feature is
    // disabled by default; keep cc's source default so Blink receives
    // integer committed offsets and the residual remains compositor-owned.
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:364-370.
    // Source: content/public/common/content_features.cc:521.
    settings.commit_fractional_scroll_deltas = false;
    // Source: third_party/blink/renderer/platform/widget/compositing/
    //         layer_tree_settings.cc:472-499 and
    //         ui/theme/overlay_scrollbar_constants.cc:12-20.
    // Aura's thinning controller is selected only by Chromium's desktop
    // overlay-scrollbar branch. macOS uses Blink-painted scrollbars and
    // must not apply Aura's idle_thickness_scale to their native bitmap.
    settings.scrollbar_animator = if config.preferences.painted_overlay_scrollbars {
        ScrollbarAnimator::ANDROID_OVERLAY
    } else {
        ScrollbarAnimator::AURA_OVERLAY
    };
    settings.scrollbar_fade_delay = TimeDelta::Milliseconds(500);
    settings.scrollbar_fade_duration = TimeDelta::Milliseconds(200);
    settings.scrollbar_thinning_duration = TimeDelta::Milliseconds(200);
    settings.idle_thickness_scale = 0.4;
    // This assembly implements the renderer's pending-tree ProxyImpl
    // protocol even when both logical sequences use one injected executor.
    // Source settings defaults target SingleThreadProxy and commit active;
    // that must not disagree with this canonical Scheduler's pending mode.
    settings.commit_to_active_tree = false;
    settings.scheduled_raster_task_limit = config.raster_task_limit;
    settings
}

// Rust-only read accessors for the fields LayerTreeHostImpl and the impl
// LayerImpls read (cc::LayerTreeSettings exposes them as public members).
impl LayerTreeSettings {
    pub fn enable_hit_test_opaqueness(&self) -> bool {
        self.enable_hit_test_opaqueness
    }
    pub fn is_layer_tree_for_ui(&self) -> bool {
        self.is_layer_tree_for_ui
    }
    pub fn scrollbar_fade_delay(&self) -> TimeDelta {
        self.scrollbar_fade_delay
    }
    pub fn scrollbar_fade_duration(&self) -> TimeDelta {
        self.scrollbar_fade_duration
    }
    pub fn scrollbar_animator(&self) -> ScrollbarAnimator {
        self.scrollbar_animator
    }
    pub fn scrollbar_thinning_duration(&self) -> TimeDelta {
        self.scrollbar_thinning_duration
    }
    pub fn enable_fluent_overlay_scrollbar(&self) -> bool {
        self.enable_fluent_overlay_scrollbar
    }
    pub fn idle_thickness_scale(&self) -> f32 {
        self.idle_thickness_scale
    }
    pub fn minimum_occlusion_tracking_size(&self) -> Size {
        self.minimum_occlusion_tracking_size
    }
    pub fn release_tile_resources_for_hidden_layers(&self) -> bool {
        self.release_tile_resources_for_hidden_layers
    }
    pub fn commit_fractional_scroll_deltas(&self) -> bool {
        self.commit_fractional_scroll_deltas
    }
    pub fn is_for_scalable_page(&self) -> bool {
        self.is_for_scalable_page
    }
    pub fn trees_in_viz_in_viz_process(&self) -> bool {
        self.trees_in_viz_in_viz_process
    }
    pub fn scrollbar_flash_once_after_scroll_update(&self) -> bool {
        self.scrollbar_flash_once_after_scroll_update
    }
    pub fn scrollbar_flash_after_any_scroll_update(&self) -> bool {
        self.scrollbar_flash_after_any_scroll_update
    }
}

#[cfg(test)]
mod host_preferences_tests {
    use super::*;
    use compositor_values::compositor_config::{BrowserControlsMode, CompositorConfig};
    use compositor_values::layer_tree_settings_features::LayerTreeSettingsFeatureValues;

    #[test]
    fn subscroll_elasticity_uses_platform_support_and_feature_independently_of_root() {
        let mut features = LayerTreeSettingsFeatureValues::CpuDesktop();
        let mut config = CompositorConfig::default();
        assert!(!GenerateLayerTreeSettings(&config, &features).enable_elastic_overscroll_for_subscroll);
        config.preferences.elastic_overscroll_supported = true;
        let child_only = GenerateLayerTreeSettings(&config, &features);
        assert!(child_only.enable_elastic_overscroll_for_subscroll);
        assert!(!child_only.enable_elastic_overscroll_on_root);
        config.preferences.elastic_overscroll_on_root = true;
        features.overscroll_effect_on_non_root_scrollers = false;
        let root_only = GenerateLayerTreeSettings(&config, &features);
        assert!(root_only.enable_elastic_overscroll_on_root);
        assert!(!root_only.enable_elastic_overscroll_for_subscroll);
    }

    #[test]
    fn widget_preferences_keep_their_own_controls_and_scale_policy() {
        let features = LayerTreeSettingsFeatureValues::CpuDesktop();
        let mut config = CompositorConfig::default();
        config.preferences.high_dpi_tile_size = Some(512);
        config.preferences.browser_controls = BrowserControlsMode::TopAndBottom;
        let normal = GenerateLayerTreeSettings(&config, &features);
        config.initial_device_scale_factor = 2.0;
        config.preferences.browser_controls = BrowserControlsMode::OffsetTags;
        config.preferences.stretch_overscroll = true;
        let tagged = GenerateLayerTreeSettings(&config, &features);
        let portable = GenerateLayerTreeSettings(&CompositorConfig::default(), &features);

        assert_eq!(normal.browser_controls, BrowserControlsMode::TopAndBottom);
        assert_eq!(normal.default_tile_size, Size::new(256, 256));
        assert_eq!(tagged.browser_controls, BrowserControlsMode::OffsetTags);
        assert_eq!(tagged.default_tile_size, Size::new(512, 512));
        assert!(tagged.stretch_overscroll);
        assert_eq!(portable.browser_controls, BrowserControlsMode::Top);
        assert!(!portable.stretch_overscroll);
    }
}
