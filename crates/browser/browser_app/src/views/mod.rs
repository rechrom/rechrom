//! Native browser components on the browser sequence. BrowserView owns the
//! controls. WebContents and edit models live with the tabs. The private Page
//! adapter draws the controls through the same pipeline as web content.
//! See chrome/browser/ui/views/frame/browser_view.cc:932-964,5074.
mod frame;
mod menu;
mod navigation;
mod page;
mod tab_strip;

use crate::{layout::BrowserLayout, page_runtime::Patch, tabs::Tabs};
pub(crate) use frame::FrameLayout;
pub(crate) use menu::{Menu, MenuKind};
use navigation::NavigationBar;
use tab_strip::TabStrip;

pub(crate) struct BrowserView {
    layout: BrowserLayout,
    tab_strip: Option<TabStrip>,
    navigation: NavigationBar,
    collapsed: bool,
    scroll_distance: f32,
    ignore_scroll: bool,
}

impl BrowserView {
    pub fn new<P>(layout: BrowserLayout, model: &Tabs<P>) -> Self {
        Self {
            layout,
            collapsed: false,
            scroll_distance: 0.0,
            ignore_scroll: false,
            tab_strip: layout.tab_strip.map(|_| TabStrip::new(model)),
            navigation: NavigationBar::new(layout.navigation, model),
        }
    }

    pub fn expandable(&self) -> bool {
        self.layout.navigation.expandable()
    }

    pub fn collapsed(&self) -> bool {
        self.collapsed
    }

    // FullscreenModel::IgnoreRemainderOfCurrentScroll. A tap on the
    // collapsed bar must win over the page's still-running inertial scroll.
    pub fn begin_interaction(&mut self, in_content: bool) {
        if !in_content {
            self.scroll_distance = 0.0;
        }
        self.ignore_scroll = !in_content;
    }

    // ios/chrome/browser/fullscreen/ui_bundled/fullscreen_model.mm:366-414,440-468.
    // Accumulate travel in the current direction. Commit only the endpoints
    // so a drag does not trigger a new document layout on every frame.
    pub fn scroll(&mut self, delta_y: f32, at_top: bool) -> Option<u32> {
        let crate::layout::AddressLayout::Expandable {
            collapsed_height, ..
        } = self.layout.navigation.address
        else {
            return None;
        };
        if at_top {
            return self.expand();
        }
        if self.ignore_scroll {
            return None;
        }
        let travel = self.layout.top_height() - u32::from(collapsed_height);
        let distance = if self.collapsed { -delta_y } else { delta_y };
        self.scroll_distance = (self.scroll_distance + distance).max(0.0);
        if self.scroll_distance < travel as f32 {
            return None;
        }
        if self.collapsed {
            return self.expand();
        }
        self.scroll_distance = 0.0;
        self.collapsed = true;
        Some(u32::from(collapsed_height))
    }

    pub fn expand(&mut self) -> Option<u32> {
        self.scroll_distance = 0.0;
        std::mem::take(&mut self.collapsed).then(|| self.layout.top_height())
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
