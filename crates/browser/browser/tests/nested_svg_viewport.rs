//! Exercise nested SVG through the production Page, retained native tree,
//! fragment publication and immutable PaintArtifact boundaries.
mod support;
use support::test_thread;

use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::{
    result::{FragmentPaintData, LayoutResultHandle, PaintFragmentCursor},
    values::{FontFace, TransformMatrix},
    testing::{LayoutObject, LayoutObjectFactoryScope},
};
use paint::{
    testing::geometry_mapper::{MapRectToRoot, MultiplyTransforms},
    artifact::{DisplayItem, DisplayItemType, PaintArtifact, PaintRect},
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Response(Option<URLResponse>);
impl URLLoadOperation for Response {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct Loader {
    html: Vec<u8>,
    image: Option<Vec<u8>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        let (mime_type, body) = if request.url.ends_with("fixture.svg") {
            (
                "image/svg+xml",
                self.image.as_ref().expect("fixture SVG").clone(),
            )
        } else {
            ("text/html", self.html.clone())
        };
        Ok(Box::new(Response(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: mime_type.into(),
            body,
            ..Default::default()
        }))))
    }
}

fn page_fixture(markup: &str, image: Option<&str>) -> Page {
    let html =
        format!("<!doctype html><style>body{{margin:0}}svg,img{{display:block}}</style>{markup}");
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(320, 240);
    constraints.fonts = vec![FontFace {
        family: "NestedSVGFixture".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let decoder = browser::CreateSVGImageDecoderWithEnvironment(&registry, &constraints);
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader {
            html: html.into_bytes(),
            image: image.map(|svg| svg.as_bytes().to_vec()),
        })),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(decoder)),
        constraints,
        None,
        None,
    );
    page.Open("https://nested-svg.test/", 16384, 4096).unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() && page.CurrentFrame().is_some() {
            break;
        }
    }
    assert!(!page.IsLoading());
    assert!(page.CurrentFrame().is_some());
    page
}

fn fixture(svg: &str) -> Page {
    page_fixture(svg, None)
}

fn id(page: &Page, name: &str) -> u64 {
    let owner = page.Document();
    let doc = owner.GetDocument();
    (0..doc.NodeCount())
        .find_map(|index| {
            doc.Node(index)
                .FindAttribute("id")
                .filter(|attribute| attribute.value == name)
                .map(|_| doc.Node(index).Id())
        })
        .unwrap_or_else(|| panic!("missing DOM node {name}"))
}

fn native<'a>(page: &'a Page, name: &str) -> &'a LayoutObject {
    let wanted = id(page, name);
    let registry = browser::CreateLayoutRegistry();
    let _factories = LayoutObjectFactoryScope::new(&registry.objects);
    let engine = page.GetLayoutEngine();
    let root = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root();
    let mut object = root as *const LayoutObject;
    while !object.is_null() {
        let current = unsafe { &*object };
        if current.DOMNodeHandle().is_some_and(|node| node.Id() == wanted) {
            return current;
        }
        object = current.NextInPreOrder(root);
    }
    panic!("missing native layout object {name}")
}

fn find_fragment(handle: &LayoutResultHandle, wanted: u64) -> Option<&FragmentPaintData> {
    fn find(node: PaintFragmentCursor<'_>, wanted: u64) -> Option<PaintFragmentCursor<'_>> {
        if node.ViewNodeId() == wanted {
            Some(node)
        } else {
            node.Children().find_map(|child| find(child, wanted))
        }
    }
    find(PaintFragmentCursor::FromHandle(handle), wanted).map(PaintFragmentCursor::PaintData)
}

fn fragment<'a>(page: &'a Page, name: &str) -> &'a FragmentPaintData {
    find_fragment(&Box::leak(Box::new(page.CurrentFrame().unwrap())).fragments, id(page, name))
        .unwrap_or_else(|| panic!("missing published fragment {name}"))
}

#[derive(Clone, Default)]
struct ReplayState {
    transform: TransformMatrix,
    clip: Option<PaintRect>,
}

/// Inspect the whole artifact in the root state, including its save/restore
/// scopes, not only a shape's local bounds: PaintArtifact::GetPaintRecord
/// (PaintRecordForArtifact) converts every chunk's property state into
/// Save/Concat/Clip ops around each item's own record (a drawing moved in
/// from the PaintController cache included).
fn rectangle_draws(artifact: &Arc<PaintArtifact>, wanted: u64, clipped: bool) -> Vec<PaintRect> {
    let record = paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        paint::artifact::PaintRecordForArtifact(artifact, root)
    });
    rectangle_draws_in(record.ops(), wanted, clipped)
}

/// Fixtures use axis-aligned rectangle clips and transforms, so mapping and
/// intersecting these rectangles is exact.
fn rectangle_draws_in(ops: &[DisplayItem], wanted: u64, clipped: bool) -> Vec<PaintRect> {
    let mut state = ReplayState::default();
    let mut stack = Vec::new();
    let mut result = Vec::new();
    for item in ops {
        match item.r#type {
            DisplayItemType::kSave
            | DisplayItemType::kSaveLayer
            | DisplayItemType::kSaveLayerAlpha
            | DisplayItemType::kSaveLayerBlend
            | DisplayItemType::kSaveLayerFilter
            | DisplayItemType::kSaveLayerDstIn => stack.push(state.clone()),
            DisplayItemType::kRestore => state = stack.pop().expect("balanced paint restore"),
            DisplayItemType::kConcat => {
                state.transform = MultiplyTransforms(&state.transform, &item.transform);
            }
            DisplayItemType::kClipRect => {
                let rect = MapRectToRoot(item.rect, &[state.transform]).unwrap();
                state.clip = Some(state.clip.map_or(rect, |clip| clip.intersection(rect)));
            }
            DisplayItemType::kDrawRect if item.node_id == wanted => {
                let rect = MapRectToRoot(item.rect, &[state.transform]).unwrap();
                let rect = if clipped {
                    state.clip.map_or(rect, |clip| clip.intersection(rect))
                } else {
                    rect
                };
                if !rect.is_empty() {
                    result.push(rect);
                }
            }
            _ => {}
        }
    }
    assert!(stack.is_empty(), "balanced paint save scopes");
    result
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> PaintRect {
    PaintRect {
        x,
        y,
        width,
        height,
    }
}

fn assert_rect(actual: PaintRect, expected: PaintRect) {
    for (label, actual, expected) in [
        ("x", actual.x, expected.x),
        ("y", actual.y, expected.y),
        ("width", actual.width, expected.width),
        ("height", actual.height, expected.height),
    ] {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{label}: {actual}, expected {expected}"
        );
    }
}

fn assert_draw(page: &Page, name: &str, expected: PaintRect, clipped: bool) {
    let draws = rectangle_draws(
        &page.CurrentPaintArtifact().unwrap(),
        id(page, name),
        clipped,
    );
    assert_eq!(draws.len(), 1, "{name}: {draws:?}");
    assert_rect(draws[0], expected);
}

fn set_attribute(page: &mut Page, name: &str, attribute: &str, value: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id(page, name),
        name: attribute.into(),
        value: value.into(),
        ..Default::default()
    })
    .unwrap();
}

#[test]
fn nested_svg_loads_through_production_page() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            r#"<svg id="outer" width="200" height="100">
                <svg id="inner" x="20" y="10" width="80" height="40">
                    <rect id="shape" width="30" height="15" fill="red"/>
                </svg>
            </svg>"#,
        );
        assert!(native(&page, "outer").IsSVGRoot());
        assert!(!native(&page, "inner").IsSVGRoot());
        assert!(native(&page, "inner").IsSVGContainer());
        assert!(native(&page, "inner").IsSVGViewportContainer());
        let viewport = fragment(&page, "inner");
        assert_eq!(viewport.ViewSize().width, 80.);
        assert_eq!(viewport.ViewSize().height, 40.);
        assert_draw(&page, "shape", rect(20., 10., 30., 15.), true);
    });
}

#[test]
fn rectangle_geometry_helper_preserves_an_ordinary_svg_root() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            r#"<svg id="outer" width="200" height="100" viewBox="0 0 100 50"><rect id="shape" x="10" y="5" width="20" height="10"/></svg>"#,
        );
        assert!(native(&page, "outer").IsSVGRoot());
        assert_draw(&page, "shape", rect(20., 10., 40., 20.), true);
    });
}

#[test]
fn nested_viewbox_applies_none_meet_slice_and_alignment() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (preserve, expected) in [
            ("none", rect(20., 10., 40., 20.)),
            ("xMidYMid meet", rect(40., 10., 20., 20.)),
            ("xMaxYMax meet", rect(60., 10., 20., 20.)),
            ("xMinYMin meet", rect(20., 10., 20., 20.)),
            ("xMidYMid slice", rect(20., -10., 40., 40.)),
        ] {
            let page = fixture(&format!(
                r#"<svg width="200" height="120"><svg x="20" y="10" width="80" height="40" viewBox="10 20 20 20" preserveAspectRatio="{preserve}"><rect id="shape" x="10" y="20" width="10" height="10"/></svg></svg>"#
            ));
            assert_draw(&page, "shape", expected, false);
        }
    });
}

#[test]
fn nested_percentages_use_the_nearest_viewport_user_space() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            r#"<svg id="outer" width="200" height="100" viewBox="0 0 100 50"><svg id="middle" x="10%" y="20%" width="50%" height="50%"><svg id="inner" x="50%" y="50%" width="50%" height="50%"><rect id="shape" width="25" height="12.5"/></svg></svg></svg>"#,
        );
        assert!(native(&page, "middle").IsSVGViewportContainer());
        assert!(native(&page, "inner").IsSVGViewportContainer());
        assert_eq!(fragment(&page, "middle").ViewSize().width, 50.);
        assert_eq!(fragment(&page, "middle").ViewSize().height, 25.);
        assert_eq!(fragment(&page, "inner").ViewSize().width, 25.);
        assert_eq!(fragment(&page, "inner").ViewSize().height, 12.5);
        assert_draw(&page, "shape", rect(70., 45., 50., 25.), false);
        assert_draw(&page, "shape", rect(70., 45., 50., 25.), true);
    });
}

#[test]
fn nested_transform_precedes_viewport_translation_and_viewbox_mapping() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            r#"<svg width="200" height="120"><g transform="translate(3 4)"><svg x="20" y="10" width="80" height="40" viewBox="0 0 40 20" transform="translate(5 7) scale(2)"><rect id="shape" width="10" height="5"/></svg></g></svg>"#,
        );
        assert_draw(&page, "shape", rect(48., 31., 40., 20.), true);
    });
}

#[test]
fn nested_overflow_clip_is_local_and_does_not_leak_to_siblings() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (overflow, expected) in [
            ("hidden", rect(20., 10., 80., 40.)),
            ("visible", rect(10., 5., 100., 60.)),
            ("auto", rect(10., 5., 100., 60.)),
            ("scroll", rect(20., 10., 80., 40.)),
        ] {
            let page = fixture(&format!(
                r#"<svg width="200" height="120"><svg id="inner" x="20" y="10" width="80" height="40" style="overflow:{overflow}"><rect id="shape" x="-10" y="-5" width="100" height="60"/></svg><rect id="sibling" x="130" y="80" width="20" height="10"/></svg>"#
            ));
            assert!(
                fragment(&page, "inner").ViewScrollContainer().is_none(),
                "overflow:{overflow} must not establish CSS scroll state"
            );
            assert_draw(&page, "shape", rect(10., 5., 100., 60.), false);
            assert_draw(&page, "shape", expected, true);
            assert_draw(&page, "sibling", rect(130., 80., 20., 10.), true);
        }
    });
}

#[test]
fn zero_sized_nested_viewports_do_not_paint_descendants() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (width, height) in [("0", "40"), ("80", "0"), ("0", "0")] {
            let page = fixture(&format!(
                r#"<svg width="200" height="120"><svg x="20" y="10" width="{width}" height="{height}" style="overflow:visible"><rect id="shape" width="30" height="15"/></svg><rect id="sibling" x="130" y="80" width="20" height="10"/></svg>"#
            ));
            assert!(rectangle_draws(
                &page.CurrentPaintArtifact().unwrap(),
                id(&page, "shape"),
                true
            )
            .is_empty());
            assert_draw(&page, "sibling", rect(130., 80., 20., 10.), true);
        }
    });
}

#[test]
fn svg_rejects_generated_boxes_and_misplaced_inline_children() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<style>
                svg.icon::before, g::after { content: "ignored" }
                svg.icon::after { display: contents; content: "ignored" }
            </style>
            <svg id="root" class="icon" width="200" height="100">
                <tspan id="invalid">Ignored</tspan>
                <g id="group"><rect id="shape" width="20" height="10"/></g>
                <text id="text" y="40"><tspan id="valid">Visible</tspan></text>
            </svg>"#,
        );
        let registry = browser::CreateLayoutRegistry();
        let _factories = LayoutObjectFactoryScope::new(&registry.objects);
        let invalid = id(&page, "invalid");
        for class in [None, Some("plain"), Some("icon")] {
            if let Some(class) = class {
                set_attribute(&mut page, "root", "class", class);
            }
            assert_eq!(id(&page, "invalid"), invalid);
            let group = native(&page, "group");
            let text = native(&page, "text");
            assert!(std::ptr::eq(native(&page, "root").SlowFirstChild(), group));
            assert!(std::ptr::eq(group.NextSibling(), text));
            assert!(text.NextSibling().is_null());
            assert!(native(&page, "shape").NextSibling().is_null());
            assert!(native(&page, "valid").IsSVGTSpan());
            assert_draw(&page, "shape", rect(0., 0., 20., 10.), true);
        }
    });
}

#[test]
fn svg_inside_foreign_object_is_an_outermost_root_again() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (open, close) in [
            ("", ""),
            ("<div xmlns='http://www.w3.org/1999/xhtml'>", "</div>"),
        ] {
            let page = fixture(&format!(
                r#"<svg id="outer" width="200" height="120"><foreignObject width="120" height="80">{open}<svg id="embedded" width="80" height="40"><svg id="nested" width="20" height="10"><rect id="shape" width="10" height="5"/></svg></svg>{close}</foreignObject></svg>"#
            ));
            assert!(native(&page, "outer").IsSVGRoot());
            assert!(native(&page, "embedded").IsSVGRoot());
            assert!(!native(&page, "embedded").IsSVGViewportContainer());
            assert!(native(&page, "nested").IsSVGViewportContainer());
            assert!(!native(&page, "nested").IsSVGRoot());
        }
    });
}

#[test]
fn changing_nested_geometry_updates_paint_and_keeps_old_artifacts_immutable() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg width="240" height="160"><svg id="inner" x="20" y="10" width="80" height="40" viewBox="0 0 40 20"><rect id="shape" width="10" height="5"/></svg></svg>"#,
        );
        let shape = id(&page, "shape");
        let original = page.CurrentPaintArtifact().unwrap().clone();
        assert_draw(&page, "shape", rect(20., 10., 20., 10.), true);
        set_attribute(&mut page, "inner", "x", "50");
        set_attribute(&mut page, "inner", "y", "30");
        assert_draw(&page, "shape", rect(50., 30., 20., 10.), true);
        set_attribute(&mut page, "inner", "width", "120");
        set_attribute(&mut page, "inner", "height", "60");
        assert_draw(&page, "shape", rect(50., 30., 30., 15.), true);
        set_attribute(&mut page, "inner", "viewBox", "0 0 20 10");
        assert_draw(&page, "shape", rect(50., 30., 60., 30.), true);
        set_attribute(&mut page, "inner", "transform", "translate(5 7)");
        assert_draw(&page, "shape", rect(55., 37., 60., 30.), true);
        set_attribute(&mut page, "inner", "viewBox", "0 0 20 20");
        assert_draw(&page, "shape", rect(85., 37., 30., 15.), true);
        set_attribute(&mut page, "inner", "preserveAspectRatio", "none");
        assert_draw(&page, "shape", rect(55., 37., 60., 15.), true);
        // A superseded artifact is not re-rendered: reused drawings moved into
        // the new artifact (DisplayItemList::AppendByMoving leaves tombstones,
        // paint_controller.cc) and its chunks name the live property nodes,
        // which PrePaint updated in place. Only its identity is retained.
        let _ = shape;
        assert!(!Arc::ptr_eq(&original, &page.CurrentPaintArtifact().unwrap()));
        assert!(native(&page, "inner").IsSVGViewportContainer());
    });
}

#[test]
fn fetched_svg_image_publishes_a_nested_viewport_record() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<img id="image" width="200" height="100" src="fixture.svg">"#,
            Some(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><svg x="20" y="10" width="80" height="40" viewBox="0 0 40 20"><rect width="10" height="5" fill="red"/></svg></svg>"#,
            ),
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        let draw = artifact
            .items
            .iter()
            .find(|item| {
                item.r#type == DisplayItemType::kDrawImageRect && item.node_id == id(&page, "image")
            })
            .expect("fetched SVG is drawn as an image");
        let image = artifact
            .resources
            .as_ref()
            .unwrap()
            .images
            .iter()
            .find(|image| image.id == draw.resource_id)
            .expect("draw has a published image resource");
        let image_resource::PaintImageContent::Document(content) = &image.content else {
            panic!("SVG resource keeps its document-paint recording");
        };
        let key = draw
            .document_image_container_key
            .as_ref()
            .expect("SVG draw container key");
        let record = content
            .exact_record_for(key)
            .expect("current SVG container record");
        let record = paint::artifact::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(record)
        .expect("SVG PaintArtifact record");
        let recording = paint::artifact::DocumentRecordArtifact(record)
            .expect("SVG record keeps its producing PaintArtifact");
        let shape = recording
            .items
            .iter()
            .find(|item| {
                item.r#type == DisplayItemType::kDrawRect
                    && item.color.red == 1.
                    && item.color.green == 0.
                    && item.color.blue == 0.
            })
            .expect("nested red rectangle is recorded");
        let draws = rectangle_draws_in(record.record.ops(), shape.node_id, true);
        assert_eq!(draws.len(), 1);
        assert_rect(draws[0], rect(20., 10., 20., 10.));
    });
}

#[test]
fn nested_viewbox_clip_stays_in_the_viewport_coordinate_system() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(
            r#"<svg width="200" height="120"><svg x="20" y="10" width="80" height="40" viewBox="10 20 20 20" preserveAspectRatio="none"><rect id="shape" width="50" height="50"/></svg></svg>"#,
        );
        assert_draw(&page, "shape", rect(-20., -30., 200., 100.), false);
        assert_draw(&page, "shape", rect(20., 10., 80., 40.), true);
    });
}

#[test]
fn reparenting_svg_reclassifies_root_and_viewport_without_changing_dom_identity() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg id="outer" width="200" height="120"></svg><div id="host"><svg id="moving" x="20" y="10" width="80" height="40"><rect id="shape" width="10" height="5"/></svg></div>"#,
        );
        let moving = id(&page, "moving");
        assert!(native(&page, "moving").IsSVGRoot());
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: id(&page, "outer"),
            child_node_id: moving,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(id(&page, "moving"), moving);
        assert!(native(&page, "moving").IsSVGViewportContainer());
        assert!(!native(&page, "moving").IsSVGRoot());
        assert_draw(&page, "shape", rect(20., 10., 10., 5.), true);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: id(&page, "host"),
            child_node_id: moving,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(id(&page, "moving"), moving);
        assert!(native(&page, "moving").IsSVGRoot());
        assert!(!native(&page, "moving").IsSVGViewportContainer());
    });
}

#[test]
fn empty_nested_viewbox_suppresses_paint_until_valid_geometry_returns() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for view_box in ["0 0 0 20", "0 0 40 0", "0 0 0 0"] {
            let mut page = fixture(&format!(
                r#"<svg width="200" height="120"><svg id="inner" x="20" y="10" width="80" height="40" viewBox="{view_box}" style="overflow:visible"><rect id="shape" width="10" height="5"/></svg></svg>"#
            ));
            assert!(rectangle_draws(
                &page.CurrentPaintArtifact().unwrap(),
                id(&page, "shape"),
                true
            )
            .is_empty());
            set_attribute(&mut page, "inner", "viewBox", "0 0 40 20");
            assert_draw(&page, "shape", rect(20., 10., 20., 10.), true);
        }
    });
}

#[test]
fn retained_overflow_mutation_refreshes_only_the_nested_clip_scope() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg width="200" height="120"><svg id="inner" x="20" y="10" width="80" height="40" style="overflow:hidden"><rect id="shape" x="-10" y="-5" width="100" height="60"/></svg><rect id="sibling" x="130" y="80" width="20" height="10"/></svg>"#,
        );
        for (overflow, expected) in [
            ("hidden", rect(20., 10., 80., 40.)),
            ("visible", rect(10., 5., 100., 60.)),
            ("hidden", rect(20., 10., 80., 40.)),
        ] {
            set_attribute(&mut page, "inner", "style", &format!("overflow:{overflow}"));
            assert_draw(&page, "shape", expected, true);
            assert_draw(&page, "sibling", rect(130., 80., 20., 10.), true);
            assert!(
                fragment(&page, "inner").ViewScrollContainer().is_none(),
                "overflow:{overflow} must not establish CSS scroll state"
            );
        }
    });
}

#[test]
fn svg_relayout_boundary_respects_flex_and_grid_ownership() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        for (display, eligible) in [("block", true), ("flex", false), ("grid", false)] {
            let mut page = fixture(&format!(
                r#"<div id="parent" style="display:{display};width:200px">
                  <svg id="root" style="display:block" width="100%" height="70">
                    <g id="moving"><rect id="box" x="50%" width="10" height="5"/></g>
                  </svg>
                </div>"#
            ));
            let registry = browser::CreateLayoutRegistry();
            let _factories = LayoutObjectFactoryScope::new(&registry.objects);
            assert_eq!(native(&page, "root").IsRelayoutBoundary(), eligible, "{display}");
            set_attribute(&mut page, "moving", "style", "transform:translateX(5px)");
            assert_draw(&page, "box", rect(105., 0., 10., 5.), true);
            let parent_style = format!("display:{display};width:240px");
            set_attribute(&mut page, "parent", "style", &parent_style);
            assert_draw(&page, "box", rect(125., 0., 10., 5.), true);
        }
    });
}

#[test]
fn svg_translation_reuses_clean_groups_but_scale_and_viewport_changes_relayout_them() {
    test_thread::run(|| {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let mut page = fixture(
            r#"<svg id="root" width="200" height="120">
              <g id="moving"><g id="content"><rect id="box" width="10" height="5"/></g></g>
              <g id="sibling"><rect id="relative" x="50%" y="60" width="20%" height="5"/></g>
            </svg>"#,
        );
        let result = |page: &Page, name: &str| {
            let object = native(page, name);
            let group = foundation::DynamicTo::<layout::testing::LayoutBox>(object);
            assert!(object.IsSVGTransformableContainer());
            let group = unsafe { group.as_ref() }.expect("a resident SVG group");
            assert_ne!(group.PhysicalFragmentCount(), 0);
            let result = group.GetLayoutResult(0);
            assert!(!result.is_null());
            result
        };
        let content = result(&page, "content");
        let sibling = result(&page, "sibling");
        assert_draw(&page, "relative", rect(100., 60., 40., 5.), true);

        // A translation changes the group's mapping but leaves the screen
        // scale used by its children unchanged (transform_helper.h:74-94).
        set_attribute(&mut page, "moving", "style", "transform:translate(3px,4px)");
        assert_draw(&page, "box", rect(3., 4., 10., 5.), true);
        assert_eq!(content, result(&page, "content"));
        assert_eq!(sibling, result(&page, "sibling"));

        set_attribute(&mut page, "moving", "style", "transform:scale(2)");
        assert_draw(&page, "box", rect(0., 0., 20., 10.), true);
        assert_ne!(content, result(&page, "content"));
        assert_eq!(sibling, result(&page, "sibling"));

        // The viewport dependency survives a layout that skipped the sibling.
        set_attribute(&mut page, "root", "width", "240");
        let registry = browser::CreateLayoutRegistry();
        let _factories = LayoutObjectFactoryScope::new(&registry.objects);
        let bounds = native(&page, "relative").ObjectBoundingBox();
        assert_eq!((bounds.x(), bounds.width()), (120., 48.));
        assert_draw(&page, "relative", rect(120., 60., 48., 5.), true);
        assert_ne!(sibling, result(&page, "sibling"));
    });
}

#[test]
fn svg_group_tracks_its_own_view_box_transform_dependencies() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg id="root" width="200" height="120">
              <g id="percent" style="transform:translateX(50%)"/>
              <g id="independent" style="translate:25% 0"/>
              <g id="origin" style="transform-origin:50% 0;transform:scale(2)"/>
              <g id="fixed" style="transform-origin:50% 0;transform:translateX(10px)"/>
            </svg>"#,
        );
        let check = |page: &Page, width: f64| {
            let registry = browser::CreateLayoutRegistry();
            let _factories = LayoutObjectFactoryScope::new(&registry.objects);
            for (name, x, dependent) in [
                ("percent", 0.5 * width, true),
                ("independent", 0.25 * width, true),
                ("origin", -0.5 * width, true),
                ("fixed", 10., false),
            ] {
                let group = native(page, name);
                assert_eq!(group.HasViewportDependence(), dependent, "{name}");
                assert_eq!(group.LocalToSVGParentTransform().E(), x, "{name}");
            }
        };
        check(&page, 200.);
        set_attribute(&mut page, "root", "width", "240");
        check(&page, 240.);
    });
}

#[test]
fn retained_css_transforms_update_svg_group_and_nested_viewport_geometry() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg width="200" height="120"><g id="group"><svg id="inner" x="20" y="10" width="80" height="40" viewBox="0 0 40 20"><rect id="shape" width="10" height="5"/></svg></g></svg>"#,
        );
        assert_draw(&page, "shape", rect(20., 10., 20., 10.), true);
        set_attribute(&mut page, "group", "style", "transform:translate(3px,4px)");
        assert_draw(&page, "shape", rect(23., 14., 20., 10.), true);
        set_attribute(
            &mut page,
            "inner",
            "style",
            "transform:translate(5px,7px) scale(2)",
        );
        assert_draw(&page, "shape", rect(48., 31., 40., 20.), true);
        set_attribute(
            &mut page,
            "group",
            "style",
            "transform:translate(11px,13px)",
        );
        assert_draw(&page, "shape", rect(56., 40., 40., 20.), true);
        set_attribute(&mut page, "inner", "style", "transform:none");
        assert_draw(&page, "shape", rect(31., 23., 20., 10.), true);
    });
}

#[test]
fn unsupported_nested_geometry_reports_explicit_layout_errors() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        // Motion-path and fill-box/stroke-box transforms are translated
        // (svg_viewport::LocalTransform, transform_helper.cc:102-167), so
        // only the untranslated length resolution remains an explicit gap.
        for (attributes, expected) in [
            ("width='2em' height='40'", "SVG viewport contextual/calculated or invalid length"),
        ] {
            let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _page = fixture(&format!(r#"<svg width="200" height="120"><svg {attributes}><rect width="10" height="5"/></svg></svg>"#));
            })).expect_err("unsupported SVG geometry must fail explicitly");
            let error = failure.downcast_ref::<foundation::UnsupportedLayout>().expect("typed UnsupportedLayout, not an unrelated invariant panic");
            assert!(error.to_string().contains(expected), "{error}");
        }
    });
}

#[test]
fn inline_svg_root_resize_does_not_reuse_an_image_container_override() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(
            r#"<svg id="outer" width="40" height="80"><svg x="50%" y="50%" width="50%" height="50%"><rect id="shape" width="10" height="10"/></svg></svg>"#,
        );
        assert_draw(&page, "shape", rect(20., 40., 10., 10.), true);
        set_attribute(&mut page, "outer", "width", "80");
        set_attribute(&mut page, "outer", "height", "160");
        assert_draw(&page, "shape", rect(40., 80., 10., 10.), true);
    });
}
