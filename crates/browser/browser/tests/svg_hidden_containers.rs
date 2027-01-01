//! SVG definitions retain layout/resource identity without ordinary paint or hit targets.
mod support;
use support::test_thread;

use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::{
    result::{FragmentPaintData, PaintFragmentCursor},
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
        family: "SvgHiddenContainerFixture".into(),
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
    // The native widget installs the system cursor metrics before input
    // (WebFrameWidgetImpl's screen/cursor info), as tests/text_controls.rs does,
    // and the editing behaviour and UI locale SelectionController reads to map
    // a gesture to positions (Settings::SetEditingBehavior, RendererPreferences).
    let editing_behavior = if cfg!(target_vendor = "apple") {
        interaction::embedder::editing::EditingBehaviorType::Mac
    } else if cfg!(target_os = "windows") {
        interaction::embedder::editing::EditingBehaviorType::Windows
    } else if cfg!(target_os = "android") {
        interaction::embedder::editing::EditingBehaviorType::Android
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
    page.Open("https://svg-hidden-container.test/", 16384, 4096)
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

fn find_fragment(node: PaintFragmentCursor<'_>, wanted: u64) -> Option<PaintFragmentCursor<'_>> {
    if node.ViewNodeId() == wanted {
        Some(node)
    } else {
        node.Children()
            .find_map(|child| find_fragment(child, wanted))
    }
}

fn fragment_cursor<'a>(page: &'a Page, name: &str) -> PaintFragmentCursor<'a> {
    find_fragment(
        PaintFragmentCursor::FromHandle(&Box::leak(Box::new(page.CurrentFrame().unwrap())).fragments),
        id(page, name),
    )
    .unwrap_or_else(|| panic!("missing published fragment {name}"))
}

fn fragment<'a>(page: &'a Page, name: &str) -> &'a FragmentPaintData {
    fragment_cursor(page, name).PaintData()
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

const HIDDEN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect id="visible" width="20" height="20" fill="blue"/><defs id="defs"><g id="group"><rect id="definition" x="30" width="40" height="40" fill="red"/></g></defs><clipPath id="clip"><rect id="clip-shape" x="70" width="40" height="40" fill="red"/></clipPath></svg>"##;

#[test]
fn hidden_svg_source_kinds_keep_descendant_layout_and_empty_visual_geometry() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture(HIDDEN);
        let registry = browser::CreateLayoutRegistry();
        let _factories = LayoutObjectFactoryScope::new(&registry.objects);
        for (name, resource, expected) in [
            (
                "defs",
                false,
                layout::values::NodeKind::kSvgHiddenContainer,
            ),
            (
                "clip",
                true,
                layout::values::NodeKind::kSvgResourceClipper,
            ),
        ] {
            let object = native(&page, name);
            assert!(object.IsSVGHiddenContainer());
            assert!(object.IsSVGContainer());
            assert_eq!(object.IsSVGResourceContainer(), resource);
            assert!(!object.IsSVGTransformableContainer());
            assert!(object.VisualRectInLocalSVGCoordinates().IsEmpty());
            let fragment = fragment(&page, name);
            assert!(fragment.paint.IsSVGHiddenContainer());
            assert_eq!(fragment.paint.SourceKind(), expected);
            assert!(fragment_cursor(&page, name).Children().next().is_some());
        }
        // FragmentPaintData reads its LayoutSVGShape's retained shape through
        // the element (LayoutObject::GetNode), which needs the Document lease.
        let _lease = page.LeaseLayoutDocument();
        for name in ["definition", "clip-shape"] {
            let object = native(&page, name);
            assert!(object.IsSVGShape());
            assert!(!object.NeedsLayout());
            assert!(fragment(&page, name).paint.SvgShape().is_some());
        }
    });
}

#[test]
fn hidden_svg_subtrees_never_paint_or_hit_and_stay_hidden_after_mutations() {
    use interaction::input_events::Offset;
    use interaction::input_events::{InputEvent, MouseEvent, MouseEventType};
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture(HIDDEN);
        let old = page.CurrentPaintArtifact().unwrap().clone();
        let old_pixels = pixels(&page, &old);
        assert_eq!(old_pixels[10 * 320 + 10].to_ne_bytes(), [0, 0, 255, 255]);
        for x in [40, 80] {
            assert_eq!(old_pixels[10 * 320 + x].to_ne_bytes(), [255, 255, 255, 255]);
            let target = page
                .Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: MouseEventType::kMove,
                    position: Offset {
                        x: x as f64,
                        y: 10.0,
                    },
                    ..Default::default()
                }))
                .unwrap()
                .target_node_id;
            assert_ne!(target, Some(id(&page, "definition")));
            assert_ne!(target, Some(id(&page, "clip-shape")));
        }
        for name in ["defs", "group", "definition", "clip", "clip-shape"] {
            assert!(
                old.items.iter().all(|item| item.node_id != id(&page, name)),
                "ordinary paint owner escaped: {name}"
            );
        }
        set_attribute(&mut page, "definition", "width", "60");
        set_attribute(
            &mut page,
            "clip-shape",
            "style",
            "opacity:0.5;fill:green;transform:translate(5px,5px)",
        );
        // The mutations dirty the hidden subtree, so PrePaint visits it and
        // Paint commits a new artifact whose cached items are moved out of
        // the old one (PaintController::CommitNewDisplayItems), as in
        // Chromium; only the current artifact is replayable.
        assert_eq!(
            pixels(&page, &page.CurrentPaintArtifact().unwrap()),
            old_pixels
        );
        // As above: the LayoutSVGShape's retained shape is read through its
        // element (LayoutObject::GetNode), which needs the Document lease.
        let _lease = page.LeaseLayoutDocument();
        assert!(fragment(&page, "definition").paint.SvgShape().is_some());
    });
}

#[test]
fn fetched_svg_hidden_definitions_match_inline_recording() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let inline = fixture(HIDDEN);
        let fetched = page_fixture(
            r#"<img src="fixture.svg" width="120" height="80">"#,
            Some(HIDDEN),
        );
        assert_eq!(
            pixels(&inline, &inline.CurrentPaintArtifact().unwrap()),
            pixels(&fetched, &fetched.CurrentPaintArtifact().unwrap()),
        );
    });
}
