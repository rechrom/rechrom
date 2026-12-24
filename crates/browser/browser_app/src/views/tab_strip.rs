//! TabStripModelObserver keeps TabViews alive across title, selection and
//! loading changes. The browser owns the icon resources and tab identities.
use super::page::Changes;
use crate::tabs::{Tab, Tabs};

pub(super) struct TabStrip {
    pub tabs: Vec<TabView>,
}

pub(super) struct TabView {
    pub id: u64,
    pub title: String,
    pub location: String,
    pub active: bool,
    pub before_active: bool,
    pub icon: TabIcon,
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

impl TabStrip {
    pub fn new<P>(model: &Tabs<P>) -> Self {
        let tabs = model.ordered();
        let active = model.active.id;
        Self {
            tabs: tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| TabView {
                    id: tab.id,
                    title: tab.contents.status.title.clone(),
                    location: tab.contents.status.location.clone(),
                    active: tab.id == active,
                    before_active: tabs.get(index + 1).is_some_and(|next| next.id == active),
                    icon: TabIcon::for_tab(tab),
                })
                .collect(),
        }
    }

    pub fn update<P>(&mut self, model: &Tabs<P>, changes: &mut Changes) {
        let tabs = model.ordered();
        if !self
            .tabs
            .iter()
            .map(|view| view.id)
            .eq(tabs.iter().map(|tab| tab.id))
        {
            // The resource URLs are position based. Publish any remapped
            // slots before installing the connected tab subtree.
            let next = Self::new(model);
            for (index, view) in next.tabs.iter().enumerate() {
                if !self
                    .tabs
                    .get(index)
                    .is_some_and(|old| old.icon.same(&view.icon))
                {
                    changes.publish_icon(index, &view.icon);
                }
            }
            changes.replace_tabs(&next);
            *self = next;
            return;
        }
        for (index, view) in self.tabs.iter_mut().enumerate() {
            let tab = tabs[index];
            let status = &tab.contents.status;
            let active = tab.id == model.active.id;
            let before_active = tabs
                .get(index + 1)
                .is_some_and(|next| next.id == model.active.id);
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
            if !view.icon.same(&icon) {
                view.icon = icon;
                changes.icon(index, view);
            }
        }
    }
}
