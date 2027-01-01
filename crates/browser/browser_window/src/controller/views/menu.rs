//! Shared menu models. Menu actions are executed by the browser host.
use super::BrowserView;
use crate::layout::NavigationButton;
use crate::controller::tabs::Tabs;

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

pub(crate) struct Menu {
    pub x: f64,
    pub width: f64,
    pub row_height: u16,
    pub rows: Vec<(String, String, String)>,
}

impl BrowserView {
    pub fn menu<P>(&self, kind: MenuKind, tabs: &Tabs<P>, window_width: f64) -> Menu {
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
        let (x, width) = self.menu_bounds(kind, window_width);
        let row_height = if nav.expandable() { nav.button_size } else { 32 };
        Menu { x, width, rows, row_height }
    }

    pub fn menu_bounds(&self, kind: MenuKind, window_width: f64) -> (f64, f64) {
        let nav = self.layout.navigation;
        let width = f64::from(self.layout.menu_width).min((window_width - 16.0).max(1.0));
        let right = (window_width - width - 8.0).max(0.0);
        let x = match kind {
            MenuKind::Site => {
                let n = nav.before_address.len() as f64;
                let buttons =
                    n * f64::from(nav.button_size) + (n - 1.0).max(0.0) * f64::from(nav.button_gap);
                let gap = if n > 0.0 {
                    f64::from(nav.address_gap)
                } else {
                    0.0
                };
                (f64::from(nav.padding) + buttons + gap).min(right)
            }
            MenuKind::Browser | MenuKind::Tabs => right,
        };
        (x, width)
    }
}
