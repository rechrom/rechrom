use super::{frame, BrowserView, FrameLayout, MenuKind};
use crate::layout::{BrowserLayout, NavigationButton::*, NavigationLayout, TabStripLayout};
use crate::{engine::Viewport, page_runtime::Patch, tabs::Tabs};

pub(super) const STRIP_LAYOUT: BrowserLayout = BrowserLayout {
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

#[test]
fn initial_document_owns_the_first_tab_subtree() {
    let html = BrowserView::new(STRIP_LAYOUT, &Tabs::<()>::new()).document();
    assert!(html.contains(r#"<div id="tabs"><div id="tab-1""#));
    assert!(html.contains(r#"id="tab-1" class="tab active""#));
    assert!(html.contains(r#"class="title"><span id="title-1">New tab"#));
    // BrowserView's root Viz frame owns both opaque backdrops and the
    // device-covered separator. ToolbarView must leave those pixels
    // transparent rather than duplicate them in its child Surface.
    assert!(html.contains("html,body{margin:0;width:100%;height:100%;font:13px sans-serif;color:#1f1f1f;background:transparent"));
    assert!(html.contains("#navigation{display:flex;align-items:center;height:46px;padding:6px;background:transparent}"));
    assert!(html.contains("id=\"forward\""));
}

#[test]
fn browser_root_backdrops_follow_toolbar_dpr_and_front_to_back_order() {
    for (scale, toolbar_height, tabstrip_height, full_border_height, fractional) in [
        (1.0, 86, 40, 1, None),
        (1.25, 108, 50, 1, Some([246, 246, 247, 255])),
        (1.5, 129, 60, 1, Some([237, 238, 240, 255])),
        (2.0, 172, 80, 2, None),
    ] {
        let view = BrowserView::new(STRIP_LAYOUT, &Tabs::<()>::new());
        let viewport = Viewport::for_content(320, 400, scale, STRIP_LAYOUT.top_height());
        let layout = FrameLayout::new(viewport, Some(&view));
        assert_eq!(layout.content.y, toolbar_height);
        assert_eq!(layout.controls.height, toolbar_height as u32);
        assert_eq!(
            layout.content.height + layout.controls.height,
            viewport.height
        );
        let root = layout.background;
        assert_eq!(root.background_color, frame::NAVIGATION_BACKGROUND);
        assert_eq!(
            root.solid_color_quads.len(),
            3 + usize::from(fractional.is_some())
        );
        let border = root.solid_color_quads[0];
        assert_eq!(border.color, frame::NAVIGATION_BORDER);
        assert_eq!(border.destination.y, toolbar_height - full_border_height);
        assert_eq!(border.destination.height, full_border_height as u32);
        let backdrop_index = if let Some(color) = fractional {
            let fractional_border = root.solid_color_quads[1];
            assert_eq!(fractional_border.color, color);
            assert_eq!(fractional_border.destination.y, border.destination.y - 1);
            assert_eq!(fractional_border.destination.height, 1);
            2
        } else {
            1
        };
        let navigation = root.solid_color_quads[backdrop_index];
        let tabstrip = root.solid_color_quads[backdrop_index + 1];
        assert_eq!(navigation.color, frame::NAVIGATION_BACKGROUND);
        assert_eq!(navigation.destination.y, tabstrip_height);
        assert_eq!(
            navigation.destination.height,
            (toolbar_height - tabstrip_height) as u32
        );
        assert_eq!(tabstrip.color, frame::TABSTRIP_BACKGROUND);
        assert_eq!(tabstrip.destination.height, tabstrip_height as u32);
    }
}

#[test]
fn layout_controls_order_state_and_frame_without_a_product_switch() {
    let layout = BrowserLayout {
        tab_strip: None,
        navigation: NavigationLayout {
            before_address: &[TabCount, NewTab],
            after_address: &[Forward, Back],
            button_size: 38,
            padding: 4,
            site_info: false,
            ..STRIP_LAYOUT.navigation
        },
        menu_width: 205,
    };
    layout.validate().unwrap();
    let mut tabs = Tabs::<()>::new();
    let mut view = BrowserView::new(layout, &tabs);
    let html = view.document();
    let mut last = 0;
    for id in ["tabsearch", "newtab", "address", "forward", "back"] {
        let pos = html.find(&format!("id=\"{id}\"")).unwrap();
        assert!(pos > last);
        last = pos;
    }
    for id in ["tabrow", "site", "reload", "menu"] {
        assert!(!html.contains(&format!("id=\"{id}\"")));
    }
    assert!(!html.contains("data-window-drag"));
    let root = FrameLayout::new(
        Viewport::for_content(320, 401, 1.25, layout.top_height()),
        Some(&view),
    );
    assert_eq!(root.content.y, 58);
    assert_eq!(root.content.height, 501);
    assert!(view.update(&tabs).is_empty());
    tabs.add_background();
    let changes = view.update(&tabs);
    assert!(matches!(&changes[..], [Patch::Text {id, value}] if id == "tabsearch" && value == "2"));
    let menu = view.menu(MenuKind::Tabs, &tabs, 320.0);
    assert_eq!(menu.width, 205.);
    assert_eq!(menu.rows.last().unwrap().0, "activate-2");
}

#[test]
fn title_change_keeps_the_loading_icon_and_address_field_mounted() {
    let mut model = Tabs::<()>::new();
    let mut view = BrowserView::new(STRIP_LAYOUT, &model);
    model.active.contents.status.loading = true;
    let changes = view.update(&model);
    assert!(changes.iter().any(
        |p| matches!(p, Patch::Html {id, value} if id == "favicon-1" && value.contains("throbber"))
    ));
    model.active.contents.status.title = "Loading <title>".into();
    let changes = view.update(&model);
    assert!(
        matches!(&changes[..], [Patch::Text {id, value}] if id == "title-1" && value == "Loading <title>")
    );
    assert!(view.update(&model).is_empty());
    assert!(view.document().contains("Loading &lt;title&gt;"));
}

#[test]
fn two_components_cannot_bind_the_same_control() {
    let mut layout = STRIP_LAYOUT;
    layout.navigation.after_address = &[NewTab];
    assert!(layout.validate().is_err());
    layout.tab_strip = None;
    layout.navigation.after_address = &[Back];
    assert!(layout.validate().is_err());
}
