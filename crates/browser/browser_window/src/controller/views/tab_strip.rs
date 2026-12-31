//! TabStripModelObserver keeps TabViews alive across title, selection and
//! loading changes. The browser owns the icon resources and tab identities.
use super::page::Changes;
use crate::controller::tabs::{Tab, Tabs};

pub(super) struct TabStrip {
    pub tabs: Vec<TabView>,
    // Controls use a persistent HTML document. Reuse the empty tab shells
    // up to the largest strip seen by this window.
    spare: Vec<u64>,
}

pub(super) struct TabView {
    pub id: u64,
    pub title: String,
    pub location: String,
    pub active: bool,
    pub before_active: bool,
    pub icon: TabIcon,
    icon_slot: usize,
}

pub(super) enum TabIcon {
    Loading,
    Default,
    Site(image_resource::ImmutableImageBitmap),
}

impl TabIcon {
    fn for_tab<P>(tab: &Tab<P>) -> Self {
        if tab.contents.status.loading {
            Self::Loading
        } else {
            tab.favicon.clone().map_or(Self::Default, Self::Site)
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Site(a), Self::Site(b)) => std::sync::Arc::ptr_eq(&a.rgba8, &b.rgba8),
            (Self::Loading, Self::Loading) | (Self::Default, Self::Default) => true,
            _ => false,
        }
    }
}

impl TabView {
    fn new<P>(tab: &Tab<P>, slot: usize, active: bool, before_active: bool) -> Self {
        Self {
            id: tab.id,
            title: tab.contents.status.title.clone(),
            location: tab.contents.status.location.clone(),
            active,
            before_active,
            icon: TabIcon::for_tab(tab),
            icon_slot: slot,
        }
    }
}

impl TabStrip {
    pub fn new<P>(model: &Tabs<P>) -> Self {
        let tabs = model.ordered();
        let active = model.active.id;
        Self {
            spare: Vec::new(),
            tabs: tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| {
                    let before = tabs.get(index + 1).is_some_and(|next| next.id == active);
                    TabView::new(*tab, index, tab.id == active, before)
                })
                .collect(),
        }
    }

    pub fn update<P>(&mut self, model: &Tabs<P>, changes: &mut Changes) {
        let tabs = model.ordered();
        // Tabs::ordered preserves the relative order of surviving IDs and
        // appends new IDs. Keep each surviving TabView and its DOM subtree.
        let mut next = 0;
        self.tabs.retain(|old| {
            if tabs.get(next).is_some_and(|tab| tab.id == old.id) {
                next += 1;
                true
            } else {
                changes.retire(old);
                self.spare.push(old.id);
                false
            }
        });
        for (index, &tab) in tabs.iter().enumerate() {
            let status = &tab.contents.status;
            let active = tab.id == model.active.id;
            let before_active = tabs
                .get(index + 1)
                .is_some_and(|next| next.id == model.active.id);
            let Some(view) = self.tabs.get_mut(index) else {
                let view = TabView::new(tab, index, active, before_active);
                changes.append_tab(index, &view, self.spare.pop());
                self.tabs.push(view);
                continue;
            };
            if (view.active, view.before_active) != (active, before_active) {
                view.active = active;
                view.before_active = before_active;
                changes.selection(view);
            }
            if view.location != status.location {
                view.location.clone_from(&status.location);
                changes.location(view);
            }
            if view.title != status.title {
                view.title.clone_from(&status.title);
                changes.title(view);
            }
            // TabIcon::SetData / UpdateThrobber (tab_icon.cc:157-181,666-705).
            // Replacing the SVG on an unrelated change would restart its clock.
            let icon = TabIcon::for_tab(tab);
            let moved = view.icon_slot != index;
            view.icon_slot = index;
            if !view.icon.same(&icon) || (moved && matches!(icon, TabIcon::Site(_))) {
                view.icon = icon;
                changes.icon(index, view);
            }
        }
    }
}
