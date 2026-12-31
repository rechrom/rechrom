//! The navigation row has one persistent address field between two button
//! groups. Loading, history and tab count come from the same tab model.
use super::page::Changes;
use crate::layout::{NavigationButton, NavigationLayout};
use crate::controller::tabs::Tabs;

pub(super) struct NavigationBar {
    pub before: Vec<ButtonView>,
    pub after: Vec<ButtonView>,
    pub reload: Option<ButtonView>,
    pub location: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonContent {
    Back,
    Forward,
    Reload,
    Stop,
    TabCount(usize),
    NewTab,
    Menu,
}

pub(super) struct ButtonView {
    pub button: NavigationButton,
    pub content: ButtonContent,
    pub enabled: bool,
}

impl NavigationBar {
    pub fn new<P>(layout: NavigationLayout, tabs: &Tabs<P>) -> Self {
        let group = |buttons: &[NavigationButton]| {
            buttons
                .iter()
                .map(|button| ButtonView::new(*button, tabs))
                .collect()
        };
        Self {
            before: group(layout.before_address),
            after: group(layout.after_address),
            reload: layout
                .expandable()
                .then(|| ButtonView::new(NavigationButton::Reload, tabs)),
            location: layout
                .expandable()
                .then(|| site_label(&tabs.active.contents.status.location)),
        }
    }

    pub fn update<P>(&mut self, tabs: &Tabs<P>, changes: &mut Changes) {
        if let Some(location) = &mut self.location {
            let next = site_label(&tabs.active.contents.status.location);
            if *location != next {
                changes.location_label(&next);
                *location = next;
            }
        }
        for view in self
            .before
            .iter_mut()
            .chain(&mut self.after)
            .chain(&mut self.reload)
        {
            let next = ButtonView::new(view.button, tabs);
            changes.button(view, &next, self.location.is_some());
            *view = next;
        }
    }
}

impl ButtonView {
    fn new<P>(button: NavigationButton, tabs: &Tabs<P>) -> Self {
        use ButtonContent as Content;
        use NavigationButton::*;
        let contents = &tabs.active.contents;
        let (content, enabled) = match button {
            Back => (
                Content::Back,
                contents.controller.history_index_for_offset(-1).is_some(),
            ),
            Forward => (
                Content::Forward,
                contents.controller.history_index_for_offset(1).is_some(),
            ),
            Reload if contents.status.loading => (Content::Stop, true),
            Reload => (Content::Reload, true),
            TabCount => (Content::TabCount(1 + tabs.background.len()), true),
            NewTab => (Content::NewTab, true),
            Menu => (Content::Menu, true),
        };
        Self {
            button,
            content,
            enabled,
        }
    }
}

// LocationBarModelImpl::GetURLForDisplay (location_bar_model_impl.cc:59-77).
// Keep meaningful subdomains, IPv6 brackets and non-default ports. A label
// never becomes the navigation target, selection or saved edit for a tab.
pub(super) fn site_label(location: &str) -> String {
    match location {
        "about:home" | "about:blank" | "" => return "New Tab".into(),
        _ if location.starts_with("data:") => return "Data URL".into(),
        _ => {}
    }
    let Ok(url) = url::Url::parse(location) else {
        return location.to_owned();
    };
    if !matches!(url.scheme(), "https" | "http") {
        return location.to_owned();
    }
    let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
    authority
        .strip_prefix("www.")
        .filter(|rest| rest.contains('.'))
        .unwrap_or(authority)
        .to_owned()
}
