//! HTML browser controls. The window supplies tab state and receives typed
//! actions. The native script and its DOM objects stay on the Page owner.
#![allow(non_snake_case)]

mod contents;
mod controls;
mod favicon;
mod frame;
mod host;
mod idl {
    include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
}
pub mod layout;
mod menu;
mod navigation;
pub mod omnibox;
mod panel;
mod patch;
mod popup;
mod script;
mod tabs;
mod template;

use layout::BrowserLayout;
use navigation::NavigationBar;
use panel::PanelView;
use tabs::TabStrip;
use window_compositor::Document;

pub use contents::{Command as Navigation, Geometry, MountLayout, Target};
pub use controls::{Action, Controls, InputRegions, Layout, NativeScript};
pub use favicon::FaviconHandler;
pub use frame::FrameLayout;
pub use host::{BrowserMessage, Input, MountedHost};
pub use menu::MenuKind;
pub use panel::Panel;
pub use patch::{control_id, find_id, Patch, Patches};
pub use popup::*;

/// Borrowed presentation data. The document generation identifies edits,
/// while the primary Page supplies thumbnails until navigation commits.
pub struct Tab<'a> {
    pub document: Document,
    pub primary: Option<Document>,
    pub status: &'a web_contents::PageStatus,
    pub favicon: Option<&'a image_resource::ImmutableImageBitmap>,
    pub omnibox: &'a omnibox::OmniboxState,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

impl Tab<'_> {
    fn id(&self) -> u64 { self.document.0 }
}

/// Only the tab strip and the tab picker need the full ordered list.
// Kept: TabStripController, impl in browser_window.
pub trait Tabs {
    fn active(&self) -> Tab<'_>;
    fn count(&self) -> usize;
    fn ordered(&self) -> Vec<Tab<'_>>;
}

// Only the browser document declares mount points. A page attribute in
// web content or an auxiliary document confers no embedding capability.
pub const SIDEBAR: &str = "sidebar";
pub const MOUNT_POINTS: &[&str] = &[SIDEBAR];

pub const EMBEDDED_VIEWS: [&str; 3] = ["content", "select-popup", "validation-overlay"];

pub struct BrowserUI {
    pub layout: BrowserLayout,
    tab_strip: Option<TabStrip>,
    navigation: NavigationBar,
}

impl BrowserUI {
    pub fn new(layout: BrowserLayout, model: &impl Tabs) -> Self {
        Self {
            layout,
            tab_strip: layout.tab_strip.map(|_| TabStrip::new(model)),
            navigation: NavigationBar::new(layout.navigation, model),
        }
    }

    /// Both outputs belong to the same trusted root. Move the installer to
    /// the document sequence, where the native script tag controls execution.
    pub fn render(&self, target: Target) -> (String, NativeScript) {
        (self.document(), NativeScript::new(target))
    }

    pub fn expandable(&self) -> bool {
        self.layout.navigation.expandable()
    }

    /// Update only components whose inputs changed. Address changes have
    /// their own path so a background title update cannot reset a live edit.
    pub fn update(&mut self, model: &impl Tabs) -> Vec<Patch> {
        let mut changes = template::Changes::default();
        if let Some(strip) = &mut self.tab_strip {
            strip.update(model, &mut changes);
        }
        self.navigation.update(model, &mut changes);
        changes.into_patches()
    }

    /// A tab switch commits the active controls and the saved edit together.
    pub fn sync(&mut self, model: &impl Tabs) -> Vec<Patch> {
        let mut changes = self.update(model);
        changes.push(self.address_focus(&model.active()));
        changes.push(Self::address(&model.active()));
        changes
    }
}

#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod tests;
