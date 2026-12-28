//! Declarative layout for one browser window. All dimensions are in DIPs.
//! Hosts can use a preset, customize a copy or supply their own layout.
//! BrowserView owns component state, geometry, input and presentation.
use self::NavigationButton::{Back, Forward, Menu, NewTab, Reload, TabCount};
use std::io;

#[derive(Clone, Copy, Debug)]
pub struct BrowserLayout {
    pub tab_strip: Option<TabStripLayout>,
    pub navigation: NavigationLayout,
    pub menu_width: u16,
    /// Single-window hosts can stay open on a fresh tab after the last close.
    pub replace_last_tab: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct TabStripLayout {
    /// Space before the first tab, including any overlaid window controls.
    pub leading_inset: u16,
    pub top_inset: u16,
    pub tab_height: u16,
    pub preferred_tab_width: u16,
}

/// The address field fills the space between two ordered groups of buttons.
#[derive(Clone, Copy, Debug)]
pub struct NavigationLayout {
    /// Place the single navigation row below the WebContents viewport.
    pub at_bottom: bool,
    pub address: AddressLayout,
    pub before_address: &'static [NavigationButton],
    pub after_address: &'static [NavigationButton],
    pub site_info: bool,
    pub button_size: u16,
    pub padding: u16,
    pub button_gap: u16,
    pub address_gap: u16,
    pub font_size: u16,
}

/// An expandable location bar has a read-only site label and a separate,
/// persistent editor. Editing expands the field horizontally within a
/// fixed-height navigation row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressLayout {
    Inline,
    Expandable { field_height: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationButton {
    Back,
    Forward,
    Reload,
    TabCount,
    NewTab,
    Menu,
}

impl NavigationLayout {
    pub(crate) fn expandable(self) -> bool {
        matches!(self.address, AddressLayout::Expandable { .. })
    }

    pub(crate) fn height(self) -> u32 {
        u32::from(self.button_size) + 2 * u32::from(self.padding)
    }

    pub(crate) fn buttons(self) -> impl Iterator<Item = NavigationButton> {
        self.before_address
            .iter()
            .chain(self.after_address)
            .copied()
            .chain(self.expandable().then_some(Reload))
    }
}

impl BrowserLayout {
    /// A tab strip above the navigation row.
    pub const DESKTOP: Self = Self {
        tab_strip: Some(TabStripLayout {
            leading_inset: 12,
            top_inset: 6,
            tab_height: 34,
            preferred_tab_width: 232,
        }),
        navigation: NavigationLayout {
            at_bottom: false,
            address: AddressLayout::Inline,
            before_address: &[Back, Forward, Reload],
            after_address: &[Menu],
            site_info: true,
            button_size: 34,
            padding: 6,
            button_gap: 2,
            address_gap: 9,
            font_size: 14,
        },
        menu_width: 280,
        replace_last_tab: false,
    };

    /// Floating bottom controls and a tab switcher on the browser Page.
    pub const MOBILE: Self = Self {
        tab_strip: None,
        navigation: NavigationLayout {
            at_bottom: true,
            address: AddressLayout::Expandable { field_height: 38 },
            before_address: &[Back],
            after_address: &[TabCount, Menu],
            site_info: true,
            button_size: 48,
            padding: 8,
            button_gap: 0,
            address_gap: 0,
            font_size: 16,
        },
        menu_width: 360,
        replace_last_tab: false,
    };

    /// Reserve a compact row above the document for hosts with a top strip.
    pub const MOBILE_TOP: Self = Self {
        navigation: NavigationLayout {
            at_bottom: false,
            button_size: 44,
            padding: 4,
            ..Self::MOBILE.navigation
        },
        ..Self::MOBILE
    };

    pub(crate) fn strip_height(self) -> u32 {
        self.tab_strip.map_or(0, |strip| {
            u32::from(strip.tab_height) + u32::from(strip.top_inset)
        })
    }

    pub fn top_height(self) -> u32 {
        if self.navigation.at_bottom { 0 } else { self.controls_height() }
    }

    pub fn controls_height(self) -> u32 {
        self.strip_height() + self.navigation.height()
    }

    pub(crate) fn validate(self) -> io::Result<()> {
        let invalid = |reason| io::Error::new(io::ErrorKind::InvalidInput, reason);
        if self.navigation.at_bottom && !self.navigation.expandable() {
            return Err(invalid("bottom navigation requires a single expandable row"));
        }
        if self.navigation.button_size == 0
            || self.navigation.font_size == 0
            || self.menu_width == 0
            || self
                .tab_strip
                .is_some_and(|s| s.tab_height == 0 || s.preferred_tab_width == 0)
        {
            return Err(invalid("browser controls must have positive dimensions"));
        }
        if let AddressLayout::Expandable { field_height } = self.navigation.address {
            if field_height < 4
                || field_height > self.navigation.button_size
                || self.tab_strip.is_some()
            {
                return Err(invalid("invalid expandable location bar geometry"));
            }
        }
        // The strip already supports switching and opening tabs. A control
        // must have exactly one owner for focus, hit testing and updates.
        for (index, button) in self.navigation.buttons().enumerate() {
            if (self.tab_strip.is_some() && matches!(button, NewTab | TabCount))
                || self.navigation.buttons().take(index).any(|b| b == button)
            {
                return Err(invalid("duplicate button in browser layout"));
            }
        }
        Ok(())
    }
}
