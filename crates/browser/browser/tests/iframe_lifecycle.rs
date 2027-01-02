//! Iframe lifecycle guards: a child frame lays out, re-lays out after a
//! script or size change, and navigates through the same per-frame lifecycle
//! as the main frame. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/frame/local_frame_view.cc
//! (UpdateLifecyclePhases runs every local frame view of the local root) and
//! core/dom/document.cc (UpdateStyleAndLayout for a node updates its frame).
mod support;
use ::dom::IDocumentToken as _;
use support::test_thread;

use browser::page::Page;
use layout::values::FontFace;
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};
use std::{cell::RefCell, io, rc::Rc};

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
            mime_type: if request.url.ends_with("/pixel.png") {
                "image/png"
            } else {
                "text/html"
            }
            .into(),
            body: if request.url.ends_with("/pixel.png") {
                vec![
                    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0,
                    0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99,
                    100, 248, 15, 0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174,
                    66, 96, 130,
                ]
            } else if request.url.ends_with("/child") {
                CHILD.as_bytes().to_vec()
            } else {
                self.0.clone()
            },
            ..Default::default()
        }))))
    }
}
struct EchoResponse(Option<XMLHttpResponseData>);
impl XMLHttpRequestOperation for EchoResponse {
    fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
        Ok(self.0.take())
    }
}
struct XHR;
impl XMLHttpRequestTransport for XHR {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        if request.url != "https://page.test/echo" {
            return Err(io::Error::other("unexpected fixture XHR"));
        }
        Ok(Box::new(EchoResponse(Some(XMLHttpResponseData {
            final_url: request.url.clone(),
            status: 200,
            body: b"received".to_vec(),
            mime_type: "text/plain".into(),
            ..Default::default()
        }))))
    }
}

fn fixture(html: &str) -> (Page, Turns) {
    fixture_at("https://page.test/frame.html", html)
}

fn fixture_at(url: &str, html: &str) -> (Page, Turns) {
    fixture_with_platform(url, html, &platform::ContextOptions::default())
}

fn fixture_with_platform(
    url: &str,
    html: &str,
    services: &platform::ContextOptions,
) -> (Page, Turns) {
    let space = browser::CreatePageHostEnvironmentWithOptions(400, 300, services);
    fixture_with_environment(url, html, space)
}

fn fixture_with_environment(
    url: &str,
    html: &str,
    mut space: browser::PageHostEnvironment,
) -> (Page, Turns) {
    let registry = browser::CreateLayoutRegistry();
    space.fonts = vec![FontFace {
        family: "IframeLifecycleFixture".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let mut page = Page::Create(
        Rc::new(RefCell::new(FixtureLoader(html.as_bytes().to_vec()))),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoderWithEnvironment(&registry, &space))),
        space,
        Some(browser::page::ScriptEnvironment {
            runtime: Box::new(
                javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::with_max_stack_size(
                    4 * 1024 * 1024,
                ),
            ),
            xhr: Box::new(XHR),
            user_agent: "iframe-lifecycle-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        None,
    );
    page.Open(url, 16384, 4096).unwrap();
    let mut turns = Turns(0);
    for _ in 0..100 {
        turns.Run(&mut page);
        if !page.IsLoading() {
            break;
        }
    }
    assert!(!page.IsLoading());
    (page, turns)
}

/// The app's page runtime interleaves task turns (`Page::RunTask`) with
/// BeginMainFrames (`Page::RunExternalBeginMainFrame` -> `UpdateRendering`).
/// A child frame's loader waits for its first rendering opportunity
/// (`LocalFrame::DidBeginRenderingForUnpaintedFrames`, reached only from `UpdateRendering`)
/// before it completes parsing and fires load, so task turns alone leave the
/// srcdoc child loading. Drive both, as the host does.
struct Turns(u64);
impl Turns {
    fn Run(&mut self, page: &mut Page) {
        page.RunTask().unwrap();
        self.0 += 1;
        let frame_time = std::time::Instant::now();
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: self.0,
            frame_time,
            deadline: frame_time + std::time::Duration::from_millis(16),
            interval: std::time::Duration::from_millis(16),
        })
        .unwrap();
    }
}

fn check(page: &mut Page, expression: &str) {
    let result = page
        .Evaluate(expression, "iframe-lifecycle-fixture")
        .unwrap();
    assert!(result.Succeeded(), "{:?}", result.exception);
}

const PAGE: &str = "<!doctype html><style>body{margin:0}iframe{border:0;width:200px;height:100px}</style>\
     <iframe srcdoc=\"<!doctype html><style>body{margin:0}#box{width:50%;height:10px}</style><div id=box></div>\"></iframe>";

fn loaded(html: &str) -> (Page, Turns) {
    let (mut page, mut turns) = fixture(html);
    // The srcdoc navigation finishes in later turns than the main load.
    for _ in 0..20 {
        turns.Run(&mut page);
    }
    (page, turns)
}

#[test]
fn child_frame_lays_out_against_its_own_viewport() {
    test_thread::run(|| {
        let (mut page, _) = loaded(PAGE);
        check(
            &mut page,
            r#"
          var doc=document.querySelector('iframe').contentDocument;
          var box=doc.getElementById('box');
          if(!box)throw Error('child document not loaded');
          if(box.offsetWidth!==100)throw Error('child box width '+box.offsetWidth);
          if(doc.documentElement.clientWidth!==200)throw Error('child viewport '+doc.documentElement.clientWidth);
        "#,
        );
    });
}

#[test]
fn script_forced_layout_updates_the_child_frame() {
    test_thread::run(|| {
        let (mut page, _) = loaded(PAGE);
        check(
            &mut page,
            r#"
          var box=document.querySelector('iframe').contentDocument.getElementById('box');
          box.style.width='30px';
          if(box.offsetWidth!==30)throw Error('forced child layout '+box.offsetWidth);
        "#,
        );
    });
}

#[test]
fn resizing_the_iframe_relays_out_the_child_frame() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(PAGE);
        check(
            &mut page,
            "document.querySelector('iframe').style.width='300px';",
        );
        for _ in 0..4 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
          var doc=document.querySelector('iframe').contentDocument;
          if(doc.documentElement.clientWidth!==300)throw Error('child viewport '+doc.documentElement.clientWidth);
          if(doc.getElementById('box').offsetWidth!==150)throw Error('child box width '+doc.getElementById('box').offsetWidth);
        "#,
        );
    });
}

#[test]
fn child_viewport_uses_css_pixels_across_scale_and_size_changes() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(PAGE);
        check(
            &mut page,
            r#"
            const frame = document.querySelector('iframe');
            function verifyViewport(w, h, scale) {
                const win = frame.contentWindow, doc = frame.contentDocument;
                const actual = [doc.documentElement.clientWidth, doc.documentElement.clientHeight,
                    win.innerWidth, win.innerHeight, win.devicePixelRatio, doc.getElementById('box').offsetWidth];
                if (actual.join() !== [w, h, w, h, scale, w / 2].join())
                    throw Error('child viewport ' + actual);
            }
            verifyViewport(200, 100, 1);
        "#,
        );
        for (scale, width, height) in [(2, 200, 100), (2, 160, 80), (1, 320, 160)] {
            // The last resize preserves the physical dimensions of the child.
            check(
                &mut page,
                &format!("frame.style.width='{width}px'; frame.style.height='{height}px';"),
            );
            page.ResizeViewport(400.0, 300.0, scale as f64).unwrap();
            for _ in 0..4 {
                turns.Run(&mut page);
            }
            check(
                &mut page,
                &format!("verifyViewport({width}, {height}, {scale})"),
            );
        }
    });
}

#[test]
fn child_geometry_read_during_navigation_keeps_media_queries_live() {
    test_thread::run(|| {
        let (mut page, mut turns) = fixture(
            r#"<!doctype html><body><script>
            if (parent !== window) {
                const width = document.documentElement.clientWidth;
                const query = matchMedia('(min-width: 200px)');
                query.addEventListener('change', e => parent.postMessage('changed ' + e.matches, '*'));
                parent.postMessage([width, innerWidth, query.matches].join(), '*');
            }
            </script>"#,
        );
        check(
            &mut page,
            r#"
            const frame = document.createElement('iframe');
            frame.style.width = '240px';
            document.body.appendChild(frame);
            void frame.contentWindow.postMessage;
            const reports = [];
            onmessage = e => reports.push(e.data);
            frame.src = 'https://other.test/viewport';
            "#,
        );
        for _ in 0..24 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (reports.join() !== '240,240,true') throw Error('initial ' + reports);
            frame.style.width = '160px';
            "#,
        );
        for _ in 0..6 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            "if (reports.join() !== '240,240,true,changed false') throw Error('resize ' + reports)",
        );
    });
}

#[test]
fn late_clipped_image_repaints_inside_a_cached_fixed_layer() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(
            r#"<!doctype html>
            <style>body{margin:0;background:#eee}#panel{position:fixed;left:40px;top:30px;
            overflow:hidden;background:white}iframe{display:block;border:0;width:200px;height:150px}</style>
            <div id=panel><iframe srcdoc="<!doctype html><body style='margin:0;background:white'>
            <div style='position:relative;overflow:hidden;width:95px;height:95px'></div>"></iframe></div>"#,
        );
        page.ResizeViewport(400.0, 300.0, 2.0).unwrap();
        for _ in 0..4 {
            turns.Run(&mut page);
        }
        let sample = |page: &Page| {
            let mut pixels = vec![0; 800 * 600];
            page.PaintArtifactInto(
                &page.CurrentPaintArtifact().unwrap(),
                800,
                600,
                2.0,
                &mut pixels,
                software_renderer::PixelFormat::Rgba8888,
                800,
            )
            .unwrap();
            // On opposite sides of the child's clip edge at x=135 CSS px.
            [130, 140].map(|x| pixels[2 * (80 * 800 + x)].to_ne_bytes())
        };
        assert_eq!(sample(&page), [[255; 4]; 2]);
        // Only mutate the child after the fixed ancestor has been recorded.
        check(
            &mut page,
            r#"
            const child = document.querySelector('iframe').contentDocument;
            const tile = child.createElement('img');
            tile.style.cssText = 'position:relative;left:-95px;top:-95px;width:380px;height:380px';
            child.querySelector('div').appendChild(tile);
            tile.src = 'https://page.test/pixel.png';
        "#,
        );
        for _ in 0..16 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            "if (!tile.complete || tile.naturalWidth !== 1) throw Error('missing image')",
        );
        assert_eq!(sample(&page), [[0, 0, 0, 255], [255; 4]]);
    });
}

#[test]
fn fragment_images_bind_preloaded_content_in_the_child_document() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(
            r#"<!doctype html><iframe srcdoc="<!doctype html><body><div></div><script>
            const preload = new Image();
            preload.src = 'https://page.test/pixel.png';
            </script>"></iframe>"#,
        );
        check(
            &mut page,
            r#"
            const child = document.querySelector('iframe').contentDocument;
            const box = child.querySelector('div');
            const img = '<img src="https://page.test/pixel.png">';
            box.innerHTML = img + img;
            const loads = [0, 0];
            for (let i = 0; i < 2; ++i) {
                const tile = child.images[i];
                if (!tile.complete || tile.naturalWidth !== 1)
                    throw Error('missing cached image ' + i);
                tile.onload = () => ++loads[i];
            }
            "#,
        );
        for _ in 0..12 {
            turns.Run(&mut page);
        }
        check(&mut page, "if (loads.join() !== '1,1') throw Error('loads ' + loads)");
    });
}

#[test]
fn child_frame_navigation_commits_a_new_document() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(PAGE);
        check(
            &mut page,
            r#"document.querySelector('iframe').srcdoc="<!doctype html><p id=next>next</p>";"#,
        );
        for _ in 0..20 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
          var doc=document.querySelector('iframe').contentDocument;
          if(!doc.getElementById('next'))throw Error('child navigation did not commit: '+doc.documentElement.outerHTML.slice(0,80));
          if(doc.getElementById('box'))throw Error('old child document still current');
        "#,
        );
    });
}

// LocalDOMWindow::ClearForReuse (local_dom_window.cc:273-291). Force
// initialization of the empty document's realm *before* the navigation.
const DYNAMIC: &str = r#"<!doctype html><style>
body { margin: 0 } iframe { border: 0; width: 300px; height: 200px }
</style><body><script>
var f = document.createElement('iframe'), source;
f.name = 'original';
document.body.appendChild(f);
var initial = f.contentWindow;
void initial.postMessage;
onmessage = e => { if (e.data === 'ready') source = e.source; };
</script>"#;

const CHILD: &str = r#"<!doctype html><style>html,body { margin: 0; height: 100% }</style>
<body><script>
var before = window.name, clicked, styleResult, delivery, cloneResult;
var responseText, lateImage, imageState;
function loadAfterNavigation() {
    fetch('/echo').then(r => r.text()).then(text => responseText = text, e => responseText = String(e));
    lateImage = new Image();
    lateImage.onload = () => { imageState = 'loaded'; };
    lateImage.onerror = () => { imageState = 'error'; };
    lateImage.src = '/pixel.png';
}
window.name = 'renamed';
document.body.addEventListener('click', function(e) {
    clicked = [e.type, e instanceof MouseEvent, this === document.body,
               e.target === this, e.clientX, e.view === window].join(',');
});
parent.postMessage('ready', '*');
const channel = new MessageChannel();
channel.port1.addEventListener('message', () => {});
const css = getComputedStyle(document.body);
styleResult = [channel.port1 instanceof MessagePort, css instanceof CSSStyleDeclaration,
               css.direction, css.getPropertyValue('direction')].join(',');
const result = structuredClone({p:channel.port1, alias:channel.port1}, {transfer:[channel.port1]});
cloneResult = result.p instanceof MessagePort && result.p === result.alias && result.p !== channel.port1;
result.p.onmessage = e => { delivery = e.data; };
channel.port2.postMessage(42);
</script>"#;

fn navigate_child(page: &mut Page, turns: &mut Turns, url: &str) {
    check(page, &format!("source = null; f.src = '{url}';"));
    for _ in 0..24 {
        turns.Run(page);
    }
    check(
        page,
        r#"
        if (!source || source !== f.contentWindow || source !== initial || source !== frames[0])
            throw Error('WindowProxy identity or posted message source changed');
        if (source.parent !== window || source.top !== window || source.self !== source)
            throw Error('wrong WindowProxy observer');
    "#,
    );
}

// ScriptController::ExecuteJavaScriptURL (script_controller.cc:270–301).
#[test]
fn javascript_url_repeats_load_for_the_initial_document_without_a_ready_state_change() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded("<!doctype html><body>parent");
        check(
            &mut page,
            r#"
            var f = document.createElement('iframe'), loads = [];
            f.addEventListener('load', () => loads.push(f.contentWindow.events.join(',')));
            f.src = 'javascript:' + encodeURIComponent(`
                window.events = [document.readyState];
                document.addEventListener('readystatechange', () => events.push('state'));
                window.addEventListener('load', () => events.push('load'));
                Promise.resolve().then(() => events.push('microtask'));
                void 0;
            `);
            document.body.appendChild(f);
            "#,
        );
        for _ in 0..8 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (loads.join() !== 'complete,microtask,load') throw Error('initial ' + loads);
            var initial = f.contentDocument;
            f.src = "javascript:void events.push('again')";
            "#,
        );
        for _ in 0..8 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (f.contentDocument !== initial || initial.readyState !== 'complete' ||
                loads.length !== 2 || loads[1] !== 'complete,microtask,load,again,load')
                throw Error('repeat ' + loads);
            "#,
        );
    });
}

#[test]
fn javascript_url_replaces_main_document_with_its_original_policy_and_token() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded("<!doctype html><body>original");
        let (root, token) = {
            let owner = page.Document();
            let doc = owner.GetDocument();
            doc.AddResponseContentSecurityPolicies(
                doc.DocumentURL(),
                &["script-src 'unsafe-inline'".into()],
                &[],
            );
            (doc.RootHandle(), doc.Token())
        };
        check(
            &mut page,
            r#"
            location.href = "javascript:'" + encodeURIComponent(
                '<!doctype html><body id="new"><script>document.write("ready")</script>'
            ) + "'";
            "#,
        );
        for _ in 0..8 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (document.body.id !== 'new' || document.body.lastChild.data !== 'ready' ||
                location.href !== 'https://page.test/frame.html' || document.readyState !== 'complete')
                throw Error('main replacement: ' + document.body.innerHTML + '/' + document.readyState);
            "#,
        );
        let owner = page.Document();
        let doc = owner.GetDocument();
        assert_ne!(doc.RootHandle(), root);
        assert_eq!(doc.Token(), token);
        assert!(!doc.ContentSecurityPolicy().AllowsScriptPreload(
            &"https://page.test/script.js".parse().unwrap(),
            "",
        ));
    });
}

#[test]
fn javascript_url_replaces_the_child_document_and_keeps_history() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            r#"
            var oldDoc = f.contentDocument, oldURL = oldDoc.URL, entries = history.length;
            f.src = "javascript:window.ran = 42";
            "#,
        );
        for _ in 0..8 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (initial.ran !== 42 || f.contentDocument !== oldDoc)
                throw Error('non-string result changed the document or did not execute');
            f.src = "javascript:'" + encodeURIComponent(
                '<!doctype html><body id="replacement">你好<script>window.ready = 42</script>'
            ) + "'";
            "#,
        );
        for _ in 0..12 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            var next = f.contentDocument;
            if (next === oldDoc || initial !== f.contentWindow || next !== initial.document)
                throw Error('Document or WindowProxy identity');
            if (next.URL !== oldURL || history.length !== entries)
                throw Error('replacement navigation changed URL or history');
            if (next.body.id !== 'replacement' || next.body.firstChild.data !== '你好' ||
                initial.ready !== 42 || initial.ran !== undefined || next.readyState !== 'complete')
                throw Error('replacement body or Window: ' + next.body.innerHTML + '/' + next.readyState);
            "#,
        );
        // A navigation started during execution wins over its string result.
        check(
            &mut page,
            r#"
            source = null;
            f.src = "javascript:location.href = '/next/child'; 'ignored'";
            "#,
        );
        for _ in 0..24 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (source !== initial || f.contentDocument.URL !== 'https://page.test/next/child' ||
                history.length !== entries + 1)
                throw Error('lost the new navigation: ' + f.contentDocument.URL + '/' + history.length);
            "#,
        );
    });
}

// FrameLoader::StartNavigation (frame_loader.cc:773-776). Losing the
// replacement load type also prunes forward history on parent restoration.
#[test]
fn dynamic_iframe_replaces_its_initial_history_entry_only() {
    test_thread::run(|| {
        let navigate = "var entries = history.length; f.src = '/child';";
        // Cover both a pending blank load and a committed blank Document.
        for html in [
            DYNAMIC.replace("</script>", &format!("{navigate}</script>")),
            format!("{DYNAMIC}<script>{navigate}</script>"),
        ] {
            let (mut page, mut turns) = loaded(&html);
            check(
                &mut page,
                r#"
                if (source !== f.contentWindow) throw Error('first child did not commit');
                if (history.length !== entries)
                    throw Error('initial iframe: ' + entries + ' -> ' + history.length);
                "#,
            );
            navigate_child(&mut page, &mut turns, "/next/child");
            check(
                &mut page,
                r#"
                if (history.length !== entries + 1)
                    throw Error('subsequent child: ' + entries + ' -> ' + history.length);
                "#,
            );
        }
    });
}

#[test]
fn window_and_document_wrappers_after_replacement_of_the_initial_empty_document() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            r#"
            if (initial.before !== 'original' || initial.name !== 'renamed' || window.renamed !== initial)
                throw Error('frame name: ' + initial.before + '/' + initial.name);
            if (initial.document !== f.contentDocument || initial.globalThis !== initial)
                throw Error('wrong child global or document');
            if (initial.styleResult !== 'true,true,ltr,ltr') throw Error('wrappers: ' + initial.styleResult);
        "#,
        );
    });
}

#[test]
fn window_crypto_provider_is_scoped_to_the_page_and_its_children() {
    use browser::webcrypto::{CryptoCompletion, CryptoError, CryptoOperation, CryptoProvider};
    use browser::webcrypto::{HashAlgorithm, Outcome};

    struct Probe;
    impl CryptoProvider for Probe {
        fn fill_random(&self, output: &mut [u8]) -> Result<(), CryptoError> {
            if output.len() == 7 {
                return Err(CryptoError::OperationError());
            }
            output.fill(0x5a);
            Ok(())
        }

        fn execute(&self, operation: CryptoOperation, done: CryptoCompletion) {
            match operation {
                CryptoOperation::Digest { algorithm: HashAlgorithm::Sha256, data } => {
                    assert_eq!(data, [1, 2, 3]);
                    done(Ok(Outcome::Bytes(vec![42; 32])));
                }
                _ => panic!("unexpected Web Crypto request"),
            }
        }
    }

    test_thread::run(|| {
        let url = "https://page.test/frame.html";
        let mut space = browser::CreatePageHostEnvironment(400, 300);
        space.web_api.crypto = Some(std::sync::Arc::new(Probe));
        let (mut page, mut turns) = fixture_with_environment(url, DYNAMIC, space);
        navigate_child(&mut page, &mut turns, "/child");
        check(&mut page, r#"
            const bytes = new Uint8Array(3);
            if (crypto.getRandomValues(bytes) !== bytes || !bytes.every(x => x === 90))
                throw Error('getRandomValues');
            if (initial.crypto.randomUUID() !== '5a5a5a5a-5a5a-4a5a-9a5a-5a5a5a5a5a5a')
                throw Error('child provider');
            let failure;
            try { crypto.getRandomValues(new Uint8Array(7)); } catch (e) { failure = e.name; }
            if (failure !== 'OperationError') throw Error('provider failure: ' + failure);
            window.finished = false;
            crypto.subtle.digest('SHA-256', new Uint8Array([1,2,3])).then(result => {
                window.finished = result.byteLength === 32 && new Uint8Array(result)[0] === 42;
            });
            if (finished) throw Error('synchronous settlement');
        "#);
        for _ in 0..5 {
            turns.Run(&mut page);
        }
        check(&mut page, "if (!finished) throw Error('digest completion')");

        let mut space = browser::CreatePageHostEnvironment(400, 300);
        space.web_api.crypto = None;
        let (mut page, mut turns) = fixture_with_environment(url, DYNAMIC, space);
        navigate_child(&mut page, &mut turns, "/child");
        check(&mut page, r#"
            for (const scope of [window, initial]) {
                if (!scope.isSecureContext || 'subtle' in scope.crypto || 'SubtleCrypto' in scope ||
                    'CryptoKey' in scope || '__webcrypto' in scope)
                    throw Error('unexpected Web Crypto exposure');
                const array = new scope.Uint8Array(8);
                if (scope.crypto.getRandomValues(array) !== array || scope.crypto.randomUUID().length !== 36)
                    throw Error('missing basic random APIs');
            }
        "#);
    });
}

#[test]
fn window_secure_context_follows_the_document_and_its_ancestors() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        check(
            &mut page,
            r#"
            const descriptor = Object.getOwnPropertyDescriptor(window, 'isSecureContext');
            if (!descriptor.enumerable || !descriptor.configurable || descriptor.set ||
                isSecureContext !== true || initial.isSecureContext !== true)
                throw Error('secure Window or inherited about:blank');
            "#,
        );
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            r#"
            if (initial.isSecureContext !== true || typeof initial.crypto.subtle !== 'object')
                throw Error('secure child after initial document replacement');
            "#,
        );

        // A trustworthy URL still has an insecure context under an HTTP
        // ancestor (security_context.cc:117-140). Both loads use FixtureLoader.
        let (mut page, mut turns) = fixture_at(
            "http://page.test/",
            r#"<!doctype html><body><script>
            if (parent !== window) {
                parent.postMessage([isSecureContext, typeof crypto.subtle].join(','), '*');
            }
            </script>"#,
        );
        check(
            &mut page,
            r#"
            const child = document.createElement('iframe');
            document.body.appendChild(child);
            if (isSecureContext !== false || child.contentWindow.isSecureContext !== false)
                throw Error('insecure Window or inherited about:blank');
            Object.defineProperty(window, 'isSecureContext', {value:true});
            if (crypto.subtle !== undefined) throw Error('shadowed secure context');
            var childContext;
            onmessage = e => childContext = e.data;
            child.src = 'https://secure.test/probe';
            "#,
        );
        for _ in 0..24 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            "if (childContext !== 'false,undefined') throw Error('insecure ancestor: ' + childContext)",
        );
    });
}

#[test]
fn input_listener_uses_the_navigated_iframes_event_and_receiver() {
    use browser::page::PageHostInput;
    use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType, Offset};
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        page.Apply(PageHostInput::InteractionTextSettings {
            editing_behavior: interaction::embedder::editing::EditingBehaviorType::Unix,
            ui_locale: c"en-US".to_owned(),
            smart_insert_delete_enabled: false,
        })
        .unwrap();
        page.Apply(PageHostInput::SystemCursorSize {
            width_dip: 0.0,
            height_dip: 0.0,
        })
        .unwrap();
        page.Apply(PageHostInput::Active(true)).unwrap();
        navigate_child(&mut page, &mut turns, "/child");
        for (kind, buttons) in [(MouseEventType::kDown, 1), (MouseEventType::kUp, 0)] {
            page.Dispatch(&InputEvent::Mouse(MouseEvent {
                r#type: kind,
                position: Offset { x: 72.0, y: 60.0 },
                button: MouseButton::kPrimary,
                buttons,
                click_count: 1,
                ..Default::default()
            }))
            .unwrap();
        }
        check(
            &mut page,
            r#"
            if (initial.clicked !== 'click,true,true,true,72,true') throw Error('event: ' + initial.clicked);
        "#,
        );
    });
}

#[test]
fn window_origin_follows_the_document_security_origin_for_messaging() {
    test_thread::run(|| {
        let (mut page, mut turns) = fixture(
            r#"<!doctype html><body><script>
            if (parent !== window) {
                onmessage = e => e.source.postMessage('reply', e.origin);
                parent.postMessage(self.origin, 'https://page.test');
            }
            </script>"#,
        );
        check(&mut page, r#"
            if (window.origin !== 'https://page.test') throw Error('top origin: ' + window.origin);
            const received = [];
            onmessage = e => {
                received.push([e.data, e.origin]);
                if (e.data === 'https://other.test:8443') e.source.postMessage('ping', e.data);
            };
            const frame = document.createElement('iframe');
            document.body.appendChild(frame);
            if (frame.contentWindow.origin !== window.origin) throw Error('about:blank origin');
            frame.src = 'https://other.test:8443/probe';
        "#);
        for _ in 0..24 {
            turns.Run(&mut page);
        }
        check(&mut page, r#"
            const other = 'https://other.test:8443';
            if (JSON.stringify(received) !== JSON.stringify([[other,other],['reply',other]]))
                throw Error('origin round trip: ' + JSON.stringify(received));
            const isolated = document.createElement('iframe');
            isolated.setAttribute('sandbox','allow-scripts');
            isolated.src = 'https://other.test/probe';
            document.body.appendChild(isolated);
        "#);
        for _ in 0..24 {
            turns.Run(&mut page);
        }
        check(&mut page, r#"
            if (JSON.stringify(received[2]) !== '["null","null"]')
                throw Error('sandbox origin: ' + JSON.stringify(received));
        "#);
    });
}

#[test]
fn saved_window_proxy_checks_the_new_origin_on_navigation() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "https://other.test/child");
        check(
            &mut page,
            r#"
            if (f.contentDocument !== null || window.renamed === initial) throw Error('cross-origin named access');
            let error;
            try { void initial.document; } catch (e) { error = e.name; }
            if (error !== 'SecurityError') throw Error('saved proxy access: ' + error);
        "#,
        );
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            "if (!initial.document || initial.document !== f.contentDocument) throw Error('return navigation')",
        );
    });
}

#[test]
fn structured_clone_entangles_message_ports_in_the_receiving_window() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            r#"
            if (!initial.cloneResult || initial.delivery !== 42) throw Error('port clone: ' + initial.cloneResult + '/' + initial.delivery);
            const c = new MessageChannel();
            let error;
            try { structuredClone(c.port1, {transfer:[c.port1, c.port1]}); } catch (e) { error = e.name; }
            if (error !== 'DataCloneError') throw Error('duplicate: ' + error);
            if (!(structuredClone(c.port1, {transfer:[c.port1]}) instanceof MessagePort))
                throw Error('failed transfer detached the port');
        "#,
        );
    });
}

// Same-origin access through the saved proxy must preserve the receiver
// for IDL calls and use the caller's proxy when a document returns its view.
#[test]
fn same_origin_window_proxy_exposes_the_current_window_interface() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            r#"
            const results = [];
            const probe = test => { try { results.push(test()); } catch (e) { results.push(String(e)); } };
            probe(() => initial.document.defaultView === initial);
            probe(() => initial instanceof initial.Window);
            probe(() => initial.getComputedStyle(initial.document.body).direction);
            probe(() => {
                const fn = () => {};
                initial.addEventListener('click', fn);
                initial.removeEventListener('click', fn);
                return true;
            });
            if (results.join('/') !== 'true/true/ltr/true') throw Error('view, prototype, style, events: ' + results.join('/'));
            let rejected = false;
            try {
                initial.getComputedStyle.call(Object.create(initial.Window.prototype), initial.document.body);
            } catch (error) { rejected = error.name === 'TypeError'; }
            if (!rejected) throw Error('a prototype cannot forge a Window receiver');
            "#,
        );
    });
}

#[test]
fn saved_window_proxy_reports_closed_after_frame_removal() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(
            &mut page,
            "if (initial.closed) throw Error('premature close'); f.remove()",
        );
        for _ in 0..4 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            "if (!initial.closed) throw Error('detached frame remains open')",
        );
    });
}

#[test]
fn reused_window_keeps_its_fetch_loader_and_processes_late_images() {
    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        navigate_child(&mut page, &mut turns, "/child");
        check(&mut page, "initial.loadAfterNavigation()");
        for _ in 0..32 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
            if (initial.responseText !== 'received' || initial.imageState !== 'loaded')
                throw Error('fetch and image: ' + initial.responseText + '/' + initial.imageState);
        "#,
        );
    });
}

#[test]
fn control_click_uses_the_owning_pages_preferences_after_child_navigation() {
    use browser::page::PageHostInput;
    use interaction::input_events::{
        EventModifiers, InputEvent, MouseButton, MouseEvent, MouseEventType, Offset,
    };
    test_thread::run(|| {
        let open = |control_click_context_menu| {
            let mut services = platform::ContextOptions::default();
            services.input.control_click_context_menu = control_click_context_menu;
            services.input.keyboard.meta_accelerator = control_click_context_menu;
            services.execution_context.native_crlf = control_click_context_menu;
            services.execution_context.prefer_rgba8_canvas = control_click_context_menu;
            services.theme.focus_ring = if control_click_context_menu { 0xff12_3456 } else { 0xff65_4321 };
            services.user_agent.navigator = if control_click_context_menu { "Host A" } else { "Host B" }.into();
            let (mut page, mut turns) = fixture_with_platform(
                "https://page.test/frame.html", DYNAMIC, &services,
            );
            // Editing behavior is deliberately identical in both Pages.
            page.Apply(PageHostInput::InteractionTextSettings {
                editing_behavior: interaction::embedder::editing::EditingBehaviorType::Unix,
                ui_locale: c"en-US".to_owned(),
                smart_insert_delete_enabled: false,
            }).unwrap();
            page.Apply(PageHostInput::SystemCursorSize {
                width_dip: 0.0,
                height_dip: 0.0,
            }).unwrap();
            page.Apply(PageHostInput::Active(true)).unwrap();
            navigate_child(&mut page, &mut turns, "/child");
            check(&mut page, r#"
                initial.menus = 0;
                initial.document.body.addEventListener('contextmenu', event => {
                    ++initial.menus;
                    event.preventDefault();
                });
            "#);
            page
        };
        let mut contextual = open(true);
        let mut ordinary = open(false);
        // Both widgets live on this thread. JS-created events in the initial
        // Window and the replaced child must read their own widget's settings.
        for (page, meta) in [(&mut contextual, true), (&mut ordinary, false)] {
            check(page, &format!(r#"
                for (const realm of [window, initial]) {{
                    const blob = new realm.Blob(['a\nb'], {{endings:'native'}});
                    if (blob.size !== ({meta} ? 4 : 3))
                        throw Error('wrong native line endings ' + blob.size);
                    if (realm.navigator.gpu && realm.navigator.gpu.getPreferredCanvasFormat() !==
                        ({meta} ? 'rgba8unorm' : 'bgra8unorm'))
                        throw Error('wrong preferred canvas format');
                    const mark = realm.document.createElement('div');
                    mark.style.outlineColor = '-webkit-focus-ring-color';
                    realm.document.body.appendChild(mark);
                    const color = realm.getComputedStyle(mark).outlineColor;
                    if (color !== ({meta} ? 'rgb(18, 52, 86)' : 'rgb(101, 67, 33)'))
                        throw Error('wrong focus ring in ' + realm.location.href + ' ' + color);
                    mark.remove();
                    for (const EventType of [realm.KeyboardEvent, realm.MouseEvent]) {{
                        const ctrl = new EventType('test', {{ctrlKey: true}});
                        const cmd = new EventType('test', {{metaKey: true}});
                        if (cmd.getModifierState('Accel') !== {meta} ||
                            ctrl.getModifierState('Accel') === {meta} ||
                            !ctrl.getModifierState('Control') || !cmd.getModifierState('Meta'))
                            throw Error('wrong accelerator on ' + realm.navigator.platform);
                    }}
                }}
            "#));
            for (kind, buttons) in [(MouseEventType::kDown, 1), (MouseEventType::kUp, 0)] {
                page.Dispatch(&InputEvent::Mouse(MouseEvent {
                    r#type: kind,
                    position: Offset { x: 72.0, y: 60.0 },
                    button: MouseButton::kPrimary,
                    buttons,
                    click_count: 1,
                    modifiers: EventModifiers { control: true, ..Default::default() },
                    ..Default::default()
                })).unwrap();
            }
        }
        check(&mut contextual, "if (navigator.platform !== 'Host A' || initial.navigator.platform !== 'Host A') throw Error(initial.navigator.platform);");
        check(&mut ordinary, "if (navigator.platform !== 'Host B' || initial.navigator.platform !== 'Host B') throw Error(initial.navigator.platform);");
        check(&mut contextual, "if (initial.menus !== 1 || initial.clicked) throw Error([initial.menus,initial.clicked]);");
        check(&mut ordinary, "if (initial.menus !== 0 || !initial.clicked) throw Error([initial.menus,initial.clicked]);");
    });
}

#[test]
fn screen_metrics_follow_the_widget_across_navigation_and_monitor_changes() {
    use browser::page::PageHostInput;
    use platform::display::{ColorGamut, SafeAreaInsets, ScreenInfo, ScreenRect};

    test_thread::run(|| {
        let (mut page, mut turns) = loaded(DYNAMIC);
        let mut info = ScreenInfo::new(ScreenRect::new(-1600, 0, 1600, 900), 2.0);
        info.available_rect = ScreenRect::new(-1600, 24, 1600, 836);
        info.depth = 30;
        info.depth_per_component = 10;
        info.gamut = ColorGamut::DisplayP3;
        page.Apply(PageHostInput::ScreenInfo(info)).unwrap();
        page.ResizeViewport(400.0, 300.0, 2.0).unwrap();
        navigate_child(&mut page, &mut turns, "/child");
        check(&mut page, r#"
            var childScreen = initial.screen;
            var displayQuery = initial.matchMedia('(device-width: 1600px)');
            function verifyScreen(win, expected) {
                const s = win.screen;
                const result = [s.width, s.height, s.availLeft, s.availTop,
                    s.availWidth, s.availHeight, s.colorDepth, s.pixelDepth,
                    s.orientation.angle, s.orientation.type];
                if (result.join() !== expected.join())
                    throw Error('wrong screen ' + win.location.href + ' ' + result);
                if (!win.matchMedia('(device-width: ' + expected[0] + 'px)').matches ||
                    !win.matchMedia('(device-height: ' + expected[1] + 'px)').matches)
                    throw Error('wrong media screen ' + win.location.href);
            }
            for (const win of [window, initial]) {
                verifyScreen(win, [1600,900,-1600,24,1600,836,30,30,0,'landscape-primary']);
                if (!win.matchMedia('(color-gamut: p3)').matches || !win.matchMedia('(color: 10)').matches)
                    throw Error('wrong screen color');
            }
            if (initial.innerWidth !== 300 || initial.devicePixelRatio !== 2 || !displayQuery.matches)
                throw Error('screen size or scale applied to iframe geometry');
            const css = initial.document.createElement('style');
            css.textContent = '#probe{width:13px}@media(device-width:1600px){#probe{width:27px}}';
            initial.document.head.appendChild(css);
            var probe = initial.document.createElement('div');
            probe.id = 'probe';
            initial.document.body.appendChild(probe);
            if (probe.offsetWidth !== 27) throw Error('initial device media ' + probe.offsetWidth);
        "#);

        // A same-DPR move to a portrait display does not resize either frame.
        let mut next = ScreenInfo::new(ScreenRect::new(0, 0, 900, 1600), 2.0);
        next.orientation_angle = 90;
        page.Apply(PageHostInput::ScreenInfo(next)).unwrap();
        for _ in 0..3 { turns.Run(&mut page); }
        check(&mut page, r#"
            for (const win of [window, initial]) {
                verifyScreen(win, [900,1600,0,0,900,1600,24,24,90,'portrait-secondary']);
                if (win.matchMedia('(color-gamut: p3)').matches) throw Error('old color gamut');
            }
            if (childScreen !== initial.screen || displayQuery.matches || initial.innerWidth !== 300)
                throw Error('stale screen or resized child');
            if (probe.offsetWidth !== 13) throw Error('stale device media ' + probe.offsetWidth);
        "#);
        page.Apply(PageHostInput::SafeAreaInsets(SafeAreaInsets {
            top: 27, bottom: 11, ..Default::default()
        })).unwrap();
        check(&mut page, r#"
            var inset = document.createElement('div');
            inset.style.cssText = 'padding-top:env(safe-area-inset-top,1px);padding-bottom:env(safe-area-inset-bottom,1px)';
            document.body.appendChild(inset);
            const value = getComputedStyle(inset);
            if (value.paddingTop !== '27px' || value.paddingBottom !== '11px')
                throw Error('wrong safe area ' + value.paddingTop + ' ' + value.paddingBottom);
        "#);
        page.Apply(PageHostInput::SafeAreaInsets(Default::default())).unwrap();
        page.ResizeViewport(420.0, 360.0, 2.0).unwrap();
        for _ in 0..3 { turns.Run(&mut page); }
        check(&mut page, r#"
            if (getComputedStyle(inset).paddingTop !== '0px' || screen.width !== 900 ||
                initial.screen.height !== 1600 || innerWidth !== 420)
                throw Error('viewport resize changed monitor or retained old safe area');
        "#);
    });
}
