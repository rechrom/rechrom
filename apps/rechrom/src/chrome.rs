//! Browser chrome controls are currently painted by a Page while BrowserView
//! owns their root backdrops. The host owns navigation and tabs. Geometry
//! follows Chromium's non-touch layout_constants / TabStyle; icon paths are
//! translated from its vector_icons (see chrome_icons/LICENSE).
pub(crate) mod controls;
pub(crate) mod omnibox;

pub const TABSTRIP_HEIGHT: f64 = 40.0;
pub const HEIGHT: f64 = TABSTRIP_HEIGHT + 46.0;
pub const TABSTRIP_BACKGROUND: [u8; 4] = [0xde, 0xe1, 0xe6, 0xff];
pub const NAVIGATION_BACKGROUND: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
pub const NAVIGATION_BORDER: [u8; 4] = [0xda, 0xdc, 0xe0, 0xff];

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

pub(crate) fn browser_root_frame(
    viewport: crate::engine::Viewport,
) -> crate::page_presentation::BrowserRootFrame {
    use crate::page_presentation::{BrowserRootFrame, BrowserRootSolidColorQuad, DeviceRect};

    let toolbar_height = viewport.toolbar_pixels().min(viewport.height);
    let tabstrip_height = (TABSTRIP_HEIGHT * viewport.scale)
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

pub fn document<P>(tabs: &crate::tabs::Tabs<P>) -> String {
    // Tab::CalculatePreferredSize / GetTabSizeInfo (tab.cc:869-873,953-958).
    // Give each tab its own standard width in DIP. The flex layout can then
    // shrink them together as space runs out, at any device scale.
    let tabstrip = tab_strip(tabs);
    // TabIcon::UpdateThrobber (chrome/browser/ui/views/tabs/tab/tab_icon.cc:
    // 640-708) pairs an InterpolatedRotation with a transform about the
    // layer's midpoint. Express that pivot in the two transform lists so
    // it tracks the icon bounds and the full turn is interpolated.
    // TabTitle uses the default 12 DIP system label (tab_title.cc:10-23,
    // label.cc:73-84, chrome_typography_provider.cc:61-77). RenderText
    // centers the cap box with integer division (render_text.cc:2076-2095).
    // The extra DIP of the 35 DIP tab overlaps the toolbar (layout_constants.cc:
    // 102-108,119-120). Center in the 34 DIP content band shared with the
    // icon and close button so flex does not round that half DIP down-screen.
    let mut html = String::from(
        r#"<!doctype html><html><head><style>
*{box-sizing:border-box}html,body{margin:0;width:100%;height:86px;font:13px sans-serif;color:#1f1f1f;background:transparent;overflow:hidden}
body.inactive{background:#e8eaed;color:#5f6368}button{display:flex;align-items:center;justify-content:center;padding:0;border:0;background:transparent;color:#444746;cursor:default;flex-shrink:0}
button.hovered{background:#d3d7dc}button[disabled]{opacity:1}button[disabled].hovered{background:transparent}button[disabled] path{fill:#bfc1c3;stroke:#bfc1c3}
svg{display:block;flex-shrink:0;width:20px;height:20px}#tabrow{user-select:none;display:flex;align-items:center;height:40px;padding:6px 12px 0 92px}
#tabsearch{width:28px;height:28px;margin-right:12px;border-radius:8px;background:#cbd0d8}#tabsearch.hovered{background:#bfc5cf}#tabsearch svg{width:18px;height:18px}
#tabs{display:flex;flex:0 1 auto;min-width:0;height:34px;gap:6px;overflow:visible}
.tab{position:relative;z-index:0;display:flex;align-items:center;flex:0 1 auto;width:232px;min-width:56px;height:34px;padding:0 8px;gap:8px;border-radius:10px;cursor:default}
.hoverbackdrop{display:none;position:absolute;z-index:-1;left:0;right:0;top:0;height:28px;border-radius:10px;background:#cbd0d8}.tab.hovered .hoverbackdrop{display:block}.tab.active .hoverbackdrop{display:none}.tab.active,.tab.active.hovered{background:#fff;border-radius:10px 10px 0 0;z-index:2}
.favicon{width:16px;height:16px;flex-shrink:0}.favicon .site-icon{display:block;width:100%;height:100%;background-size:contain;background-position:center;background-repeat:no-repeat}.favicon svg{width:16px;height:16px}
.throbber{animation:throbber-rotate 1568ms linear infinite;transform-origin:0 0}
@keyframes throbber-rotate{
  from{transform:translate(50%,50%) rotate(0deg) translate(-50%,-50%)}
  to{transform:translate(50%,50%) rotate(360deg) translate(-50%,-50%)}
}
.title{flex:1;min-width:0;height:100%;display:flex;align-items:center;overflow:hidden;white-space:nowrap;font:12px system-ui,sans-serif;pointer-events:none}
.title span{text-box-trim:trim-both;text-box-edge:cap alphabetic}
.close{height:28px;width:28px;min-width:28px;border-radius:14px;margin-left:-4px;margin-right:-4px}.close svg{height:16px;width:16px}.close.hovered{background:#c5c9d0}
.separator{position:absolute;right:-1px;top:9px;width:2px;height:16px;background:#aeb4be;border-radius:1px}.active .separator,.beforeactive .separator,.tab.hovered .separator{display:none}
.shoulder{display:none;position:absolute;bottom:0;width:12px;height:12px}.active .shoulder{display:block}.left{left:-12px}.right{right:-12px}
#newtab{height:28px;width:28px;min-width:28px;margin-left:8px;border-radius:14px}#newtab svg{width:16px;height:16px}#dragspace{flex:1;min-width:42px;height:34px}
#navigation{display:flex;align-items:center;height:46px;padding:6px;background:transparent}
.navbutton{height:34px;width:34px;border-radius:17px;margin-right:2px}#reload{margin-right:9px}
#omnibox{display:flex;align-items:center;flex:1;min-width:48px;height:34px;border:2px solid transparent;border-radius:17px;background:#f1f3f4;margin-right:9px}
#omnibox.hovered{background:#e8eaed}#omnibox.focused,#omnibox.focused.hovered{border-color:#1a73e8;background:white}
#site{height:28px;width:28px;min-width:28px;border-radius:14px;margin-left:2px;margin-right:4px}#site svg{height:16px;width:16px}
input{flex:1;min-width:8px;width:100%;height:30px;padding:0 10px 0 0;border:0;background:transparent;color:#202124;font:14px sans-serif;outline:none}
#menu{height:34px;width:34px;border-radius:17px}
button.hovered.pressed:not([disabled]){background:#b8bec7}#tabsearch.hovered.pressed{background:#aab2bf}
</style></head><body id="chrome"><div id="tabrow"><button id="tabsearch" aria-label="Search tabs" title="Search tabs">ICON:chevron</button><div id="tabs">__RECHROM_TABSTRIP__</div><button id="newtab" aria-label="New tab" title="New tab (⌘T)">ICON:add</button><div id="dragspace"></div></div><div id="navigation"><button id="back" class="navbutton" aria-label="Back" title="Back">ICON:back</button><button id="forward" class="navbutton" aria-label="Forward" title="Forward">ICON:forward</button><button id="reload" class="navbutton" aria-label="Reload" title="Reload (⌘R)">ICON:reload</button><div id="omnibox"><button id="site" aria-label="Page information" title="Page information">ICON:site</button><input id="address" type="text" aria-label="Address" value=""></div><button id="menu" aria-label="Browser menu" title="Browser menu">ICON:menu</button></div></body></html>"#,
    );
    html = html.replace("__RECHROM_TABSTRIP__", &tabstrip);
    for (name, svg) in [
        ("back", include_str!("chrome_icons/back.svg")),
        ("forward", include_str!("chrome_icons/forward.svg")),
        ("reload", include_str!("chrome_icons/reload.svg")),
        ("site", include_str!("chrome_icons/site.svg")),
        ("menu", include_str!("chrome_icons/menu.svg")),
        ("add", include_str!("chrome_icons/add.svg")),
        ("chevron", include_str!("chrome_icons/chevron.svg")),
    ] {
        html = html.replace(&format!("ICON:{name}"), svg);
    }
    html
}
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub fn tab_strip<P>(tabs: &crate::tabs::Tabs<P>) -> String {
    let ordered = tabs.ordered();
    ordered.iter().enumerate().map(|(index, tab)| {
        let active = tab.id == tabs.active.id;
        let before_active = ordered.get(index + 1).is_some_and(|next| next.id == tabs.active.id);
        format!(r##"<div id="tab-{}" class="tab{}{}" title="{}"><span class="hoverbackdrop"></span><svg class="shoulder left" width="12" height="12" viewBox="0 0 12 12"><path fill="#fff" d="M0 12 A12 12 0 0 0 12 0 L12 12 Z"/></svg><svg class="shoulder right" width="12" height="12" viewBox="0 0 12 12"><path fill="#fff" d="M0 0 A12 12 0 0 0 12 12 L0 12 Z"/></svg><span id="favicon-{}" class="favicon">{}</span><span class="title"><span id="title-{}">{}</span></span><button id="close-{}" class="close" aria-label="Close tab">{}</button><span class="separator"></span></div>"##,
            tab.id, if active { " active" } else { "" }, if before_active { " beforeactive" } else { "" }, escape(&tab.location),
            tab.id, TabIcon::for_tab(tab).html(index), tab.id, escape(&tab.title), tab.id, include_str!("chrome_icons/close.svg"))
    }).collect()
}

// TabIcon::SetData / OnPaint (tab_icon.cc:157-181,268-303). Only
// browser-owned slot URLs enter the toolbar markup, never page-supplied text.
#[derive(Clone)]
pub(crate) enum TabIcon {
    Loading,
    Default,
    Site(image_resource::ImmutableImageBitmap),
}

impl TabIcon {
    pub fn for_tab<P>(tab: &crate::tabs::Tab<P>) -> Self {
        if tab.loading {
            Self::Loading
        } else {
            tab.favicon.clone().map_or(Self::Default, Self::Site)
        }
    }
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Site(a), Self::Site(b)) => std::sync::Arc::ptr_eq(&a.rgba8, &b.rgba8),
            (Self::Loading, Self::Loading) | (Self::Default, Self::Default) => true,
            _ => false,
        }
    }
    pub fn source(slot: usize) -> String {
        format!("rechrom://tab-icons/{slot}")
    }
    pub fn html(&self, slot: usize) -> String {
        match self {
            Self::Site(_) => format!(r#"<span class="site-icon" style="background-image:url({})"></span>"#, Self::source(slot)),
            Self::Default => include_str!("chrome_icons/page.svg").into(),
            Self::Loading => {
                // ThrobberView::OnPaint (tab_icon.cc:74-89) and PaintArc
                // (ui/gfx/paint_throbber.cc:30-63). Inset the centerline by half
                // the stroke width and draw an open arc in the icon's coordinates.
                r##"<svg class="throbber" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1A7 7 0 1 1 1 8" fill="none" stroke="#1a73e8" stroke-width="2" stroke-linecap="round"/></svg>"##.into()
            }
        }
    }
}

/// Browser-owned popups are separate small Pages; their document never mutates
/// the site's DOM. Coordinates are in the content viewport below the toolbar.
pub fn popup_document(rows: &[(String, String, String)], width: f64, x: f64) -> String {
    let entries: String = rows.iter().map(|(id, label, shortcut)| format!(
        r#"<button id="{}"><span class="label">{}</span><span class="shortcut">{}</span></button>"#,
        escape(id), escape(label), escape(shortcut))).collect();
    format!(
        r#"<!doctype html><html><head><style>*{{box-sizing:border-box}}html,body{{margin:0;width:100%;height:100%;background:transparent;font:13px sans-serif;color:#202124}}#popup{{position:absolute;left:{x}px;top:4px;width:{width}px;padding:8px 0;background:#fff;border:1px solid #dadce0;border-radius:8px;box-shadow:0 4px 12px rgba(0,0,0,.2)}}button{{display:flex;align-items:center;width:100%;height:32px;padding:0 16px;background:transparent;border:0;text-align:left;color:#202124;font:13px sans-serif;cursor:default}}button.hovered{{background:#e8eaed}}button:focus{{background:#e8eaed}}.label{{flex:1;min-width:0;white-space:nowrap;overflow:hidden}}.shortcut{{margin-left:16px;color:#5f6368;font-size:12px}}</style></head><body><div id="popup">{entries}</div></body></html>"#
    )
}
/// Where a select popup's list box goes in the content viewport (CSS px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectPopupLayout {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub row_height: f64,
}

/// The element id of the popup row for list index `list_index`.
pub fn select_popup_option_id(list_index: i32) -> String {
    format!("option-{list_index}")
}

/// The list index a popup row id names (`select_popup_option_id`).
pub fn select_popup_list_index(id: &str) -> Option<i32> {
    id.strip_prefix("option-")?.parse().ok()
}

/// The popup's list box below its anchor, or above it when more room is
/// there (listPicker.js / pickerCommon.js `_fixWindowSize` and
/// `adjustWindowRect`: the anchor's width at least, as many rows as fit).
pub fn select_popup_layout(
    request: &interaction::embedder::popup::PopupMenuRequest,
    viewport_width: f64,
    viewport_height: f64,
) -> SelectPopupLayout {
    use interaction::embedder::popup::PopupMenuItemType;
    let font_size = if request.font_size.is_finite() && request.font_size > 0.0 {
        request.font_size
    } else {
        13.0
    };
    // listPicker.css with InternalPopupMenu's option padding (4px) and its
    // 24px minimum target size (internal_popup_menu.cc:384-408).
    let row_height = (font_size * 1.25 + 8.0).max(24.0).round();
    let content_height: f64 = request
        .items
        .iter()
        .map(|item| match item.item_type {
            PopupMenuItemType::Separator => 9.0,
            _ => row_height,
        })
        .sum::<f64>()
        + 2.0;
    let longest = request
        .items
        .iter()
        .map(|item| item.label.chars().count())
        .max()
        .unwrap_or(0) as f64;
    let max_width = (viewport_width - 8.0).max(1.0);
    let width = request
        .anchor
        .width
        .max(longest * font_size * 0.6 + 40.0)
        .min(max_width);
    let anchor = request.anchor;
    let below = (viewport_height - (anchor.y + anchor.height)).max(0.0);
    let above = anchor.y.max(0.0);
    let (y, height) = if content_height <= below || below >= above {
        (anchor.y + anchor.height, content_height.min(below.max(row_height)))
    } else {
        let height = content_height.min(above);
        (anchor.y - height, height)
    };
    let x = if request.is_rtl {
        anchor.x + anchor.width - width
    } else {
        anchor.x
    };
    let x = x.min(viewport_width - width).max(0.0);
    SelectPopupLayout {
        x,
        y: y.max(0.0),
        width,
        height,
        row_height,
    }
}

/// The select popup's own document, built from the PopupMenuRequest as
/// InternalPopupMenu::WriteDocument builds the listPicker document from
/// `window.dialogArguments` (internal_popup_menu.cc:322-458): one row per
/// list item, optgroup labels and separators included. Pickable options
/// are buttons whose id names their list index.
pub fn select_popup_document(
    request: &interaction::embedder::popup::PopupMenuRequest,
    layout: &SelectPopupLayout,
) -> String {
    use interaction::embedder::popup::PopupMenuItemType;
    let font_size = if request.font_size.is_finite() && request.font_size > 0.0 {
        request.font_size
    } else {
        13.0
    };
    let mut rows = String::new();
    for item in &request.items {
        let title = if item.title.is_empty() {
            String::new()
        } else {
            format!(r#" title="{}""#, escape(&item.title))
        };
        let aria = if item.aria_label.is_empty() {
            String::new()
        } else {
            format!(r#" aria-label="{}""#, escape(&item.aria_label))
        };
        let group = if item.in_group { " in-group" } else { "" };
        match item.item_type {
            PopupMenuItemType::Option if !item.disabled => rows.push_str(&format!(
                r#"<button id="{}" class="option{group}"{title}{aria}>{}</button>"#,
                select_popup_option_id(item.list_index),
                escape(&item.label)
            )),
            PopupMenuItemType::Option => rows.push_str(&format!(
                r#"<div class="option disabled{group}"{title}{aria}>{}</div>"#,
                escape(&item.label)
            )),
            PopupMenuItemType::OptGroup => rows.push_str(&format!(
                r#"<div class="optgroup{}"{title}{aria}>{}</div>"#,
                if item.disabled { " disabled" } else { "" },
                escape(&item.label)
            )),
            PopupMenuItemType::Separator => rows.push_str(&format!(
                r#"<hr class="separator{group}"{title}{aria}>"#
            )),
        }
    }
    let direction = if request.is_rtl { "rtl" } else { "ltr" };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="only light"><style>*{{box-sizing:border-box}}html,body{{margin:0;width:100%;height:100%;background:transparent;overflow:hidden}}#popup{{position:absolute;left:{x}px;top:{y}px;width:{width}px;height:{height}px;overflow-x:hidden;overflow-y:auto;direction:{direction};background:#fff;color:#000;border:1px solid #767676;font:{font_size}px system-ui,sans-serif}}.option,.optgroup{{display:flex;align-items:center;width:100%;min-height:{row}px;height:{row}px;margin:0;padding:0 8px;border:0;background:transparent;color:inherit;font:inherit;text-align:start;white-space:pre;overflow:hidden;text-overflow:ellipsis;cursor:default}}.optgroup{{font-weight:bold}}.in-group{{padding-inline-start:20px}}.disabled{{color:#6d6d6d}}button.option:hover,button.option:focus{{background:#1967d2;color:#fff;outline:none}}hr.separator{{height:1px;margin:4px 0;border:0;background:#c6c6c6}}</style></head><body><div id="popup" role="listbox">{rows}</div></body></html>"#,
        x = layout.x,
        y = layout.y,
        width = layout.width,
        height = layout.height,
        row = layout.row_height,
    )
}
pub fn reload_icon(loading: bool) -> &'static str {
    if loading {
        include_str!("chrome_icons/close.svg")
    } else {
        include_str!("chrome_icons/reload.svg")
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::Viewport;

    #[test]
    fn initial_document_owns_the_first_tab_subtree() {
        let tabs = crate::tabs::Tabs::<()>::new();
        let html = super::document(&tabs);
        assert!(html.contains(r#"<div id="tabs"><div id="tab-1""#));
        assert!(html.contains(r#"id="tab-1" class="tab active""#));
        assert!(html.contains(r#"class="title"><span id="title-1">New tab"#));
        // BrowserView's root Viz frame owns both opaque backdrops and the
        // device-covered separator. ToolbarView must leave those pixels
        // transparent rather than duplicate them in its child Surface.
        assert!(html.contains("html,body{margin:0;width:100%;height:86px;font:13px sans-serif;color:#1f1f1f;background:transparent"));
        assert!(html.contains("#navigation{display:flex;align-items:center;height:46px;padding:6px;background:transparent}"));
        assert!(!html.contains("__RECHROM_"));
    }

    #[test]
    fn browser_root_backdrops_follow_toolbar_dpr_and_front_to_back_order() {
        for (scale, toolbar_height, tabstrip_height, full_border_height, fractional) in [
            (1.0, 86, 40, 1, None),
            (1.25, 108, 50, 1, Some([246, 246, 247, 255])),
            (1.5, 129, 60, 1, Some([237, 238, 240, 255])),
            (2.0, 172, 80, 2, None),
        ] {
            let root = super::browser_root_frame(Viewport {
                width: 320,
                height: 400,
                scale,
            });
            assert_eq!(root.background_color, super::NAVIGATION_BACKGROUND);
            assert_eq!(
                root.solid_color_quads.len(),
                3 + usize::from(fractional.is_some())
            );
            let border = root.solid_color_quads[0];
            assert_eq!(border.color, super::NAVIGATION_BORDER);
            assert_eq!(border.destination.y, toolbar_height - full_border_height);
            assert_eq!(border.destination.height, full_border_height as u32);
            let backdrop_index = if let Some(color) = fractional {
                let fractional_border = root.solid_color_quads[1];
                assert_eq!(fractional_border.color, color);
                assert_eq!(fractional_border.destination.y, border.destination.y - 1);
                assert_eq!(fractional_border.destination.height, 1);
                2
            } else {
                1
            };
            let navigation = root.solid_color_quads[backdrop_index];
            let tabstrip = root.solid_color_quads[backdrop_index + 1];
            assert_eq!(navigation.color, super::NAVIGATION_BACKGROUND);
            assert_eq!(navigation.destination.y, tabstrip_height);
            assert_eq!(
                navigation.destination.height,
                (toolbar_height - tabstrip_height) as u32
            );
            assert_eq!(tabstrip.color, super::TABSTRIP_BACKGROUND);
            assert_eq!(tabstrip.destination.height, tabstrip_height as u32);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
impl DragRegion {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// ValidationMessageOverlayDelegate's separate, transparent document. Retain
/// Chromium's resource styling; animation integration can use this Page's own
/// timeline without reaching backward into the author Paint lifecycle.
pub fn validation_bubble_document(message: &[u16]) -> String {
    let css = include_str!("chrome_validation_bubble.css");
    let icon = include_str!("chrome_input_alert.svg");
    let message = escape(&String::from_utf16_lossy(message));
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="light dark"><style>{css}
html,body{{width:100%;height:100%;background:transparent;pointer-events:none}}
</style></head><body><div id="container" class="" style="left:0;top:0"><div id="outer-arrow-top"></div><div id="inner-arrow-top"></div><div id="spacer-top"></div><main id="bubble-body" role="alert">{icon}<div dir="auto" id="main-message">{message}</div><div id="sub-message"></div></main><div id="outer-arrow-bottom"></div><div id="inner-arrow-bottom"></div><div id="spacer-bottom"></div></div></body></html>"#
    )
}

/// ValidationMessageOverlayDelegate::AdjustBubblePosition, cc:261-371. Inputs
/// are the anchor and the independent overlay Page's measured CSS geometry.
pub fn validation_bubble_position(
    anchor: browser::page::ValidationMessageRect,
    bubble: (f64, f64),
    viewport: crate::engine::Viewport,
) -> Vec<crate::page_runtime::Patch> {
    use crate::page_runtime::Patch;
    let height = f64::from(viewport.height) / viewport.scale;
    let (width, bubble_height) = bubble;
    let below = height - anchor.y - anchor.height >= bubble_height;
    let y = if below {
        anchor.y + anchor.height
    } else {
        anchor.y - bubble_height
    };
    let x = (anchor.x + anchor.width * 0.5 - width * 0.5)
        .max(0.0)
        .min((viewport.logical_width() - width).max(0.0));
    let anchor_left = (anchor.x + 8.0).min(anchor.x + anchor.width * 0.5);
    let arrow_anchor = if x + 18.0 < anchor_left {
        (anchor_left - x).min(width - 18.0)
    } else {
        18.0
    };
    let arrow_x = arrow_anchor - 8.0;
    let origin = if below { "top" } else { "bottom" };
    let class = if below {
        "shown-fully"
    } else {
        "shown-fully bottom-arrow"
    };
    let mut patches = vec![
        Patch::Attribute {
            id: "container".into(),
            name: "style".into(),
            value: Some(format!(
                "left:{x}px;top:{y}px;transform-origin:{:.2}% {origin}",
                arrow_anchor * 100.0 / width
            )),
        },
        Patch::Attribute {
            id: "container".into(),
            name: "class".into(),
            value: Some(class.into()),
        },
    ];
    for id in if below {
        ["outer-arrow-top", "inner-arrow-top"]
    } else {
        ["outer-arrow-bottom", "inner-arrow-bottom"]
    } {
        patches.push(Patch::Attribute {
            id: id.into(),
            name: "style".into(),
            value: Some(format!("left:{arrow_x}px")),
        });
    }
    patches
}
