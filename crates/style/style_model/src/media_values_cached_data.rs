// Copyright 2014 The Chromium Authors. BSD-style license; see Chromium LICENSE.
use super::color_space_gamut::ColorSpaceGamut;
use super::device_posture_provider::DevicePostureType;
use super::display_mode::DisplayMode;
use super::forced_colors::ForcedColors;
use super::navigation_controls::NavigationControls;
use super::preferred_color_scheme::PreferredColorScheme;
use super::preferred_contrast::PreferredContrast;
use super::scripting::Scripting;
use super::web_preferences::{
    HoverType, OutputDeviceUpdateAbilityType, PointerDeviceSettings, PointerType,
};
use super::window_show_state::WindowShowState;
use foundation::{String, WritingMode};

/// Glyph measurements carried only by a property-conversion scope. Media
/// queries retain their initial-font measurements; the cascade installs these
/// values from the element's selected font, like Blink's
/// CSSToLengthConversionData::FontSizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontRelativeLengthMetrics {
    pub ex: f32,
    pub ch: f32,
    pub ic: f32,
    pub cap: f32,
}
// cpp: third_party/blink/renderer/core/css/media_values_cached.h:28-88
#[derive(Clone, Debug, PartialEq)]
pub struct MediaValuesCachedData {
    pub safe_area: Option<display_values::SafeAreaInsets>,
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub small_viewport_width: f64,
    pub small_viewport_height: f64,
    pub large_viewport_width: f64,
    pub large_viewport_height: f64,
    pub dynamic_viewport_width: f64,
    pub dynamic_viewport_height: f64,
    pub device_width: i32,
    pub device_height: i32,
    /// LocalFrame::DevicePixelRatio: host/inspector device scale multiplied by
    /// LayoutZoomFactor. Consumers must not multiply zoom a second time.
    pub device_pixel_ratio: f32,
    pub theme: style_values::RendererTheme,
    /// LocalFrame::LayoutZoomFactor retained independently for CSS coordinate
    /// conversion; it is already represented in `device_pixel_ratio` above.
    pub layout_zoom_factor: f32,
    pub device_supports_hdr: bool,
    pub color_bits_per_component: i32,
    pub monochrome_bits_per_component: i32,
    pub inverted_colors: bool,
    pub primary_pointer_type: PointerType,
    pub available_pointer_types: i32,
    pub primary_hover_type: HoverType,
    pub output_device_update_ability_type: OutputDeviceUpdateAbilityType,
    pub available_hover_types: i32,
    pub em_size: f32,
    pub ex_size: f32,
    pub ch_size: f32,
    pub ic_size: f32,
    pub cap_size: f32,
    pub line_height: f32,
    /// Style property conversion's retained unzoomed document-element
    /// line-height.
    /// MediaValuesCached::LineHeight/RootLineHeight continue to use
    /// `line_height`; this optional owner is installed only for a translated
    /// style-application scope, matching CSSToLengthConversionData's separate
    /// LineHeightSize root member.
    pub style_root_line_height: Option<f32>,
    pub style_font_metrics: Option<FontRelativeLengthMetrics>,
    pub style_root_font_metrics: Option<FontRelativeLengthMetrics>,
    /// Style property conversion's nearest eligible query-container size.
    /// These are physical CSS-pixel axes, matching
    /// CSSToLengthConversionData::ContainerSizes. A missing axis falls back
    /// to the small viewport when a cq* unit is evaluated.
    pub style_container_width: Option<f64>,
    pub style_container_height: Option<f64>,
    /// Writing mode of the element whose property is being converted. This is
    /// only consulted by the logical cqi/cqb units.
    pub style_writing_mode: Option<WritingMode>,
    pub three_d_enabled: bool,
    pub strict_mode: bool,
    pub media_type: String,
    pub display_mode: DisplayMode,
    pub window_show_state: WindowShowState,
    pub resizable: bool,
    pub color_gamut: ColorSpaceGamut,
    pub preferred_color_scheme: PreferredColorScheme,
    pub preferred_contrast: PreferredContrast,
    pub prefers_reduced_motion: bool,
    pub prefers_reduced_data: bool,
    pub prefers_reduced_transparency: bool,
    pub forced_colors: ForcedColors,
    pub navigation_controls: NavigationControls,
    /// Page scrollbar facts needed while root style is resolved before the
    /// retained LayoutView can be borrowed. These are the explicit package
    /// boundary for PaintLayerScrollableArea::ComputeScrollbarWidthsForViewportUnits.
    pub scrollbar_theme_auto_thickness: i32,
    pub scrollbar_theme_thin_thickness: i32,
    pub scrollbar_theme_uses_overlay_scrollbars: bool,
    pub visual_viewport_supplies_scrollbars: bool,
    pub hide_scrollbars: bool,
    /// WebThemeEngine::GetSize(kPartInnerSpinButton).width() in DIPs, which
    /// LayoutTheme::AdjustInnerSpinButtonStyle (layout_theme.cc:550-563)
    /// reads while a text field's spin button is styled. NativeThemeBase
    /// returns GetVerticalScrollbarButtonSize() with a zero height for it
    /// (native_theme_base.cc:96-107), the same width as kScrollbarUpArrow.
    pub inner_spin_button_width_dip: i32,
    pub horizontal_viewport_segments: i32,
    pub vertical_viewport_segments: i32,
    pub device_posture: DevicePostureType,
    pub scripting: Scripting,
}
impl Default for MediaValuesCachedData {
    // cpp: third_party/blink/renderer/core/css/media_values_cached.h:32-86
    // cpp: third_party/blink/renderer/core/css/media_values_cached.cc:13
    fn default() -> Self {
        Self {
            safe_area: None,
            viewport_width: 0.0,
            viewport_height: 0.0,
            small_viewport_width: 0.0,
            small_viewport_height: 0.0,
            large_viewport_width: 0.0,
            large_viewport_height: 0.0,
            dynamic_viewport_width: 0.0,
            dynamic_viewport_height: 0.0,
            device_width: 0,
            device_height: 0,
            device_pixel_ratio: 1.0,
            theme: Default::default(),
            layout_zoom_factor: 1.0,
            device_supports_hdr: false,
            color_bits_per_component: 8,
            monochrome_bits_per_component: 0,
            inverted_colors: false,
            primary_pointer_type: PointerType::kPointerNone,
            available_pointer_types: 1,
            primary_hover_type: HoverType::kHoverNone,
            output_device_update_ability_type: OutputDeviceUpdateAbilityType::kFastType,
            available_hover_types: 1,
            em_size: 16.0,
            ex_size: 8.0,
            ch_size: 8.0,
            ic_size: 16.0,
            cap_size: 16.0,
            line_height: 0.0,
            style_root_line_height: None,
            style_font_metrics: None,
            style_root_font_metrics: None,
            style_container_width: None,
            style_container_height: None,
            style_writing_mode: None,
            three_d_enabled: false,
            strict_mode: true,
            media_type: String::default(),
            display_mode: DisplayMode::kBrowser,
            window_show_state: WindowShowState::kDefault,
            resizable: true,
            color_gamut: ColorSpaceGamut::SRGB,
            preferred_color_scheme: PreferredColorScheme::kLight,
            preferred_contrast: PreferredContrast::kNoPreference,
            prefers_reduced_motion: false,
            prefers_reduced_data: false,
            prefers_reduced_transparency: false,
            forced_colors: ForcedColors::kNone,
            navigation_controls: NavigationControls::kNone,
            scrollbar_theme_auto_thickness: 0,
            scrollbar_theme_thin_thickness: 0,
            scrollbar_theme_uses_overlay_scrollbars: false,
            visual_viewport_supplies_scrollbars: false,
            hide_scrollbars: false,
            inner_spin_button_width_dip: 0,
            horizontal_viewport_segments: 0,
            vertical_viewport_segments: 0,
            device_posture: DevicePostureType::kContinuous,
            scripting: Scripting::kNone,
        }
    }
}
// cpp: third_party/blink/renderer/core/css/media_values_cached.h:26,164

/// The frame facts MediaValues reads, as one plain value the frame's view
/// holds and hands to its Document's StyleEngine when one changes
/// (`StyleMutation::FrameMediaChanged`). Each field names its Blink reader in
/// media_values.cc (MediaValues::Calculate*), which the
/// MediaValuesCachedData(Document&) constructor (media_values_cached.cc)
/// calls on the Document's LocalFrame.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameMediaFacts {
    pub screen_info: Option<display_values::ScreenInfo>,
    pub safe_area: Option<display_values::SafeAreaInsets>,
    /// CalculateViewportWidth / CalculateViewportHeight: LocalFrameView's
    /// layout size in CSS pixels. Rechrom has no browser-controls or
    /// virtual-keyboard insets, so the small / large / dynamic viewports
    /// share this size. The device size comes from the widget screen.
    pub viewport_width: f64,
    pub viewport_height: f64,
    /// LocalFrameView::ForceLayoutForPagination. The first page's content
    /// width and height in CSS px determine viewport units in the document.
    /// Width and height media features still use the sheet dimensions.
    pub print_initial_containing_block: Option<foundation::LayoutSize>,
    /// CalculateDevicePixelRatio: LocalFrame::DevicePixelRatio, the screen
    /// device scale already multiplied by LayoutZoomFactor.
    pub device_pixel_ratio: f32,
    pub theme: style_values::RendererTheme,
    /// LocalFrame::LayoutZoomFactor, kept separately for CSS coordinate
    /// conversion; it is already represented in `device_pixel_ratio`.
    pub layout_zoom_factor: f32,
    /// CalculateMediaType: LocalFrameView::MediaType ("print" while
    /// printing, else "screen").
    pub printing: bool,
    /// CalculatePreferredColorScheme / CalculateForcedColors /
    /// CalculatePrefersReducedMotion: the Page's Settings.
    pub preferred_color_scheme: PreferredColorScheme,
    pub forced_colors: ForcedColors,
    pub prefers_reduced_motion: bool,
    /// CalculatePrimaryPointerType / CalculateAvailablePointerTypes /
    /// CalculatePrimaryHoverType / CalculateAvailableHoverTypes
    /// (media_values.cc:352-383): the Page's Settings, which WebViewImpl
    /// copies from the host's WebPreferences.
    pub pointer_device: PointerDeviceSettings,
    /// The scrollbar theme facts PaintLayerScrollableArea::
    /// ComputeScrollbarWidthsForViewportUnits reads while root style is
    /// resolved (ScrollbarTheme::ScrollbarThickness / UsesOverlayScrollbars).
    pub scrollbar_theme_auto_thickness: i32,
    pub scrollbar_theme_thin_thickness: i32,
    pub scrollbar_theme_uses_overlay_scrollbars: bool,
    /// VisualViewport supplies the root scrollbars; Settings hide them.
    pub visual_viewport_supplies_scrollbars: bool,
    pub hide_scrollbars: bool,
    /// The web theme's scrollbar up-arrow width in DIPs (WebThemeEngine
    /// GetSize(kPartScrollbarUpArrow)) LayoutThemeDefault::
    /// ClampedMenuListArrowPaddingSize reads; 0 when the theme has no such
    /// part (layout_theme_default.cc).
    pub scrollbar_up_arrow_width_dip: i32,
    /// The platform's native system colors the Page's ColorProvider maps
    /// onto the CSS system colors (ui/color/win/
    /// css_system_color_mixer_win.cc:14-35), which LayoutTheme::
    /// SystemColorFromColorProvider resolves system color keywords from.
    /// None where Chromium has no native mapping.
    pub native_system_colors: Option<style_values::NativeSystemColors>,
}

impl Default for FrameMediaFacts {
    fn default() -> Self {
        Self {
            screen_info: None,
            safe_area: None,
            viewport_width: 0.0,
            viewport_height: 0.0,
            print_initial_containing_block: None,
            device_pixel_ratio: 1.0,
            theme: Default::default(),
            layout_zoom_factor: 1.0,
            printing: false,
            preferred_color_scheme: PreferredColorScheme::kLight,
            forced_colors: ForcedColors::kNone,
            prefers_reduced_motion: false,
            pointer_device: PointerDeviceSettings::default(),
            scrollbar_theme_auto_thickness: 0,
            scrollbar_theme_thin_thickness: 0,
            scrollbar_theme_uses_overlay_scrollbars: false,
            visual_viewport_supplies_scrollbars: false,
            hide_scrollbars: false,
            scrollbar_up_arrow_width_dip: 0,
            native_system_colors: None,
        }
    }
}

impl MediaValuesCachedData {
    /// cpp: media_values_cached.cc MediaValuesCachedData::
    /// MediaValuesCachedData(Document&), reading the frame through
    /// MediaValues::Calculate* (media_values.cc). Fields the frame does not
    /// supply keep the MediaValuesCachedData defaults.
    pub fn FromFrame(frame: &FrameMediaFacts) -> Self {
        let width = frame.viewport_width;
        let height = frame.viewport_height;
        let units = if frame.printing {
            frame.print_initial_containing_block
        } else {
            None
        }
        .unwrap_or(foundation::LayoutSize { width, height });
        let screen = frame.screen_info.unwrap_or_else(|| display_values::ScreenInfo::new(
            display_values::ScreenRect::new(0, 0, width.round() as i32, height.round() as i32),
            f64::from(frame.device_pixel_ratio),
        ));
        Self {
            safe_area: frame.safe_area,
            viewport_width: width,
            viewport_height: height,
            // MediaValues::CalculateDeviceWidth/Height use the screen rect
            // in DIPs. Resolution still uses the frame's effective zoom.
            device_width: screen.rect.width,
            device_height: screen.rect.height,
            device_supports_hdr: screen.supports_hdr,
            color_bits_per_component: if screen.monochrome { 0 } else { i32::from(screen.depth_per_component) },
            monochrome_bits_per_component: if screen.monochrome { i32::from(screen.depth_per_component) } else { 0 },
            color_gamut: match screen.gamut {
                display_values::ColorGamut::Srgb => ColorSpaceGamut::SRGB,
                display_values::ColorGamut::DisplayP3 => ColorSpaceGamut::P3,
                display_values::ColorGamut::Bt2020 => ColorSpaceGamut::BT2020,
            },
            device_pixel_ratio: frame.device_pixel_ratio,
            theme: frame.theme,
            layout_zoom_factor: frame.layout_zoom_factor,
            // CalculateDefaultFontSize: Settings::GetDefaultFontSize.
            em_size: 16.0,
            media_type: String::from(if frame.printing { "print" } else { "screen" }),
            preferred_color_scheme: frame.preferred_color_scheme,
            prefers_reduced_motion: frame.prefers_reduced_motion,
            forced_colors: frame.forced_colors,
            // CalculateScripting: script is enabled in every Rechrom frame.
            scripting: Scripting::kEnabled,
            // CalculatePrimaryPointerType / CalculateAvailablePointerTypes /
            // CalculatePrimaryHoverType / CalculateAvailableHoverTypes
            // (media_values.cc:352-383) read the frame's Settings.
            primary_pointer_type: frame.pointer_device.primary_pointer_type,
            available_pointer_types: frame.pointer_device.available_pointer_types,
            primary_hover_type: frame.pointer_device.primary_hover_type,
            available_hover_types: frame.pointer_device.available_hover_types,
            scrollbar_theme_auto_thickness: frame.scrollbar_theme_auto_thickness,
            scrollbar_theme_thin_thickness: frame.scrollbar_theme_thin_thickness,
            scrollbar_theme_uses_overlay_scrollbars: frame
                .scrollbar_theme_uses_overlay_scrollbars,
            visual_viewport_supplies_scrollbars: frame.visual_viewport_supplies_scrollbars,
            hide_scrollbars: frame.hide_scrollbars,
            // native_theme_base.cc:96-107: the inner spin button part is the
            // vertical scrollbar button's width.
            inner_spin_button_width_dip: frame.scrollbar_up_arrow_width_dip,
            ..Default::default()
        }
        .WithViewportSizeForUnits(units.width, units.height)
    }

    // Blink core/frame/local_frame_view.cc:942-1009. Rechrom has no
    // browser controls or keyboard insets. All three unit families share
    // the same initial containing block.
    fn WithViewportSizeForUnits(mut self, width: f64, height: f64) -> Self {
        self.small_viewport_width = width;
        self.small_viewport_height = height;
        self.large_viewport_width = width;
        self.large_viewport_height = height;
        self.dynamic_viewport_width = width;
        self.dynamic_viewport_height = height;
        self
    }

    /// Blink ViewportSizeChangeScopeForPrinting, style_resolver.cc:2145-2178.
    /// Resolve page declarations against the default sheet. Otherwise a
    /// viewport-relative page margin would depend on the area it creates.
    pub fn ForPageBox(&self) -> Self {
        self.clone().WithViewportSizeForUnits(self.viewport_width, self.viewport_height)
    }
}
