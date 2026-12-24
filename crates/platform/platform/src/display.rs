//! A display is shared by many windows. Query on the owning UI sequence.
//! See ui/display/screen.h GetDisplayNearestWindow. The per-window output
//! device remains with the surface, even when the window changes screens.
pub use display_values::{ColorGamut, Orientation, SafeAreaInsets, ScreenInfo, ScreenRect};

/// The screen and content view fields of widget VisualProperties. A monitor
/// transition can change them without resizing the widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayProperties {
    pub screen: ScreenInfo,
    pub safe_area: Option<SafeAreaInsets>,
}

/// The current monitor for this view. None means temporarily unavailable.
// Kept: native window monitors and fixed offscreen displays.
pub trait DisplayProvider {
    fn screen_info(&self) -> Option<ScreenInfo>;
}

impl DisplayProvider for ScreenInfo {
    fn screen_info(&self) -> Option<ScreenInfo> {
        Some(*self)
    }
}
