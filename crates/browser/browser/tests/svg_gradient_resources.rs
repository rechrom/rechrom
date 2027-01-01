//! SVG gradients are built by their LayoutSVGResourceGradient from the
//! cascaded stop styles and the template (`href`) attributes, and read by a
//! client through its SVGResources (SVGObjectPainter::PreparePaint ->
//! LayoutSVGResourcePaintServer::ApplyShader).
#![allow(non_snake_case)]
mod support;
use support::test_thread;

use browser::page::Page;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::result::{FragmentPaintData, LayoutResultHandle, PaintFragmentCursor};
use layout::values::{Offset, PaintShaderKind, PaintSpreadMethod, SvgPaintServer};
use std::{cell::RefCell, io, rc::Rc, sync::Arc};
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
        Ok(Box::new(Response(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: self.0.clone(),
            ..Default::default()
        }))))
    }
}

const MARKUP: &str = r##"<style>#first { stop-color:rgba(255,0,0,.5) } defs { stop-opacity:.1;stop-color:yellow } #first { stop-opacity:garbage }</style><svg width="200" height="100" viewBox="0 0 200 100"><defs>
<linearGradient id="MixedCase" x2="50%"><stop id="first" offset="70%" stop-color="red" stop-opacity=".5"/>
<stop offset="20%" style="stop-color:currentColor;color:blue;stop-opacity:50%"/></linearGradient>
<radialGradient id="radial" href="#MixedCase" gradientUnits="userSpaceOnUse" spreadMethod="reflect" gradientTransform="translate(2 3)"/>
<linearGradient id="cycle" href="#cycle"/></defs><rect id="shape" width="10" height="10" fill="url('#MixedCase')" stroke="url(#radial)"/>
<rect id="fallback" y="60" width="20" height="20" fill="url(#missing) green"/><rect id="loop" x="30" y="60" width="20" height="20" fill="url(#cycle) currentColor" color="blue"/></svg>"##;

fn fixture() -> Page {
    let html = format!("<!doctype html><style>body{{margin:0}}svg{{display:block}}</style>{MARKUP}");
    let registry = browser::CreateLayoutRegistry();
    let constraints = browser::CreatePageHostEnvironment(320, 240);
    let decoder = browser::CreateSVGImageDecoderWithEnvironment(&registry, &constraints);
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader(html.into_bytes()))),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(decoder)),
        constraints,
        None,
        None,
    );
    page.Open("https://svg-gradient-resources.test/", 16384, 4096)
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() && page.CurrentFrame().is_some() {
            break;
        }
    }
    assert!(page.CurrentFrame().is_some());
    page
}

fn id(page: &Page, name: &str) -> u64 {
    let owner = page.Document();
    let doc = owner.GetDocument();
    (0..doc.NodeCount())
        .find_map(|index| {
            let node = doc.Node(index);
            node.FindAttribute("id")
                .is_some_and(|attribute| attribute.value == name)
                .then(|| node.Id())
        })
        .unwrap_or_else(|| panic!("missing DOM node {name}"))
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

/// The `fill` (or `stroke`) paint server shader `name` paints with, from its
/// LayoutSVGResourcePaintServer; None when the reference names none.
fn server(page: &Page, name: &str, stroke: bool) -> Option<Arc<SvgPaintServer>> {
    let wanted = id(page, name);
    let _lease = page.LeaseLayoutDocument();
    let presented = page.CurrentFrame().unwrap();
    let resources = find_fragment(&presented.fragments, wanted)
        .unwrap_or_else(|| panic!("missing published fragment {name}"))
        .SvgResources()?;
    let reference_box = gfx::RectF::new(
        gfx::PointF::new(0.0, 0.0),
        gfx::SizeF::new(10.0, 10.0),
    );
    if stroke {
        resources.StrokeShader(reference_box, 1.0)
    } else {
        resources.FillShader(reference_box, 1.0)
    }
}

fn pixel(page: &Page, x: usize, y: usize) -> [u8; 4] {
    let mut result = vec![0; 320 * 240];
    page.PaintArtifactInto(
        &page.CurrentPaintArtifact().unwrap(),
        320,
        240,
        1.0,
        &mut result,
        software_renderer::PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    result[y * 320 + x].to_ne_bytes()
}

fn check_gradient(page: &Page) {
    let fill = server(page, "shape", false).unwrap();
    assert_eq!(fill.kind, PaintShaderKind::kLinearGradient);
    assert_eq!(fill.end.x, 0.5);
    assert_eq!(fill.stops.len(), 2);
    assert_eq!(fill.stops[0].offset, 0.7);
    assert_eq!(fill.stops[1].offset, 0.7);
    assert!(
        (fill.stops[0].color.alpha - 0.25).abs() < 1.0 / 255.0,
        "first stop alpha={}",
        fill.stops[0].color.alpha
    );
    assert_eq!(fill.stops[1].color.alpha, 0.5);
    assert_eq!(fill.stops[1].color.blue, 1.0);
    let stroke = server(page, "shape", true).unwrap();
    assert_eq!(stroke.kind, PaintShaderKind::kRadialGradient);
    assert_eq!(stroke.spread, PaintSpreadMethod::kReflect);
    assert!(!stroke.unit_coordinates);
    assert_eq!(stroke.center, Offset { x: 100.0, y: 50.0 });
    assert_eq!(stroke.focal, stroke.center);
    assert_eq!(stroke.transform.values[12], 2.0);
}

#[test]
fn gradients_use_cascaded_stops_and_template_attributes() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = fixture();
        check_gradient(&page);
        // A missing target or a self-referencing template supplies no server;
        // the client paints its fallback color.
        assert!(server(&page, "fallback", false).is_none());
        assert_eq!(pixel(&page, 10, 70), [0, 128, 0, 255]);
        assert_eq!(pixel(&page, 40, 70), [0, 0, 255, 255]);
    });
}

#[test]
fn gradients_refresh_when_resource_stops_change() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture();
        check_gradient(&page);
        let old = server(&page, "shape", false).unwrap();
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page, "first"),
            name: "style".into(),
            value: "stop-color:green;stop-opacity:25%".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(pixel(&page, 40, 70), [0, 0, 255, 255]);
        let fill = server(&page, "shape", false).unwrap();
        assert!(!Arc::ptr_eq(&old, &fill), "the stop change rebuilds the shader");
        assert!((fill.stops[0].color.alpha - 0.25).abs() < 1.0 / 255.0);
        assert!(fill.stops[0].color.green > 0.0);
    });
}

#[test]
fn bounding_box_gradient_tracks_resized_client_without_a_stop_change() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = fixture();
        // The two stops coincide at 70% of x2 (50% of the client width).
        // A pixel at x=7 changes sides when the boundary moves from 3.5
        // to 14 and back, even though the gradient definition is unchanged.
        let before = pixel(&page, 7, 5);
        assert!(before[2] > before[0]);
        for width in ["40", "10"] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page, "shape"),
                name: "width".into(),
                value: width.into(),
                ..Default::default()
            })
            .unwrap();
            let sample = pixel(&page, 7, 5);
            if width == "40" {
                assert!(sample[0] > sample[2], "{sample:?}");
            } else {
                assert_eq!(sample, before);
            }
        }
    });
}
