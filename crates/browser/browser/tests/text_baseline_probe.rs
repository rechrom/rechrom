use browser::page::{Page, WebViewClient, WebLocalFrameClient};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Client(browser::page::PageChromeState);
impl WebViewClient for Client {
    fn DidEventHandlerChromeEffect(&mut self, effect: browser::page::EventHandlerChromeEffect) {
        self.0.Apply(effect);
    }
}
impl WebLocalFrameClient for Client {}

fn open(url: &str, width: u32, height: u32, scale: f64) -> Page {
    let options = loader::network::DefaultURLLoaderOptions::default();
    let loader = Rc::new(RefCell::new(
        loader::network::DefaultURLLoader::new(options).unwrap(),
    ));
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(width, height);
    constraints.environment.device_pixel_ratio = scale;
    let mut page = Page::Create(
        loader,
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        constraints,
        None,
        Some(Rc::new(RefCell::new(Client::default()))),
    );
    page.Open(url, 16384, 4096).unwrap();
    while page.IsLoading() {
        page.RunTask().unwrap();
    }
    page
}

/// A developer diagnostic, not a regression test: it loads a page the
/// developer writes to `/private/tmp` (no repo fixture exists), only prints
/// font metrics and glyph placement, and writes a PNG back to that folder.
#[test]
#[ignore = "developer probe over a local /private/tmp fixture; run with --ignored"]
fn probe_text_baseline() {
    const FIXTURE: &str = "/private/tmp/text-baseline-fixture.html";
    if !std::path::Path::new(FIXTURE).exists() {
        eprintln!("probe_text_baseline: {FIXTURE} is absent; nothing to probe");
        return;
    }
    let _heap = foundation::LayoutHeapScope::new();
    let page = open(
        "file:///private/tmp/text-baseline-fixture.html",
        640,
        400,
        2.0,
    );
    let frame = page.CurrentFrame().unwrap();
    let frame_artifact = page.CurrentPaintArtifact().unwrap().clone();
    {
        let owner = page.Document();
        let document = owner.GetDocument();
        for index in 0..document.NodeCount() {
            let node = document.Node(index);
            let Some(resolved) = document.ResolvedStyleFor(index) else {
                continue;
            };
            let native = unsafe { &*resolved.computed_style_owner.Get() };
            let font = unsafe { &*native.GetFont() };
            let primary = font.PrimaryFont();
            if !primary.is_null() {
                let metrics = unsafe { &*primary }.GetFontMetrics();
                eprintln!(
                    "FONT_METRICS node={} size={} float_ascent={} ascent={} float_descent={} descent={} line_spacing={}",
                    node.Id(),
                    native.ComputedFontSize(),
                    metrics.FloatAscent(),
                    metrics.Ascent(),
                    metrics.FloatDescent(),
                    metrics.Descent(),
                    metrics.LineSpacing(),
                );
            }
        }
    }
    for item in frame_artifact.items.iter() {
        if !item.glyphs.is_empty() {
            eprintln!(
                "TEXT_ITEM node={} rect={:?} origin={:?} line_top={} line_height={} size={} baseline={} glyphs={}",
                item.node_id,
                item.rect,
                item.text_blob_origin,
                item.text_line_top,
                item.text_line_height,
                item.font_size,
                item.baseline,
                item.glyphs.len()
            );
        }
    }
    let mut pixels = vec![0_u32; 1280 * 800];
    page.PaintArtifactInto(
        &frame_artifact,
        1280,
        800,
        2.0,
        &mut pixels,
        software_renderer::PixelFormat::Rgba8888,
        1280,
    )
    .unwrap();
    let bytes: Vec<u8> = pixels.into_iter().flat_map(u32::to_ne_bytes).collect();
    std::fs::write(
        "/private/tmp/rechrom-text-baseline.png",
        raster::EncodeRgbaPng(&bytes, 1280, 800),
    )
    .unwrap();
}
