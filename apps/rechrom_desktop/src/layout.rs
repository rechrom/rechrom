use browser_shell::layout::{BrowserLayout, NavigationButton::*, NavigationLayout, TabStripLayout};

pub const LAYOUT: BrowserLayout = BrowserLayout {
    tab_strip: Some(TabStripLayout {
        leading_inset: 92,
        top_inset: 6,
        tab_height: 34,
        preferred_tab_width: 232,
    }),
    navigation: NavigationLayout {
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
};
