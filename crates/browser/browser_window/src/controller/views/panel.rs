//! The switcher embeds only independent thumbnail surfaces. A card never
//! keeps the original WebContents frame or its delegated children alive.
use base_containers::FlatMap;
use super::{navigation::site_label, BrowserView, MenuKind};
use crate::controller::{
    chrome::escape,
    engine::Viewport,
    page_presentation::{Document, Thumbnail},
    page_runtime::{Handle, Patch},
    tabs::Tabs,
};
use std::{fmt::Write, sync::Arc};

// The selected tab is the first card. Thumbnail delivery must not replace
// the scroller, reset its position, or restart the panel animation.
#[derive(Default, PartialEq)]
enum Contents {
    #[default]
    Closed,
    Actions(String),
    Cards(Vec<(u64, String)>),
}

#[derive(Default, PartialEq)]
pub(crate) struct Panel {
    contents: Contents,
    previews: FlatMap<u64, Thumbnail>,
    device_scale: f64,
}

const SHADE: &str = r#"<button id="shade" data-input-overlay aria-label="Dismiss"></button>"#;

/// State of the one #panel element in the controls document. A hidden
/// panel retains its markup, never the embedded surface bindings.
#[derive(Default)]
pub(crate) struct PanelView {
    mounted: Arc<Panel>,
    hidden: bool,
}

impl PanelView {
    pub fn update(&mut self, next: Arc<Panel>) -> Vec<Patch> {
        let mut patches = Vec::new();
        let hide = next.contents == Contents::Closed;
        let rebuild = !hide && self.mounted.contents != next.contents;
        // Detach old surfaces while their elements are still connected.
        for id in self.mounted.previews.keys().filter(|_| !self.hidden) {
            if rebuild || !next.previews.contains_key(id) {
                patches.push(Patch::Embed {
                    id: format!("preview-{id}"),
                    surface: None,
                });
            }
        }
        if hide != self.hidden {
            patches.push(Patch::Attribute {
                id: "panel".into(),
                name: "hidden".into(),
                value: hide.then(String::new),
            });
        }
        if hide {
            self.hidden = true;
            return patches;
        }
        if rebuild {
            patches.push(Patch::Html {
                id: "panel".into(),
                value: next.html(),
            });
        }
        for (&id, image) in next.previews.iter() {
            let old = if rebuild || self.hidden {
                None
            } else {
                self.mounted.previews.get(&id)
            };
            if self.mounted.device_scale != next.device_scale
                || old.is_none_or(|prev| (prev.width, prev.height) != (image.width, image.height))
            {
                // Embedded surfaces use physical pixels. Fit the image to a 150 CSS px card.
                let width = f64::from(image.width) / next.device_scale;
                let height = f64::from(image.height) / next.device_scale;
                let scale = 150.0 / width;
                patches.push(Patch::Attribute {
                    id: format!("preview-{id}"),
                    name: "style".into(),
                    value: Some(format!(
                        "width:{width}px;height:{height}px;transform:scale({scale})"
                    )),
                });
            }
            if old.is_none_or(|prev| prev.surface != image.surface) {
                patches.push(Patch::Embed {
                    id: format!("preview-{id}"),
                    surface: Some(image.surface),
                });
            }
        }
        self.hidden = false;
        self.mounted = next;
        patches
    }
}

impl Panel {
    pub(super) fn html(&self) -> String {
        let cards = match &self.contents {
            Contents::Closed => return String::new(),
            Contents::Actions(html) => return html.clone(),
            Contents::Cards(cards) => cards,
        };
        let mut html = String::from(SHADE);
        let size = if cards.len() == 1 { " single" } else { "" };
        write!(html, r#"<div id="switcher" class="bubble{size}"><div class="bubble-title">Tabs<button id="panel-newtab">{}New tab</button></div><div id="cards">"#, include_str!("icons/add.svg")).unwrap();
        for (index, (id, title)) in cards.iter().enumerate() {
            let current = if index == 0 { " current" } else { "" };
            let label = escape(title);
            write!(html, r#"<div class="card{current}"><button class="choose" id="activate-{id}" aria-label="{label}"><span class="preview">"#).unwrap();
            write!(
                html,
                r#"<web-contents id="preview-{id}" class="preview-source"></web-contents>"#
            )
            .unwrap();
            write!(html, r#"</span><span class="caption">{label}</span></button><button class="close-card" id="close-{id}" aria-label="Close {label}">{}</button></div>"#, include_str!("icons/close.svg")).unwrap();
        }
        html.push_str("</div></div>");
        html
    }
}

impl BrowserView {
    pub fn panel(
        &self,
        kind: MenuKind,
        tabs: &Tabs<Handle>,
        viewport: Viewport,
        thumbnails: &FlatMap<Document, Thumbnail>,
    ) -> Panel {
        if kind != MenuKind::Tabs {
            let mut html = String::from(SHADE);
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
            return Panel {
                contents: Contents::Actions(html),
                ..Default::default()
            };
        }
        let mut ordered = tabs.ordered();
        // Start with the selected tab, retaining strip order around it.
        let selected = ordered
            .iter()
            .position(|tab| tab.id == tabs.active.id)
            .unwrap();
        ordered.rotate_left(selected);
        let mut cards = Vec::with_capacity(ordered.len());
        let mut previews = FlatMap::new();
        for tab in ordered {
            let status = &tab.contents.status;
            let label = if status.title.is_empty() {
                site_label(&status.location)
            } else {
                status.title.clone()
            };
            cards.push((tab.id, label));
            if let Some(image) = tab
                .contents
                .primary_page()
                .and_then(|page| thumbnails.get(&page.document))
            {
                previews.insert(tab.id, *image);
            }
        }
        Panel {
            contents: Contents::Cards(cards),
            previews,
            device_scale: viewport.scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz::adapter::SurfaceId;

    fn cards(surface: Option<u64>, device_scale: f64) -> Panel {
        let mut panel = Panel {
            contents: Contents::Cards(vec![(1, "A".into()), (2, "B".into())]),
            device_scale,
            ..Default::default()
        };
        for (id, surface) in [(1, surface), (2, Some(20))] {
            if let Some(surface) = surface {
                panel.previews.insert(
                    id,
                    Thumbnail {
                        surface: SurfaceId(surface),
                        width: 300,
                        height: 600,
                    },
                );
            }
        }
        panel
    }

    #[test]
    fn late_previews_keep_the_scroller_and_unchanged_bindings() {
        let mut panel = PanelView::default();
        let open = panel.update(Arc::new(cards(None, 2.0)));
        assert!(matches!(open.first(), Some(Patch::Html { .. })));
        let patches = panel.update(Arc::new(cards(Some(10), 2.0)));
        assert!(matches!(&patches[..], [
            Patch::Attribute { id, value: Some(style), .. },
            Patch::Embed { id: target, surface: Some(SurfaceId(10)) },
        ] if id == "preview-1" && id == target && style == "width:150px;height:300px;transform:scale(1)"));

        let patches = panel.update(Arc::new(cards(Some(11), 2.0)));
        assert!(matches!(&patches[..], [
            Patch::Embed { id, surface: Some(SurfaceId(11)) }
        ] if id == "preview-1"));

        let patches = panel.update(Arc::new(cards(Some(11), 3.0)));
        assert_eq!(patches.len(), 2);
        assert!(patches.iter().all(|patch| matches!(patch,
            Patch::Attribute { value: Some(style), .. } if style == "width:100px;height:200px;transform:scale(1.5)"
        )));

        let patches = panel.update(Arc::new(cards(None, 3.0)));
        assert!(matches!(&patches[..], [Patch::Embed { id, surface: None }] if id == "preview-1"));
        assert!(panel.update(Arc::new(cards(None, 3.0))).is_empty());

        let closed = panel.update(Arc::default());
        assert!(matches!(&closed[..], [
            Patch::Embed { id, surface: None },
            Patch::Attribute { name, value: Some(_), .. },
        ] if id == "preview-2" && name == "hidden"));
        let reopened = panel.update(Arc::new(cards(None, 3.0)));
        assert!(matches!(&reopened[..], [
            Patch::Attribute { name, value: None, .. },
            Patch::Attribute { .. },
            Patch::Embed { id, surface: Some(SurfaceId(20)) },
        ] if name == "hidden" && id == "preview-2"));
    }
}
