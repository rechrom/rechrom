//! Project root window coordinates and occlusion onto individual page widgets.
use interaction::input_events::Offset;
use platform::display::{DisplayProperties, SafeAreaInsets};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Reserved logical height in the root viewport. Child surfaces have no inset.
    pub toolbar_height: u32,
    pub toolbar_at_bottom: bool,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// Insets in the receiving Page's coordinates. The widget's layout and
/// visible viewports use device pixels. CSS env() values use logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageInsets {
    pub viewport: browser::page::ViewportInsets,
    pub safe_area: Option<SafeAreaInsets>,
}

#[derive(Clone, Copy, Debug)]
pub struct ResizeRequest {
    pub(crate) insets: PageInsets,
    pub viewport: Viewport,
    /// Root browser viewport that owns this visual-properties update. A Page
    /// may receive a derived child viewport (toolbar or content), but the root
    /// value remains attached so its committed frame can acknowledge the
    /// exact browser geometry that produced it.
    pub root_viewport: Viewport,
    pub queued_at: Instant,
    pub samples: usize,
}
impl ResizeRequest {
    pub fn new(viewport: Viewport, queued_at: Instant) -> Self {
        Self {
            viewport,
            root_viewport: viewport,
            insets: PageInsets::default(),
            queued_at,
            samples: 1,
        }
    }
    pub(crate) fn for_page(self, viewport: Viewport, insets: PageInsets) -> Self {
        Self {
            viewport,
            insets,
            ..self
        }
    }
    pub fn merge(&mut self, next: Self) {
        self.viewport = next.viewport;
        self.insets = next.insets;
        self.root_viewport = next.root_viewport;
        self.queued_at = self.queued_at.min(next.queued_at);
        self.samples = self.samples.saturating_add(next.samples);
    }
    pub fn trace_id(self) -> u64 {
        browser_tracing::instant_id(self.queued_at)
    }
}
impl Viewport {
    /// A Page widget has no browser toolbar of its own.
    pub(crate) fn widget(self) -> Self {
        Self {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            ..self
        }
    }

    /// Overlay widgets cover the page, including the area under floating controls.
    pub(super) fn overlay(self) -> Self {
        Self {
            height: self.page_pixels(),
            ..self.widget()
        }
    }

    pub(super) fn overlay_origin(self) -> Offset {
        Offset {
            x: 0.,
            y: self.content_top_dip(),
        }
    }

    pub fn virtual_display(self) -> DisplayProperties {
        let rect = platform::display::ScreenRect::new(
            0,
            0,
            self.logical_width().round() as i32,
            (f64::from(self.height) / self.scale).round() as i32,
        );
        DisplayProperties {
            screen: platform::display::ScreenInfo::new(rect, self.scale),
            safe_area: None,
        }
    }

    /// CLI and DevTools sizes describe the content in CSS pixels. Round the
    /// two surfaces separately so the content gets the exact requested size.
    pub fn for_content(width: u32, height: u32, scale: f64, toolbar_height: u32) -> Self {
        let mut root = Self {
            width: (f64::from(width) * scale).round() as u32,
            height: (f64::from(height) * scale).round() as u32,
            scale,
            toolbar_height,
            toolbar_at_bottom: false,
        };
        root.height = root.height.saturating_add(root.toolbar_pixels());
        root
    }
    pub fn toolbar_dip(self) -> f64 {
        f64::from(self.toolbar_height)
    }
    pub fn toolbar_pixels(self) -> u32 {
        (self.toolbar_dip() * self.scale).round() as u32
    }
    pub fn content_top(self) -> u32 {
        if self.toolbar_at_bottom {
            0
        } else {
            self.toolbar_pixels()
        }
    }
    pub fn content_top_dip(self) -> f64 {
        if self.toolbar_at_bottom {
            0.0
        } else {
            self.toolbar_dip()
        }
    }
    pub fn toolbar_top(self) -> u32 {
        if self.toolbar_at_bottom {
            self.content_pixels()
        } else {
            0
        }
    }
    pub fn logical_width(self) -> f64 {
        f64::from(self.width) / self.scale
    }
    pub fn content_pixels(self) -> u32 {
        self.height.saturating_sub(self.toolbar_pixels()).max(1)
    }
    /// Bottom controls float over the document. Its frame extends under
    /// the controls while the visible viewport stops above them.
    pub fn page_pixels(self) -> u32 {
        if self.toolbar_at_bottom {
            self.height
        } else {
            self.content_pixels()
        }
    }
    pub fn content_height(self) -> f64 {
        f64::from(self.content_pixels()) / self.scale
    }
    pub(super) fn changes_visual_properties(self, current: Self) -> bool {
        self.valid() && self != current
    }

    pub fn valid(self) -> bool {
        self.width > 0
            && self.height > self.toolbar_pixels()
            && self.scale.is_finite()
            && self.scale > 0.0
            && u64::from(self.width) * u64::from(self.height) <= 64 * 1024 * 1024
    }
}

/// The safe area and toolbar padding are logical units. The keyboard
/// occlusion and the resulting dock position are in device pixels.
pub(super) struct WindowGeometry {
    pub root: Viewport,
    pub display: DisplayProperties,
    pub toolbar_padding: u32,
    pub keyboard: u32,
}

impl WindowGeometry {
    fn pixels(&self, dip: u32) -> u32 {
        (f64::from(dip) * self.root.scale).round() as u32
    }

    // The row already includes padding, which becomes the gap above a docked keyboard.
    fn resting_dock_bottom(&self) -> u32 {
        let bottom = self.display.safe_area.map_or(0, |safe| safe.bottom);
        self.pixels(bottom.saturating_sub(self.toolbar_padding))
    }

    pub fn dock_bottom(&self) -> u32 {
        self.keyboard.max(self.resting_dock_bottom())
    }

    pub fn tab_insets(&self, child: Viewport, origin: Offset) -> PageInsets {
        let mut reserved = browser::page::ViewportInsets::default();
        if self.root.toolbar_at_bottom {
            let toolbar = self.root.toolbar_pixels();
            let resting = self.resting_dock_bottom();
            reserved.top = self.pixels(self.display.safe_area.map_or(0, |safe| safe.top));
            reserved.bottom = resting.saturating_add(toolbar);
            reserved.occluded = self
                .keyboard
                .max(resting)
                .saturating_add(toolbar)
                .saturating_sub(reserved.bottom);
        } else {
            reserved.occluded = self.keyboard;
        }
        embedded_insets(self.root, child, origin, reserved, self.display.safe_area)
    }

    pub fn overlay_insets(&self) -> PageInsets {
        embedded_insets(
            self.root,
            self.root.overlay(),
            self.root.overlay_origin(),
            Default::default(),
            self.display.safe_area,
        )
    }

    pub fn resize_overlay(&self, resize: ResizeRequest) -> ResizeRequest {
        resize.for_page(self.root.overlay(), self.overlay_insets())
    }
}

// Project the window edges onto the embedded widget, then expose only
// the safe area still inside its layout viewport. Like WKWebViewIOS.mm
// _computedUnobscuredSafeAreaInset and Blink Page::UpdateSafeAreaInsetWithBrowserControls,
// subtract permanent obstructions once. The keyboard only clips the visual viewport.
fn embedded_insets(
    root: Viewport,
    child: Viewport,
    origin: Offset,
    reserved: browser::page::ViewportInsets,
    safe_area: Option<SafeAreaInsets>,
) -> PageInsets {
    let px = |dip: f64| (dip * root.scale).round() as i64;
    let left = px(origin.x);
    let top = px(origin.y);
    let right = i64::from(root.width) - left - i64::from(child.width);
    let bottom = i64::from(root.height) - top - i64::from(child.height);
    let overlap = |inset: u32, gap: i64, extent: u32| {
        (i64::from(inset) - gap.max(0)).clamp(0, i64::from(extent)) as u32
    };
    let mut viewport = browser::page::ViewportInsets::default();
    viewport.top = overlap(reserved.top, top, child.height);
    viewport.bottom = overlap(reserved.bottom, bottom, child.height);
    viewport.occluded = overlap(
        reserved.bottom.saturating_add(reserved.occluded),
        bottom,
        child.height,
    )
    .saturating_sub(viewport.bottom);
    let safe_area = safe_area.map(|safe| {
        let remaining = |dip: u32, gap: i64, extent: u32| {
            let pixels = overlap(px(f64::from(dip)) as u32, gap, extent);
            (f64::from(pixels) / child.scale).round() as u32
        };
        let height = viewport.layout_height(child.height);
        SafeAreaInsets {
            top: remaining(safe.top, top + i64::from(viewport.top), height),
            bottom: remaining(safe.bottom, bottom + i64::from(viewport.bottom), height),
            left: remaining(safe.left, left, child.width),
            right: remaining(safe.right, right, child.width),
        }
    });
    PageInsets {
        viewport,
        safe_area,
    }
}

#[cfg(test)]
mod tests {
    use super::Viewport;

    #[test]
    fn identical_root_visual_properties_are_a_no_op() {
        let current = Viewport {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            width: 900,
            height: 700,
            scale: 2.0,
        };
        assert!(!current.changes_visual_properties(current));
        assert!(!Viewport {
            width: 0,
            ..current
        }
        .changes_visual_properties(current));
        assert!(Viewport {
            width: 901,
            ..current
        }
        .changes_visual_properties(current));
        assert!(Viewport {
            scale: 1.0,
            ..current
        }
        .changes_visual_properties(current));
    }

    #[test]
    fn embedded_insets_follow_all_four_edges_and_widget_origin() {
        use super::SafeAreaInsets;
        use super::{embedded_insets, Offset};

        let root = Viewport::for_content(402, 874, 3., 0);
        let safe = SafeAreaInsets {
            top: 62,
            bottom: 34,
            left: 48,
            right: 44,
        };
        let child = Viewport::for_content(362, 794, 3., 0);
        let local =
            |x, y| embedded_insets(root, child, Offset { x, y }, Default::default(), Some(safe));
        assert_eq!(
            local(0., 0.).safe_area,
            Some(SafeAreaInsets {
                top: 62,
                bottom: 0,
                left: 48,
                right: 4,
            })
        );
        assert_eq!(
            local(10., 20.).safe_area,
            Some(SafeAreaInsets {
                top: 42,
                bottom: 0,
                left: 38,
                right: 14,
            })
        );
        assert_eq!(
            local(40., 80.).safe_area,
            Some(SafeAreaInsets {
                top: 0,
                bottom: 34,
                left: 8,
                right: 44,
            })
        );
    }

    #[test]
    fn embedded_insets_consume_controls_once_and_keep_keyboard_out_of_layout() {
        use super::SafeAreaInsets;
        use super::{embedded_insets, Offset};
        use browser::page::ViewportInsets;

        let root = Viewport::for_content(402, 874, 3., 0);
        let safe = Some(SafeAreaInsets {
            top: 62,
            bottom: 34,
            ..Default::default()
        });
        let reserved = ViewportInsets {
            top: 186,
            bottom: 270,
            occluded: 600,
        };
        let full = embedded_insets(root, root, Offset::default(), reserved, safe);
        assert_eq!(full.safe_area, Some(SafeAreaInsets::default()));
        assert_eq!(full.viewport.layout_height(root.height), 722 * 3);
        assert_eq!(full.viewport.occluded, 600);
        let child = Viewport::for_content(402, 722, 3., 0);
        let inset = embedded_insets(root, child, Offset { x: 0., y: 62. }, reserved, safe);
        assert_eq!(
            inset.viewport,
            ViewportInsets {
                occluded: 600,
                ..Default::default()
            }
        );
        assert_eq!(inset.safe_area, full.safe_area);
        let keyboard = ViewportInsets {
            occluded: 600,
            ..Default::default()
        };
        assert_eq!(
            embedded_insets(root, root, Offset::default(), keyboard, safe).safe_area,
            safe
        );
    }
}
