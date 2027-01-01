//! Shared menu models. Menu actions are executed by the browser host.
use super::BrowserView;
use crate::layout::NavigationButton;
use crate::controller::{chrome::escape, tabs::Tabs};
use interaction::input_events::KeyEvent;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKind {
    Browser,
    Tabs,
    Site,
}

impl MenuKind {
    pub fn from_control(id: &str) -> Option<Self> {
        match id {
            "menu" => Some(Self::Browser),
            "tabsearch" => Some(Self::Tabs),
            "site" => Some(Self::Site),
            _ => None,
        }
    }
}

#[derive(PartialEq)]
pub(crate) struct Menu {
    kind: MenuKind,
    bottom: bool,
    pub(super) rows: Vec<(String, String, String)>,
}

impl Menu {
    pub fn html(&self) -> String {
        let title = match self.kind {
            MenuKind::Browser => "Browser menu",
            MenuKind::Tabs => "Tabs",
            MenuKind::Site => "Site information",
        };
        let (shade, frame) = if self.bottom {
            (super::panel::SHADE, "bubble")
        } else {
            ("", "menu")
        };
        let site = if self.kind == MenuKind::Site { " site-info" } else { "" };
        let mut html = format!(
            r#"{shade}<div id="actions" class="{frame}{site}" role="group" aria-label="{title}" data-input-overlay><div class="items">"#
        );
        if self.kind == MenuKind::Site {
            write!(html, "<strong>{title}</strong>").unwrap();
        }
        for (action, label, shortcut) in &self.rows {
            write!(html, r#"<button class="action" id="panel-{}">"#, escape(action)).unwrap();
            if self.bottom {
                html.push_str(match action.as_str() {
                    "newtab" => include_str!("icons/add.svg"),
                    "close" => include_str!("icons/close.svg"),
                    "reload" => include_str!("icons/reload.svg"),
                    "forward" => include_str!("icons/forward.svg"),
                    "home" => include_str!("icons/home.svg"),
                    _ => "",
                });
            }
            write!(html, r#"<span class="label">{}</span>"#, escape(label)).unwrap();
            if !self.bottom && !shortcut.is_empty() {
                write!(html, r#"<span class="shortcut">{}</span>"#, escape(shortcut)).unwrap();
            }
            html.push_str("</button>");
        }
        html.push_str("</div></div>");
        html
    }

    // HTML buttons handle activation and ordinary Tab traversal. Only the
    // arrow keys and crossing the menu boundary need a focus destination.
    pub fn focus_target(&self, focused: Option<&str>, key: &KeyEvent) -> Option<String> {
        let reverse = match key.key.as_str() {
            "ArrowUp" => true,
            "ArrowDown" => false,
            "Tab" => key.modifiers.shift,
            _ => return None,
        };
        let current = focused
            .and_then(|id| id.strip_prefix("panel-"))
            .and_then(|id| self.rows.iter().position(|row| row.0 == id));
        let next = if reverse {
            current.and_then(|i| i.checked_sub(1))
        } else {
            current.map(|i| i + 1).filter(|&i| i < self.rows.len())
        };
        let row = match next {
            Some(_) if key.key == "Tab" => return None,
            Some(i) => &self.rows[i],
            None if reverse => self.rows.last()?,
            None => self.rows.first()?,
        };
        Some(format!("panel-{}", row.0))
    }
}

impl BrowserView {
    pub(super) fn menu<P>(&self, kind: MenuKind, tabs: &Tabs<P>) -> Menu {
        let nav = self.layout.navigation;
        let active = &tabs.active;
        let action =
            |id: &str, label: &str, shortcut: &str| (id.into(), label.into(), shortcut.into());
        let rows = match kind {
            MenuKind::Tabs => {
                let mut rows = Vec::new();
                if nav.expandable() && !nav.buttons().any(|b| b == NavigationButton::NewTab) {
                    rows.push(action("newtab", "New tab", "+"));
                }
                // Keep actions that have no dedicated button reachable.
                if self.tab_strip.is_none() {
                    rows.push(action("close", "Close tab", ""));
                    if !nav
                        .buttons()
                        .any(|button| button == NavigationButton::Forward)
                        && active
                            .contents
                            .controller
                            .history_index_for_offset(1)
                            .is_some()
                    {
                        rows.push(action("forward", "Forward", ""));
                    }
                }
                for tab in tabs.ordered() {
                    let status = &tab.contents.status;
                    let label = if status.title.is_empty() {
                        &status.location
                    } else {
                        &status.title
                    };
                    let marker = if self.tab_strip.is_none() && tab.id == active.id {
                        "✓"
                    } else {
                        ""
                    };
                    rows.push(action(&format!("activate-{}", tab.id), label, marker));
                }
                rows
            }
            MenuKind::Site => vec![action("info", &active.contents.status.location, "")],
            MenuKind::Browser if nav.expandable() => {
                let mut rows = vec![action("newtab", "New tab", "+")];
                if active
                    .contents
                    .controller
                    .history_index_for_offset(1)
                    .is_some()
                {
                    rows.push(action("forward", "Forward", ""));
                }
                rows.push(action(
                    "reload",
                    if active.contents.status.loading {
                        "Stop"
                    } else {
                        "Reload"
                    },
                    "",
                ));
                #[cfg(feature = "devtools-panel")]
                rows.push(action("devtools", "Developer tools", "F12"));
                rows.push(action("home", "Home", ""));
                rows.push(action("close", "Close tab", ""));
                rows
            }
            MenuKind::Browser => vec![
                action("newtab", "New tab", "⌘T"),
                action("reload", "Reload", "⌘R"),
                #[cfg(feature = "devtools-panel")]
                action("devtools", "Developer tools", "F12"),
                action("home", "Home", ""),
                action("close", "Close tab", "⌘W"),
            ],
        };
        Menu { kind, bottom: nav.at_bottom, rows }
    }

    // CSS constrains the menu to the viewport and tracks resizes. Only
    // layout preset metrics belong here, never a second hit-test rectangle.
    pub(super) fn menu_style(&self, html: &mut String) {
        let nav = self.layout.navigation;
        // Allow for the frame's padding, borders and viewport insets.
        let inset = if nav.at_bottom { 34 } else { 26 };
        write!(html, "#panel .items{{max-height:calc(100vh - {}px)}}",
            self.layout.controls_height() + inset).unwrap();
        if nav.at_bottom {
            return;
        }
        let n = nav.before_address.len();
        let site = usize::from(nav.padding)
            + n * usize::from(nav.button_size)
            + n.saturating_sub(1) * usize::from(nav.button_gap)
            + if n > 0 { usize::from(nav.address_gap) } else { 0 };
        let row = if nav.expandable() { nav.button_size } else { 34 };
        let font = if row >= 44 { "15px system-ui,sans-serif" } else { "13px sans-serif" };
        let width = self.layout.menu_width;
        write!(html, r#"
#panel{{top:{}px;bottom:0;overflow:hidden}}
#panel .menu{{width:{width}px}}
#panel .site-info{{left:clamp(8px,100% - {width}px - 8px,{site}px);right:auto}}
#panel .menu button{{min-height:{row}px;font:{font}}}
"#, self.layout.top_height()).unwrap();
    }
}
