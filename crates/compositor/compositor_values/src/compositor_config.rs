//! The Page compositor configuration and widget viewport values, named by the
//! main half (LayerTreeView::Initialize, LayerTreeHost::SetViewportRectAndScale)
//! and the impl half (LayerTreeHostImpl construction) alike. Moved from
//! compositor/src/engine.rs.
//!
//! Source: third_party/blink/renderer/platform/widget/compositing/
//!         layer_tree_settings.cc GenerateLayerTreeSettings (the initial
//!         screen size and device scale factor it reads);
//!         third_party/blink/public/common/widget/visual_properties.h
//!         (new_size, screen_infos device_scale_factor, page scale limits,
//!         visibility).
use compositor_tree::geometry::Size;

/// Browser controls and LocalSurfaceId allocation follow the embedding
/// contract (layer_tree_host_impl.cc GenerateRenderFrameMetadata).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserControlsMode {
    #[default]
    Top,
    TopAndBottom,
    OffsetTags,
}

/// Renderer widget defaults selected by the embedder. The layer tree owns
/// the scale, memory and scheduling algorithms (layer_tree_settings.cc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompositorPreferences {
    pub browser_controls: BrowserControlsMode,
    pub short_scroll_animations: bool,
    pub stretch_overscroll: bool,
    pub bgra_output: bool,
    pub xr_hit_testing: bool,
    pub opaque_solid_color_layers_only: bool,
    pub uniform_corner_radii_only: bool,
    /// Native support for wheel effects on nested scrollers.
    pub elastic_overscroll_supported: bool,
    /// Native wheel elasticity. Direct touch always supports root rubber-banding.
    pub elastic_overscroll_on_root: bool,
    pub high_dpi_tile_size: Option<u16>,
    pub painted_overlay_scrollbars: bool,
    pub fluent_scrollbars: bool,
    pub raster_inducing_scroll: bool,
    pub android_frame_throttling: bool,
}

#[derive(Clone, Debug)]
pub struct CompositorConfig {
    pub preferences: CompositorPreferences,
    pub page_overlap_limit: Option<u32>,
    pub thread: bool,
    /// Whether the root render pass preserves alpha instead of filling the
    /// viewport with the default opaque background.
    pub transparent_background: bool,
    /// Initial widget viewport used by Blink's compositor settings policy.
    /// The compositor still receives every later viewport through Commit.
    pub initial_viewport_size: Size,
    pub initial_device_scale_factor: f32,
    pub raster_task_limit: usize,
    /// Maximum number of independent task-graph drains offered to the
    /// embedding's raster executor. The executor remains authoritative for
    /// the actual worker count and sequencing policy.
    pub raster_worker_limit: usize,
}
impl Default for CompositorConfig {
    fn default() -> Self {
        Self {
            preferences: Default::default(),
            page_overlap_limit: None,
            thread: false,
            transparent_background: false,
            initial_viewport_size: Size::default(),
            initial_device_scale_factor: 1.0,
            raster_task_limit: 32,
            raster_worker_limit: 8,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CompositorViewportState {
    pub size: Size,
    pub device_scale_factor: f32,
    pub page_scale_factor: f32,
    pub min_page_scale_factor: f32,
    pub max_page_scale_factor: f32,
    pub visible: bool,
}
impl CompositorViewportState {
    /// Whether the size, device scale factor and page scale limits are a
    /// valid widget viewport.
    pub fn IsValid(&self) -> bool {
        !(self.size.width() < 0
            || self.size.height() < 0
            || !self.device_scale_factor.is_finite()
            || self.device_scale_factor <= 0.0
            || !self.page_scale_factor.is_finite()
            || self.page_scale_factor <= 0.0
            || !self.min_page_scale_factor.is_finite()
            || self.min_page_scale_factor <= 0.0
            || !self.max_page_scale_factor.is_finite()
            || self.max_page_scale_factor < self.min_page_scale_factor
            || self.page_scale_factor < self.min_page_scale_factor
            || self.page_scale_factor > self.max_page_scale_factor)
    }
}
