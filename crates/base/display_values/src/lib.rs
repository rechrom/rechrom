//! Values shared across the widget boundary (ui/display/screen_info.h).
//! All rectangles are in screen DIPs. Negative desktop coordinates are valid.
//! No monitor handle, native calls or window ownership crosses this boundary.
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Clip the desktop work area to this monitor before converting to DIPs.
    pub fn intersection(self, area: Self) -> Option<Self> {
        let x = self.x.max(area.x);
        let y = self.y.max(area.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(area.x.saturating_add(area.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(area.y.saturating_add(area.height));
        (x < right && y < bottom).then(|| Self::new(x, y, right - x, bottom - y))
    }

    pub fn to_dip(self, scale: f64) -> Self {
        let dip = |v| (f64::from(v) / scale).round() as i32;
        Self::new(dip(self.x), dip(self.y), dip(self.width), dip(self.height))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorGamut {
    Srgb,
    DisplayP3,
    Bt2020,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    PortraitPrimary,
    PortraitSecondary,
    LandscapePrimary,
    LandscapeSecondary,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenInfo {
    /// Native display identity for the display link, when one is available.
    pub display_id: Option<u32>,
    pub rect: ScreenRect,
    pub available_rect: ScreenRect,
    pub device_scale_factor: f64,
    pub depth: u16,
    pub depth_per_component: u8,
    pub monochrome: bool,
    pub gamut: ColorGamut,
    pub supports_hdr: bool,
    pub orientation_angle: u16,
    pub refresh_rate_millihertz: Option<u32>,
}

impl ScreenInfo {
    /// Single SDR display for hosts without extended display information.
    pub fn new(rect: ScreenRect, device_scale_factor: f64) -> Self {
        Self {
            display_id: None,
            rect,
            available_rect: rect,
            device_scale_factor,
            depth: 24,
            depth_per_component: 8,
            monochrome: false,
            gamut: ColorGamut::Srgb,
            supports_hdr: false,
            orientation_angle: 0,
            refresh_rate_millihertz: None,
        }
    }

    pub fn valid(&self) -> bool {
        self.rect.width > 0
            && self.rect.height > 0
            && self.available_rect.width >= 0
            && self.available_rect.height >= 0
            && self.device_scale_factor.is_finite()
            && self.device_scale_factor > 0.0
            && matches!(self.orientation_angle, 0 | 90 | 180 | 270)
    }

    pub fn interval(&self) -> Option<Duration> {
        self.refresh_rate_millihertz
            .filter(|hz| *hz > 0)
            .map(|hz| Duration::from_secs_f64(1000.0 / f64::from(hz)))
    }

    // ScreenOrientationController::ComputeOrientation, screen_orientation_controller.cc.
    pub fn orientation(&self) -> Orientation {
        use Orientation::*;
        let tall = if self.orientation_angle % 180 != 0 {
            self.rect.height < self.rect.width
        } else {
            self.rect.height > self.rect.width
        };
        match (self.orientation_angle, tall) {
            (90, true) | (0, false) => LandscapePrimary,
            (90, false) | (180, true) => PortraitSecondary,
            (180, false) | (270, true) => LandscapeSecondary,
            _ => PortraitPrimary,
        }
    }
}

/// Local viewport insets in CSS pixels. These belong to the view, not the
/// monitor work area (display_cutout_host_impl.cc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SafeAreaInsets {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}
