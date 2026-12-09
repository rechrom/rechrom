//! HTML image-map focus painting through DOM, LayoutImage and ImagePainter.
mod support;
use support::test_thread;

use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction::input_events::{FocusEvent, FocusEventType, InputEvent};
use layout::{
    result::{FragmentPaintData, PaintFragmentCursor, LayoutResultHandle},
    testing::{LayoutBox, LayoutObject, LayoutObjectFactoryScope},
    values::FontFace,
};
use paint::artifact::{DisplayItemType, PaintRect};
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Response(Option<URLResponse>);
impl URLLoadOperation for Response {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct Loader(Vec<u8>);
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        // The images need a real resource: HTMLImageElement::SelectSourceURL
        // gives an <img> without an available image its fallback content
        // (LayoutBlockFlow), and only LayoutImage paints image-map focus.
        let (mime_type, body) = if request.url.ends_with("fixture.png") {
            (
                "image/png",
                include_bytes!(
                    "../../../loader/image_decoders/tests/fixtures/avif-source/paris_icc_exif_xmp.png"
                )
                .to_vec(),
            )
        } else {
            ("text/html", self.0.clone())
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

fn fixture() -> Page {
    let html = br##"<!doctype html><style>
        body { margin: 0 }
        img { display:block; width:100px; height:80px; border:2px solid; padding:3px }
        area:focus-visible { outline: 1px auto rgb(10,20,30) }
      </style>
      <img id=image src=fixture.png usemap="#map">
      <img id=image2 src=fixture.png usemap="#map">
      <canvas id=canvas></canvas>
      <map name=map>
        <area id=area shape=rect coords="10,20,30,40" href="#">
        <area id=empty-area shape=circle coords="10,20,0" href="#">
      </map>"##;
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(180, 140);
    constraints.fonts = vec![FontFace {
        family: "ImageMapFocusRing".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let svg = browser::CreateSVGImageDecoderWithEnvironment(&registry, &constraints);
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader(html.to_vec()))),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(svg)),
        constraints,
        None,
        None,
    );
    page.Open("https://image-map-focus.test/", 16 * 1024, 4096)
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() && page.CurrentFrame().is_some() {
            break;
        }
    }
    assert!(!page.IsLoading());
    page
}

fn id(page: &Page, name: &str) -> u64 {
    let owner = page.Document();
    let document = owner.GetDocument();
    (0..document.NodeCount())
        .find_map(|index| {
            document
                .Node(index)
                .FindAttribute("id")
                .filter(|attribute| attribute.value == name)
                .map(|_| document.Node(index).Id())
        })
        .unwrap()
}

fn native<'a>(page: &'a Page, name: &str) -> &'a LayoutObject {
    let wanted = id(page, name);
    let registry = browser::CreateLayoutRegistry();
    let _factories = LayoutObjectFactoryScope::new(&registry.objects);
    let engine = page.GetLayoutEngine();
    let root = engine.Pointer().ResidentLayoutTree().unwrap().Root();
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

/// A host focus or blur of `target` (focus routing into
/// FocusController::SetFocusedElement / Element::blur).
fn focus(page: &mut Page, target: u64, r#type: FocusEventType) {
    page.Dispatch(&InputEvent::Focus(FocusEvent {
        r#type,
        target_node_id: target,
        related_target_node_id: None,
    }))
    .unwrap();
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
fn focused_area_records_clipped_image_area_focus_path() {
    test_thread::run(|| {
        let mut page = fixture();
        let area = id(&page, "area");
        let image = id(&page, "image");
        let second_image = id(&page, "image2");
        assert!(native(&page, "image").CanBeSelectionLeafInternal());
        assert!(!native(&page, "canvas").CanBeSelectionLeafInternal());
        let image_box =
            unsafe { &*(native(&page, "image") as *const LayoutObject).cast::<LayoutBox>() };
        let canvas_box =
            unsafe { &*(native(&page, "canvas") as *const LayoutObject).cast::<LayoutBox>() };
        assert!(image_box.BackgroundShouldAlwaysBeClipped());
        assert!(!canvas_box.BackgroundShouldAlwaysBeClipped());
        assert_eq!(
            page.Document().GetDocument().ImageMapImageForAreaId(area),
            Some(image)
        );
        assert!(!page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .any(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath));

        // Focus through the FocusController (Element::focus ->
        // FocusController::SetFocusedElement), which stores the Document's
        // focused flag SelectorChecker reads for :focus-visible; the frame
        // must be focused and active (Page::SetActive) for it to match.
        page.Apply(browser::page::PageHostInput::Active(true)).unwrap();
        focus(&mut page, area, FocusEventType::kFocus);

        let owner = page.Document();
        let document = owner.GetDocument();
        let area_index = document.FindNodeById(area).unwrap();
        let area_style = document
            .ResolvedStyleFor(area_index)
            .expect("focused display:none area must have ensured style");
        let area_source = unsafe { area_style.computed_style_owner.Get().as_ref() }
            .expect("focused area native computed style");
        assert!(area_source.HasOutline());
        assert!(area_source.OutlineStyleIsAuto());
        {
            // A synchronous reader of the resident fragments holds a lease
            // over the Document it borrows: the fragment's live image-map
            // focus fact reaches the image element through
            // LayoutObject::GetNode, as ImagePainter reads it during Paint.
            let _lease = layout::lifecycle::DocumentLease::new(document);
            let presented = page.CurrentFrame().unwrap();
            let image_fragment =
                find_fragment(&presented.fragments, image).expect("image fragment");
            assert!(
                image_fragment.paint.FocusedImageMapArea().is_some(),
                "focused area must reach LayoutImage fragment"
            );
        }
        drop(owner);

        let items = page.CurrentPaintArtifact().unwrap().items.clone();
        let stroke = items
            .iter()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath)
            .expect("focused image-map area path");
        assert_eq!(stroke.stroke_width, 3.0);
        assert_eq!(stroke.corner_radius, 3.0);
        assert_eq!(stroke.path.len(), 5);
        assert_eq!(stroke.path[0].point.x, 10.0);
        assert_eq!(stroke.path[0].point.y, 20.0);
        assert_eq!(stroke.path[2].point.x, 30.0);
        assert_eq!(stroke.path[2].point.y, 40.0);
        let stroke_position = items
            .iter()
            .position(|item| std::ptr::eq(item, stroke))
            .unwrap();
        let clip = items[..stroke_position]
            .iter()
            .rev()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kClipRect)
            .expect("content-box focus clip");
        assert_eq!(
            clip.rect,
            PaintRect {
                x: 5.0,
                y: 5.0,
                width: 100.0,
                height: 80.0,
            }
        );
        assert!(!items.iter().any(|item| {
            item.node_id == second_image && item.r#type == DisplayItemType::kStrokePath
        }));

        set_attribute(&mut page, "area", "coords", "12,22,32,42");
        let changed = page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath)
            .cloned()
            .expect("changed image-map area path");
        assert_eq!(changed.path[0].point.x, 12.0);
        assert_eq!(changed.path[0].point.y, 22.0);
        assert_eq!(changed.path[2].point.x, 32.0);
        assert_eq!(changed.path[2].point.y, 42.0);

        set_attribute(&mut page, "area", "shape", "circle");
        set_attribute(&mut page, "area", "coords", "50,40,10");
        let circle = page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath)
            .cloned()
            .expect("circle image-map area path");
        assert_eq!(circle.path.len(), 6);
        assert_eq!(circle.path[0].point.x, 60.0);
        assert_eq!(circle.path[0].point.y, 40.0);

        set_attribute(&mut page, "area", "shape", "poly");
        set_attribute(&mut page, "area", "coords", "5,6,15,16,25,6");
        let polygon = page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath)
            .cloned()
            .expect("polygon image-map area path");
        assert_eq!(polygon.path.len(), 4);
        assert!(polygon.even_odd);
        assert_eq!(polygon.path[2].point.x, 25.0);
        assert_eq!(polygon.path[2].point.y, 6.0);

        set_attribute(&mut page, "area", "shape", "default");
        let default_shape = page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .find(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath)
            .cloned()
            .expect("default image-map area path");
        assert_eq!(default_shape.path.len(), 5);
        assert_eq!(default_shape.path[0].point.x, 0.0);
        assert_eq!(default_shape.path[0].point.y, 0.0);
        assert_eq!(default_shape.path[2].point.x, 110.0);
        assert_eq!(default_shape.path[2].point.y, 90.0);

        set_attribute(
            &mut page,
            "area",
            "style",
            "outline: 1px solid rgb(10,20,30)",
        );
        assert!(!page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .any(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath));
        set_attribute(
            &mut page,
            "area",
            "style",
            "outline: 1px auto rgb(10,20,30)",
        );
        assert!(page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .any(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath));

        set_attribute(&mut page, "image", "usemap", "#other");
        let reassociated = page.CurrentPaintArtifact().unwrap().items.clone();
        assert!(!reassociated
            .iter()
            .any(|item| { item.node_id == image && item.r#type == DisplayItemType::kStrokePath }));
        assert!(reassociated.iter().any(|item| {
            item.node_id == second_image && item.r#type == DisplayItemType::kStrokePath
        }));
        set_attribute(&mut page, "image", "usemap", "#map");
        let restored = page.CurrentPaintArtifact().unwrap().items.clone();
        assert!(restored
            .iter()
            .any(|item| { item.node_id == image && item.r#type == DisplayItemType::kStrokePath }));
        assert!(!restored.iter().any(|item| {
            item.node_id == second_image && item.r#type == DisplayItemType::kStrokePath
        }));

        focus(&mut page, area, FocusEventType::kBlur);
        assert!(!page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .any(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath));

        let empty_area = id(&page, "empty-area");
        focus(&mut page, empty_area, FocusEventType::kFocus);
        assert!(!page
            .CurrentPaintArtifact()
            .unwrap()
            .items
            .iter()
            .any(|item| item.node_id == image && item.r#type == DisplayItemType::kStrokePath));
    });
}
