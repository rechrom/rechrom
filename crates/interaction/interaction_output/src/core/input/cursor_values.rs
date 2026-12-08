// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handler.cc:668-687
// (SelectCursor's ChromeClient::GetScreenInfo / GetScreenInfos reads),
// content/browser/renderer_host/render_widget_host_view_base.cc:526-530,948
// (the native cursor size in DIP), ui/gfx/geometry/size_f.h and
// ui/color ColorScheme as the cursor reads them.
//
// The Page facts cursor selection reads, lent by every frame's view
// (PageViewState::cursor_screen_info / system_cursor_size_dip). Defined in
// the output leaf so the layer-1 FrameView can carry them;
// `interaction_event_handling::core::input::event_handler_cursor` and the
// facade's `hit_testing_unit::cursor` re-export them.
#![allow(non_camel_case_types)]

/// gfx::SizeF as the cursor code reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SizeF {
    pub width: f32,
    pub height: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    kLight,
    kDark,
}
/// ChromeClient::GetScreenInfo/GetScreenInfos values. The embedding supplies
/// the native cursor size in DIP; it is independent of CSS and Layout geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResidentCursorHostMetrics {
    pub device_scale_factor: f32,
    pub system_cursor_size_dip: SizeF,
}
/// The Page facts cursor selection reads: ChromeClient screen info and the
/// preferred color scheme StyleEngine::ResolveColorSchemeForEmbedding uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorScreenInfo {
    pub host_metrics: ResidentCursorHostMetrics,
    pub preferred_color_scheme: ColorScheme,
}
