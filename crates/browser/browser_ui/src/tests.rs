use super::{frame, BrowserUI, FrameLayout, MenuKind};
use crate::layout::{BrowserLayout, NavigationButton::*, NavigationLayout};
use crate::{Patch, Tab, Tabs, omnibox::OmniboxState};
use window_compositor::Viewport;
use web_contents::{PageStatus, SessionStorageNamespace, WebContents};

pub(crate) struct Model {
    pub contents: WebContents<()>,
    pub omnibox: OmniboxState,
    pub selected: u64,
    count: usize,
}

impl Model {
    pub fn new() -> Self {
        let status = PageStatus {
            location: "about:home".into(),
            title: "New tab".into(),
            ..Default::default()
        };
        Self {
            contents: WebContents::new(None, status, Default::default(), SessionStorageNamespace::new()),
            omnibox: Default::default(),
            selected: 1,
            count: 1,
        }
    }

    pub fn add_background(&mut self) {
        self.count += 1;
    }

    fn tab(&self, id: u64) -> Tab<'_> {
        Tab {
            document: (id, self.contents.document_generation()),
            primary: None,
            status: &self.contents.status,
            favicon: None,
            omnibox: &self.omnibox,
            can_go_back: self.contents.history_index_for_offset(-1).is_some(),
            can_go_forward: self.contents.history_index_for_offset(1).is_some(),
        }
    }
}

impl Tabs for Model {
    fn active(&self) -> Tab<'_> { self.tab(self.selected) }
    fn count(&self) -> usize { self.count }
    fn ordered(&self) -> Vec<Tab<'_>> {
        (1..=self.count as u64).map(|id| self.tab(id)).collect()
    }
}

#[test]
fn initial_document_owns_the_first_tab_subtree() {
    let html = BrowserUI::new(BrowserLayout::DESKTOP, &Model::new()).document();
    assert!(!html.contains(r#"id="tabsearch""#));
    assert!(html.contains(r#"<div id="tabs"><div id="tab-1""#));
    assert!(html.contains(r#"id="tab-1" class="tab active""#));
    assert!(html.contains(r#"class="title"><span id="title-1">New tab"#));
    // BrowserUI's root Viz frame owns both opaque backdrops and the
    // device-covered separator. ToolbarView must leave those pixels
    // transparent rather than duplicate them in its child Surface.
    assert!(html.contains("html,body{margin:0;width:100%;height:100%;font:13px sans-serif;color:#1f1f1f;background:transparent"));
    assert!(html.contains("#navigation{display:flex;align-items:center;height:46px;padding:6px;background:transparent}"));
    assert!(html.contains("id=\"forward\""));
    assert_eq!(html.matches(" native-input>").count(), 1);
    assert!(html.contains(r#"<web-contents id="content" class="embedded-view" native-input></web-contents>"#));
}

#[test]
fn mobile_controls_float_over_content_and_open_the_tab_card_panel() {
    let layout = BrowserLayout::MOBILE;
    layout.validate().unwrap();
    assert_eq!(layout.top_height(), 0);
    assert_eq!(layout.controls_height(), 64);
    let mut tabs = Model::new();
    tabs.add_background();
    let view = BrowserUI::new(layout, &tabs);
    let html = view.document();
    assert!(html.contains(r#"id="load-progress""#));
    assert!(html.contains(r#"<div id="panel">"#));
    assert_eq!(html.matches(" native-input>").count(), 1);

    let mut viewport = Viewport::for_content(390, 700, 2.0, layout.controls_height());
    viewport.toolbar_at_bottom = layout.navigation.at_bottom;
    let frame = FrameLayout::new(viewport, Some(&view));
    assert_eq!(frame.content.y, 0);
    assert_eq!(frame.content.height, frame.root.height);
    assert_eq!(viewport.toolbar_top(), 1400);
    let panel = view.panel(MenuKind::Tabs, &tabs, viewport, &Default::default());
    let html = panel.html();
    assert!(html.contains(r#"id="cards""#));
    assert_eq!(html.matches(r#"class="choose""#).count(), 2);
    assert_eq!(html.matches(r#"class="preview-source""#).count(), 2);
}

#[test]
fn mobile_top_reserves_the_measurement_strip_above_content() {
    let layout = BrowserLayout::MOBILE_TOP;
    layout.validate().unwrap();
    assert_eq!(layout.top_height(), 52);
    let view = BrowserUI::new(layout, &Model::new());
    let viewport = Viewport::for_content(390, 700, 2.0, layout.top_height());
    let frame = FrameLayout::new(viewport, Some(&view));
    assert_eq!(frame.content.y, 104);
    assert_eq!(frame.content.height, 1400);
    assert!(view.document().contains(r#"<div id="panel">"#));
}

#[test]
fn browser_root_backdrops_follow_toolbar_dpr_and_front_to_back_order() {
    for (scale, toolbar_height, tabstrip_height, full_border_height, fractional) in [
        (1.0, 86, 40, 1, None),
        (1.25, 108, 50, 1, Some([246, 246, 247, 255])),
        (1.5, 129, 60, 1, Some([237, 238, 240, 255])),
        (2.0, 172, 80, 2, None),
    ] {
        let view = BrowserUI::new(BrowserLayout::DESKTOP, &Model::new());
        let viewport = Viewport::for_content(320, 400, scale, BrowserLayout::DESKTOP.top_height());
        let layout = FrameLayout::new(viewport, Some(&view));
        assert_eq!(layout.content.y, toolbar_height);
        assert_eq!(layout.root.height, viewport.height);
        assert_eq!(layout.content.height + toolbar_height as u32, layout.root.height);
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
            ..BrowserLayout::DESKTOP.navigation
        },
        menu_width: 205,
        ..BrowserLayout::DESKTOP
    };
    layout.validate().unwrap();
    let mut tabs = Model::new();
    let mut view = BrowserUI::new(layout, &tabs);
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
    let menu = view.menu(MenuKind::Tabs, &tabs);
    assert!(html.contains("#panel .menu{width:205px}"));
    assert_eq!(menu.rows.last().unwrap().0, "activate-2");
}

#[test]
fn title_change_keeps_the_loading_icon_and_address_field_mounted() {
    let mut model = Model::new();
    let mut view = BrowserUI::new(BrowserLayout::DESKTOP, &model);
    model.contents.status.loading = true;
    let changes = view.update(&model);
    assert!(changes.iter().any(
        |p| matches!(p, Patch::Attribute {id, name, value: Some(value)}
            if id == "favicon-1" && name == "class" && value == "favicon loading")
    ));
    model.contents.status.title = "Loading <title>".into();
    let changes = view.update(&model);
    assert!(
        matches!(&changes[..], [Patch::Text {id, value}] if id == "title-1" && value == "Loading <title>")
    );
    assert!(view.update(&model).is_empty());
    assert!(view.document().contains("Loading &lt;title&gt;"));
}

#[test]
fn two_components_cannot_bind_the_same_control() {
    let mut layout = BrowserLayout::DESKTOP;
    layout.navigation.after_address = &[NewTab];
    assert!(layout.validate().is_err());
    layout.tab_strip = None;
    layout.navigation.after_address = &[Back];
    assert!(layout.validate().is_err());
}
