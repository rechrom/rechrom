//! Document-owned SVG clip resources survive canonical style and frame updates.
use style::testing::StyleEngineTesting as _;
use layout::lifecycle::PaintInputScope as _;
mod support;
use support::test_thread;
use dom::DOMLayoutMutations;

use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::{
    result::{FragmentPaintData, PaintFragmentCursor, LayoutResultHandle},
    values::FontFace,
    testing::{LayoutObject, LayoutObjectFactoryScope},
};
use paint::artifact::PaintArtifact;
use std::{cell::RefCell, io, rc::Rc};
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
        family: "SvgPaintOwnershipFixture".into(),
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
    page.Open("https://svg-paint-ownership.test/", 16384, 4096)
        .unwrap();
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
    let mut stack = vec![doc.Root()];
    while let Some(index) = stack.pop() {
        let node = doc.Node(index);
        if node
            .FindAttribute("id")
            .is_some_and(|attribute| attribute.value == name)
        {
            return node.Id();
        }
        stack.extend(node.Children().iter().rev().copied());
    }
    panic!("missing DOM node {name}")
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
            node.Children()
                .into_iter()
                .find_map(|child| find(child, wanted))
        }
    }
    find(PaintFragmentCursor::FromHandle(handle), wanted).map(PaintFragmentCursor::PaintData)
}

fn fragment<'a>(page: &'a Page, name: &str) -> &'a FragmentPaintData {
    find_fragment(&Box::leak(Box::new(page.CurrentFrame().unwrap())).fragments, id(page, name))
        .unwrap_or_else(|| panic!("missing published fragment {name}"))
}

/// The `clip-path` of `name`'s published fragment with its
/// LayoutSVGResourceClipper content bound (ClipPathClipper's resource
/// lookup), read under the Page's Document lease.
fn clip(page: &Page, name: &str) -> Option<layout::values::ClipPathPaint> {
    let wanted = id(page, name);
    let _lease = page.LeaseLayoutDocument();
    find_fragment(&page.CurrentFrame().unwrap().fragments, wanted)
        .unwrap_or_else(|| panic!("missing published fragment {name}"))
        .ClipPath()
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

fn pixels(page: &Page, artifact: &std::sync::Arc<PaintArtifact>) -> Vec<u32> {
    let mut result = vec![0; 320 * 240];
    page.PaintArtifactInto(
        artifact,
        320,
        240,
        1.0,
        &mut result,
        software_renderer::PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    result
}

const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><clipPath id="clip"><rect id="geometry" width="30" height="40" fill="red"/></clipPath><g id="target" clip-path="url(#clip)"><rect width="60" height="60" fill="blue"/></g></svg>"##;

#[test]
fn canonical_clip_reference_retains_document_resource() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let p = fixture(CLIPPED);
        let clip = clip(&p, "target").expect("canonical clip");
        assert!(
            clip.reference_graph.is_some(),
            "canonical reference lost document resource"
        );
        let actual = pixels(&p, &p.CurrentPaintArtifact().unwrap());
        assert_eq!(actual[20 * 320 + 20].to_ne_bytes(), [0, 0, 255, 255]);
        assert_eq!(actual[20 * 320 + 40].to_ne_bytes(), [255, 255, 255, 255]);
    });
}

#[test]
fn unreferenced_clip_definition_has_no_ordinary_pixels() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><clipPath id="unused"><rect id="geometry" width="40" height="40" fill="red"/></clipPath><rect x="50" y="50" width="10" height="10" fill="blue"/></svg>"##,
        );
        assert!(
            native(&p, "geometry").IsSVGChild(),
            "resource descendants retain native layout"
        );
        let actual = pixels(&p, &p.CurrentPaintArtifact().unwrap());
        assert_eq!(actual[20 * 320 + 20].to_ne_bytes(), [255, 255, 255, 255]);
        assert_eq!(actual[55 * 320 + 55].to_ne_bytes(), [0, 0, 255, 255]);
    });
}

fn current_pixels(page: &Page) -> Vec<u32> {
    pixels(page, &page.CurrentPaintArtifact().unwrap())
}
fn pixel(values: &[u32], x: usize, y: usize) -> [u8; 4] {
    values[y * 320 + x].to_ne_bytes()
}
fn animate(page: &mut Page, name: &str, declarations: &str, time: f64) {
    page.TickAnimations(animation::AnimationTick {
        monotonic_time: time,
        samples: vec![animation::AnimationStyleSample {
            node_id: id(page, name),
            effect_id: 7,
            declarations: style::ParseCSSDeclarationList(declarations),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap();
}

#[test]
fn resource_mutations_refresh_unchanged_consumers_and_keep_old_frames() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(CLIPPED);
        // A superseded PaintArtifact is not replayed after a repaint: its
        // cached items moved into the new artifact as tombstones
        // (paint_controller.cc:283-286,752-790; display_item_list.h:197-232)
        // and its chunks name the live, in-place-updated property nodes.
        let graph = clip(&p, "target").unwrap().reference_graph.unwrap();
        set_attribute(&mut p, "geometry", "width", "50");
        assert_eq!(pixel(&current_pixels(&p), 40, 20), [0, 0, 255, 255]);
        assert!(!std::sync::Arc::ptr_eq(
            &graph,
            &clip(&p, "target").unwrap().reference_graph.unwrap()
        ));
        set_attribute(&mut p, "clip", "id", "renamed");
        assert!(
            clip(&p, "target").is_none(),
            "missing resource is no clip"
        );
        assert_eq!(pixel(&current_pixels(&p), 55, 55), [0, 0, 255, 255]);
        set_attribute(&mut p, "renamed", "id", "clip");
        assert_eq!(pixel(&current_pixels(&p), 55, 55), [255, 255, 255, 255]);
        page_replace_children(
            &mut p,
            "clip",
            r#"<rect id="replacement" width="10" height="10"/>"#,
        );
        assert_eq!(pixel(&current_pixels(&p), 5, 5), [0, 0, 255, 255]);
        assert_eq!(pixel(&current_pixels(&p), 20, 20), [255, 255, 255, 255]);
    });
}

fn page_replace_children(page: &mut Page, name: &str, markup: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetInnerHTML,
        target_node_id: id(page, name),
        value: markup.into(),
        ..Default::default()
    })
    .unwrap();
}

#[test]
fn valid_empty_missing_wrong_kind_and_fetched_clip_are_distinct() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(CLIPPED);
        page_replace_children(&mut p, "clip", "");
        let bound = clip(&p, "target").unwrap();
        assert!(bound.reference_graph.as_ref().unwrap().children.is_empty());
        assert_eq!(pixel(&current_pixels(&p), 20, 20), [255, 255, 255, 255]);
        set_attribute(&mut p, "clip", "id", "unused");
        assert!(clip(&p, "target").is_none());
        assert_eq!(pixel(&current_pixels(&p), 20, 20), [0, 0, 255, 255]);
        let p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><defs><rect id="clip"/><clipPath id="clip"><rect width="10" height="10"/></clipPath></defs><rect id="target" width="60" height="60" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        assert!(
            clip(&p, "target").is_none(),
            "first ID wins before resource type check"
        );
        assert_eq!(pixel(&current_pixels(&p), 20, 20), [0, 0, 255, 255]);
        let inline = fixture(CLIPPED);
        let fetched = page_fixture(r#"<img src="fixture.svg">"#, Some(CLIPPED));
        assert_eq!(pixel(&current_pixels(&inline), 20, 20), [0, 0, 255, 255]);
        assert_eq!(current_pixels(&inline), current_pixels(&fetched));
    });
}

#[test]
fn paint_only_animation_preserves_resource_binding_and_old_artifact() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(CLIPPED);
        let before = current_pixels(&p);
        let graph = clip(&p, "target").unwrap().reference_graph.unwrap();
        animate(&mut p, "target", "opacity:0.5", 1.0);
        assert_eq!(fragment(&p, "target").Style().unwrap().Opacity(), 0.5);
        let current = clip(&p, "target").unwrap().reference_graph.unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&graph, &current),
            "unchanged resource binding should stay retained"
        );
        let after = current_pixels(&p);
        assert_eq!(pixel(&after, 40, 20), [255, 255, 255, 255]);
        assert_ne!(pixel(&after, 20, 20), pixel(&before, 20, 20));
        // The animation updated the live EffectPaintPropertyNode in place
        // (EffectPaintPropertyNode::Update); the superseded artifact names the
        // same node, so it is not replayed as the pre-animation frame.
        animate(&mut p, "target", "opacity:1", 2.0);
        assert_eq!(current_pixels(&p), before);
    });
}

#[test]
fn resource_units_transforms_visibility_and_use_target_refresh() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><defs><rect id="source" width="20" height="40"/><rect id="other" width="40" height="20"/></defs><clipPath id="clip"><use id="instance" href="#source"/></clipPath><rect id="target" width="80" height="80" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        assert_eq!(pixel(&current_pixels(&p), 10, 30), [0, 0, 255, 255]);
        set_attribute(&mut p, "instance", "href", "#other");
        assert_eq!(pixel(&current_pixels(&p), 10, 30), [255, 255, 255, 255]);
        assert_eq!(pixel(&current_pixels(&p), 30, 10), [0, 0, 255, 255]);
        set_attribute(&mut p, "instance", "transform", "translate(20 20)");
        assert_eq!(pixel(&current_pixels(&p), 30, 30), [0, 0, 255, 255]);
        set_attribute(&mut p, "instance", "style", "transform:none");
        set_attribute(&mut p, "other", "style", "visibility:hidden");
        assert_eq!(pixel(&current_pixels(&p), 30, 30), [255, 255, 255, 255]);
        set_attribute(&mut p, "other", "style", "visibility:visible");
        assert_eq!(pixel(&current_pixels(&p), 30, 10), [0, 0, 255, 255]);
        let p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><clipPath id="clip" clipPathUnits="objectBoundingBox"><rect width=".5" height="1"/></clipPath><rect id="target" x="10" y="10" width="60" height="40" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        assert_eq!(pixel(&current_pixels(&p), 20, 20), [0, 0, 255, 255]);
        assert_eq!(pixel(&current_pixels(&p), 50, 20), [255, 255, 255, 255]);
    });
}

#[test]
fn canonical_inherited_reference_keeps_originating_scope_across_shadow_root() {
    test_thread::run(|| {
        use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMShadowRootMode};
        use layout::values::SvgClipGeometry;
        use layout::LayoutEngine;
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(
            r##"<!doctype html><body><svg width="1" height="1"><defs><clipPath id="clip"><rect width="40" height="40"/></clipPath></defs></svg><div id="host" style="width:80px;height:80px;clip-path:url(#clip)"></div>"##,
        );
        let document = owner.GetDocumentMut();
        let host = (0..document.NodeCount())
            .find(|&i| {
                document
                    .Node(i)
                    .FindAttribute("id")
                    .is_some_and(|attr| attr.value == "host")
            })
            .unwrap();
        let document_scope = document.SVGResourceScope(host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        fn add(
            document: &mut dom::Document,
            parent: usize,
            tag: &str,
            attrs: &[(&str, &str)],
        ) -> usize {
            let node = document.CreateElement(
                DOMNamespace::kSVG,
                tag.into(),
                attrs
                    .iter()
                    .map(|(name, value)| DOMAttribute {
                        local_name: (*name).into(),
                        value: (*value).into(),
                        ..Default::default()
                    })
                    .collect(),
            );
            document.AppendChild(parent, node);
            node
        }
        let svg = add(
            document,
            shadow,
            "svg",
            &[
                ("width", "80"),
                ("height", "80"),
                ("style", "clip-path:inherit"),
            ],
        );
        let clip = add(document, svg, "clipPath", &[("id", "clip")]);
        add(document, clip, "rect", &[("width", "10"), ("height", "10")]);
        let own = add(
            document,
            svg,
            "rect",
            &[
                ("width", "60"),
                ("height", "60"),
                ("clip-path", "url(#clip)"),
            ],
        );
        let inherited = add(
            document,
            svg,
            "rect",
            &[
                ("width", "60"),
                ("height", "60"),
                ("style", "clip-path:inherit"),
            ],
        );
        let own_id = document.Node(own).Id();
        let inherited_id = document.Node(inherited).Id();
        let shadow_scope = document.SVGResourceScope(own);
        let mut style_engine = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        style_engine
            .RecalcStyleForDocument(&mut owner)
            .unwrap();
        let registry = browser::CreateLayoutRegistry();
        let mut engine = LayoutEngine::new(&registry);
        support::layout_environment::ApplyFixtureEnvironment(
            &mut engine,
            owner.GetDocument(),
            &browser::CreatePageHostEnvironment(320, 240),
        );
        owner.EmitLayoutMutations(&Default::default(), |document, mutation| {
            !engine.UpdateTree(document, mutation).is_empty()
        });
        {
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            engine.Layout();
            engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
        }
        // The live LayoutSVGResourceClippers resolve each reference against
        // the client's TreeScope through the leased Document.
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        let fragments = &engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let own_clip = find_fragment(fragments, own_id)
            .unwrap()
            .ClipPath()
            .unwrap();
        let inherited_clip = find_fragment(fragments, inherited_id)
            .unwrap()
            .ClipPath()
            .unwrap();
        assert_eq!(own_clip.reference_scope, Some(shadow_scope));
        assert_eq!(inherited_clip.reference_scope, Some(document_scope));
        let width = |clip: &layout::values::ClipPathPaint| match clip
            .reference_graph
            .as_ref()
            .unwrap()
            .children[0]
            .geometry
            .as_ref()
            .unwrap()
        {
            SvgClipGeometry::kRect { width, .. } => width.value,
            _ => panic!("expected rectangle"),
        };
        assert_eq!(width(&own_clip), 10.0);
        assert_eq!(width(&inherited_clip), 40.0);
    });
}

#[test]
fn percentage_resource_uses_its_viewport_and_bbox_transform_order() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(
            r##"<svg id="viewport" xmlns="http://www.w3.org/2000/svg" width="100" height="120"><clipPath id="clip"><rect width="50%" height="100%"/></clipPath><rect id="target" width="80" height="40" fill="blue" clip-path="url(#clip)"/><rect id="second" y="60" width="40" height="40" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        let resource_width = clip(&p, "target").unwrap().reference_viewport.unwrap().width;
        // Native SVG viewport dimensions are quantized to LayoutUnit (1/64px).
        assert!((resource_width - 100.0).abs() <= 1.0 / 64.0);
        assert_eq!(
            resource_width,
            clip(&p, "second").unwrap().reference_viewport.unwrap().width
        );
        let actual = current_pixels(&p);
        assert_eq!(pixel(&actual, 45, 20), [0, 0, 255, 255]);
        assert_eq!(pixel(&actual, 55, 20), [255, 255, 255, 255]);
        assert_eq!(pixel(&actual, 35, 75), [0, 0, 255, 255]);
        set_attribute(&mut p, "viewport", "width", "120");
        let resource_width = clip(&p, "target").unwrap().reference_viewport.unwrap().width;
        assert!((resource_width - 120.0).abs() <= 1.0 / 64.0);
        assert_eq!(pixel(&current_pixels(&p), 55, 20), [0, 0, 255, 255]);
        let p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><clipPath id="clip" clipPathUnits="objectBoundingBox" transform="translate(10 0)"><rect width=".5" height="1"/></clipPath><rect id="target" width="60" height="40" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        let actual = current_pixels(&p);
        assert_eq!(pixel(&actual, 5, 20), [255, 255, 255, 255]);
        assert_eq!(pixel(&actual, 20, 20), [0, 0, 255, 255]);
        assert_eq!(pixel(&actual, 45, 20), [255, 255, 255, 255]);
    });
}

#[test]
fn canonical_css_geometry_and_zoomed_clip_translation_refresh() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut p = fixture(
            r##"<svg xmlns="http://www.w3.org/2000/svg" style="zoom:2" width="80" height="80"><clipPath id="clip"><rect id="geometry" width="20" height="20" transform="translate(10 0)"/></clipPath><rect id="target" width="60" height="40" fill="blue" clip-path="url(#clip)"/></svg>"##,
        );
        let actual = current_pixels(&p);
        assert_eq!(pixel(&actual, 15, 15), [255, 255, 255, 255]);
        assert_eq!(pixel(&actual, 25, 15), [0, 0, 255, 255]);
        assert_eq!(pixel(&actual, 65, 15), [255, 255, 255, 255]);
        set_attribute(&mut p, "geometry", "style", "width:30px;transform:none");
        let actual = current_pixels(&p);
        assert_eq!(pixel(&actual, 5, 15), [0, 0, 255, 255]);
        assert_eq!(pixel(&actual, 55, 15), [0, 0, 255, 255]);
        assert_eq!(pixel(&actual, 65, 15), [255, 255, 255, 255]);
    });
}

#[test]
fn foundation_asset_inline_and_fetched_retains_real_clip_content() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let asset = r###"<svg xmlns="http://www.w3.org/2000/svg" width="42" height="42" viewBox="-1 -1 1026 1026" id="Wikimedia-logo_black"><clipPath id="ga"><path d="m0-33 471 471v363h82V438l471-471v1057H0" /></clipPath><g clip-path="url(#ga)"><path d="M511 224a288 288 0 1 0 2 0" /><path fill="none" stroke="#000" stroke-width="116" d="M511 102a410 410 0 1 0 2 0" /></g><path d="M511 28a158 158 0 1 0 2 0z" /></svg>"###;
        let inline = fixture(asset);
        let fetched = page_fixture(r#"<img src="fixture.svg">"#, Some(asset));
        // Keep this lifecycle regression focused on the resource's solid
        // regions. svg_edge_raster separately requires exact inline/fetched
        // pixels through record lowering, clip raster and final composition.
        // Verify the resource's semantically solid regions in both routes:
        // head/body/outer ring survive, the central clip slot stays empty,
        // and the definition never paints the surrounding canvas.
        for actual in [current_pixels(&inline), current_pixels(&fetched)] {
            for (x, y) in [(21, 7), (5, 20), (18, 29), (25, 28), (21, 38)] {
                assert_eq!(pixel(&actual, x, y), [0, 0, 0, 255]);
            }
            for (x, y) in [(1, 1), (21, 18), (21, 27), (10, 5)] {
                assert_eq!(pixel(&actual, x, y), [255, 255, 255, 255]);
            }
            let dark = actual
                .iter()
                .filter(|pixel| {
                    let p = pixel.to_ne_bytes();
                    p[0] < 100 && p[1] < 100 && p[2] < 100 && p[3] == 255
                })
                .count();
            assert!(dark > 200, "the Foundation body must not be blank: {dark}");
        }
    });
}

#[test]
fn html_paint_input_updates_retain_text_geometry_fonts_and_clip_resource() {
    test_thread::run(|| {
        use layout::LayoutEngine;
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(&format!(
            "<!doctype html><body style='margin:0'><div id='label' style='color:red'>label</div>{CLIPPED}"
        ));
        let registry = browser::CreateLayoutRegistry();
        let mut engine = LayoutEngine::new(&registry);
        let mut constraints = browser::CreatePageHostEnvironment(320, 240);
        constraints.fonts = vec![FontFace {
            family: "SvgPaintOwnershipFixture".into(),
            bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }]
        .into();
        let mut styles = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        styles
            .RecalcStyleForDocument(&mut owner)
            .unwrap();
        support::layout_environment::ApplyFixtureEnvironment(&mut engine, owner.GetDocument(), &constraints);
        owner.EmitLayoutMutations(&Default::default(), |document, m| !engine.UpdateTree(document, m).is_empty());
        {
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            engine.Layout();
            engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
        }
        owner.DidCommitPaint();
        let old = engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let index = |owner: &dom::DOM, name: &str| {
            (0..owner.GetDocument().NodeCount())
                .find(|&i| {
                    owner
                        .GetDocument()
                        .Node(i)
                        .FindAttribute("id")
                        .is_some_and(|a| a.value == name)
                })
                .unwrap()
        };
        let label = index(&owner, "label");
        let target_id = owner.GetDocument().Node(index(&owner, "target")).Id();
        let clip_graph = {
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            find_fragment(&old, target_id)
                .unwrap()
                .ClipPath()
                .unwrap()
                .reference_graph
                .unwrap()
        };
        let label_id = owner.GetDocument().Node(label).Id();
        let text_id = owner
            .GetDocument()
            .Node(owner.GetDocument().Node(label).Children()[0])
            .Id();
        let glyphs = find_fragment(&old, text_id)
            .unwrap()
            .paint
            .glyph_runs
            .clone();
        let label_root = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root();
        let mut object = label_root as *const LayoutObject;
        while unsafe { &*object }.OwnerNodeIdDefault() as u64 != label_id {
            object = unsafe { &*object }.NextInPreOrder(label_root);
            assert!(!object.is_null());
        }
        let bound_font = unsafe { &*object }.StyleRef().FontBinding();
        assert!(bound_font.GetNonNull().is_some());
        owner.GetDocumentMut().SetAttribute(
            label,
            dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "color:blue".into(),
                ..Default::default()
            },
        );
        styles
            .RecalcStyleForDocument(&mut owner)
            .unwrap();
        assert!(owner.EmitPaintInputs(label_id, &Default::default(), |document, m| !engine.UpdateTree(document, m).is_empty()));
        assert!(engine.UpdateFrame(layout::mutation::FrameUpdate::PaintInputs(owner.GetDocument(), layout::lifecycle::PrePaintInputUpdate::PendingNodes)).paint);
        let current = &engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let text = find_fragment(current, text_id).unwrap();
        {
            let style = text.Style().unwrap();
            let (red, _, blue) = style.ResolvedColor(style.Color(), None).ToSRGB();
            assert_eq!(blue, 1.0);
            assert_eq!(red, 0.0);
        }
        assert!(text.paint.glyph_runs == glyphs);
        assert_eq!(
            text.ViewFragmentInstanceId(),
            find_fragment(&old, text_id).unwrap().ViewFragmentInstanceId()
        );
        assert!(unsafe { &*object }.StyleRef().FontBinding() == bound_font);
        owner.GetDocumentMut().SetAttribute(
            label,
            dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "color:blue;text-decoration:underline".into(),
                ..Default::default()
            },
        );
        styles
            .RecalcStyleForDocument(&mut owner)
            .unwrap();
        assert!(owner.EmitPaintInputs(label_id, &Default::default(), |document, m| !engine.UpdateTree(document, m).is_empty()));
        assert!(engine.UpdateFrame(layout::mutation::FrameUpdate::PaintInputs(owner.GetDocument(), layout::lifecycle::PrePaintInputUpdate::PendingNodes)).paint);
        let retained = engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let text = find_fragment(&retained, text_id).unwrap();
        assert!(
            text.Style().unwrap().HasAppliedTextDecorations()
        );
        assert!(text.paint.glyph_runs == glyphs);
        assert!(engine.UpdateFrame(layout::mutation::FrameUpdate::PaintInputs(owner.GetDocument(), layout::lifecycle::PrePaintInputUpdate::Document)).paint);
        let published = engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let exported = find_fragment(&published, text_id).unwrap();
        assert!(
            exported.paint.SourceStyle().map(|style| style as *const _)
                == text.paint.SourceStyle().map(|style| style as *const _)
        );
        assert_eq!(
            exported.paint.self_ink_overflow,
            text.paint.self_ink_overflow
        );
        assert_eq!(exported.paint.ink_overflow, text.paint.ink_overflow);
        assert!(exported.paint.glyph_runs == text.paint.glyph_runs);
        // Unrelated HTML paint-input updates leave the LayoutSVGResourceClipper
        // cache alone: its clients keep sharing the same content.
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        let current_graph = find_fragment(&engine.WithPaintInput(|input| input.Handle().clone()).unwrap(), target_id)
            .unwrap()
            .ClipPath()
            .unwrap()
            .reference_graph
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(&clip_graph, &current_graph));
    });
}

/// LayoutSVGResourceFilter data, read through a filter client
/// (SVGElementResourceClient::UpdateFilterData) instead of a document-wide
/// filter inventory.
mod resource_filter_data {
    use super::*;
    use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMShadowRootMode};
    use layout::values::{SvgFilterGraph, SvgFilterInput, SvgFilterPrimitiveKind, SvgLightSource, SvgTransferFunction};
    use std::sync::Arc;

    fn element(
        owner: &mut dom::DOM,
        parent: Option<usize>,
        tag: &str,
        id: &str,
        dx: Option<&str>,
        href: Option<&str>,
    ) -> usize {
        let document = owner.GetDocumentMut();
        let node = document.CreateElementDefault(DOMNamespace::kSVG, tag.into());
        for (name, value) in [("id", Some(id)), ("dx", dx), ("href", href)] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                document.SetAttribute(
                    node,
                    DOMAttribute {
                        local_name: name.into(),
                        value: value.into(),
                        ..Default::default()
                    },
                );
            }
        }
        if let Some(parent) = parent {
            document.AppendChild(parent, node);
        }
        node
    }
    fn set_dom_attribute(owner: &mut dom::DOM, node: usize, name: &str, value: &str) {
        owner.GetDocumentMut().SetAttribute(
            node,
            DOMAttribute {
                local_name: name.into(),
                value: value.into(),
                ..Default::default()
            },
        );
    }
    /// A rect in `parent` whose `filter: url(#filter)` makes it a client of
    /// that LayoutSVGResourceFilter.
    fn client(owner: &mut dom::DOM, parent: usize, filter: &str) -> u64 {
        let node = element(owner, Some(parent), "rect", "", None, None);
        set_dom_attribute(owner, node, "width", "10");
        set_dom_attribute(owner, node, "height", "10");
        set_dom_attribute(owner, node, "filter", &format!("url(#{filter})"));
        owner.GetDocument().Node(node).Id()
    }
    /// The filter data bound to `client`'s `filter: url()` after a full style
    /// and layout update; None when the reference names no filter.
    fn filter_data(owner: &mut dom::DOM, client: u64) -> Option<Arc<SvgFilterGraph>> {
        use layout::LayoutEngine;
        let inputs = std::rc::Rc::new(style::embedder::StyleEnvironment::default());
        inputs.SetMedia(style::media_queries::media_values_cached::MediaValuesCachedData {
            viewport_width: 320.,
            viewport_height: 240.,
            ..Default::default()
        });
        let mut style = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), owner, inputs, Default::default());
        style.RecalcStyleForDocument(owner).unwrap();
        let registry = browser::CreateLayoutRegistry();
        let mut layout = LayoutEngine::new(&registry);
        support::layout_environment::ApplyFixtureEnvironment(
            &mut layout,
            owner.GetDocument(),
            &browser::CreatePageHostEnvironment(320, 240),
        );
        owner.EmitLayoutMutations(&Default::default(), |document, mutation| {
            !layout.UpdateTree(document, mutation).is_empty()
        });
        {
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            layout.Layout();
            layout.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
        }
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        find_fragment(&layout.WithPaintInput(|input| input.Handle().clone()).unwrap(), client)
            .expect("filter client fragment")
            .FilterOperations(None)
            .into_iter()
            .find_map(|filter| filter.reference_graph)
    }
    fn first_offset(owner: &mut dom::DOM, client: u64) -> f64 {
        let graph = filter_data(owner, client).expect("bound filter data");
        assert!(graph.unsupported.is_none(), "{:?}", graph.unsupported);
        match graph.primitives[0].kind {
            SvgFilterPrimitiveKind::kOffset { dx, .. } => dx,
            _ => panic!("expected offset primitive"),
        }
    }
    #[test]
    fn filter_lengths_keep_specified_initials_and_absolute_units() {
        test_thread::run(|| {
            let _heap = foundation::LayoutHeapScope::new();
            let mut owner = dom::DOM::new();
            let root = owner.GetDocument().Root();
            let svg = element(&mut owner, Some(root), "svg", "", None, None);
            let filter = element(&mut owner, Some(svg), "filter", "lengths", None, None);
            // SVGFilterBuilder skips direct SVG children whose runtime type is
            // not SVGFilterPrimitiveStandardAttributes, even when their tag
            // happens to start with `fe`.
            element(&mut owner, Some(filter), "feMergeNode", "", None, None);
            element(&mut owner, Some(filter), "feWhatever", "", None, None);
            let primitive = element(&mut owner, Some(filter), "feOffset", "", Some("1"), None);
            for (node, name, value) in [
                (filter, "x", "invalid"),
                (filter, "y", "2.54cm"),
                (filter, "width", "50%"),
                (filter, "height", "12PX"),
                (primitive, "x", "invalid"),
                (primitive, "width", "invalid"),
                (primitive, "in", " SourceAlpha "),
            ] {
                set_dom_attribute(&mut owner, node, name, value);
            }
            let relative = element(&mut owner, Some(svg), "filter", "relative", None, None);
            set_dom_attribute(&mut owner, relative, "x", "1em");
            let drop_filter = element(&mut owner, Some(svg), "filter", "drop", None, None);
            let drop_shadow = element(
                &mut owner,
                Some(drop_filter),
                "feDropShadow",
                "",
                None,
                None,
            );
            for (name, value) in [
                ("stdDeviation", "-1 3"),
                ("flood-color", "#204060"),
                ("flood-opacity", ".5"),
            ] {
                set_dom_attribute(&mut owner, drop_shadow, name, value);
            }
            let lengths_client = client(&mut owner, svg, "lengths");
            let relative_client = client(&mut owner, svg, "relative");
            let drop_client = client(&mut owner, svg, "drop");
            let graph = filter_data(&mut owner, lengths_client).unwrap();
            assert!(graph.unsupported.is_none(), "{:?}", graph.unsupported);
            assert_eq!(graph.region.x.as_ref().unwrap().value, -10.0);
            assert!(graph.region.x.as_ref().unwrap().percentage);
            assert!((graph.region.y.as_ref().unwrap().value - 96.0).abs() < 0.0001);
            assert!(!graph.region.y.as_ref().unwrap().percentage);
            assert_eq!(graph.region.width.as_ref().unwrap().value, 50.0);
            assert!(graph.region.width.as_ref().unwrap().percentage);
            assert_eq!(graph.region.height.as_ref().unwrap().value, 12.0);
            assert!(!graph.region.height.as_ref().unwrap().percentage);
            assert_eq!(graph.primitives[0].region.x.as_ref().unwrap().value, 0.0);
            assert!(graph.primitives[0].region.x.as_ref().unwrap().percentage);
            assert_eq!(graph.primitives[0].region.width.as_ref().unwrap().value, 100.0);
            assert!(graph.primitives[0].region.width.as_ref().unwrap().percentage);
            assert_eq!(
                graph.primitives[0].input,
                SvgFilterInput::kNamed(" SourceAlpha ".into())
            );
            let relative = filter_data(&mut owner, relative_client).unwrap();
            // SVGLength::ConvertToLength resolves font-relative units against
            // the <filter> element's own style (svg_length.cc:140-150).
            assert!(relative.unsupported.is_none(), "{:?}", relative.unsupported);
            let x = relative.region.x.as_ref().unwrap();
            assert!(!x.percentage && x.calculated.is_none());
            assert!(x.value > 0.0);
            let drop = filter_data(&mut owner, drop_client).unwrap();
            assert!(drop.unsupported.is_none(), "{:?}", drop.unsupported);
            match drop.primitives[0].kind {
                SvgFilterPrimitiveKind::kDropShadow {
                    sigma_x,
                    sigma_y,
                    dx,
                    dy,
                    color,
                } => {
                    assert_eq!((sigma_x, sigma_y, dx, dy), (0.0, 3.0, 2.0, 2.0));
                    assert!((color.red - 32.0 / 255.0).abs() < 0.0001);
                    assert!((color.green - 64.0 / 255.0).abs() < 0.0001);
                    assert!((color.blue - 96.0 / 255.0).abs() < 0.0001);
                    assert!((color.alpha - 0.5).abs() < 0.0001);
                }
                _ => panic!("expected drop-shadow primitive"),
            }
        });
    }
    #[test]
    fn nested_filter_entities_require_the_svg_runtime_type() {
        test_thread::run(|| {
            let _heap = foundation::LayoutHeapScope::new();
            let mut owner = dom::DOM::new();
            let root = owner.GetDocument().Root();
            let svg = element(&mut owner, Some(root), "svg", "", None, None);
            let filter = element(
                &mut owner,
                Some(svg),
                "filter",
                "typed-children",
                None,
                None,
            );

            let merge = element(&mut owner, Some(filter), "feMerge", "", None, None);
            let foreign_merge_node = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "feMergeNode".into());
            set_dom_attribute(&mut owner, foreign_merge_node, "in", "SourceAlpha");
            owner
                .GetDocumentMut()
                .AppendChild(merge, foreign_merge_node);
            let merge_node = element(&mut owner, Some(merge), "feMergeNode", "", None, None);
            set_dom_attribute(&mut owner, merge_node, "in", "SourceGraphic");

            let transfer = element(
                &mut owner,
                Some(filter),
                "feComponentTransfer",
                "",
                None,
                None,
            );
            let function = element(&mut owner, Some(transfer), "feFuncR", "", None, None);
            set_dom_attribute(&mut owner, function, "type", "linear");
            set_dom_attribute(&mut owner, function, "slope", ".75");
            let foreign_function = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "feFuncR".into());
            set_dom_attribute(&mut owner, foreign_function, "type", "linear");
            set_dom_attribute(&mut owner, foreign_function, "slope", ".25");
            owner
                .GetDocumentMut()
                .AppendChild(transfer, foreign_function);

            let lighting = element(
                &mut owner,
                Some(filter),
                "feDiffuseLighting",
                "",
                None,
                None,
            );
            let foreign_light = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "feDistantLight".into());
            set_dom_attribute(&mut owner, foreign_light, "azimuth", "90");
            owner.GetDocumentMut().AppendChild(lighting, foreign_light);
            let point = element(&mut owner, Some(lighting), "fePointLight", "", None, None);
            set_dom_attribute(&mut owner, point, "x", "1");
            set_dom_attribute(&mut owner, point, "y", "2");
            set_dom_attribute(&mut owner, point, "z", "3");
            let flood = element(&mut owner, Some(filter), "feFlood", "", None, None);
            set_dom_attribute(
                &mut owner,
                flood,
                "color-interpolation-filters",
                "linearRGB",
            );
            let image = element(&mut owner, Some(filter), "feImage", "", None, None);
            set_dom_attribute(
                &mut owner,
                image,
                "color-interpolation-filters",
                "linearRGB",
            );
            let typed_client = client(&mut owner, svg, "typed-children");

            let graph = filter_data(&mut owner, typed_client).unwrap();
            assert!(graph.unsupported.is_none(), "{:?}", graph.unsupported);
            assert_eq!(graph.primitives.len(), 5);
            match &graph.primitives[0].kind {
                SvgFilterPrimitiveKind::kMerge { inputs } => {
                    assert_eq!(inputs, &[SvgFilterInput::kSourceGraphic]);
                }
                kind => panic!("expected merge primitive, got {kind:?}"),
            }
            match &graph.primitives[1].kind {
                SvgFilterPrimitiveKind::kComponentTransfer { functions } => {
                    assert!(matches!(
                        &functions[0],
                        SvgTransferFunction::kLinear { slope, intercept }
                            if *slope == 0.75 && *intercept == 0.0
                    ));
                }
                kind => panic!("expected component-transfer primitive, got {kind:?}"),
            }
            match &graph.primitives[2].kind {
                SvgFilterPrimitiveKind::kLighting {
                    light: Some(SvgLightSource::kPoint { x, y, z }),
                    ..
                } => assert_eq!((*x, *y, *z), (1.0, 2.0, 3.0)),
                kind => panic!("expected point-light primitive, got {kind:?}"),
            }
            assert!(!graph.primitives[3].linear_rgb);
            assert!(matches!(
                graph.primitives[3].kind,
                SvgFilterPrimitiveKind::kFlood { .. }
            ));
            assert!(!graph.primitives[4].linear_rgb);
            assert!(matches!(
                graph.primitives[4].kind,
                SvgFilterPrimitiveKind::kImage { .. }
            ));
        });
    }
    #[test]
    fn filter_target_uses_tree_order_scope_and_href_does_not_inherit() {
        test_thread::run(|| {
            let _heap = foundation::LayoutHeapScope::new();
            let mut owner = dom::DOM::new();
            let detached = element(&mut owner, None, "filter", "base", None, None);
            element(&mut owner, Some(detached), "feOffset", "", Some("9"), None);
            let root = owner.GetDocument().Root();
            // A Document admits one element child (Document::ChildTypeAllowed),
            // and only the document element gets a LayoutObject under the
            // LayoutView: the svg and the shadow host below share an html
            // document element.
            let html = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "html".into());
            owner.GetDocumentMut().AppendChild(root, html);
            let svg = element(&mut owner, Some(html), "svg", "", None, None);
            let base = element(&mut owner, Some(svg), "filter", "base", None, None);
            element(&mut owner, Some(base), "feOffset", "", Some("3"), None);
            element(
                &mut owner,
                Some(svg),
                "filter",
                "derived",
                None,
                Some("#base"),
            );
            let base_client = client(&mut owner, svg, "base");
            let derived_client = client(&mut owner, svg, "derived");
            // A detached filter with the same id is not a resource.
            assert_eq!(first_offset(&mut owner, base_client), 3.);
            let derived = filter_data(&mut owner, derived_client).unwrap();
            assert!(derived.primitives.is_empty());
            assert!(derived.unsupported.is_none());
            let first = element(&mut owner, None, "filter", "base", None, None);
            element(&mut owner, Some(first), "feOffset", "", Some("5"), None);
            owner.GetDocumentMut().InsertBefore(svg, first, base);
            assert_eq!(
                first_offset(&mut owner, base_client),
                5.,
                "tree order, not arena order"
            );
            owner.GetDocumentMut().Remove(first);
            assert_eq!(first_offset(&mut owner, base_client), 3.);
            owner.GetDocumentMut().Remove(base);
            assert!(
                filter_data(&mut owner, base_client).is_none(),
                "a missing target binds no filter"
            );
            let derived = filter_data(&mut owner, derived_client).unwrap();
            assert!(derived.primitives.is_empty());
            assert!(derived.unsupported.is_none());
            owner.GetDocumentMut().AppendChild(svg, detached);
            assert_eq!(first_offset(&mut owner, base_client), 9.);
            let host = owner
                .GetDocumentMut()
                .CreateElementDefault(DOMNamespace::kHTML, "x-host".into());
            owner.GetDocumentMut().AppendChild(html, host);
            let shadow = owner
                .GetDocumentMut()
                .AttachShadowRoot(host, DOMShadowRootMode::kOpen);
            let shadow_svg = element(&mut owner, Some(shadow), "svg", "", None, None);
            let shadow_base = element(&mut owner, Some(shadow_svg), "filter", "base", None, None);
            element(
                &mut owner,
                Some(shadow_base),
                "feOffset",
                "",
                Some("7"),
                None,
            );
            element(
                &mut owner,
                Some(shadow_svg),
                "filter",
                "shadow-derived",
                None,
                Some("#base"),
            );
            let shadow_base_client = client(&mut owner, shadow_svg, "base");
            let shadow_derived_client = client(&mut owner, shadow_svg, "shadow-derived");
            // Each reference resolves in its client's TreeScope.
            assert_eq!(first_offset(&mut owner, base_client), 9.);
            assert_eq!(first_offset(&mut owner, shadow_base_client), 7.);
            let shadow_derived = filter_data(&mut owner, shadow_derived_client).unwrap();
            assert!(shadow_derived.primitives.is_empty());
            assert!(shadow_derived.unsupported.is_none());
            // Default primitive regions must not crop an offset SVG shape
            // to its original object bounds. (A superseded PaintArtifact is
            // not replayed: its cached items moved out as tombstones,
            // paint_controller.cc:283-286.)
            let mut page = fixture(
                r##"<svg width="180" height="100"><defs><filter id="shift" filterUnits="userSpaceOnUse" x="0" y="0" width="180" height="100"><feOffset id="offset" dx="12"/></filter></defs><rect id="filtered" x="16" y="16" width="20" height="20" fill="red" filter="url(#shift)"/></svg>"##,
            );
            assert_eq!(pixel(&current_pixels(&page), 32, 20), [255, 0, 0, 255]);
            set_attribute(&mut page, "offset", "dx", "24");
            assert_eq!(pixel(&current_pixels(&page), 54, 20), [255, 0, 0, 255]);
            assert_eq!(pixel(&current_pixels(&page), 30, 20), [255, 255, 255, 255]);
            page_replace_children(
                &mut page,
                "shift",
                r#"<feOffset dx="12" result="first"/><feOffset in="first" dx="12"/>"#,
            );
            assert_eq!(pixel(&current_pixels(&page), 54, 20), [255, 0, 0, 255]);
            assert_eq!(pixel(&current_pixels(&page), 30, 20), [255, 255, 255, 255]);
            page_replace_children(&mut page, "shift", r#"<feOffset id="offset" dx="-24"/>"#);
            assert_eq!(pixel(&current_pixels(&page), 4, 20), [255, 0, 0, 255]);
            assert_eq!(pixel(&current_pixels(&page), 14, 20), [255, 255, 255, 255]);
            set_attribute(&mut page, "offset", "dy", "12");
            assert_eq!(pixel(&current_pixels(&page), 4, 32), [255, 0, 0, 255]);
            assert_eq!(pixel(&current_pixels(&page), 4, 20), [255, 255, 255, 255]);
            set_attribute(&mut page, "offset", "dy", "-24");
            assert_eq!(pixel(&current_pixels(&page), 4, 4), [255, 0, 0, 255]);
            set_attribute(&mut page, "offset", "dx", "180");
            assert_eq!(pixel(&current_pixels(&page), 20, 20), [255, 255, 255, 255]);
            set_attribute(&mut page, "offset", "dx", "12");
            set_attribute(&mut page, "offset", "dy", "0");
            set_attribute(&mut page, "filtered", "transform", "translate(10 8)");
            assert_eq!(pixel(&current_pixels(&page), 40, 28), [255, 0, 0, 255]);
            assert_eq!(pixel(&current_pixels(&page), 30, 20), [255, 255, 255, 255]);
        });
    }
}
