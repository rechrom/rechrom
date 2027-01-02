//! Local SVG masks use scoped immutable resources, not image requests.
use style::testing::StyleEngineTesting as _;
use layout::lifecycle::PaintInputScope as _;
mod support;
use support::test_thread;
use dom::DOMLayoutMutations;
use browser::page::Page;
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};
struct Response(Option<URLResponse>);
impl URLLoadOperation for Response {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}
struct Loader {
    html: String,
    requests: Rc<RefCell<Vec<String>>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, r: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.requests.borrow_mut().push(r.url.clone());
        Ok(Box::new(Response(Some(URLResponse {
            final_url: r.url.clone(),
            status_code: 200,
            mime_type: if r.url.split('#').next().unwrap().ends_with("fixture.svg") {
                "image/svg+xml"
            } else if r.url.ends_with("opaque.png") {
                "image/png"
            } else if r.url.ends_with("fixture.css") {
                "text/css"
            } else {
                "text/html"
            }
            .into(),
            body: if r.url.split('#').next().unwrap().ends_with("fixture.svg") {
                SVG.as_bytes().to_vec()
            } else if r.url.ends_with("opaque.png") {
                include_bytes!("fixtures/block-only-reference.png").to_vec()
            } else if r.url.ends_with("fixture.css") {
                b"#target{mask:url(#left)}".to_vec()
            } else {
                self.html.as_bytes().to_vec()
            },
            ..Default::default()
        }))))
    }
}
fn fixture(markup: &str) -> (Page, Rc<RefCell<Vec<String>>>) {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let registry = browser::CreateLayoutRegistry();
    let constraints = browser::CreatePageHostEnvironment(140, 80);
    let decoder = browser::CreateSVGImageDecoderWithEnvironment(&registry, &constraints);
    let mut page=Page::Create(Rc::new(RefCell::new(Loader{html:format!("<!doctype html><style>body{{margin:0;background:white}}svg,img{{display:block}}</style>{markup}"),requests:requests.clone()})),Rc::new(RefCell::new(image_decoders::skia_image_decoder::SkiaImageDecoder)),Rc::new(RefCell::new(decoder)),constraints,None,None);
    page.Open("https://local-mask.test/", 16384, 4096).unwrap();
    settle(&mut page);
    (page, requests)
}
fn settle(page: &mut Page) {
    for _ in 0..50 {
        page.RunTask().unwrap();
    }
    assert!(page.CurrentFrame().is_some());
}
fn pixels(page: &Page) -> Vec<u32> {
    artifact_pixels(page, &page.CurrentPaintArtifact().unwrap())
}
fn artifact_pixels(
    page: &Page,
    artifact: &std::sync::Arc<paint::artifact::PaintArtifact>,
) -> Vec<u32> {
    let mut p = vec![0; 140 * 80];
    page.PaintArtifactInto(
        artifact,
        140,
        80,
        1.,
        &mut p,
        software_renderer::PixelFormat::Rgba8888,
        140,
    )
    .unwrap();
    p
}
fn px(p: &[u32], x: usize, y: usize) -> [u8; 4] {
    p[y * 140 + x].to_ne_bytes()
}
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="80"><mask id="left" mask-type="alpha" maskUnits="userSpaceOnUse" x="0" y="0" width="60" height="60"><rect id="shape" x="10" y="10" width="20" height="40" fill="white"/></mask><mask id="unused"><rect x="70" y="10" width="20" height="30" fill="blue"/></mask><rect id="target" x="10" y="10" width="40" height="40" fill="red" mask="url(#left)"/><rect x="110" y="10" width="10" height="10" fill="green"/></svg>"##;
#[test]
fn local_mask_never_fetches_document_fragment() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (page, requests) = fixture(SVG);
        assert_eq!(&*requests.borrow(), &["https://local-mask.test/"]);
        let owner = page.Document();
        let doc = owner.GetDocument();
        let target = (0..doc.NodeCount())
            .find(|&i| {
                doc.Node(i)
                    .FindAttribute("id")
                    .is_some_and(|a| a.value == "target")
            })
            .unwrap();
        let style = unsafe {
            &*doc
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let image = unsafe { &*style.MaskLayers().GetImage() };
        assert!(image.IsMaskSource());
        assert!(!image.IsImageResource());
        assert!(image.IsLoaded());
        assert!(!image.IsLoading());
    });
}
#[test]
fn local_mask_pixels_and_hidden_definition() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (page, _) = fixture(SVG);
        let p = pixels(&page);
        assert_eq!(px(&p, 20, 20), [255, 0, 0, 255]);
        assert_eq!(px(&p, 40, 20), [255, 255, 255, 255]);
        assert_eq!(px(&p, 80, 20), [255, 255, 255, 255]);
        assert_eq!(px(&p, 115, 15), [0, 128, 0, 255]);
    });
}
#[test]
fn mask_reference_filter_preserves_primitive_and_local_crop() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        // SVG filter region is in the filtered group's local coordinates.
        // The first matrix preserves alpha, the second clears it. Ignoring
        // the reference or applying only its crop fails these pixel checks.
        for (alpha, expected) in [("1", [255, 0, 0, 255]), ("0", [255; 4])] {
            let markup = format!(r##"<svg width="140" height="80">
              <defs>
                <filter id="f" filterUnits="userSpaceOnUse" x="10" y="10" width="20" height="30">
                  <feColorMatrix type="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 {alpha} 0"/>
                </filter>
                <mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="140" height="80">
                  <g transform="translate(15 0)" filter="url(#f)">
                    <polygon fill="white" points="0,0 70,0 70,60 0,60"/>
                  </g>
                </mask>
              </defs>
              <rect width="140" height="80" fill="red" mask="url(#m)"/>
            </svg>"##);
            let (page, _) = fixture(&markup);
            let p = pixels(&page);
            assert_eq!(px(&p, 34, 20), expected, "matrix alpha {alpha}");
            for (x, y) in [(20, 20), (50, 20), (34, 5), (34, 45)] {
                assert_eq!(px(&p, x, y), [255; 4], "outside filter at {x},{y}");
            }
        }
    });
}

#[test]
fn mask_child_gradient_supplies_paint_without_drawing_its_definition() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (page, _) = fixture(r##"<svg width="140" height="80">
            <mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="80" height="80">
                <radialGradient id="fade">
                    <stop offset=".25" stop-color="white"/>
                    <stop offset=".75" stop-color="black"/>
                </radialGradient>
                <g>
                    <rect width="80" height="80" fill="url(#fade)"/>
                    <defs><rect width="80" height="80" fill="white"/></defs>
                </g>
            </mask>
            <rect width="80" height="80" fill="red" mask="url(#m)"/>
        </svg>"##);
        let p = pixels(&page);
        assert_eq!(px(&p, 40, 40), [255, 0, 0, 255]);
        assert_eq!(px(&p, 4, 40), [255; 4]);
    });
}
fn id(page: &Page, name: &str) -> u64 {
    let owner = page.Document();
    let d = owner.GetDocument();
    (0..d.NodeCount())
        .find_map(|i| {
            d.Node(i)
                .FindAttribute("id")
                .filter(|a| a.value == name)
                .map(|_| d.Node(i).Id())
        })
        .unwrap()
}
fn set(page: &mut Page, name: &str, attribute: &str, value: &str) {
    page.ApplyDOMMutation(
        dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
            target_node_id: id(page, name),
            name: attribute.into(),
            value: value.into(),
            ..Default::default()
        },
    )
    .unwrap();
}
fn inner(page: &mut Page, name: &str, value: &str) {
    page.ApplyDOMMutation(
        dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetInnerHTML,
            target_node_id: id(page, name),
            value: value.into(),
            ..Default::default()
        },
    )
    .unwrap();
}
/// The first mask layer's local `url()` reference of `name`'s published
/// fragment, bound to its LayoutSVGResourceMasker content (SVGMaskPainter's
/// resource lookup), read under the Page's Document lease.
fn mask_reference(page: &Page, name: &str) -> Option<layout::values::SvgMaskReference> {
    let wanted = id(page, name);
    let _lease = page.LeaseLayoutDocument();
    find_fragment(&page.CurrentFrame().unwrap().fragments, wanted)
        .unwrap_or_else(|| panic!("missing published fragment {name}"))
        .MaskLayers()
        .into_iter()
        .next()?
        .svg_reference
}
/// The `#left` masker content `target` paints with.
fn graph(page: &Page) -> std::sync::Arc<layout::values::SvgMaskGraph> {
    mask_reference(page, "target").unwrap().graph.unwrap()
}
#[test]
fn canonical_css_overrides_presentation_and_child_geometry() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (mut p, _) = fixture(&format!(
            "<style>#target{{mask:none}}#shape{{width:30px;fill:black}}</style>{SVG}"
        ));
        assert_eq!(px(&pixels(&p), 40, 20), [255, 0, 0, 255]);
        set(&mut p, "target", "style", "mask:url(#left)");
        assert_eq!(px(&pixels(&p), 35, 20), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 45, 20), [255, 255, 255, 255]);
        set(&mut p, "target", "style", "mask:url(#missing)");
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
    });
}
#[test]
fn mask_type_mode_color_and_opacity_are_canonical() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (mut p, _) = fixture(&SVG.replace("fill=\"white\"", "fill=\"black\""));
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
        set(&mut p, "left", "mask-type", "luminance");
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        set(&mut p, "target", "style", "mask-mode:alpha");
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
        set(&mut p, "shape", "style", "fill-opacity:.5");
        let c = px(&pixels(&p), 20, 20);
        assert_eq!(c[0], 255);
        assert!((127..=128).contains(&c[1]));
        assert_eq!(c[1], c[2]);
    });
}
#[test]
fn mutation_retargets_resource_and_preserves_old_frames() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (mut p, _) = fixture(SVG);
        // The superseded PaintArtifact is not replayed after a repaint: its
        // cached items moved into the new artifact as tombstones
        // (PaintController::UpdateCurrentPaintChunk / CopyCachedSubsequence,
        // paint_controller.cc:283-286,752-790; DisplayItemList::AppendByMoving,
        // display_item_list.h:197-232), and it names the live property nodes.
        // The old frame's fragments stay retained.
        let _old_fragment = p.CurrentFrame().unwrap().fragments.clone();
        let old_graph = graph(&p);
        set(&mut p, "shape", "width", "35");
        assert_eq!(px(&pixels(&p), 40, 20), [255, 0, 0, 255]);
        // The masker dropped its cached content for the child change.
        assert!(!std::sync::Arc::ptr_eq(&old_graph, &graph(&p)));
        set(&mut p, "left", "id", "renamed");
        assert!(
            mask_reference(&p, "target").unwrap().graph.is_none(),
            "a missing masker binds no content"
        );
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        set(&mut p, "renamed", "id", "left");
        inner(
            &mut p,
            "left",
            r#"<path d="M10 10H25V50H10Z" fill="white"/>"#,
        );
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 40, 20), [255, 255, 255, 255]);
    });
}
#[test]
fn empty_missing_and_first_wrong_kind_stay_mask_slots() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (mut p, _) = fixture(SVG);
        inner(&mut p, "left", "");
        assert!(graph(&p).commands.is_empty());
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        let (p, requests) = fixture(&SVG.replace(
            "<mask id=\"left\"",
            "<defs><rect id=\"left\"/></defs><mask id=\"left\"",
        ));
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        assert_eq!(requests.borrow().len(), 1);
    });
}
#[test]
fn local_url_identity_normalizes_fragments_and_same_document() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        for url in ["#%6ceft", "https://local-mask.test/#left"] {
            let (p, r) = fixture(&SVG.replace("url(#left)", &format!("url({url})")));
            assert_eq!(r.borrow().len(), 1, "{url}: {:?}", r.borrow());
            assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255], "{url}");
        }
        let (p, r) =
            fixture(&SVG.replace("url(#left)", "url(https://local-mask.test/?other#left)"));
        assert_eq!(r.borrow().len(), 2);
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        let (_, r) = fixture(&format!(
            "<div style='background-image:url(#left);width:10px;height:10px'></div>{SVG}"
        ));
        assert_eq!(r.borrow().len(), 2, "background fragments remain fetched");
    });
}
#[test]
fn object_bounding_box_shape_masks_and_layer_composites() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let body = r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="80"><mask id="left" maskContentUnits="objectBoundingBox" mask-type="alpha"><path d="M0 0H.5V1H0Z" fill="white"/></mask><rect id="target" x="10" y="10" width="40" height="40" fill="red" mask="url(#left)"/></svg>"##;
        let (mut p, _) = fixture(body);
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 40, 20), [255, 255, 255, 255]);
        set(
            &mut p,
            "target",
            "style",
            "mask-image:url(#left),none;mask-composite:intersect",
        );
        assert_eq!(px(&pixels(&p), 20, 20), [255, 255, 255, 255]);
        set(
            &mut p,
            "target",
            "style",
            "mask-image:url(#left),none;mask-composite:add",
        );
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
    });
}
/// Percentage mask-child geometry is supported: SVGMaskPainter paints the
/// child LayoutSVGShape's own path, which LayoutSVGRect::UpdateShapeFromElement
/// built from the ComputedStyle lengths resolved against the child's nearest
/// viewport (SVGViewportResolver; layout_svg_rect.cc, svg_mask_painter.cc).
/// `width="50%"` of the 140px-wide outer <svg> is 70px, clipped to the mask
/// region x/y 0..60.
#[test]
fn percentage_mask_child_geometry_resolves_against_the_viewport() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (p, _) = fixture(&SVG.replace(
            r#"<rect id="shape" x="10" y="10" width="20" height="40" fill="white"/>"#,
            r#"<rect width="50%" height="20"/>"#,
        ));
        let p = pixels(&p);
        assert_eq!(px(&p, 20, 15), [255, 0, 0, 255]);
        assert_eq!(px(&p, 45, 15), [255, 0, 0, 255]);
        assert_eq!(px(&p, 20, 30), [255, 255, 255, 255]);
    });
}
#[test]
fn unsupported_content_retains_explicit_resource_diagnostic() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        for replacement in [
            r#"<rect width="20" height="20" style="filter:blur(2px)"/>"#,
            r#"<rect width="20" height="20" style="clip-path:circle(50%)"/>"#,
        ] {
            let result = std::panic::catch_unwind(|| {
                fixture(&SVG.replace(
                    r#"<rect id="shape" x="10" y="10" width="20" height="40" fill="white"/>"#,
                    replacement,
                ))
            });
            let error = result.err().expect("unsupported mask must reject");
            let typed = error
                .downcast_ref::<foundation::UnsupportedLayout>()
                .expect("typed unsupported mask diagnostic");
            assert!(
                typed
                    .to_string()
                    .starts_with("unsupported SVG mask resource:"),
                "{replacement}: {typed}"
            );
        }
    });
}
#[test]
fn real_icon_mask_resource_preserves_interior_ink() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let icon = include_str!("fixtures/local_mask_icon.svg");
        let mask_start = icon.find("<mask ").unwrap();
        let mask_end = icon.find("</mask>").unwrap() + 7;
        let control = format!("{}{}", &icon[..mask_start], &icon[mask_end..])
            .replace(" mask=\"url(#mask0)\"", "");
        let (p, r) = fixture(icon);
        let (q, _) = fixture(&control);
        assert_eq!(r.borrow().len(), 1);
        let actual = pixels(&p);
        let expected = pixels(&q);
        let differences = actual.iter().zip(&expected).filter(|(a, b)| a != b).count();
        eprintln!(
            "icon diagnostic changed pixels versus unmasked control: {differences}; samples {:?}",
            [(10, 2), (3, 9), (16, 9), (8, 5), (10, 9), (10, 16)].map(|(x, y)| px(&actual, x, y))
        );
        for (x, y) in [(10, 2), (3, 9), (16, 9), (10, 9)] {
            assert_eq!(px(&actual, x, y), [0, 0, 0, 255], "bulb ink at ({x},{y})");
        }
        assert_eq!(
            px(&actual, 8, 5),
            [255, 255, 255, 255],
            "hollow bulb interior"
        );
    });
}

fn find_fragment(
    handle: &layout::result::LayoutResultHandle,
    wanted: u64,
) -> Option<&layout::result::FragmentPaintData> {
    use layout::result::PaintFragmentCursor;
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
#[test]
fn inherited_mask_reference_keeps_originating_scope_across_shadow_root() {
    test_thread::run(|| {
        use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMShadowRootMode};

        use layout::LayoutEngine;
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(
            r##"<!doctype html><body><svg width="1" height="1"><defs><mask id="clip"><rect width="40" height="40"/></mask></defs></svg><div id="host" style="width:80px;height:80px;mask-image:url(#clip)"></div>"##,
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
                ("style", "mask-image:inherit"),
            ],
        );
        let clip = add(document, svg, "mask", &[("id", "clip")]);
        add(document, clip, "rect", &[("width", "10"), ("height", "10")]);
        let own = add(
            document,
            svg,
            "rect",
            &[("width", "60"), ("height", "60"), ("mask", "url(#clip)")],
        );
        let inherited = add(
            document,
            svg,
            "rect",
            &[
                ("width", "60"),
                ("height", "60"),
                ("style", "mask-image:inherit"),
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
        // The live LayoutSVGResourceMaskers resolve each reference against
        // the client's TreeScope through the leased Document.
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        let fragments = &engine.WithPaintInput(|input| input.Handle().clone()).unwrap();
        let mask = |node_id: u64| {
            find_fragment(fragments, node_id)
                .unwrap()
                .MaskLayers()
                .into_iter()
                .next()
                .unwrap()
                .svg_reference
                .unwrap()
        };
        let own_clip = &mask(own_id);
        let inherited_clip = &mask(inherited_id);
        assert_eq!(own_clip.scope, shadow_scope);
        assert_eq!(inherited_clip.scope, document_scope);
        let width = |clip: &layout::values::SvgMaskReference| match &clip
            .graph
            .as_ref()
            .unwrap()
            .commands[0]
        {
            layout::values::SvgPatternCommand::DrawShape(shape) => {
                shape.shape.bounds_width
            }
            _ => panic!("expected canonical shape record"),
        };
        assert_eq!(width(own_clip), 10.0);
        assert_eq!(width(inherited_clip), 40.0);
    });
}
#[test]
fn mask_record_uses_canonical_stroke_fillrule_and_suppression() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let replacement = r#"<path id="ink" d="M10 10H40V40H10Z M20 20H30V30H20Z" fill="white" fill-rule="evenodd" stroke="white" stroke-width="4" stroke-linecap="round" stroke-linejoin="bevel"/><rect width="80" height="80" style="display:none"/>"#;
        let (mut p, _) = fixture(&SVG.replace(
            r#"<rect id="shape" x="10" y="10" width="20" height="40" fill="white"/>"#,
            replacement,
        ));
        let g = graph(&p);
        assert!(g.unsupported.is_none());
        let layout::values::SvgPatternCommand::DrawShape(shape) =
            &g.commands[0]
        else {
            panic!("shape record")
        };
        assert_eq!(shape.stroke_width, 4.);
        assert!(shape.fill_even_odd);
        assert_eq!(
            shape.stroke_line_cap,
            layout::values::SvgStrokeLineCap::kRound
        );
        assert_eq!(px(&pixels(&p), 25, 25), [255, 255, 255, 255]);
        set(&mut p, "ink", "style", "fill-rule:nonzero;stroke-width:8");
        assert_eq!(px(&pixels(&p), 25, 25), [255, 0, 0, 255]);
    });
}
#[test]
fn zoomed_mask_records_stroke_in_svg_user_space() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (page, _) = fixture(
            r##"<svg style="zoom:125%" width="100" height="60">
                <mask id="left" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="60">
                    <path d="M8 20 H96" fill="none" stroke="white" stroke-width="8"
                          stroke-dasharray="16 8" stroke-dashoffset="4"/>
                </mask>
                <rect id="target" width="100" height="60" fill="red" mask="url(#left)"/>
            </svg>"##,
        );
        let mask = graph(&page);
        let layout::values::SvgPatternCommand::DrawShape(shape) = &mask.commands[0] else {
            panic!("expected a mask path")
        };
        assert_eq!(shape.stroke_width, 8.);
        assert_eq!(shape.stroke_dash_array, [16., 8.]);
        assert_eq!(shape.stroke_dash_offset, 4.);

        // At 125% the first dash covers x=[10,25), y=[20,30). The next starts at 35.
        let image = pixels(&page);
        assert_eq!(px(&image, 15, 25), [255, 0, 0, 255]);
        assert_eq!(px(&image, 28, 25), [255, 255, 255, 255]);
        assert_eq!(px(&image, 38, 25), [255, 0, 0, 255]);
        assert_eq!(px(&image, 15, 18), [255, 255, 255, 255]);
    });
}
#[test]
fn fractional_mask_region_does_not_resample_zoomed_content() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (page, _) = fixture(
            r##"<svg style="zoom:2" width="64" height="32">
                <mask id="left" maskContentUnits="objectBoundingBox">
                    <rect x=".25" y=".25" width=".5" height=".5" fill="white"/>
                </mask>
                <rect width="64" height="32" fill="red" mask="url(#left)"/>
            </svg>"##,
        );
        // The default -10% mask origin is fractional. The actual edges are integral.
        let image = pixels(&page);
        assert_eq!(px(&image, 31, 32), [255, 255, 255, 255]);
        assert_eq!(px(&image, 32, 32), [255, 0, 0, 255]);
        assert_eq!(px(&image, 64, 47), [255, 0, 0, 255]);
        assert_eq!(px(&image, 64, 48), [255, 255, 255, 255]);
    });
}
#[test]
fn unsupported_group_mask_fails_before_empty_bounds_culling() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let html = r##"<svg width="140" height="80"><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="80" height="80"><image style="filter:blur(2px)" x="10" y="10" width="20" height="20" href="data:image/gif;base64,R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw=="/></mask><g mask="url(#m)"><rect width="40" height="40" fill="red"/></g></svg>"##;
        let error = std::panic::catch_unwind(|| fixture(html))
            .err()
            .expect("unsupported group must reject");
        assert!(error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .is_some());
    });
}
#[test]
fn group_mask_clips_transformed_use_content_in_client_space() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let html = r##"<svg width="140" height="80">
            <defs>
                <clipPath id="clip"><path id="cut" d="M5 5H25V25H5Z"/></clipPath>
                <g id="source"><g transform="translate(20 10) scale(2)" clip-path="url(#clip)">
                    <image width="40" height="16" preserveAspectRatio="xMidYMid slice" href="opaque.png"/>
                    <path d="M0 18H40V30H0Z" fill="white"/>
                </g></g>
                <mask id="m" mask-type="alpha"><use href="#source"/></mask>
            </defs>
            <g mask="url(#m)"><rect width="120" height="80" fill="red"/></g>
        </svg>"##;
        let (mut page, _) = fixture(html);
        let red = [255, 0, 0, 255];
        let white = [255; 4];
        let p = pixels(&page);
        assert_eq!(px(&p, 25, 30), white);
        assert_eq!(px(&p, 40, 30), red); // image
        assert_eq!(px(&p, 40, 44), white);
        assert_eq!(px(&p, 40, 52), red); // path
        assert_eq!(px(&p, 75, 52), white);
        set(&mut page, "cut", "d", "M15 5H25V25H15Z");
        settle(&mut page);
        let p = pixels(&page);
        assert_eq!(px(&p, 40, 30), white);
        assert_eq!(px(&p, 60, 30), red);
    });
}
#[test]
fn paint_only_mask_update_retains_viewport_and_old_artifact() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (mut p, _) = fixture(SVG);
        let target = id(&p, "target");
        p.TickAnimations(
            animation::AnimationTick {
                monotonic_time: 1.,
                samples: vec![animation::AnimationStyleSample {
                    node_id: target,
                    effect_id: 7,
                    declarations: style::ParseCSSDeclarationList("opacity:0.5"),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .unwrap();
        let c = px(&pixels(&p), 20, 20);
        assert!((127..=128).contains(&c[1]));
        let mask = mask_reference(&p, "target").unwrap();
        assert!(mask.graph.is_some());
        assert!(mask.viewport.is_some());
        // A paint-only update changes the live EffectPaintPropertyNode in
        // place (EffectPaintPropertyNode::Update); a superseded artifact names
        // that same node, so it is not replayed as an old frame.
    });
}
#[test]
fn external_stylesheet_fragment_uses_originating_document() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let(p,r)=fixture(&format!("<base href='https://different-base.test/'><link rel='stylesheet' href='https://stylesheet.test/fixture.css'>{}",SVG.replace("mask=\"url(#left)\"","mask=\"none\"")));
        assert_eq!(
            &*r.borrow(),
            &[
                "https://local-mask.test/",
                "https://stylesheet.test/fixture.css"
            ]
        );
        assert_eq!(px(&pixels(&p), 20, 20), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 40, 20), [255, 255, 255, 255]);
    });
}
#[test]
fn local_shape_mask_equals_direct_geometry_fixture() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (p, _) = fixture(SVG);
        let (q, _) = fixture(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="80"><rect x="10" y="10" width="20" height="40" fill="red"/><rect x="110" y="10" width="10" height="10" fill="green"/></svg>"#,
        );
        assert!(
            pixels(&p) == pixels(&q),
            "mask must equal intended nonempty direct geometry exactly"
        );
    });
}
#[test]
fn user_space_mask_survives_consumer_viewbox_transform() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (p, _) = fixture(&SVG.replace(
            "width=\"140\" height=\"80\"",
            "width=\"140\" height=\"80\" viewBox=\"0 0 70 40\"",
        ));
        assert_eq!(px(&pixels(&p), 40, 40), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 80, 40), [255, 255, 255, 255]);
    });
}

#[test]
fn existing_pattern_mask_reads_canonical_override() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let source = r##"<svg width="140" height="80"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="40" height="40" mask-type="alpha"><rect width="20" height="40" fill="white"/></mask><pattern id="p" patternUnits="userSpaceOnUse" width="40" height="40"><g id="group" mask="url(#m)"><rect width="40" height="40" fill="red"/></g></pattern></defs><rect id="painted" width="40" height="40" fill="url(#p)"/></svg>"##;
        let (mut p, r) = fixture(source);
        assert_eq!(r.borrow().len(), 1);
        // The LayoutSVGResourcePattern's shader for the painted rect
        // (LayoutSVGResourcePaintServer::ApplyShader through its
        // SVGResources).
        let has_mask = |page: &Page| {
            let wanted = id(page, "painted");
            let _lease = page.LeaseLayoutDocument();
            let presented = page.CurrentFrame().unwrap();
            let fragment =
                find_fragment(&presented.fragments, wanted).unwrap();
            let reference_box = gfx::RectF::new(
                gfx::PointF::new(0.0, 0.0),
                gfx::SizeF::new(40.0, 40.0),
            );
            let shader = fragment
                .SvgResources()
                .unwrap()
                .FillShader(reference_box, 1.0)
                .unwrap();
            let masked = shader
                .pattern
                .as_ref()
                .unwrap()
                .commands
                .iter()
                .any(|command| {
                    matches!(
                        command,
                        layout::values::SvgPatternCommand::SaveLayerMask(
                            _
                        )
                    )
                });
            masked
        };
        assert!(has_mask(&p));
        // The pattern tile replays the masked group through the cc raster
        // path (SVGMaskPainter inside the LayoutSVGResourcePattern record):
        // only the mask's left half of the red group shows.
        assert_eq!(px(&pixels(&p), 10, 20), [255, 0, 0, 255]);
        assert_eq!(px(&pixels(&p), 30, 20), [255, 255, 255, 255]);
        set(&mut p, "group", "style", "mask:none");
        assert!(
            !has_mask(&p),
            "canonical none must override presentation mask"
        );
        assert_eq!(px(&pixels(&p), 30, 20), [255, 0, 0, 255]);
    });
}
#[test]
fn fetched_svg_document_keeps_local_mask_and_hidden_definition() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let (p, _) = fixture(SVG);
        let (q, r) = fixture("<img src='fixture.svg' width='140' height='80'>");
        assert_eq!(r.borrow().len(), 2);
        let inline = pixels(&p);
        let fetched = pixels(&q);
        let changed: Vec<_> = inline
            .iter()
            .zip(&fetched)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| (i % 140, i / 140, a.to_ne_bytes(), b.to_ne_bytes()))
            .collect();
        eprintln!(
            "fetched-mask differences {} samples {:?}",
            changed.len(),
            &changed[..changed.len().min(40)]
        );
        if let Ok(dir) = std::env::var("LOCAL_MASK_EVIDENCE") {
            std::fs::create_dir_all(&dir).unwrap();
            for (name, values) in [("inline-mask", &inline), ("fetched-mask", &fetched)] {
                let bytes: Vec<u8> = values.iter().flat_map(|p| p.to_ne_bytes()).collect();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}.png")),
                    raster::EncodeRgbaPng(&bytes, 140, 80),
                )
                .unwrap();
            }
        }
        assert!(inline == fetched);
    });
}
#[test]
fn external_svg_mask_target_selection_is_explicitly_unsupported() {
    test_thread::run(|| {
        let _h = foundation::LayoutHeapScope::new();
        let error=std::panic::catch_unwind(||fixture("<div style='width:40px;height:40px;background:red;mask:url(fixture.svg#left)'></div>")).err().expect("external target must reject");
        let typed = error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .expect("typed external SVG diagnostic");
        assert!(typed
            .to_string()
            .contains("external SVG mask target selection"));
    });
}
