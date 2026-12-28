//! The switcher embeds only independent thumbnail surfaces. A card never
//! keeps the original WebContents frame or its delegated children alive.
use super::{navigation::site_label, BrowserView, MenuKind};
use crate::{
    chrome::escape,
    engine::Viewport,
    page_presentation::{Document, Thumbnail},
    page_runtime::Handle,
    tabs::Tabs,
};
use std::{collections::BTreeMap, fmt::Write};
use viz::adapter::SurfaceId;

#[derive(Default, PartialEq)]
pub(crate) struct Panel {
    pub html: String,
    pub previews: Vec<(String, SurfaceId)>,
}

impl BrowserView {
    pub fn panel(
        &self,
        kind: MenuKind,
        tabs: &Tabs<Handle>,
        viewport: Viewport,
        thumbnails: &BTreeMap<Document, Thumbnail>,
    ) -> Panel {
        let mut panel = Panel::default();
        let html = &mut panel.html;
        html.push_str(r#"<button id="shade" data-input-overlay aria-label="Dismiss"></button>"#);
        if kind != MenuKind::Tabs {
            let menu = self.menu(kind, tabs, viewport.logical_width());
            let class = if kind == MenuKind::Site {
                "site-info"
            } else {
                ""
            };
            write!(html, r#"<div id="actions" class="bubble {class}">"#).unwrap();
            for (action, label, _) in menu.rows {
                let icon = match action.as_str() {
                    "newtab" => include_str!("icons/add.svg"),
                    "close" => include_str!("icons/close.svg"),
                    "reload" => include_str!("icons/reload.svg"),
                    "forward" => include_str!("icons/forward.svg"),
                    "home" => include_str!("icons/home.svg"),
                    _ => "",
                };
                write!(
                    html,
                    r#"<button class="action" id="panel-{action}">{icon}{}</button>"#,
                    escape(&label)
                )
                .unwrap();
            }
            html.push_str("</div>");
            return panel;
        }
        let mut ordered = tabs.ordered();
        // Start with the selected tab, retaining strip order around it.
        let selected = ordered
            .iter()
            .position(|tab| tab.id == tabs.active.id)
            .unwrap();
        ordered.rotate_left(selected);
        let size = if ordered.len() == 1 { " single" } else { "" };
        write!(html, r#"<div id="switcher" class="bubble{size}"><div class="bubble-title">Tabs<button id="panel-newtab">{}New tab</button></div><div id="cards">"#, include_str!("icons/add.svg")).unwrap();
        for tab in ordered {
            let id = tab.id;
            let status = &tab.contents.status;
            let label = escape(&if status.title.is_empty() {
                site_label(&status.location)
            } else {
                status.title.clone()
            });
            let current = if id == tabs.active.id { " current" } else { "" };
            write!(html, r#"<div class="card{current}"><button class="choose" id="activate-{id}" aria-label="{label}"><span class="preview">"#).unwrap();
            if let Some(&Thumbnail {
                surface,
                width,
                height,
            }) = tab
                .contents
                .primary_page()
                .and_then(|page| thumbnails.get(&page.document))
            {
                // Embedded surfaces use physical pixels. Express their native
                // extent in the panel's CSS coordinates before fitting the card.
                let width = f64::from(width) / viewport.scale;
                let height = f64::from(height) / viewport.scale;
                let scale = 150.0 / width;
                let node = format!("preview-{id}");
                write!(html, r#"<web-contents id="{node}" class="preview-source" style="width:{width}px;height:{height}px;transform:scale({scale})"></web-contents>"#).unwrap();
                panel.previews.push((node, surface));
            }
            write!(html, r#"</span><span class="caption">{label}</span></button><button class="close-card" id="close-{id}" aria-label="Close {label}">{}</button></div>"#, include_str!("icons/close.svg")).unwrap();
        }
        html.push_str("</div></div>");
        panel
    }
}
