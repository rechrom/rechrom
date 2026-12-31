//! Mouse hit-test matrix: each case loads a small page, presses the primary
//! button at a point and checks the DOM target Chromium's
//! EventHandler::HitTestResultAtLocation picks (the innermost element under
//! the point in paint order; a text hit targets its parent element).
mod support;
use support::test_thread;

use browser::page::Page;
use image_decoders::skia_image_decoder::SkiaImageDecoder;
use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType, Offset};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};
use std::{cell::RefCell, io, rc::Rc};

struct Operation(Option<URLResponse>);
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct FixtureLoader(Vec<u8>);
impl URLLoader for FixtureLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Operation(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: self.0.clone(),
            ..Default::default()
        }))))
    }
}

const STYLE: &str = "<!doctype html><html id=\"html\"><style>html,body{margin:0;height:100%}body{font:16px/20px sans-serif}</style>";

fn fixture(body: &str) -> Page {
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(320, 200);
    constraints.fonts = vec![layout::values::FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let html = format!("{STYLE}<body id=\"body\">{body}</body></html>");
    let mut page = Page::Create(
        Rc::new(RefCell::new(FixtureLoader(html.into_bytes()))),
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        constraints,
        None,
        None,
    );
    let editing_behavior = if cfg!(target_os = "macos") {
        interaction::embedder::editing::EditingBehaviorType::Mac
    } else if cfg!(target_os = "windows") {
        interaction::embedder::editing::EditingBehaviorType::Windows
    } else {
        interaction::embedder::editing::EditingBehaviorType::Unix
    };
    page.Apply(browser::page::PageHostInput::InteractionTextSettings {
        editing_behavior,
        ui_locale: c"en-US".to_owned(),
        smart_insert_delete_enabled: cfg!(target_os = "macos"),
    })
    .unwrap();
    page.Apply(browser::page::PageHostInput::SystemCursorSize { width_dip: 0.0, height_dip: 0.0 })
        .unwrap();
    page.Open("https://hit.test/", 16384, 4096).unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() {
            break;
        }
    }
    assert!(!page.IsLoading());
    let mut pixels = vec![0; 320 * 200];
    page.PaintInto(320, 200, 1.0, &mut pixels, software_renderer::PixelFormat::Rgba8888, 320)
        .unwrap();
    page
}

/// The element id (or "#<node id>" / "none") of a DOM node id, for messages.
fn name(page: &Page, node: Option<u64>) -> String {
    let Some(node) = node else {
        return "none".into();
    };
    let owner = page.Document();
    let document = owner.GetDocument();
    (0..document.NodeCount())
        .find(|&index| document.Node(index).Id() == node)
        // Mouse events dispatch to HitTestResult::InnerElement(): a text hit
        // targets its parent element (MouseEventManager, event_handler.cc).
        .map(|index| {
            if document.Node(index).Type() == dom::persistent_document::DOMNodeType::kText {
                document.Node(index).Parent().unwrap_or(index)
            } else {
                index
            }
        })
        .map(|index| {
            document
                .Node(index)
                .FindAttribute("id")
                .map(|attribute| attribute.value.to_string())
                .unwrap_or_else(|| format!("#{node}"))
        })
        .unwrap_or_else(|| format!("#{node}"))
}

/// Presses and releases the primary button at (x, y); returns the target's name.
fn target_at(page: &mut Page, x: f64, y: f64) -> String {
    let mut event = MouseEvent {
        r#type: MouseEventType::kMove,
        button: MouseButton::kNone,
        position: Offset { x, y },
        ..Default::default()
    };
    page.Dispatch(&InputEvent::Mouse(event.clone())).unwrap();
    event.r#type = MouseEventType::kDown;
    event.button = MouseButton::kPrimary;
    event.buttons = MouseButton::kPrimary.ButtonsMask();
    event.click_count = 1;
    let result = page.Dispatch(&InputEvent::Mouse(event.clone())).unwrap();
    event.r#type = MouseEventType::kUp;
    event.buttons = 0;
    page.Dispatch(&InputEvent::Mouse(event)).unwrap();
    name(page, result.target_node_id)
}

/// Asserts every (x, y) → expected element id of one page.
fn check(body: &'static str, cases: &[(f64, f64, &'static str)]) {
    {
        let mut page = fixture(body);
        let mut failures = Vec::new();
        for &(x, y, expected) in cases {
            let actual = target_at(&mut page, x, y);
            if actual != expected {
                failures.push(format!("({x},{y}): expected {expected}, got {actual}"));
            }
        }
        assert!(failures.is_empty(), "hit-test mismatches:\n{}", failures.join("\n"));
    }
}

#[test]
fn z_index_picks_the_topmost_positioned_box() {
    test_thread::run(|| check(
        r#"<div id="a" style="position:absolute;left:10px;top:10px;width:100px;height:100px;background:red;z-index:2"></div>
           <div id="b" style="position:absolute;left:50px;top:50px;width:100px;height:100px;background:blue;z-index:1"></div>"#,
        &[(60.0, 60.0, "a"), (130.0, 130.0, "b"), (20.0, 20.0, "a"), (200.0, 180.0, "body")],
    ));
}

#[test]
fn later_sibling_wins_without_z_index() {
    test_thread::run(|| check(
        r#"<div id="a" style="position:absolute;left:10px;top:10px;width:100px;height:100px;background:red"></div>
           <div id="b" style="position:absolute;left:50px;top:50px;width:100px;height:100px;background:blue"></div>"#,
        &[(60.0, 60.0, "b"), (20.0, 20.0, "a")],
    ));
}

#[test]
fn negative_z_index_child_is_behind_its_parents_content() {
    test_thread::run(|| check(
        r#"<div id="p" style="position:relative;z-index:0;width:200px;height:100px">
             <div id="neg" style="position:absolute;z-index:-1;left:0;top:0;width:100px;height:100px;background:red"></div>
           </div>"#,
        &[(50.0, 50.0, "neg"), (150.0, 50.0, "p")],
    ));
}

#[test]
fn pointer_events_none_passes_through() {
    test_thread::run(|| check(
        r#"<div id="under" style="position:absolute;left:0;top:0;width:200px;height:100px;background:blue"></div>
           <div id="over" style="position:absolute;left:0;top:0;width:200px;height:100px;background:red;pointer-events:none"></div>"#,
        &[(50.0, 50.0, "under")],
    ));
}

#[test]
fn visibility_hidden_passes_through_but_visible_child_is_hit() {
    test_thread::run(|| check(
        r#"<div id="under" style="position:absolute;left:0;top:0;width:200px;height:100px;background:blue"></div>
           <div id="over" style="position:absolute;left:0;top:0;width:200px;height:100px;visibility:hidden">
             <div id="child" style="visibility:visible;width:50px;height:50px;background:green"></div>
           </div>"#,
        &[(100.0, 80.0, "under"), (20.0, 20.0, "child")],
    ));
}

#[test]
fn opacity_zero_is_still_hit() {
    test_thread::run(|| check(
        r#"<div id="under" style="position:absolute;left:0;top:0;width:200px;height:100px;background:blue"></div>
           <div id="over" style="position:absolute;left:0;top:0;width:200px;height:100px;background:red;opacity:0"></div>"#,
        &[(50.0, 50.0, "over")],
    ));
}

#[test]
fn transformed_box_is_hit_where_it_is_painted() {
    test_thread::run(|| check(
        r#"<div id="t" style="width:100px;height:50px;background:red;transform:translate(100px,80px)"></div>"#,
        &[(150.0, 100.0, "t"), (50.0, 25.0, "body")],
    ));
}

#[test]
fn rotated_box_excludes_its_untransformed_corners() {
    test_thread::run(|| check(
        r#"<div id="r" style="position:absolute;left:100px;top:50px;width:100px;height:100px;background:red;transform:rotate(45deg)"></div>"#,
        &[(150.0, 100.0, "r"), (103.0, 53.0, "body"), (150.0, 35.0, "r")],
    ));
}

#[test]
fn scaled_box_is_hit_in_its_scaled_area() {
    test_thread::run(|| check(
        r#"<div id="s" style="position:absolute;left:100px;top:50px;width:40px;height:40px;background:red;transform:scale(2)"></div>"#,
        &[(85.0, 35.0, "s"), (155.0, 105.0, "s"), (75.0, 25.0, "body")],
    ));
}

#[test]
fn border_radius_excludes_the_rounded_corner() {
    test_thread::run(|| check(
        r#"<div id="round" style="position:absolute;left:0;top:0;width:100px;height:100px;border-radius:50px;background:red"></div>"#,
        &[(50.0, 50.0, "round"), (5.0, 5.0, "body"), (95.0, 95.0, "body")],
    ));
}

#[test]
fn clip_path_excludes_the_clipped_area() {
    test_thread::run(|| check(
        r#"<div id="clip" style="position:absolute;left:0;top:0;width:100px;height:100px;background:red;clip-path:circle(40px at 50px 50px)"></div>"#,
        &[(50.0, 50.0, "clip"), (5.0, 5.0, "body")],
    ));
}

#[test]
fn overflow_hidden_clips_descendants() {
    test_thread::run(|| check(
        r#"<div id="clipper" style="position:absolute;left:0;top:0;width:100px;height:100px;overflow:hidden;background:#eee">
             <div id="wide" style="width:300px;height:50px;background:red"></div>
           </div>"#,
        &[(50.0, 20.0, "wide"), (150.0, 20.0, "body"), (50.0, 80.0, "clipper")],
    ));
}

#[test]
fn text_targets_its_parent_element() {
    test_thread::run(|| check(
        r#"<div id="block">before <span id="inline">inline text</span> after</div>"#,
        &[(5.0, 10.0, "block"), (80.0, 10.0, "inline")],
    ));
}

#[test]
fn fixed_position_box_is_hit_in_viewport_space() {
    test_thread::run(|| check(
        r#"<div id="tall" style="height:1000px"></div>
           <div id="fixed" style="position:fixed;right:0;bottom:0;width:100px;height:50px;background:red"></div>"#,
        &[(270.0, 180.0, "fixed"), (10.0, 10.0, "tall")],
    ));
}

#[test]
fn relative_inline_block_is_hit() {
    test_thread::run(|| check(
        r#"<div id="line">text <span id="ib" style="display:inline-block;position:relative;width:60px;height:30px;background:red"></span> text</div>"#,
        &[(70.0, 15.0, "ib")],
    ));
}

#[test]
fn float_is_above_the_following_block_background() {
    test_thread::run(|| check(
        r#"<div id="float" style="float:left;width:100px;height:100px;background:red"></div>
           <div id="block" style="height:150px;background:#eee"></div>"#,
        &[(50.0, 50.0, "float"), (200.0, 50.0, "block")],
    ));
}

#[test]
fn flex_and_grid_items_are_hit() {
    test_thread::run(|| check(
        r#"<div style="display:flex;height:50px"><div id="f1" style="width:100px"></div><div id="f2" style="width:100px"></div></div>
           <div style="display:grid;grid-template-columns:100px 100px;height:50px"><div id="g1"></div><div id="g2"></div></div>"#,
        &[(50.0, 25.0, "f1"), (150.0, 25.0, "f2"), (50.0, 75.0, "g1"), (150.0, 75.0, "g2")],
    ));
}

#[test]
fn table_cells_are_hit() {
    test_thread::run(|| check(
        r#"<table style="border-collapse:collapse"><tr><td id="c1" style="width:100px;height:40px;padding:0"></td><td id="c2" style="width:100px;height:40px;padding:0"></td></tr></table>"#,
        &[(50.0, 20.0, "c1"), (150.0, 20.0, "c2")],
    ));
}

#[test]
fn svg_shapes_are_hit_by_geometry() {
    test_thread::run(|| check(
        r#"<svg id="svg" width="200" height="100"><rect id="rect" x="10" y="10" width="80" height="80" fill="red"/><circle id="circle" cx="150" cy="50" r="40" fill="blue"/></svg>"#,
        &[(50.0, 50.0, "rect"), (150.0, 50.0, "circle"), (115.0, 15.0, "svg")],
    ));
}

#[test]
fn positioned_svg_shapes_are_hit() {
    test_thread::run(|| check(
        r#"<svg id="svg" width="200" height="100" style="position:relative;left:20px;top:20px"><rect id="rect" x="10" y="10" width="80" height="80" fill="red"/></svg>"#,
        &[(70.0, 70.0, "rect"), (190.0, 90.0, "svg")],
    ));
}

#[test]
fn svg_text_and_transformed_groups_are_hit() {
    test_thread::run(|| check(
        r#"<svg id="svg" width="300" height="150"><g id="g" transform="translate(100 50)"><rect id="moved" width="50" height="50" fill="red"/></g><text id="label" x="10" y="130" font-size="20">SVG text</text></svg>"#,
        &[(120.0, 70.0, "moved"), (20.0, 20.0, "svg"), (30.0, 125.0, "label")],
    ));
}

#[test]
fn svg_pointer_events_and_fill_none() {
    test_thread::run(|| check(
        r#"<svg id="svg" width="200" height="100"><rect id="hollow" x="10" y="10" width="80" height="80" fill="none" stroke="black" stroke-width="10"/><rect id="ghost" x="110" y="10" width="80" height="80" fill="red" pointer-events="none"/></svg>"#,
        &[(50.0, 50.0, "svg"), (12.0, 50.0, "hollow"), (150.0, 50.0, "svg")],
    ));
}

#[test]
fn absolute_child_of_inline_inside_opacity_is_hit() {
    test_thread::run(|| check(
        r#"<div id="fade" style="opacity:0.5">text <span id="inl">inline<div id="abs" style="position:absolute;left:150px;top:100px;width:50px;height:50px;background:blue"></div></span></div>"#,
        &[(175.0, 125.0, "abs")],
    ));
}

#[test]
fn scrolled_overflow_container_hits_scrolled_content() {
    test_thread::run(|| check(
        r#"<div id="scroller" style="position:absolute;left:0;top:0;width:200px;height:100px;overflow:auto">
             <div id="first" style="height:100px;background:red"></div>
             <div id="second" style="height:100px;background:blue"></div>
           </div>"#,
        &[(50.0, 50.0, "first")],
    ));
}
