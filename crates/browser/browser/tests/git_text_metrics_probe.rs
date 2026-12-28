use browser::page::{Page, WebViewClient, WebLocalFrameClient, ScriptEnvironment};
use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
use layout::result::PaintFragmentCursor;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLStreamOperation};

fn dump_word_fragments(fragment: PaintFragmentCursor<'_>, word_ids: &[u64]) {
    let data = fragment.PaintData();
    let node_id = data.ViewNodeId();
    if word_ids.contains(&node_id) {
        eprintln!(
            "WORD_FRAGMENT node={} kind={:?} offset={:?} layer_client={} self_painting={} transform={} establishes={}",
            node_id,
            data.paint.SourceKind(),
            fragment.ViewOffsetInContainer(),
            data.paint.PaintLayerClientId(),
            data.paint.PaintLayerIsSelfPainting(),
            data.Style().is_some_and(|style| style.HasTransform()),
            data.ViewEstablishesPaintState(),
        );
    }
    for child in fragment.Children() {
        dump_word_fragments(child, word_ids);
    }
}

struct RecordingLoader {
    inner: loader::network::DefaultURLLoader,
    requests: Rc<RefCell<Vec<String>>>,
}

impl URLLoader for RecordingLoader {
    fn LoadStream(&mut self, request: &URLRequest) -> std::io::Result<Box<dyn URLStreamOperation>> {
        self.requests.borrow_mut().push(request.url.clone());
        self.inner.LoadStream(request)
    }

    fn Load(&mut self, request: &URLRequest) -> std::io::Result<Box<dyn URLLoadOperation>> {
        self.requests.borrow_mut().push(request.url.clone());
        self.inner.Load(request)
    }
}

#[derive(Default)]
struct Client {
    chrome: browser::page::PageChromeState,
    errors: Rc<RefCell<Vec<String>>>,
    resource_errors: Rc<RefCell<Vec<String>>>,
}
impl WebViewClient for Client {
    fn DidEventHandlerChromeEffect(&mut self, effect: browser::page::EventHandlerChromeEffect) {
        self.chrome.Apply(effect);
    }
}
impl WebLocalFrameClient for Client {
    fn DidReportScriptError(
        &mut self,
        error: &javascript::javascript_runtime::JavaScriptException,
    ) {
        self.errors.borrow_mut().push(error.message.clone());
    }

    fn DidFailResource(&mut self, url: &str, message: &str) {
        self.resource_errors
            .borrow_mut()
            .push(format!("{url}: {message}"));
    }
}

/// A developer diagnostic, not a regression test: it loads a live site over
/// the network (`RECHROM_TEXT_PROBE_URL`, default github.com), settles for
/// seconds of wall time and only prints metrics, so it cannot run in an
/// offline or time-limited test pass.
#[test]
#[ignore = "developer probe over a live network page; run with --ignored"]
fn git_text_metrics_probe() {
    let _heap = foundation::LayoutHeapScope::new();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let options = loader::network::DefaultURLLoaderOptions {
        backend: platform_system::services().http,
        ..Default::default()
    };
    let loader = Rc::new(RefCell::new(RecordingLoader {
        inner: loader::network::DefaultURLLoader::new(options.clone()).unwrap(),
        requests: requests.clone(),
    }));
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(1280, 720);
    constraints.environment.device_pixel_ratio = 2.0;
    let errors = Rc::new(RefCell::new(Vec::new()));
    let resource_errors = Rc::new(RefCell::new(Vec::new()));
    let mut page = Page::Create(
        loader,
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        constraints,
        Some(ScriptEnvironment {
            runtime: Box::new(QuickJsJavaScriptRuntime::new()),
            xhr: loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&options).unwrap(),
            user_agent: options.user_agent,
            user_agent_metadata: Default::default(),
        }),
        Some(Rc::new(RefCell::new(Client {
            chrome: Default::default(),
            errors: errors.clone(),
            resource_errors: resource_errors.clone(),
        }))),
    );
    let url = std::env::var("RECHROM_TEXT_PROBE_URL")
        .unwrap_or_else(|_| "https://github.com".to_string());
    page.Open(&url, 16384, 4096).unwrap();
    while page.IsLoading() {
        page.RunTask().unwrap();
    }
    let settle_ms = std::env::var("RECHROM_TEXT_PROBE_SETTLE_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(8_000);
    let settle_deadline = Instant::now() + Duration::from_millis(settle_ms);
    while Instant::now() < settle_deadline {
        page.RunTask().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    for error in errors.borrow().iter() {
        eprintln!("SCRIPT_ERROR {error}");
    }
    for error in resource_errors.borrow().iter() {
        eprintln!("RESOURCE_ERROR {error}");
    }
    for request in requests.borrow().iter().filter(|url| url.contains(".js")) {
        eprintln!("SCRIPT_REQUEST {request}");
    }

    let owner = page.Document();
    let document = owner.GetDocument();
    let word_ids: Vec<_> = (0..document.NodeCount())
        .filter_map(|index| {
            let node = document.Node(index);
            node.FindAttribute("class")
                .is_some_and(|attribute| {
                    attribute
                        .value
                        .split_ascii_whitespace()
                        .any(|v| v == "word")
                })
                .then_some(node.Id())
        })
        .collect();
    dump_word_fragments(
        PaintFragmentCursor::FromHandle(&page.CurrentFrame().unwrap().fragments),
        &word_ids,
    );
    for index in 0..document.NodeCount() {
        let node = document.Node(index);
        let Some(resolved) = document.ResolvedStyleFor(index) else {
            continue;
        };
        let style = unsafe { &*resolved.computed_style_owner.Get() };
        let size = style.ComputedFontSize();
        if !matches!(size as i32, 14 | 16 | 36 | 56) {
            continue;
        }
        let primary = unsafe { &*style.GetFont() }.PrimaryFont();
        if primary.is_null() {
            continue;
        }
        let metrics = unsafe { &*primary }.GetFontMetrics();
        eprintln!(
            "NODE id={} name={} size={} weight={} ascent={} float_ascent={} descent={} float_descent={} height={} line_spacing={}",
            node.Id(),
            node.Name(),
            size,
            style.GetFontDescription().Weight().ToFloat(),
            metrics.Ascent(),
            metrics.FloatAscent(),
            metrics.Descent(),
            metrics.FloatDescent(),
            metrics.Height(),
            metrics.LineSpacing(),
        );
    }

    let frame = page.CurrentFrame().unwrap();
    let frame_artifact = page.CurrentPaintArtifact().unwrap().clone();
    for (chunk_index, chunk) in frame_artifact.chunks.get(&paint::artifact::artifact_access()).iter().enumerate() {
        for (semantic_offset, recorded) in frame_artifact
            .display_items.get(&paint::artifact::artifact_access())
            .ItemsInRange(chunk.begin_index as usize, chunk.end_index as usize)
            .iter()
            .enumerate()
        {
            let headline = frame_artifact.items[recorded.record_begin..recorded.record_end]
                .iter()
                .any(|op| {
                    op.r#type == paint::artifact::DisplayItemType::kDrawGlyphRun
                        && op.font_size as i32 == 56
                });
            if !headline {
                continue;
            }
            eprintln!(
                "HEADLINE_CHUNK chunk={} semantic={} id={:?} chunk_bounds={:?} drawable={:?} item_visual={:?} record={}..{} has_text={} transform_id={}",
                chunk_index,
                chunk.begin_index as usize + semantic_offset,
                recorded.id,
                chunk.bounds,
                chunk.drawable_bounds,
                recorded.visual_rect,
                recorded.record_begin,
                recorded.record_end,
                recorded.record_has_text,
                chunk.properties.transform.id,
            );
            let mut transform = Some(chunk.properties.transform.clone());
            while let Some(node) = transform {
                transform = paint::artifact::property_cell::with_access(|access| {
                    let state = node.state(access);
                    eprintln!(
                        "  CHUNK_TRANSFORM id={} tx={} ty={} reasons={:?}",
                        node.id,
                        state.matrix.values[12],
                        state.matrix.values[13],
                        state.direct_compositing_reasons,
                    );
                    state.parent.clone()
                });
            }
        }
    }
    for (item_index, item) in frame_artifact.items.iter().enumerate() {
        if (50..90).contains(&item_index) {
            eprintln!(
                "RAW_ITEM index={} type={:?} node={} tx={} ty={} rect={:?}",
                item_index,
                item.r#type,
                item.node_id,
                item.transform.values[12],
                item.transform.values[13],
                item.rect,
            );
        }
    }
    for (item_index, item) in frame_artifact
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            !item.glyphs.is_empty()
                && item.text_blob_origin.y < 720.0
                && matches!(item.font_size as i32, 14 | 16 | 36 | 56)
        })
    {
        eprintln!(
            "GLYPH index={} node={} rect={:?} origin={:?} line_top={} line_height={} size={} baseline={} count={}",
            item_index,
            item.node_id,
            item.rect,
            item.text_blob_origin,
            item.text_line_top,
            item.text_line_height,
            item.font_size,
            item.baseline,
            item.glyphs.len(),
        );
        if item.font_size as i32 == 56 {
            for (glyph_index, glyph) in item.glyphs.iter().enumerate() {
                eprintln!(
                    "  GLYPH_POSITION index={} id={} x={} y={} canvas_rotation={}",
                    glyph_index,
                    glyph.id,
                    glyph.offset.x + item.text_blob_origin.x,
                    glyph.offset.y + item.text_blob_origin.y,
                    glyph.canvas_rotation,
                );
            }
            let mut dom_index = document.FindNodeById(item.node_id);
            while let Some(index) = dom_index {
                let dom_node = document.Node(index);
                eprintln!(
                    "  DOM id={} name={} data={:?} class={:?}",
                    dom_node.Id(),
                    dom_node.Name(),
                    dom_node.Data(),
                    dom_node
                        .FindAttribute("class")
                        .map(|attribute| attribute.value.as_str()),
                );
                dom_index = dom_node.Parent();
            }
            let access = paint::artifact::artifact_access();
            let chunk = frame_artifact
                .chunks.get(&access)
                .iter()
                .find(|chunk| {
                    chunk.begin_index as usize <= item_index
                        && item_index < chunk.end_index as usize
                })
                .expect("headline glyph paint chunk");
            let mut transform = Some(chunk.properties.transform.clone());
            while let Some(node) = transform {
                transform = paint::artifact::property_cell::with_access(|access| {
                    let state = node.state(access);
                    eprintln!(
                        "  TRANSFORM id={} tx={} ty={} reasons={:?}",
                        node.id,
                        state.matrix.values[12],
                        state.matrix.values[13],
                        state.direct_compositing_reasons,
                    );
                    state.parent.clone()
                });
            }
        }
    }
}
