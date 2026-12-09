//! Frozen independent source Browser::Open evidence. The URL loader is a
//! deterministic test transport; parser, CSS, decoding, fonts, layout and paint
//! are the production Rust implementations.
use document_resources::{
    DocumentResourceFetcher, DocumentResourceFetcherClient, DocumentResourceHost,
};
use dom::DOM;
use image_decoders::skia_image_decoder::SkiaImageDecoder;
use javascript::{
    javascript_runtime::JavaScriptRuntime, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
};
use layout::values::FontFace;
use script_runner::script_scheduler::{ScriptLoadClient, ScriptScheduler};
use std::{cell::RefCell, io, path::PathBuf, rc::Rc};
use loader::network::{RequestDestination, URLLoadOperation, URLLoader, URLRequest, URLResponse};
use webapi::dom_bindings::DOMJavaScriptBindings;

struct Operation {
    response: Option<URLResponse>,
    remaining: usize,
}
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        if self.remaining != 0 {
            self.remaining -= 1;
            return Ok(None);
        }
        Ok(self.response.take())
    }
}
struct Loader {
    root: PathBuf,
    trace: Rc<RefCell<Vec<String>>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.trace.borrow_mut().push(format!(
            "request\t{}\t{}\t{}",
            request.destination as u8, request.url, request.referrer
        ));
        let name = request.url.rsplit('/').next().unwrap();
        if name == "missing.ttf" {
            return Err(io::Error::other("fixture font unavailable"));
        }
        if name == "unused.ttf" {
            return Err(io::Error::other("unused font requested"));
        }
        let (path, mime, final_url, remaining) = match name {
            "entry" => (
                self.root.join("page.html"),
                "text/html",
                "https://page.test/redirect/page.html".into(),
                1,
            ),
            "sheet.css" => (
                self.root.join(name),
                "text/css",
                "https://cdn.test/css/sheet.css".into(),
                2,
            ),
            "font.ttf" => (
                PathBuf::from(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/fonts/Roboto-Regular.ttf"
                )),
                "font/ttf",
                request.url.clone(),
                1,
            ),
            _ => (
                self.root.join(name),
                "image/svg+xml",
                request.url.clone(),
                1,
            ),
        };
        Ok(Box::new(Operation {
            remaining,
            response: Some(URLResponse {
                body: std::fs::read(path)?,
                mime_type: mime.into(),
                final_url,
                status_code: 200,
                ..Default::default()
            }),
        }))
    }
}
/// The fetcher changes the image and font owners itself; the fixture's host
/// clears resolved styles on a style invalidation, as Page's lifecycle would
/// re-resolve them, and records failures.
struct Host {
    document: Rc<RefCell<DOM>>,
    trace: Rc<RefCell<Vec<String>>>,
}
impl DocumentResourceHost for Host {
    fn InvalidateLifecycle(&self, invalidation: foundation::LifecycleInvalidation) {
        if invalidation.style {
            self.document
                .borrow_mut()
                .GetDocumentMut()
                .ClearResolvedStyles();
        }
    }
    fn PresentVideoFrame(&self, _: u64, _: image_resource::VideoFrameResource) {
        panic!("source no-script fixture has no video")
    }
    fn DocumentImageFrameChanged(&self, _: std::sync::Arc<image_resource::DocumentImageFrame>) {
        panic!("source no-script fixture has no document images")
    }
    fn DidFailResource(&self, url: &str, error: &str) {
        self.trace
            .borrow_mut()
            .push(format!("failure\t{url}\t{error}"));
    }
}
struct Client {
    host: Host,
    trace: Rc<RefCell<Vec<String>>>,
}
impl ScriptLoadClient for Client {
    fn DidReportScriptError(&mut self, e: &javascript::javascript_runtime::JavaScriptException) {
        panic!("unexpected script error: {}", e.message);
    }
    fn DidFailResource(&mut self, url: &str, error: &str) {
        self.trace
            .borrow_mut()
            .push(format!("failure\t{url}\t{error}"));
    }
}
impl DocumentResourceFetcherClient for Client {
    fn Host(&self) -> &dyn DocumentResourceHost {
        &self.host
    }
    fn HasJavaScript(&self) -> bool {
        false
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        panic!("source no-script fixture emits no image events");
    }
    fn DispatchStyleSheetEvent(&mut self, _: u64, _: String, _: bool) {
        panic!("source no-script fixture emits no stylesheet events");
    }
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-resources fixture directory"]
fn parser_resource_fetcher_and_frame_match_unchanged_cpp_browser() {
    crate::test_thread::run(body);
}
fn body() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../artifacts/cpp-reference/page-resources");
    let trace = Rc::new(RefCell::new(Vec::new()));
    let loader: Rc<RefCell<dyn URLLoader>> = Rc::new(RefCell::new(Loader {
        root: root.clone(),
        trace: trace.clone(),
    }));
    let decode = Rc::new(loader::fetch::decode::DecodeEngine::WithDecoders(
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(
            &crate::CreateLayoutRegistry(),
        ))),
    ));
    let resource_engine = Rc::new(loader::fetch::ResourceFetcher::WithDecodeEngine(
        loader.clone(),
        decode,
        "https://page.test/entry".into(),
    ));
    let response = loader::fetch::RequireResponse(loader::fetch::AwaitResource(&mut resource_engine.Start(
        URLRequest {
            url: "https://page.test/entry".into(),
            destination: RequestDestination::kDocument,
            ..Default::default()
        },
    )))
    .unwrap();
    let current_url = response.final_url.clone();
    resource_engine.SetDocumentURL(current_url.clone());
    let document = Rc::new(RefCell::new(DOM::new()));
    let mut constraints = crate::CreateBrowserConstraints(160, 96);
    constraints.fonts = vec![FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let constraints = Rc::new(RefCell::new(constraints));
    let resources = Rc::new(DocumentResourceFetcher::WithEngine(
        resource_engine,
        document.clone(),
        &layout::values::FrameEnvironment::FromConstraintSpace(&constraints.borrow()),
    ));
    let changed = document.clone();
    let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
        document.clone(),
        Box::new(move |mutation| {
            crate::dom_mutation::ApplyDOMTreeMutation(&mut changed.borrow_mut(), mutation);
        }),
    )));
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(bindings.clone());
    assert!(runtime
        .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
        .Succeeded());
    let mut scheduler =
        ScriptScheduler::new(document.clone(), bindings, loader, current_url.clone());
    scheduler.InstallResourceFetcher(resources.clone()).unwrap();
    let mut client = Client {
        host: Host {
            document: document.clone(),
            trace: trace.clone(),
        },
        trace: trace.clone(),
    };
    scheduler
        .ParseDocument(
            &loader::document_loader::DecodeText(&response).unwrap(),
            13,
            3,
            &mut runtime,
            &realm,
            &mut client,
        )
        .unwrap();
    scheduler
        .FinishStyleSheets(None, &mut runtime, &realm, &mut client)
        .unwrap();
    crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut document.borrow_mut(), &constraints.borrow());
    resources.QueueReferencedImages().unwrap();
    resources.PrepareFontFaces();
    resources.StartPendingFonts();
    resources.LoadPendingImages(&mut client);
    resources.LoadPendingFonts(&mut client);
    // The fetcher keeps its own image catalog; the fixture Layout reads it
    // through the constraint snapshot.
    constraints.borrow_mut().images = resources.Images();
    crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut document.borrow_mut(), &constraints.borrow());
    let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
    crate::page::lifecycle::test_support::LayoutPersistentDocument(
        &mut layout_engine,
        &mut document.borrow_mut(),
        &dom::UserInteractionState::default(),
        &constraints.borrow(),
    );
    // Page::PublishPaintResources then PaintEngine::Update(Until::Paint), as
    // the Page frame lifecycle paints the laid-out document.
    let mut paint_engine = paint::PaintEngine::new();
    {
        let constraints = constraints.borrow();
        let _ = paint_engine.Apply(paint::PaintMutation::ResourcesChanged(
            std::sync::Arc::new(paint::artifact::PaintResources {
                fonts: constraints.fonts.clone(),
                images: constraints.images.clone(),
                canvases: constraints.canvases.clone(),
                device_pixel_ratio: constraints.device_pixel_ratio,
                preferred_color_scheme: constraints.preferred_color_scheme,
                layout_zoom_factor: constraints.layout_zoom_factor,
                viewport: constraints.viewport,
                ..Default::default()
            }),
        ));
    }
    let items = {
        let layout_output = layout_engine
            .GetLayoutResult()
            .expect("successful layout has fragments");
        let owner = document.borrow();
        paint_engine
            .Update(
                paint::PaintUpdateInput {
                    layout: &layout_output,
                    dom: owner.GetDocument(),
                    frames: None,
                    editing: Default::default(),
                    lifecycle: None,
                    document: None,
                },
                paint::Until::Paint,
            )
            .output
            .expect("Until::Paint commits")
            .IntoArtifact()
    };
    trace.borrow_mut().push(format!("url\t{current_url}"));
    for source in [
        "rect.svg",
        "missing.svg",
        "https://page.test/assets/rect.svg",
    ] {
        let owner = document.borrow();
        let line = match owner.GetDocument().ImageResourceFor(source) {
            Some(image) => format!(
                "image\t{source}\t{}\t{}\t{}\t{}",
                image.id, image.natural_width, image.natural_height, image.resolution_scale
            ),
            None => format!("image\t{source}\tmissing"),
        };
        trace.borrow_mut().push(line);
    }
    let catalog = items.resources.as_ref().unwrap();
    for font in &catalog.fonts {
        trace.borrow_mut().push(format!(
            "font\t{}\t{}\t{}\t{}",
            font.family,
            font.weight,
            u8::from(font.italic),
            font.bytes.len()
        ));
    }
    for image in catalog.images.iter() {
        let bytes = image.BitmapPixels().map_or_else(
            || format!("document-revision-{}", image.revision),
            |pixels| {
                pixels
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            },
        );
        trace.borrow_mut().push(format!(
            "pixels\t{}\t{}\t{}\t{bytes}",
            image.id, image.width, image.height
        ));
    }
    let reference = std::fs::read_to_string(root.join("results.tsv")).unwrap();
    let pixels = crate::paint_artifact_raster::RasterizePaintArtifactTransparent(&items, 160, 96);
    let expected = std::fs::read(root.join("frame.rgba")).unwrap();
    let differing = pixels
        .chunks_exact(4)
        .zip(expected.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    std::fs::write(
        root.join("results-rust.tsv"),
        trace.borrow().join("\n") + "\n",
    )
    .unwrap();
    std::fs::write(root.join("frame-rust.rgba"), &pixels).unwrap();
    eprintln!(
        "source full-resource fixture: {differing}/{} pixels differ; resource-state-equal={}",
        expected.len() / 4,
        trace.borrow().join("\n") + "\n" == reference
    );
    assert_eq!(
        trace.borrow().join("\n") + "\n",
        reference,
        "native source requests/resource state"
    );
    assert_eq!(pixels.len(), expected.len());
    assert_eq!(differing, 0, "full resource fixture pixels differ");
}
