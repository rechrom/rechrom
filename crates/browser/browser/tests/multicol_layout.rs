//! Multicol geometry and fragmentation across layout and live style changes.
mod support;
use support::test_thread;

use browser::page::Page;
use layout::{result::PaintFragmentCursor, values::{FontFace, Offset, Size}};
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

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
struct XHR;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for XHR {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(io::Error::other("unexpected fixture XHR"))
    }
}

fn fixture(css: &str, children: &str) -> Page {
    let html = format!("<!doctype html><style>body{{margin:0}}#columns{{width:220px;column-count:2;column-gap:20px;{css}}}.item{{height:20px;background:red}}</style><div id=columns>{children}</div>");
    let registry = browser::CreateLayoutRegistry();
    let mut space = browser::CreatePageHostEnvironment(640, 480);
    space.fonts = vec![FontFace {
        family: "ButtonFixture".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let mut page = Page::Create(
        Rc::new(RefCell::new(FixtureLoader(html.into_bytes()))),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        space,
        Some(browser::page::ScriptEnvironment {
            runtime: Box::new(
                javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::with_max_stack_size(
                    4 * 1024 * 1024,
                ),
            ),
            xhr: Box::new(XHR),
            user_agent: "button-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        None,
    );
    page.Open("https://page.test/columns.html", 16384, 4096)
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() {
            break;
        }
    }
    assert!(!page.IsLoading());
    page
}

fn find_fragment<'a>(
    node: PaintFragmentCursor<'a>,
    parent: Offset,
    predicate: &impl Fn(PaintFragmentCursor<'a>) -> bool,
) -> Option<(PaintFragmentCursor<'a>, Offset)> {
    let offset = node.ViewOffsetInContainer();
    let absolute = Offset {
        x: parent.x + offset.x,
        y: parent.y + offset.y,
    };
    if predicate(node) {
        return Some((node, absolute));
    }
    node.Children()
        .find_map(|child| find_fragment(child, absolute, predicate))
}

fn children(node: PaintFragmentCursor<'_>) -> Vec<PaintFragmentCursor<'_>> {
    node.Children().collect()
}

fn item(page: &Page, name: &str) -> (Offset, Size) {
    let owner = page.Document();
    let doc = owner.GetDocument();
    let index = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == name)
        })
        .unwrap();
    let id = doc.Node(index).Id();
    let frame = page.CurrentFrame().unwrap();
    let (fragment, offset) = find_fragment(
        PaintFragmentCursor::FromHandle(&frame.fragments),
        Offset::default(),
        &|f| f.ViewNodeId() == id,
    )
    .unwrap();
    (offset, fragment.ViewSize())
}
const ITEMS: &str = "<div class=item id=a></div><div class=item id=b></div><div class=item id=c></div><div class=item id=d></div>";
#[test]
fn balanced_columns_publish_real_column_geometry() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture("", ITEMS);
        assert_eq!(item(&page, "columns").1.height, 40.0);
        for (id, x, y) in [
            ("a", 0., 0.),
            ("b", 0., 20.),
            ("c", 120., 0.),
            ("d", 120., 20.),
        ] {
            let (offset, size) = item(&page, id);
            assert_eq!(offset, Offset { x, y }, "{id}");
            assert_eq!(size.width, 100., "{id}");
            assert_eq!(size.height, 20., "{id}");
        }
    });
}

fn column_fragments(page: &Page) -> PaintFragmentCursor<'_> {
    let owner = page.Document();
    let doc = owner.GetDocument();
    let i = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == "columns")
        })
        .unwrap();
    let id = doc.Node(i).Id();
    find_fragment(
        PaintFragmentCursor::FromHandle(&Box::leak(Box::new(page.CurrentFrame().unwrap())).fragments),
        Offset::default(),
        &|f| f.ViewNodeId() == id,
    )
    .unwrap()
    .0
}

#[test]
fn column_width_and_count_resolve_against_available_inline_size() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for css in [
            "column-count:auto;column-width:100px",
            "column-count:4;column-width:100px",
        ] {
            let page = fixture(css, ITEMS);
            assert_eq!(item(&page, "c").0, Offset { x: 120., y: 0. });
            assert_eq!(item(&page, "columns").1.height, 40.);
        }
    });
}

#[test]
fn empty_multicol_retains_one_anonymous_fragmentainer() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "column-fill:auto;height:100px;width:210px;column-gap:10px",
            "",
        );
        let container = column_fragments(&page);
        assert_eq!(container.ViewSize().height, 100.);
        let columns = children(container);
        assert_eq!(columns.len(), 1);
        assert_eq!(columns[0].ViewNodeId(), 0);
        assert_eq!(columns[0].ViewSize().width, 100.);
        assert_eq!(columns[0].ViewSize().height, 100.);
        assert!(children(columns[0]).is_empty());
    });
}

#[test]
fn clipped_retry_keeps_the_cut_without_creating_a_continuation() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (tag, display) in [("div", "block"), ("div", "flex"), ("fieldset", "block")] {
            let mut page = fixture(
                "column-fill:auto;height:60px",
                &format!(
                    "<{tag} id=box style='display:{display};margin:0;border:none;padding:0;flex-direction:column;overflow:clip;height:47px'>\
                     <div style='flex:none;height:25px'></div><div style='flex:none;height:15px'></div>\
                     <div id=c style='flex:none;height:35px'></div><div id=d style='flex:none;height:12px'></div></{tag}>"
                ),
            );
            for (rule, height) in [("avoid", 60), ("avoid", 81), ("auto", 60)] {
                assert!(page
                    .Evaluate(
                        &format!(
                            "var s=document.getElementById('c').style;s.breakBefore='{rule}';s.breakInside='{rule}';\
                             document.getElementById('columns').style.height='{height}px'"
                        ),
                        "test:clipped-retry",
                    )
                    .unwrap()
                    .Succeeded());
                page.RunTask().unwrap();
                let columns = children(column_fragments(&page));
                assert_eq!(columns.len(), 1);
                assert_eq!(item(&page, "box").1.height, 47.);
                // Block flow stops before the pair that needs to stay
                // together. Flex places its children in the clipped box.
                if display == "block" && rule == "avoid" && height == 60 {
                    let mut clipped = children(columns[0])[0];
                    if tag == "fieldset" {
                        clipped = children(clipped)[0];
                    }
                    assert_eq!(children(clipped).len(), 1);
                    assert_eq!(children(clipped)[0].ViewSize().height, 25.);
                } else {
                    assert_eq!(item(&page, "c").1.height, 35.);
                    assert_eq!(item(&page, "d").0, Offset { x: 0., y: 75. });
                }
            }
        }
    });
}

#[test]
fn fixed_height_fragments_one_block_and_allows_overflow_columns() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (height, expected) in [(150., vec![100., 50.]), (250., vec![100., 100., 50.])] {
            let page = fixture(
                "column-fill:auto;height:100px;width:210px;column-gap:10px",
                &format!("<div style='width:75%;height:{height}px'></div>"),
            );
            let columns = children(column_fragments(&page));
            assert_eq!(columns.len(), expected.len());
            for (i, (column, height)) in columns.iter().zip(expected).enumerate() {
                assert_eq!(
                    column.ViewOffsetInContainer(),
                    Offset {
                        x: i as f64 * 110.,
                        y: 0.
                    }
                );
                assert_eq!(column.ViewSize().width, 100.);
                assert_eq!(column.ViewSize().height, 100.);
                let content = children(*column);
                assert_eq!(content[0].ViewSize().width, 75.);
                assert_eq!(content[0].ViewSize().height, height);
            }
        }
    });
}

#[test]
fn balancing_honors_box_edges_and_min_max_height() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (constraint, container_height, column_height, count) in [
            ("", 60., 50., 3),
            ("min-height:70px", 80., 50., 3),
            ("max-height:40px", 50., 40., 4),
        ] {
            let page=fixture(&format!("column-count:3;column-gap:10px;width:320px;border:3px solid;padding:2px;{constraint}"), "<div style='width:30px;height:150px'></div>");
            let container = column_fragments(&page);
            assert_eq!(container.ViewSize().height, container_height, "{constraint}");
            let columns = children(container);
            assert_eq!(columns.len(), count, "{constraint}");
            for (i, column) in columns.iter().enumerate() {
                assert_eq!(
                    column.ViewOffsetInContainer(),
                    Offset {
                        x: 5. + i as f64 * 110.,
                        y: 5.
                    }
                );
                assert_eq!(column.ViewSize().height, column_height, "{constraint}");
            }
        }
    });
}

#[test]
fn balancing_stretches_for_unbreakable_children_and_forced_breaks() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page=fixture("", "<div style='height:30px;break-inside:avoid'></div><div style='height:30px;break-inside:avoid'></div><div style='height:30px;break-inside:avoid'></div>");
        assert_eq!(item(&page, "columns").1.height, 60.);
        let page = fixture(
            "",
            "<div style='height:30px;break-after:column'></div><div style='height:50px'></div>",
        );
        assert_eq!(item(&page, "columns").1.height, 50.);
        assert_eq!(children(column_fragments(&page)).len(), 2);
    });
}

#[test]
fn columns_use_logical_direction_and_subpixel_progression() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture("direction:rtl", ITEMS);
        assert_eq!(item(&page, "a").0, Offset { x: 120., y: 0. });
        assert_eq!(item(&page, "c").0, Offset { x: 0., y: 0. });
        let page = fixture(
            "width:100px;column-count:3;column-gap:0",
            "<div style='height:90px'></div>",
        );
        let columns = children(column_fragments(&page));
        assert_eq!(columns.len(), 3);
        assert_eq!(columns[0].ViewOffsetInContainer().x, 0.);
        assert_eq!(columns[1].ViewOffsetInContainer().x, 33.328125);
        assert_eq!(columns[2].ViewOffsetInContainer().x, 66.671875);
    });
}

#[test]
fn inline_content_fragments_in_columns() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "font:16px/20px ButtonFixture",
            "one<br>two<br>three<br>four",
        );
        let columns = children(column_fragments(&page));
        assert_eq!(columns.len(), 2);
        assert_eq!(item(&page, "columns").1.height, 40.);
        assert!(columns.iter().all(|c| c.Children().next().is_some()));
    });
}

#[test]
fn terminal_column_keeps_its_own_slot_across_result_replacement() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture("", ITEMS);
        let before = page.CurrentFrame().unwrap().fragments;
        let last_column = |node: PaintFragmentCursor<'_>| {
            node.FragmentainerInstanceId().is_some() && node.ViewOffsetInContainer().x > 0.
        };
        let old = {
            let _lease = page.LeaseLayoutDocument();
            let root = PaintFragmentCursor::FromHandle(&before);
            let (column, _) = find_fragment(root, Offset::default(), &last_column).unwrap();
            assert_eq!(column.ViewSize().width, 100.);
            column.PrePaintSlot().unwrap()
        };

        assert!(page
            .Evaluate(
                "document.getElementById('columns').style.width='260px'",
                "test:terminal-column",
            )
            .unwrap()
            .Succeeded());
        page.RunTask().unwrap();

        // Only the column occurrence changed. PrePaint must keep the
        // publication owner and the old lease must still own the old slot.
        let after = page.CurrentFrame().unwrap().fragments;
        assert!(!before.PtrEq(&after));
        assert!(std::sync::Arc::ptr_eq(
            &before.PaintStateLease().unwrap(),
            &after.PaintStateLease().unwrap(),
        ));
        let _lease = page.LeaseLayoutDocument();
        let root = PaintFragmentCursor::FromHandle(&after);
        let (column, _) = find_fragment(root, Offset::default(), &last_column).unwrap();
        assert_eq!(column.ViewSize().width, 120.);
        assert!(!std::ptr::eq(old, column.PrePaintSlot().unwrap()));
        let root = PaintFragmentCursor::FromHandle(&before);
        let (previous, _) = find_fragment(root, Offset::default(), &last_column).unwrap();
        assert!(std::ptr::eq(old, previous.PrePaintSlot().unwrap()));
    });
}

#[test]
fn column_layout_survives_style_content_and_width_mutations() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture("", ITEMS);
        assert_eq!(item(&page, "c").0, Offset { x: 120., y: 0. });
        assert!(page
            .Evaluate(
                "document.getElementById('columns').style.columnCount='1'",
                "test:columns"
            )
            .unwrap()
            .Succeeded());
        page.RunTask().unwrap();
        assert_eq!(item(&page, "c").0, Offset { x: 0., y: 40. });
        assert_eq!(item(&page, "columns").1.height, 80.);
        assert!(page.Evaluate("var c=document.getElementById('columns');c.style.columnCount='auto';c.style.columnWidth='100px';c.style.width='220px';document.getElementById('d').style.height='40px'", "test:columns").unwrap().Succeeded());
        page.RunTask().unwrap();
        page.RunTask().unwrap();
        assert_eq!(item(&page, "columns").1.width, 220.);
        assert_eq!(children(column_fragments(&page)).len(), 2);
        assert!(page
            .Evaluate(
                "document.getElementById('columns').style.width='100px'",
                "test:columns"
            )
            .unwrap()
            .Succeeded());
        page.RunTask().unwrap();
        assert_eq!(children(column_fragments(&page)).len(), 1);
        assert_eq!(item(&page, "columns").1.height, 100.);
    });
}

#[test]
fn column_rules_follow_balanced_columns_and_stop_at_spanners() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let css = "column-rule:4px solid blue";
        let page = fixture(css, ITEMS);
        let rules = column_fragments(&page).GapRules().unwrap().rules;
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].offset, Offset { x: 108., y: 0. });
        assert_eq!(rules[0].size, Size { width: 4., height: 40. });

        let html = format!("{ITEMS}<div style='column-span:all;height:12px'></div>{ITEMS}");
        let page = fixture(css, &html);
        let rules = column_fragments(&page).GapRules().unwrap().rules;
        assert_eq!(rules.len(), 2);
        for (rule, y) in rules.iter().zip([0., 52.]) {
            assert_eq!(rule.offset, Offset { x: 108., y });
            assert_eq!(rule.size, Size { width: 4., height: 40. });
        }
    });
}

#[test]
fn wrapped_rules_stop_at_the_last_occupied_column() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "column-height:40px;column-fill:auto;row-gap:12px;column-rule:4px solid blue;row-rule:2px solid green",
            &format!("{ITEMS}<div class=item></div>"),
        );
        let rules = column_fragments(&page).GapRules().unwrap().rules;
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|rule| rule.offset == Offset { x: 108., y: 0. }
            && rule.size == Size { width: 4., height: 40. }));
        assert!(rules.iter().any(|rule| rule.offset == Offset { x: 0., y: 45. }
            && rule.size == Size { width: 100., height: 2. }));
    });
}

#[test]
fn column_intrinsic_width_and_percentage_gaps_use_source_values() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (css, width) in [
            ("display:inline-block;width:auto", 220.),
            ("display:inline-block;width:auto;column-width:120px", 260.),
        ] {
            let page = fixture(css, "<div style='width:100px;height:80px'></div>");
            assert_eq!(item(&page, "columns").1.width, width);
        }
        let page = fixture("column-gap:10%", ITEMS);
        assert_eq!(item(&page, "a").1.width, 99.);
        assert_eq!(item(&page, "c").0.x, 121.);
    });
}

#[test]
fn ordinary_list_content_keeps_ids_across_fragmentainers() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page=fixture("font:16px/20px ButtonFixture", "<ul style='list-style:none;margin:0;padding:0'><li id=a>One</li><li id=b>Two</li><li id=c>Three</li><li id=d>Four</li></ul>");
        assert_eq!(item(&page, "a").0, Offset { x: 0., y: 0. });
        assert_eq!(item(&page, "c").0, Offset { x: 120., y: 0. });
        let columns = children(column_fragments(&page));
        assert_eq!(columns.len(), 2);
        assert_ne!(
            columns[0].FragmentainerInstanceId(),
            columns[1].FragmentainerInstanceId()
        );
    });
}

#[test]
fn formatting_context_change_rechecks_real_spanner_candidates() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            "",
            "<div id=fc style='display:flow-root'><div id=span style='column-span:all;height:40px'></div></div>",
        );
        assert_eq!(item(&page, "span").1.width, 100.);
        for (display, width, height) in [("block", 220., 40.), ("flow-root", 100., 20.)] {
            assert!(page
                .Evaluate(
                    &format!("document.getElementById('fc').style.display='{display}'"),
                    "test:spanner-admission",
                )
                .unwrap()
                .Succeeded());
            page.RunTask().unwrap();
            assert_eq!(item(&page, "span").1.width, width);
            assert_eq!(item(&page, "columns").1.height, height);
        }
    });
}

#[test]
fn spanners_balance_the_preceding_line_and_resume_after_collapsed_margins() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "height:100px;column-fill:auto",
            "<div class=item id=a></div><div class=item id=b></div>\
             <div id=s style='column-span:all;height:10px;margin:4px 0 7px'></div>\
             <div id=t style='column-span:all;width:80px;height:10px;margin:5px auto 3px'></div>\
             <div class=item id=c></div><div class=item id=d></div>",
        );
        for (id, x, y, width) in [
            ("a", 0., 0., 100.),
            ("b", 120., 0., 100.),
            ("s", 0., 24., 220.),
            ("t", 70., 41., 80.),
            ("c", 0., 54., 100.),
            ("d", 0., 74., 100.),
        ] {
            let (offset, size) = item(&page, id);
            assert_eq!(offset, Offset { x, y }, "{id}");
            assert_eq!(size.width, width, "{id}");
        }
    });
}

#[test]
fn leading_spanner_contributes_once_to_intrinsic_width() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "width:max-content",
            "<div style='column-span:all;width:170px;height:10px'></div>\
             <div class=item id=a style='width:40px'></div>\
             <div class=item id=b style='width:40px'></div>",
        );
        assert_eq!(item(&page, "columns").1.width, 170.);
        assert_eq!(item(&page, "columns").1.height, 30.);
        assert_eq!(item(&page, "a").0, Offset { x: 0., y: 10. });
        assert_eq!(item(&page, "b").0, Offset { x: 95., y: 10. });
    });
}

#[test]
fn wrapped_columns_resolve_row_gaps_against_the_container() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "column-wrap:wrap;height:20px;column-fill:auto;row-gap:25%",
            ITEMS,
        );
        assert_eq!(item(&page, "columns").1.height, 20.);
        assert_eq!(item(&page, "c").0, Offset { x: 0., y: 25. });
        assert_eq!(item(&page, "d").0, Offset { x: 120., y: 25. });
    });
}

#[test]
fn spanner_that_cannot_fit_starts_in_the_next_row() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "column-height:40px;column-fill:auto;row-gap:8px",
            "<div class=item></div><div class=item></div><div class=item></div>\
             <div id=s style='column-span:all;height:18px'></div>\
             <div class=item id=a></div><div class=item></div><div class=item></div>",
        );
        assert_eq!(item(&page, "s").0, Offset { x: 0., y: 48. });
        assert_eq!(item(&page, "a").0, Offset { x: 0., y: 66. });
        assert_eq!(item(&page, "columns").1.height, 136.);
    });
}

#[test]
fn positioned_content_uses_an_existing_row_before_appending_columns() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            "width:210px;column-gap:10px;column-height:60px;row-gap:8px;column-fill:auto",
            "<div id=cb style='position:relative;height:20px'>\
             <div id=abs style='position:absolute;top:145px;left:4px;width:12px;height:10px'></div>\
             </div>",
        );
        // Blink out_of_flow_layout_part.cc:3086-3092. Extra columns
        // overflow inline in the last row established by normal flow.
        assert_eq!(item(&page, "columns").1.height, 60.);
        assert_eq!(item(&page, "abs").0, Offset { x: 224., y: 25. });
        assert!(page
            .Evaluate(
                "document.getElementById('cb').style.height='170px'",
                "test:columns"
            )
            .unwrap()
            .Succeeded());
        page.RunTask().unwrap();
        assert_eq!(item(&page, "columns").1.height, 128.);
        assert_eq!(item(&page, "abs").0, Offset { x: 4., y: 93. });
        assert!(page
            .Evaluate(
                "document.getElementById('abs').style.top='255px'",
                "test:columns"
            )
            .unwrap()
            .Succeeded());
        page.RunTask().unwrap();
        assert_eq!(item(&page, "columns").1.height, 128.);
        assert_eq!(item(&page, "abs").0, Offset { x: 224., y: 83. });
    });
}

fn nested_columns(outer: &str, inner: &str) -> Page {
    fixture(
        &format!("width:420px;{outer}"),
        &format!(
            "<div id=inner style='column-count:2;column-gap:8px;{inner}'>\
             {ITEMS}<div class=item id=e></div><div class=item id=f></div></div>\
             <div id=after style='height:6px'></div>"
        ),
    )
}

#[test]
fn nested_columns_continue_outside_unless_their_definite_height_fits() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (height, last_x, last_y, after_x, after_y) in [
            ("auto", 220., 20., 440., 0.),
            ("40px", 208., 20., 220., 0.),
            ("65px", 220., 20., 220., 25.),
        ] {
            let page = nested_columns(
                "height:40px;column-fill:auto",
                &format!("column-fill:auto;height:{height}"),
            );
            let last = item(&page, "f").0;
            assert_eq!((last.x, last.y), (last_x, last_y), "{height}");
            let after = item(&page, "after").0;
            assert_eq!((after.x, after.y), (after_x, after_y), "{height}");
        }
    });
}

#[test]
fn nested_balancing_keeps_the_outer_height_and_the_last_line_distinct() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = nested_columns("column-fill:balance", "column-fill:balance");
        assert_eq!(item(&page, "columns").1.height, 33.);
        assert_eq!(item(&page, "f").0, Offset { x: 324., y: 7. });
        assert_eq!(item(&page, "after").0, Offset { x: 220., y: 27. });
    });
}

#[test]
fn split_inner_row_remembers_the_consumed_height_in_the_next_outer_column() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = nested_columns(
            "height:40px;column-fill:auto",
            "column-fill:auto;column-height:50px;row-gap:4px",
        );
        // The second outer column has only 10 px left of the first row.
        // The two halves of e occupy both inner columns. The next row
        // cannot fit here and f must start in the third outer column.
        let (offset, size) = item(&page, "e");
        assert_eq!(offset, Offset { x: 220., y: 0. });
        assert_eq!(size.height, 10.);
        assert_eq!(item(&page, "f").0, Offset { x: 440., y: 0. });
    });
}

#[test]
fn nested_fixed_height_continues_without_repeating_completed_content() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            "width:420px;height:40px;column-fill:auto",
            "<div style='column-count:2;column-fill:auto;height:95px'><div class=item></div></div>\
             <div id=after style='height:6px'></div>",
        );
        let columns = children(column_fragments(&page));
        assert_eq!(columns.len(), 3);
        for (i, height) in [40., 40., 15.].into_iter().enumerate() {
            let inner = children(columns[i])[0];
            assert_eq!(inner.ViewSize().height, height);
            assert_eq!(inner.Children().count(), usize::from(i == 0));
        }
        assert_eq!(item(&page, "after").0, Offset { x: 440., y: 15. });
    });
}

fn nested_spanners(inner: &str, spanners: &str) -> Page {
    fixture(
        "width:420px;height:60px;column-fill:auto",
        &format!(
            "<div style='column-count:2;column-gap:8px;column-fill:auto;{inner}'>\
             <div class=item></div><div class=item></div><div class=item></div>\
             {spanners}<div class=item id=d></div><div class=item></div><div class=item></div>\
             </div><div id=end style='height:6px'></div>"
        ),
    )
}

#[test]
fn a_split_spanner_resumes_before_its_sibling_and_the_remaining_columns() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = nested_spanners(
            "",
            "<div id=s style='column-span:all;height:105px'></div>\
             <div id=t style='column-span:all;height:14px'></div>",
        );
        let (offset, size) = item(&page, "s");
        assert_eq!(offset, Offset { x: 0., y: 30. });
        assert_eq!((size.width, size.height), (200., 30.));
        assert_eq!(item(&page, "t").0, Offset { x: 440., y: 15. });
        assert_eq!(item(&page, "d").0, Offset { x: 440., y: 29. });
        assert_eq!(item(&page, "end").0, Offset { x: 660., y: 0. });
    });
}

#[test]
fn resumed_spanner_discards_start_margin_and_keeps_end_margin() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = nested_spanners(
            "",
            "<div id=s style='column-span:all;height:65px;margin:5px 4px 3px'></div>",
        );
        let (offset, size) = item(&page, "s");
        assert_eq!(offset, Offset { x: 4., y: 35. });
        assert_eq!((size.width, size.height), (192., 25.));
        assert_eq!(item(&page, "d").0, Offset { x: 220., y: 43. });
    });
}

#[test]
fn moving_a_spanner_to_another_row_can_require_an_outer_break() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = nested_spanners(
            "column-height:38px;row-gap:6px",
            "<div id=s style='column-span:all;height:14px'></div>",
        );
        assert_eq!(item(&page, "s").0, Offset { x: 220., y: 0. });
        assert_eq!(item(&page, "d").0, Offset { x: 220., y: 14. });
        assert_eq!(item(&page, "end").0, Offset { x: 440., y: 38. });
    });
}
