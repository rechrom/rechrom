//! The navigation row has one persistent address field between two button
//! groups. Loading, history and tab count come from the same tab model.
use super::page::Changes;
use crate::{
    layout::{NavigationButton, NavigationLayout},
    tabs::Tabs,
};

pub(super) struct NavigationBar {
    pub before: Vec<ButtonView>,
    pub after: Vec<ButtonView>,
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
        }
    }

    pub fn update<P>(&mut self, tabs: &Tabs<P>, changes: &mut Changes) {
        for view in self.before.iter_mut().chain(&mut self.after) {
            let next = ButtonView::new(view.button, tabs);
            changes.button(view, &next);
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
