//! Shared control behavior and content-owned popups.
pub(crate) mod browser_host;
mod idl {
    include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
}
pub(crate) mod controls;
pub(crate) mod omnibox;
pub(crate) mod web_contents;

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
/// Top-bar menus have a separate popup Page positioned in content coordinates.
pub fn popup_document(
    rows: &[(String, String, String)],
    width: f64,
    x: f64,
    row_height: u16,
) -> String {
    let font = if row_height >= 44 {
        "15px system-ui,sans-serif"
    } else {
        "13px sans-serif"
    };
    let entries: String = rows.iter().map(|(id, label, shortcut)| format!(
        r#"<button id="{}"><span class="label">{}</span><span class="shortcut">{}</span></button>"#,
        escape(id), escape(label), escape(shortcut))).collect();
    format!(
        r#"<!doctype html><html><head><style>*{{box-sizing:border-box}}html,body{{margin:0;width:100%;height:100%;background:transparent;font:13px sans-serif;color:#202124}}#popup{{position:absolute;left:{x}px;top:4px;width:{width}px;max-height:calc(100% - 8px);overflow-y:auto;padding:8px 0;background:#fff;border:1px solid #dadce0;border-radius:8px;box-shadow:0 4px 12px rgba(0,0,0,.2)}}button{{display:flex;align-items:center;width:100%;height:{row_height}px;padding:0 16px;background:transparent;border:0;text-align:left;color:#202124;font:{font};cursor:default}}button.hovered{{background:#e8eaed}}button:focus{{background:#e8eaed}}.label{{flex:1;min-width:0;white-space:nowrap;overflow:hidden}}.shortcut{{margin-left:16px;color:#5f6368;font-size:12px}}</style></head><body><div id="popup">{entries}</div></body></html>"#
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
pub use platform::host::window::DragRegion;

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
    viewport: crate::controller::engine::Viewport,
) -> Vec<crate::controller::page_runtime::Patch> {
    use crate::controller::page_runtime::Patch;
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
