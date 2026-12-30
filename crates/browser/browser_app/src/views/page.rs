//! Page presentation of the native component tree. Only this adapter needs
//! to know how a view is encoded for the browser Page.
use super::{
    navigation::{ButtonContent, ButtonView},
    tab_strip::{TabIcon, TabStrip, TabView},
    BrowserView,
};
use crate::{
    chrome::escape,
    layout::{AddressLayout, NavigationButton, TabStripLayout},
};
use crate::{page_runtime::Patch, tabs::Tab};
use std::fmt::Write;

impl BrowserView {
    pub fn address<P>(tab: &Tab<P>) -> Patch {
        Patch::Omnibox(tab.omnibox.presentation(
            (tab.id, tab.contents.document_generation()),
            &tab.contents.status.location,
        ))
    }

    pub fn address_focus<P>(&self, tab: &Tab<P>) -> Patch {
        // LocationBarViewController::switchToEditing (location_bar_view_controller.mm:
        // 269-272) keeps both views mounted. The label never owns the IME.
        let (id, focused_class) = if self.expandable() {
            ("navigation", "editing")
        } else {
            ("omnibox", "focused")
        };
        Patch::Attribute {
            id: id.into(),
            name: "class".into(),
            value: Some(if tab.omnibox.focused { focused_class } else { "" }.into()),
        }
    }

    pub fn top_inset(color: Option<u32>) -> Patch {
        Patch::Attribute {
            id: "top-inset".into(),
            name: "style".into(),
            value: color.map(|argb| format!("background:#{:06x}", argb & 0xffffff)),
        }
    }

    pub fn load_progress(percent: Option<u8>) -> Patch {
        Patch::Attribute {
            id: "load-progress".into(),
            name: "style".into(),
            value: Some(match percent {
                Some(p) => format!("display:block;width:{p}%"),
                None => "display:none".into(),
            }),
        }
    }

    pub fn document(&self) -> String {
        let mut html = String::from(r#"<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="script-src 'none'; object-src 'none'; frame-src 'none'; base-uri 'none'"><style>"#);
        html.push_str(include_str!("controls.css"));
        if let Some(strip) = self.layout.tab_strip {
            strip_style(&mut html, strip, self.layout.strip_height());
        }
        let nav = self.layout.navigation;
        let size = nav.button_size;
        if let AddressLayout::Expandable { field_height } = nav.address {
            write!(html, r#"
#navigation{{display:flex;align-items:center;height:{height}px;padding:{padding}px;background:transparent;font-size:{font}px}}
#navigation button,#omnibox{{height:{size}px}}
#navigation button{{width:{size}px}}
#field{{height:{field_height}px;top:{inset}px;border-radius:{radius}px}}
#address{{height:{field_height}px;font-size:{font}px}}
"#, height=nav.height(), padding=nav.padding, font=nav.font_size,
                inset=(size-field_height)/2, radius=field_height/2).unwrap();
            html.push_str(include_str!("expandable.css"));
        } else {
            let fill = if self.tab_strip.is_some() {
                "#f1f3f4"
            } else {
                "white"
            };
            let left = if nav.site_info { 0 } else { 12 };
            write!(html, r#"
#navigation{{display:flex;align-items:center;height:{height}px;padding:{padding}px;background:transparent}}
.navbutton{{height:{size}px;width:{size}px;border-radius:{radius}px}}
#omnibox{{display:flex;align-items:center;flex:1;min-width:48px;height:{size}px;border:2px solid transparent;border-radius:{radius}px;background:{fill};margin-right:{gap}px}}
input{{flex:1;min-width:8px;width:100%;height:{input}px;padding:0 10px 0 {left}px;border:0;background:transparent;color:#202124;font:{font}px sans-serif;outline:none}}
@media(max-width:220px){{#navigation #forward[disabled]{{display:none}}#omnibox{{min-width:0;overflow:hidden}}}}
"#,
            height=nav.height(),padding=nav.padding,radius=size/2,
            gap=if nav.after_address.is_empty() { 0 } else { nav.address_gap },
            input=size.saturating_sub(4),font=nav.font_size,
        ).unwrap();
        }
        write!(
            html,
            ".embedded-view{{display:block;position:absolute;left:0;right:0;top:{}px;bottom:0;overflow:hidden;pointer-events:none}}.embedded-view[native-input]{{pointer-events:auto}}",
            self.layout.top_height(),
        ).unwrap();
        // The parent layout owns the child widgets' geometry. The main
        // content fills all remaining space when no page is displayed.
        html.push_str("#workspace{display:flex}#workspace>.embedded-view{position:relative;top:auto;bottom:auto;left:auto;right:auto;min-width:0}#content{flex:1 1 0}#sidebar{display:none}#sidebar[page]{display:block;flex:0 0 50%;max-width:50%;pointer-events:auto}@media(min-width:800px){#sidebar[page]{max-width:66.6667%}}");
        html.push_str("#split-guide{display:none;position:absolute;top:0;bottom:0;width:3px;margin-right:-1px;pointer-events:none;background:#1a73e8;z-index:1}");
        if nav.at_bottom {
            html.push_str(include_str!("bottom.css"));
            write!(
                html,
                "#panel{{bottom:{}px}}#tools{{width:{}px}}#navigation.editing #tools,#navigation #cancel{{width:{size}px}}",
                nav.height(),
                usize::from(size) * self.navigation.after.len(),
            ).unwrap();
        }
        html.push_str(r#"</style></head><body id="chrome">"#);
        if let Some(strip) = &self.tab_strip {
            write!(html, r#"<div id="dragstrip" data-window-drag></div><div id="tabrow"><div id="tabs">{tabs}</div><button id="newtab" aria-label="New tab" title="New tab (⌘T)">{add}</button><div id="dragspace" data-window-drag></div></div>"#,
                tabs = strip.html(), add = include_str!("icons/add.svg")
            ).unwrap();
        }
        if nav.at_bottom {
            html.push_str(r#"<div id="top-inset" aria-hidden="true"></div>"#);
        }
        html.push_str(r#"<div id="navigation" data-input-overlay>"#);
        append_group(
            &mut html,
            &self.navigation.before,
            nav.button_gap,
            nav.address_gap,
            nav.expandable(),
        );
        html.push_str(r#"<div id="omnibox">"#);
        if nav.expandable() {
            html.push_str(r#"<div id="field"></div>"#);
        }
        if nav.site_info {
            write!(html, r#"<button id="site" aria-label="Page information" title="Page information">{}</button>"#, include_str!("icons/site.svg")).unwrap();
        }
        if let Some(label) = &self.navigation.location {
            // The outer box elides from the left. Isolate the URL itself so
            // a leading numeric label keeps its left-to-right order.
            write!(html, r#"<span id="location"><bdi id="site-label" dir="ltr">{}</bdi></span>"#, escape(label)).unwrap();
        }
        let placeholder = if nav.expandable() {
            r#" placeholder="Search or type URL""#
        } else {
            ""
        };
        // omnibox_text_field_ios.mm:108-116. Let the Page request a web
        // search keyboard with a Go key through the normal text input state.
        write!(
            html,
            r#"<input id="address" type="text" inputmode="search" enterkeyhint="go" aria-label="Address" value=""{placeholder}>"#
        )
        .unwrap();
        if let Some(reload) = &self.navigation.reload {
            append_group(&mut html, std::slice::from_ref(reload), 0, 0, true);
            write!(
                html,
                r#"<button id="clear" aria-label="Clear address">{}</button>"#,
                include_str!("icons/clear.svg")
            )
            .unwrap();
        }
        if nav.at_bottom {
            html.push_str(r#"<div id="load-track"><div id="load-progress"></div></div>"#);
        }
        html.push_str("</div>");
        if nav.at_bottom {
            html.push_str(r#"<div id="tools">"#);
        }
        append_group(
            &mut html,
            &self.navigation.after,
            nav.button_gap,
            0,
            nav.expandable(),
        );
        if nav.at_bottom {
            html.push_str("</div>");
        }
        if nav.expandable() {
            let cancel = if nav.at_bottom { include_str!("icons/close.svg") } else { "Cancel" };
            write!(html, r#"<button id="cancel" aria-label="Cancel">{cancel}</button>"#).unwrap();
        }
        html.push_str("</div>");
        html.push_str(r#"<div id="workspace" class="embedded-view"><web-contents id="content" class="embedded-view" native-input></web-contents>"#);
        #[cfg(feature = "cdp")]
        html.push_str(r#"<div id="inspector-highlight" style="display:none"></div>"#);
        for id in super::MOUNT_POINTS {
            write!(html, r#"<web-contents id="{id}" class="embedded-view"></web-contents>"#).unwrap();
        }
        html.push_str(r#"<div id="split-guide"></div></div>"#);
        for id in &super::EMBEDDED_VIEWS[1..] {
            write!(html, r#"<web-contents id="{id}" class="embedded-view"></web-contents>"#).unwrap();
        }
        if nav.at_bottom {
            html.push_str(r#"<div id="panel"></div>"#);
        }
        html.push_str(r#"<script type="application/x-rechrom-rust" id="controls"></script>"#);
        html.push_str("</body></html>");
        html
    }
}

fn append_group(html: &mut String, buttons: &[ButtonView], gap: u16, end: u16, expandable: bool) {
    for (index, button) in buttons.iter().enumerate() {
        let margin = if index + 1 == buttons.len() { end } else { gap };
        let icon = match (expandable, button.content) {
            (true, ButtonContent::Back) => include_str!("icons/previous.svg").to_owned(),
            (true, ButtonContent::Menu) => include_str!("icons/more.svg").to_owned(),
            (true, ButtonContent::TabCount(n)) => format!(r#"<span id="counter">{n}</span>"#),
            _ => button.icon(),
        };
        write!(html, r#"<button id="{id}" class="navbutton" style="margin-right:{margin}px" aria-label="{label}" title="{label}"{disabled}>{icon}</button>"#,
            id=button.id(),label=button.label(),
            disabled=if button.enabled {""} else {" disabled"},
        ).unwrap();
    }
}

impl ButtonView {
    pub(super) fn id(&self) -> &'static str {
        use NavigationButton::*;
        match self.button {
            Back => "back",
            Forward => "forward",
            Reload => "reload",
            TabCount => "tabsearch",
            NewTab => "newtab",
            Menu => "menu",
        }
    }

    pub(super) fn label(&self) -> &'static str {
        use ButtonContent::*;
        match self.content {
            Back => "Back",
            Forward => "Forward",
            Reload => "Reload",
            Stop => "Stop",
            TabCount(_) => "Tabs",
            NewTab => "New tab",
            Menu => "Browser menu",
        }
    }

    pub(super) fn icon(&self) -> String {
        use ButtonContent::*;
        match self.content {
            Back => include_str!("icons/back.svg"),
            Forward => include_str!("icons/forward.svg"),
            Reload | Stop => concat!(
                r#"<span class="reload-icon">"#,
                include_str!("icons/reload.svg"),
                r#"</span><span class="stop-icon">"#,
                include_str!("icons/close.svg"),
                "</span>"
            ),
            NewTab => include_str!("icons/add.svg"),
            Menu => include_str!("icons/menu.svg"),
            TabCount(n) => return n.to_string(),
        }
        .into()
    }
}

fn strip_style(html: &mut String, strip: TabStripLayout, row: u32) {
    // HorizontalTabStripRegionView::IsPositionInWindowCaption
    // (horizontal_tab_strip_region_view.cc:833-850). Only the empty strip
    // above the tabs and the grab handle after the last button are draggable.
    // Tab::CalculatePreferredSize / GetTabSizeInfo (tab.cc:869-873,953-958).
    // Give each tab its own standard width in DIP. The flex layout can then
    // shrink them together as space runs out, at any device scale.
    // TabIcon::UpdateThrobber (chrome/browser/ui/views/tabs/tab/tab_icon.cc:
    // 640-708) rotates a static arc about its layer's midpoint. Keep the
    // pivot on the icon box so the compositor receives a pure rotation
    // curve, independent of toolbar and content repaints.
    // TabTitle uses the default 12 DIP system label (tab_title.cc:10-23,
    // label.cc:73-84, chrome_typography_provider.cc:61-77). RenderText
    // centers the cap box with integer division (render_text.cc:2076-2095).
    // The extra DIP of the 35 DIP tab overlaps the toolbar (layout_constants.cc:
    // 102-108,119-120). Center in the 34 DIP content band shared with the
    // icon and close button so flex does not round that half DIP down-screen.
    write!(
        html,
        include_str!("tab_strip.css.in"),
        leading = strip.leading_inset,
        top = strip.top_inset,
        height = strip.tab_height,
        width = strip.preferred_tab_width,
        row = row,
    )
    .unwrap();
}

impl TabStrip {
    pub(super) fn html(&self) -> String {
        let mut html = String::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            html.push_str(&tab.html(index));
        }
        html
    }
}

impl TabView {
    fn html(&self, index: usize) -> String {
        // ThrobberView::OnPaint (tab_icon.cc:74-89) uses an open arc
        // inset by half the stroke width. CSS animates it only while loading.
        format!(r##"<div id="tab-{id}" class="{class}" title="{location}"><span class="hoverbackdrop"></span><svg class="shoulder left" width="12" height="12" viewBox="0 0 12 12"><path fill="#fff" d="M0 12 A12 12 0 0 0 12 0 L12 12 Z"/></svg><svg class="shoulder right" width="12" height="12" viewBox="0 0 12 12"><path fill="#fff" d="M0 0 A12 12 0 0 0 12 12 L0 12 Z"/></svg><span id="favicon-{id}" class="{icon_class}"{style}>{page}{loading}</span><span class="title"><span id="title-{id}">{title}</span></span><button id="close-{id}" class="close" aria-label="Close tab">{close}</button><span class="separator"></span></div>"##,
            id=self.id,class=self.class(),location=escape(&self.location),
            icon_class=self.icon.class(),
            style=self.icon.style(index).map_or(String::new(), |s| format!(r#" style="{s}""#)),
            page=include_str!("icons/page.svg"),
            loading=r##"<svg class="throbber" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1A7 7 0 1 1 1 8" fill="none" stroke="#1a73e8" stroke-width="2" stroke-linecap="round"/></svg>"##,
            title=escape(&self.title),close=include_str!("icons/close.svg")
        )
    }

    pub(super) fn class(&self) -> &'static str {
        if self.active {
            "tab active"
        } else if self.before_active {
            "tab beforeactive"
        } else {
            "tab"
        }
    }
}

// Only browser-owned slot URLs enter the toolbar markup.
impl TabIcon {
    pub fn source(slot: usize) -> String {
        format!("rechrom://tab-icons/{slot}")
    }
    pub(super) fn class(&self) -> &'static str {
        match self {
            Self::Default => "favicon",
            Self::Loading => "favicon loading",
            Self::Site(_) => "favicon site-icon",
        }
    }

    pub(super) fn style(&self, slot: usize) -> Option<String> {
        matches!(self, Self::Site(_)).then(|| format!("background-image:url({})", Self::source(slot)))
    }
}

/// Encode one component update as one revision on the controls Page.
#[derive(Default)]
pub(super) struct Changes(Vec<Patch>);

impl Changes {
    pub fn into_patches(self) -> Vec<Patch> {
        self.0
    }

    pub fn location_label(&mut self, label: &str) {
        self.0.push(Patch::Text {
            id: "site-label".into(),
            value: label.into(),
        });
    }

    pub fn button(&mut self, view: &ButtonView, next: &ButtonView, expandable: bool) {
        if next.enabled != view.enabled {
            self.0.push(Patch::Attribute {
                id: view.id().into(),
                name: "disabled".into(),
                value: (!next.enabled).then(String::new),
            });
        }
        if next.content != view.content {
            let id = view.id();
            if let ButtonContent::TabCount(count) = next.content {
                self.0.push(Patch::Text {
                    id: if expandable { "counter" } else { id }.into(),
                    value: count.to_string(),
                });
            } else {
                // CSS switches the two mounted icons with the accessible label.
                for name in ["title", "aria-label"] {
                    self.0.push(Patch::Attribute {
                        id: id.into(),
                        name: name.into(),
                        value: Some(next.label().into()),
                    });
                }
            }
        }
    }

    fn attribute(&mut self, id: String, name: &str, value: Option<String>) {
        self.0.push(Patch::Attribute {
            id,
            name: name.into(),
            value,
        });
    }

    pub fn retire(&mut self, tab: &TabView) {
        let id = tab.id;
        self.attribute(format!("tab-{id}"), "class", Some("retired-tab".into()));
        self.attribute(format!("tab-{id}"), "title", None);
        self.attribute(format!("favicon-{id}"), "class", Some("favicon".into()));
        self.attribute(format!("favicon-{id}"), "style", None);
        self.0.push(Patch::Text {
            id: format!("title-{id}"),
            value: String::new(),
        });
        // The shell is reused, but its old layout and paint objects can go.
        self.0.push(Patch::SubtreeRetired);
    }

    pub fn append_tab(&mut self, slot: usize, tab: &TabView, spare: Option<u64>) {
        let Some(old) = spare else {
            self.publish_icon(slot, &tab.icon);
            self.0.push(Patch::AppendHtml {
                id: "tabs".into(),
                value: tab.html(slot),
            });
            return;
        };
        self.0.push(Patch::AppendChild {
            id: "tabs".into(),
            child: format!("tab-{old}"),
        });
        for role in ["tab", "title", "favicon", "close"] {
            self.attribute(format!("{role}-{old}"), "id", Some(format!("{role}-{}", tab.id)));
        }
        self.attribute(format!("close-{}", tab.id), "class", Some("close".into()));
        self.location(tab);
        self.title(tab);
        self.icon(slot, tab);
        self.selection(tab);
    }

    pub fn selection(&mut self, tab: &TabView) {
        self.0.push(Patch::Attribute {
            id: format!("tab-{}", tab.id),
            name: "class".into(),
            value: Some(tab.class().into()),
        });
    }

    pub fn location(&mut self, tab: &TabView) {
        self.0.push(Patch::Attribute {
            id: format!("tab-{}", tab.id),
            name: "title".into(),
            value: Some(tab.location.clone()),
        });
    }

    pub fn title(&mut self, tab: &TabView) {
        self.0.push(Patch::Text {
            id: format!("title-{}", tab.id),
            value: tab.title.clone(),
        });
    }

    pub fn publish_icon(&mut self, slot: usize, icon: &TabIcon) {
        if let TabIcon::Site(bitmap) = icon {
            self.0.push(Patch::Image {
                id: "tabs".into(),
                source: TabIcon::source(slot),
                bitmap: bitmap.clone(),
            });
        }
    }

    pub fn icon(&mut self, slot: usize, tab: &TabView) {
        self.publish_icon(slot, &tab.icon);
        let id = format!("favicon-{}", tab.id);
        self.attribute(id.clone(), "style", tab.icon.style(slot));
        self.attribute(id, "class", Some(tab.icon.class().into()));
    }
}
