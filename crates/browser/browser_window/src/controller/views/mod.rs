//! Native browser components on the browser sequence. BrowserView owns the
//! controls and the embedding boxes in the root Page. WebContents and edit
//! models live with the tabs. Child Pages submit their own frames to Viz.
//! See chrome/browser/ui/views/frame/browser_view.cc:932-964,5074.
mod frame;
mod menu;
mod navigation;
mod panel;
mod page;
mod tab_strip;

use crate::layout::BrowserLayout;
use crate::controller::{page_runtime::Patch, tabs::Tabs};
pub(crate) use frame::FrameLayout;
pub(crate) use menu::{Menu, MenuKind};
pub(crate) use panel::{Panel, PanelView};
use navigation::NavigationBar;
use tab_strip::TabStrip;

// Only the browser document declares mount points. A page attribute in
// web content or an auxiliary document confers no embedding capability.
pub(crate) const MOUNT_POINTS: &[&str] = &["sidebar"];

pub(crate) const EMBEDDED_VIEWS: [&str; 4] = [
    "content",
    "browser-popup", "select-popup", "validation-overlay",
];

pub(crate) struct BrowserView {
    pub(super) layout: BrowserLayout,
    tab_strip: Option<TabStrip>,
    navigation: NavigationBar,
}

impl BrowserView {
    pub fn new<P>(layout: BrowserLayout, model: &Tabs<P>) -> Self {
        Self {
            layout,
            tab_strip: layout.tab_strip.map(|_| TabStrip::new(model)),
            navigation: NavigationBar::new(layout.navigation, model),
        }
    }

    pub fn expandable(&self) -> bool {
        self.layout.navigation.expandable()
    }

    /// Update only components whose inputs changed. Address changes have
    /// their own path so a background title update cannot reset a live edit.
    pub fn update<P>(&mut self, model: &Tabs<P>) -> Vec<Patch> {
        let mut changes = page::Changes::default();
        if let Some(strip) = &mut self.tab_strip {
            strip.update(model, &mut changes);
        }
        self.navigation.update(model, &mut changes);
        changes.into_patches()
    }

    /// A tab switch commits the active controls and the saved edit together.
    pub fn sync<P>(&mut self, model: &Tabs<P>) -> Vec<Patch> {
        let mut changes = self.update(model);
        changes.push(self.address_focus(&model.active));
        changes.push(Self::address(&model.active));
        changes
    }
}

#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod tests;
