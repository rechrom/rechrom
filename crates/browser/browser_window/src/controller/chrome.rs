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
    viewport: crate::controller::viewport::Viewport,
) -> Vec<crate::controller::page::Patch> {
    use crate::controller::page::Patch;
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

pub fn data_url(html: &str) -> String {
    let mut url = String::from("data:text/html;charset=utf-8,");
    for byte in html.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            url.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(&mut url, "%{byte:02X}").unwrap();
        }
    }
    url
}

pub(crate) fn home_url(autofocus: bool) -> String {
    let home = HOME.replace("{search_url}", omnibox::SEARCH_URL);
    if autofocus {
        data_url(&home)
    } else {
        data_url(&home.replace(" autofocus>", ">"))
    }
}

const HOME: &str = r#"<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><title>New Tab</title><style>
*{box-sizing:border-box}html,body{margin:0;width:100%;height:100%}
body{display:flex;align-items:center;justify-content:center;padding:0 20px;background:#fdfefe;color:#062142;font:14px Arial,sans-serif}
main{width:100%;max-width:560px;min-width:0;margin:auto}
.brand{display:flex;align-items:center;justify-content:center;gap:12px;margin-bottom:42px}
.brand svg{width:48px;height:42px}
h1{margin:0;font-size:30px;line-height:1;font-weight:700;letter-spacing:-1.1px}
form{position:relative;width:100%}
.search-icon{position:absolute;left:17px;top:15px;width:17px;height:17px;color:#687d99;pointer-events:none}
input{display:block;width:100%;height:48px;padding:0 18px 0 48px;border:1px solid #cbd7e1;border-radius:8px;background:#fff;color:#062142;font:15px Arial,sans-serif;outline:none}
input:focus{border-color:#91a7c5;caret-color:#3c5980}
.favorites{margin-top:66px}
.favorites h2{display:none}
.sites{display:flex;justify-content:center;gap:18px}
.site{display:flex;flex-direction:column;align-items:center;gap:10px;width:88px;padding:10px 4px;border-radius:8px;color:#062142;text-decoration:none}
.site:hover{background:#edf1f7}
.icon{display:flex;align-items:center;justify-content:center;width:38px;height:38px;border:1px solid #d7e2e8;border-radius:8px;background:#fff;color:#15919d}
.icon svg{width:24px;height:22px}
.github svg{width:21px;height:21px;fill:#181717}
.google svg{width:22px;height:22px}
.label{font-size:13px}
@media(max-width:600px){
body{height:auto;min-height:100%;padding:22px 20px;font-family:system-ui,sans-serif}
.brand{margin-bottom:30px}
input{border-radius:24px;border-color:#e2e8ef;box-shadow:0 2px 6px rgba(18,39,70,.07);font:16px system-ui,sans-serif}
input::selection{background:#d6e3f5;color:#172943}
.favorites{margin-top:40px}
.sites{gap:8px}
.label{line-height:16px}
.site{min-width:0}
}
</style></head><body><main><header class="brand"><svg viewBox="0 0 220 190" aria-hidden="true"><g transform="translate(-111.5 -66.5) scale(.35)"><path fill='#15919d' d="M519 324V282C519 244 551 211 590 216L849 259C883 265 910 290 910 326V545C910 584 880 609 844 602L790 594V538L830 545C849 549 861 538 861 521V354C861 337 850 327 834 325L597 283C580 280 568 290 568 306V331Z"/><path fill='#062142' d="M355 388C355 347 386 320 427 327L728 376C757 381 775 403 775 432V476C760 454 745 446 717 441L441 392C422 388 409 399 409 419V575C409 591 418 602 434 605L701 648C714 651 722 645 722 631V461C750 467 775 486 775 512V651C775 692 747 716 710 709L410 660C377 654 355 630 355 595Z"/></g></svg><h1>Rechrom</h1></header><form action="{search_url}" method="get"><svg class="search-icon" viewBox="0 0 20 20" aria-hidden="true"><circle cx="8.5" cy="8.5" r="5.5" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12.5 12.5L17 17" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg><input name="q" inputmode="search" enterkeyhint="search" placeholder="Search the web" autofocus></form><section class="favorites"><h2>Favorites</h2><nav class="sites"><a class="site" href="https://rechrom.dev"><span class="icon"><svg viewBox="0 0 220 190" aria-hidden="true"><g transform="translate(-111.5 -66.5) scale(.35)"><path fill='#15919d' d="M519 324V282C519 244 551 211 590 216L849 259C883 265 910 290 910 326V545C910 584 880 609 844 602L790 594V538L830 545C849 549 861 538 861 521V354C861 337 850 327 834 325L597 283C580 280 568 290 568 306V331Z"/><path fill='#062142' d="M355 388C355 347 386 320 427 327L728 376C757 381 775 403 775 432V476C760 454 745 446 717 441L441 392C422 388 409 399 409 419V575C409 591 418 602 434 605L701 648C714 651 722 645 722 631V461C750 467 775 486 775 512V651C775 692 747 716 710 709L410 660C377 654 355 630 355 595Z"/></g></svg></span><span class="label">Rechrom</span></a><a class="site" href="https://www.google.com"><span class="icon google"><svg viewBox="0 0 48 48" aria-hidden="true"><path fill='#ffc107' d="M43.6 20H24v8h11.3C33.7 32.7 29.2 36 24 36c-6.6 0-12-5.4-12-12s5.4-12 12-12c3.1 0 5.8 1.2 8 3.1l5.7-5.7C34.1 6.1 29.3 4 24 4 13 4 4 13 4 24s9 20 20 20 20-9 20-20c0-1.3-.1-2.7-.4-4Z"/><path fill='#ff3d00' d="M6.3 14.7l6.6 4.8C14.7 15.1 19 12 24 12c3.1 0 5.8 1.2 8 3.1l5.7-5.7C34.1 6.1 29.3 4 24 4c-7.7 0-14.3 4.3-17.7 10.7Z"/><path fill='#4caf50' d="M24 44c5.2 0 9.9-2 13.4-5.2l-6.2-5.2C29.1 35.1 26.7 36 24 36c-5.2 0-9.6-3.3-11.3-7.9l-6.5 5C9.6 39.5 16.3 44 24 44Z"/><path fill='#1976d2' d="M43.6 20H24v8h11.3c-.8 2.3-2.3 4.2-4.2 5.6l6.2 5.2C41 35.5 44 30.2 44 24c0-1.3-.1-2.7-.4-4Z"/></svg></span><span class="label">Google</span></a><a class="site" href="https://github.com/rechrom/rechrom"><span class="icon github"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 .7C5.6.7.4 5.9.4 12.3c0 5.1 3.3 9.4 7.8 10.9.6.1.8-.3.8-.6v-2.2c-3.2.7-3.9-1.4-3.9-1.4-.5-1.4-1.3-1.7-1.3-1.7-1.1-.7.1-.7.1-.7 1.2.1 1.8 1.2 1.8 1.2 1.1 1.8 2.8 1.3 3.5 1 .1-.8.4-1.3.7-1.6-2.5-.3-5.2-1.3-5.2-5.7 0-1.3.4-2.3 1.2-3.1-.1-.3-.5-1.5.1-3.1 0 0 1-.3 3.2 1.2.9-.3 1.9-.4 2.9-.4s2 .1 2.9.4c2.2-1.5 3.2-1.2 3.2-1.2.6 1.6.2 2.8.1 3.1.8.9 1.2 1.9 1.2 3.1 0 4.4-2.7 5.4-5.2 5.7.4.3.8 1 .8 2v3c0 .4.2.7.8.6 4.5-1.5 7.8-5.8 7.8-10.9C23.6 5.9 18.4.7 12 .7Z"/></svg></span><span class="label">GitHub</span></a></nav></section></main></body></html>"#;
