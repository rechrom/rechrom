//! BrowserViewLayout places the controls and the contents in one root.
//! Round the top inset once and assign every remaining row to WebContents.
use super::BrowserView;
use crate::layout::BrowserLayout;
use crate::controller::{viewport::Viewport, page_presentation::{BrowserRootFrame, BrowserRootSolidColorQuad, DeviceRect}};

pub(crate) struct FrameLayout {
    pub root: DeviceRect,
    pub content: DeviceRect,
    pub background: BrowserRootFrame,
}

impl FrameLayout {
    pub fn new(viewport: Viewport, view: Option<&BrowserView>) -> Self {
        Self {
            root: DeviceRect::new(0, 0, viewport.width, viewport.height),
            content: DeviceRect::new(0, viewport.content_top() as i32, viewport.width, viewport.page_pixels()),
            background: view.map_or_else(BrowserRootFrame::default, |view| {
                background(viewport, view.layout)
            }),
        }
    }
}

impl Default for BrowserRootFrame {
    fn default() -> Self {
        Self {
            background_color: NAVIGATION_BACKGROUND,
            solid_color_quads: Vec::new(),
        }
    }
}

pub(super) const TABSTRIP_BACKGROUND: [u8; 4] = [0xde, 0xe1, 0xe6, 0xff];
pub(super) const NAVIGATION_BACKGROUND: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
pub(super) const NAVIGATION_BORDER: [u8; 4] = [0xda, 0xdc, 0xe0, 0xff];

fn covered_color(background: [u8; 4], foreground: [u8; 4], coverage: f64) -> [u8; 4] {
    let coverage = coverage.clamp(0.0, 1.0);
    let channel = |background: u8, foreground: u8| {
        (f64::from(background) * (1.0 - coverage) + f64::from(foreground) * coverage).round() as u8
    };
    [
        channel(background[0], foreground[0]),
        channel(background[1], foreground[1]),
        channel(background[2], foreground[2]),
        0xff,
    ]
}

fn background(viewport: Viewport, layout: BrowserLayout) -> BrowserRootFrame {
    let toolbar_height = viewport.toolbar_pixels();
    if layout.navigation.at_bottom {
        return BrowserRootFrame::default();
    }
    if layout.tab_strip.is_none() {
        return BrowserRootFrame {
            background_color: NAVIGATION_BACKGROUND,
            solid_color_quads: vec![BrowserRootSolidColorQuad {
                destination: DeviceRect::new(0, viewport.toolbar_top() as i32, viewport.width, toolbar_height),
                color: [0xf1, 0xf3, 0xf4, 0xff],
            }],
        };
    }
    let tabstrip_height = (f64::from(layout.strip_height()) * viewport.scale)
        .round()
        .clamp(0.0, f64::from(toolbar_height)) as u32;
    let navigation_height = toolbar_height.saturating_sub(tabstrip_height);
    // The toolbar Page rasterizes a one-CSS-pixel border with device coverage:
    // whole device rows use the border color and the remaining top row is the
    // border composited over navigation white. Represent that coverage as an
    // opaque root quad so a stale toolbar Surface and its root gutter match at
    // fractional DPR without requiring a post-render pixel patch.
    let full_border_height = (viewport.scale.floor() as u32).min(navigation_height);
    let fractional_border_coverage = viewport.scale.fract();
    let full_border_y = toolbar_height.saturating_sub(full_border_height);
    let mut solid_color_quads = Vec::with_capacity(4);
    if full_border_height != 0 {
        solid_color_quads.push(BrowserRootSolidColorQuad {
            destination: DeviceRect::new(
                0,
                full_border_y as i32,
                viewport.width,
                full_border_height,
            ),
            color: NAVIGATION_BORDER,
        });
    }
    if fractional_border_coverage > f64::EPSILON && full_border_y != 0 {
        solid_color_quads.push(BrowserRootSolidColorQuad {
            destination: DeviceRect::new(0, full_border_y as i32 - 1, viewport.width, 1),
            color: covered_color(
                NAVIGATION_BACKGROUND,
                NAVIGATION_BORDER,
                fractional_border_coverage,
            ),
        });
    }
    solid_color_quads.extend([
        BrowserRootSolidColorQuad {
            destination: DeviceRect::new(
                0,
                tabstrip_height as i32,
                viewport.width,
                navigation_height,
            ),
            color: NAVIGATION_BACKGROUND,
        },
        BrowserRootSolidColorQuad {
            destination: DeviceRect::new(0, 0, viewport.width, tabstrip_height),
            color: TABSTRIP_BACKGROUND,
        },
    ]);

    BrowserRootFrame {
        background_color: NAVIGATION_BACKGROUND,
        // Aggregated render-pass quads are front-to-back. Border coverage
        // overlaps the navigation background and therefore precedes it.
        solid_color_quads,
    }
}
