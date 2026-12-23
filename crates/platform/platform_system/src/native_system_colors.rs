//! ui::GetCurrentSysColors (ui/color/win/native_color_mixers_win.cc:27-43):
//! the Windows system colors the browser's ColorProvider maps onto the CSS
//! system colors (ui/color/win/css_system_color_mixer_win.cc:14-35). Only
//! Windows has this mapping (ui/color/BUILD.gn:206); other platforms return
//! None and keep CompleteDefaultCssSystemColorDefinition's colors.

#[cfg(target_os = "windows")]
pub use platform_windows::native_system_colors::GetCurrentSysColors;

#[cfg(not(target_os = "windows"))]
pub fn GetCurrentSysColors() -> Option<style_values::NativeSystemColors> {
    None
}
