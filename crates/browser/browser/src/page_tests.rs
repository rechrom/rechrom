use crate::page::{Page, WebViewClient, WebLocalFrameClient, PageFrame};
use dom::Document;
use image_decoders::skia_image_decoder::SkiaImageDecoder;
use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
use layout::values::FontFace;
use std::{cell::RefCell, io, path::PathBuf, rc::Rc};
use loader::network::{RequestDestination, URLLoadOperation, URLLoader, URLRequest, URLResponse};
struct Operation(usize, Option<URLResponse>);
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        if self.0 != 0 {
            self.0 -= 1;
            return Ok(None);
        }
        Ok(self.1.take())
    }
}
struct Loader(PathBuf, Rc<RefCell<Vec<String>>>);
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.1.borrow_mut().push(format!(
            "request\t{}\t{}\t{}",
            request.destination as u8, request.url, request.referrer
        ));
        let name = request.url.rsplit('/').next().unwrap();
        if name == "missing-module.js" {
            return Err(io::Error::other("fixture module unavailable"));
        }
        if name == "retry.js"
            && self
                .1
                .borrow()
                .iter()
                .filter(|line| {
                    line.starts_with("request\t")
                        && line.split('\t').nth(2) == Some(request.url.as_str())
                })
                .count()
                == 1
        {
            return Err(io::Error::other("fixture transient module failure"));
        }
        let document = request.destination == RequestDestination::kDocument;
        if name == "missing.ttf" {
            return Err(io::Error::other("fixture font unavailable"));
        }
        if name == "unused.ttf" {
            return Err(io::Error::other("unused font requested"));
        }
        let (path, mime, final_url, polls) = if document {
            (
                self.0.join("page.html"),
                "text/html",
                "https://page.test/redirect/page.html".into(),
                1,
            )
        } else if name == "sheet.css" {
            (
                self.0.join(name),
                "text/css",
                "https://cdn.test/css/sheet.css".into(),
                2,
            )
        } else if name == "font.ttf" {
            (
                PathBuf::from(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../assets/fonts/Roboto-Regular.ttf"
                )),
                "font/ttf",
                request.url.clone(),
                1,
            )
        } else {
            (
                self.0.join(name),
                if name.ends_with(".js") {
                    "text/javascript"
                } else if name.ends_with(".png") {
                    "image/png"
                } else if name.ends_with(".jpg") {
                    "image/jpeg"
                } else if name.ends_with(".raster") {
                    "image/x-source-test"
                } else {
                    "image/svg+xml"
                },
                if name == "redirect-module.js" {
                    "https://cdn.test/mod/redirected.js".into()
                } else {
                    request.url.clone()
                },
                1,
            )
        };
        Ok(Box::new(Operation(
            polls,
            Some(URLResponse {
                body: std::fs::read(path)?,
                final_url,
                status_code: 200,
                mime_type: mime.into(),
                ..Default::default()
            }),
        )))
    }
}
struct XHR;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for XHR {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(io::Error::other("unexpected fixture XHR"))
    }
}
struct Client {
    chrome: crate::page::PageChromeState,
    trace: Rc<RefCell<Vec<String>>>,
    frames: Rc<RefCell<Vec<Vec<u8>>>>,
}
impl WebViewClient for Client {
    fn DidEventHandlerChromeEffect(&mut self, effect: crate::page::EventHandlerChromeEffect) {
        self.chrome.Apply(effect);
    }
    fn DidPresentFrame(&mut self, frame: &PageFrame, artifact: &paint::artifact::PaintArtifact) {
        assert_eq!(frame.recording_revision, artifact.recording_revision);
        self.trace
            .borrow_mut()
            .push(format!("frame\t{}", frame.sequence));
        self.frames
            .borrow_mut()
            .push(crate::paint_artifact_raster::RasterizePaintArtifactTransparent(
                artifact,
                160,
                96,
            ));
    }
}
impl WebLocalFrameClient for Client {
    fn DidCommit(&mut self, url: &str) {
        self.trace.borrow_mut().push(format!("commit\t{url}"));
    }
    fn DidFinishLoad(&mut self) {
        self.trace.borrow_mut().push("finish".into());
    }
    fn DidFail(&mut self, message: &str) {
        self.trace
            .borrow_mut()
            .push(format!("page-error\t{message}"));
    }
    fn DidFailResource(&mut self, url: &str, message: &str) {
        self.trace
            .borrow_mut()
            .push(format!("resource-error\t{url}\t{message}"));
    }
    fn DidReportScriptError(
        &mut self,
        error: &javascript::javascript_runtime::JavaScriptException,
    ) {
        self.trace
            .borrow_mut()
            .push(format!("script-error\t{}", error.message));
    }
}
fn state(d: &Document, i: usize, trace: &mut Vec<String>) {
    let n = d.Node(i);
    if let Some(id) = n.FindAttribute("id") {
        trace.push(format!(
            "node\t{}{}",
            id.value,
            n.FindAttribute("style")
                .map_or(String::new(), |a| format!("\t{}", a.value))
        ));
    }
    if n.IsHTMLElement("body") {
        trace.push(format!(
            "events\t{}",
            n.FindAttribute("data-events")
                .map_or("", |a| a.value.as_str())
        ));
    }
    for &c in n.Children() {
        state(d, c, trace);
    }
}
fn record(page: &Page, stage: &str, trace: &Rc<RefCell<Vec<String>>>) {
    trace.borrow_mut().push(format!("stage\t{stage}"));
    let owner = page.Document();
    state(
        owner.GetDocument(),
        owner.GetDocument().Root(),
        &mut trace.borrow_mut(),
    );
}
#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/live-page fixture directory"]
fn live_page_load_tasks_measurements_and_frames_match_cpp() {
    crate::test_thread::run(body);
}
fn body() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../artifacts/cpp-reference/live-page");
    let trace = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(RefCell::new(Vec::new()));
    let mut page = create_page(&root, &trace, &frames);
    assert!(page.CurrentFrame().is_none());
    page.OpenSynchronously("https://page.test/entry", 13, 3)
        .unwrap();

    record(&page, "open", &trace);
    // The legacy synchronous oracle records a completed finite task batch.
    // Give it an explicit budget; the window host uses one task per turn.
    page.RunFor(std::time::Duration::from_millis(100)).unwrap();
    record(&page, "tasks", &trace);
    page.Evaluate("document.getElementById('box').style.width='41px';if(document.getElementById('box').offsetWidth!==41)throw Error('measurement 41')", "fixture:mutation").unwrap();
    record(&page, "evaluate", &trace);
    page.Evaluate(
        "if(document.getElementById('box').offsetWidth!==41)throw Error('measurement cached')",
        "fixture:read",
    )
    .unwrap();
    record(&page, "read", &trace);
    let actual = trace.borrow().join("\n") + "\n";
    std::fs::write(root.join("results-rust.tsv"), &actual).unwrap();
    let expected = std::fs::read_to_string(root.join("results.tsv")).unwrap();
    assert_eq!(
        actual, expected,
        "native Page lifecycle, task and mutation ordering"
    );
    assert_eq!(
        frames.borrow().len(),
        3,
        "native initial, task and evaluate frames; read must not present a frame"
    );
    for (i, frame) in frames.borrow().iter().enumerate() {
        let expected = std::fs::read(root.join(format!("frame-{}.rgba", i + 1))).unwrap();
        std::fs::write(root.join(format!("frame-rust-{}.rgba", i + 1)), frame).unwrap();
        let differences = frame
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(frame.len(), expected.len());
        assert_eq!(differences, 0, "native Page frame {}", i + 1);
        eprintln!("native live Page frame {}: 0/15360 pixels differ", i + 1);
    }
}

fn create_page(
    root: &std::path::Path,
    trace: &Rc<RefCell<Vec<String>>>,
    frames: &Rc<RefCell<Vec<Vec<u8>>>>,
) -> Page {
    let registry = crate::CreateLayoutRegistry();
    let mut space = crate::CreatePageHostEnvironment(160, 96);
    space.fonts = vec![FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader(root.to_path_buf(), trace.clone()))),
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
        space,
        Some(crate::page::ScriptEnvironment {
            runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                4 * 1024 * 1024,
            )),
            xhr: Box::new(XHR),
            user_agent: "source-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        Some(Rc::new(RefCell::new(Client {
            chrome: Default::default(),
            trace: trace.clone(),
            frames: frames.clone(),
        }))),
    );
    // The native widget reports its cursor metrics before any input
    // (RenderWidgetHostViewBase::SetSystemCursorSize), as the app host and
    // the text_controls fixture do; EventHandler::SelectCursor reads them.
    page.SetSystemCursorSize(0.0, 0.0).unwrap();
    crate::test_thread::InstallInteractionTextSettings(&mut page);
    page
}

// Focus dispatch requires the LocalFrame's DocumentFocus and FrameSelection.
// Exercise the real Page and observe its WebLocalFrameClient error boundary.
fn reported_script_errors(trace: &RefCell<Vec<String>>) -> Vec<String> {
    trace.borrow().iter()
        .filter_map(|entry| entry.strip_prefix("script-error\t").map(str::to_owned))
        .collect()
}

#[test]
fn connected_inline_script_current_script_jobs_and_timer_follow_source_order() {
    crate::test_thread::run(|| {
        let trace = Default::default();
        let mut page = create_page(&std::env::temp_dir(), &trace, &Default::default());
        page.ParseDocumentSource(r#"<html><head><script id='parser'>
        globalThis.order=['parser'];globalThis.once=0;
        const detached=document.createElement('div');const s=document.createElement('script');s.id='dynamic';
        s.textContent="once++;order.push('script');if(document.currentScript.id!=='dynamic')throw Error('currentScript');Promise.resolve().then(()=>order.push(document.currentScript&&document.currentScript.id==='parser'?'job':'bad-job'));";
        s.onload=()=>order.push('load');detached.appendChild(s);
        if(once!==0)throw Error('detached executed');document.head.appendChild(detached);
        s.setAttribute('data-again','yes');document.head.appendChild(detached);
        setTimeout(()=>order.push('timer'),0);
        if(document.currentScript.id!=='parser')throw Error('parser rerun');
    </script></head></html>"#).unwrap();
        page.RunTask().unwrap();
        // PendingScript::ExecuteScriptBlockInternal (pending_script.cc:312-338)
        // restores the parser script before the outer checkpoint. Inline
        // scripts have no load event. Keep the listener to catch one.
        let check = page.Evaluate(r#"
            if (once !== 1 || JSON.stringify(order) !== '["parser","script","job","timer"]')
                throw Error(JSON.stringify(order));
        "#, "fixture:insertion-order").unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        assert!(reported_script_errors(&trace).is_empty());
        assert!(!trace.borrow().iter().any(|entry| entry.starts_with("request\t")));
    });
}

#[test]
fn parser_reports_focus_listener_error_before_enclosing_script_error() {
    crate::test_thread::run(|| {
        let trace = Default::default();
        let mut page = create_page(&std::env::temp_dir(), &trace, &Default::default());
        page.ParseDocumentSource(r#"<input id=a><input id=b><script>
            var a=document.getElementById('a');
            a.focus();
            a.addEventListener('blur',()=>{throw Error('listener-first')});
            document.getElementById('b').focus();
            throw Error('script-second')
        </script>"#).unwrap();
        let errors = reported_script_errors(&trace);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].contains("listener-first"));
        assert!(errors[1].contains("script-second"));
    });
}

#[test]
fn text_mutations_move_the_live_range_and_coalesce_selectionchange() {
    crate::test_thread::run(|| {
        let trace = Default::default();
        let mut page = create_page(&std::env::temp_dir(), &trace, &Default::default());
        page.ParseDocumentSource("<!doctype html><p id='p'>abcdef</p><input id='i' value='abc'>")
            .unwrap();
        let run = |page: &mut Page, script| {
            let result = page.Evaluate(script, "fixture:selectionchange").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
        };
        run(&mut page, r#"
            var text = document.getElementById('p').firstChild, selection = window.getSelection();
            var events = [], input = document.getElementById('i');
            document.addEventListener('selectionchange', e => {
                events.push([e.target === input, e.bubbles, e.cancelable, e.composed].join('/'));
            });
            selection.collapse(text, 5);
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            events.length = 0;
            text.replaceData(0, 2, 'z');
            var tail = text.splitText(2);
            if (selection.anchorNode !== tail || selection.anchorOffset !== 2)
                throw Error('stale range after split: ' + selection.anchorOffset);
            if (events.length) throw Error('synchronous selectionchange');
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (events.join() !== 'false/false/false/false') throw Error('document: ' + events);
            events.length = 0;
            tail.replaceData(2, 1, 'X');
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (events.length) throw Error('unchanged endpoints: ' + events);
            input.setSelectionRange(1, 99, 'backward');
            if (document.activeElement === input || selection.anchorNode !== tail ||
                input.selectionStart !== 1 || input.selectionEnd !== 3 ||
                input.selectionDirection !== 'backward') throw Error('unfocused range');
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (events.join() !== 'true/true/false/false') throw Error('cached: ' + events);
            events.length = 0;
            input.focus();
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (input.selectionStart !== 1 || input.selectionEnd !== 3 ||
                input.selectionDirection !== 'backward') throw Error('focus restore');
            events.length = 0;
            input.setSelectionRange(0, 2);
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (events.join() !== 'true/true/false/false') throw Error('control: ' + events);
            events.length = 0;
            input.setSelectionRange(0, 2);
        "#);
        page.RunTask().unwrap();
        run(&mut page, r#"
            if (events.length) throw Error('unchanged control: ' + events);
            input.setRangeText('😀', 0, 2, 'select');
            if (input.value !== '😀c' || input.selectionStart !== 0 || input.selectionEnd !== 2)
                throw Error('UTF-16 splice');
            input.setRangeText('\uD800');
            if (input.value.charCodeAt(0) !== 0xD800 || input.value.slice(1) !== 'c' ||
                input.selectionStart !== 0 || input.selectionEnd !== 1)
                throw Error('preserve lone surrogate');
            input.blur();
            var onFocus = '';
            input.addEventListener('focus', () => {
                onFocus = [input.selectionStart, input.selectionEnd].join('/');
            });
            input.select();
            if (onFocus !== '0/2') throw Error('select before focus: ' + onFocus);
            selection.removeAllRanges();
            if (selection.rangeCount !== 0) throw Error('clear selection');
        "#);
        assert!(reported_script_errors(&trace).is_empty());
    });
}

#[test]
fn source_window_document_order_and_listener_exception_reporting_survive_reentry() {
    crate::test_thread::run(|| {
        let trace = Default::default();
        let mut page = create_page(&std::env::temp_dir(), &trace, &Default::default());
        page.ParseDocumentSource("<input id=a><input id=b>").unwrap();
        let result = page.Evaluate(r#"
            var log=[],a=document.getElementById('a'),b=document.getElementById('b');
            window.addEventListener('focusin',()=>log.push('wc'),true);
            document.addEventListener('focusin',()=>log.push('dc'),true);
            a.addEventListener('focusin',()=>log.push('a'));
            document.addEventListener('focusin',()=>log.push('db'));
            window.addEventListener('focusin',()=>log.push('wb'));
            a.focus();
            if(log.join(',')!=='wc,dc,a,db,wb')throw Error('window/document focus order '+log);
            a.addEventListener('blur',()=>{b.setAttribute('data-blur','yes');throw Error('reported listener')});
            b.focus();
            if(document.activeElement!==b||b.getAttribute('data-blur')!=='yes')throw Error('focus failed after listener exception');
        "#, "focus-events").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        let errors = reported_script_errors(&trace);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("reported listener"));
        page.RunTask().unwrap();
        assert_eq!(reported_script_errors(&trace), errors);
    });
}

#[test]
fn dynamic_focus_listener_errors_are_reported_at_the_owning_checkpoint() {
    crate::test_thread::run(|| {
        // PendingScript fires load on external scripts. Use the fixture
        // loader so that the final focus really comes from that event.
        let root = std::env::temp_dir().join(format!("rechrom-focus-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("page.html"), r#"<html><head></head><body>
            <input id='first'><input id='second'><script>
            document.getElementById('first').onfocus=()=>{throw Error('first-focus')};
            document.getElementById('second').onfocus=()=>{throw Error('second-focus')};
            const s=document.createElement('script');
            s.src='focus.js';
            s.onload=()=>document.getElementById('first').focus();
            document.head.appendChild(s);
        </script></body></html>"#).unwrap();
        std::fs::write(root.join("focus.js"), r#"
            document.getElementById('first').focus();
            Promise.resolve().then(()=>document.getElementById('second').focus());
            throw Error('dynamic-evaluate');
        "#).unwrap();
        let trace = Default::default();
        let mut page = create_page(&root, &trace, &Default::default());
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096).unwrap();
        for _ in 0..8 {
            page.RunTask().unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
        let errors = reported_script_errors(&trace);
        assert_eq!(errors.len(), 4, "{errors:?}");
        for (actual, expected) in errors.iter().zip([
            "first-focus", "dynamic-evaluate", "second-focus", "first-focus",
        ]) {
            assert!(actual.contains(expected), "{actual} != {expected}");
        }
    });
}

#[test]
fn computed_style_background_decorations_reach_paint_artifact() {
    crate::test_thread::run(|| {
        let root =
            std::env::temp_dir().join(format!("rechrom-native-style-paint-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
            html,body{margin:0}.probe{width:40px;height:40px;border-radius:50%;
            box-shadow:4px 4px 3px rgba(255,0,0,.7);
            background:linear-gradient(to right,rgb(0,180,255),rgb(255,220,0))}
            </style><div class=probe></div>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        let artifact = &page.CurrentPaintArtifact().unwrap();
        let gradient = artifact.items.iter().find(|item| {
            matches!(
                item.r#type,
                paint::artifact::DisplayItemType::kDrawGradientRect
                    | paint::artifact::DisplayItemType::kDrawTiledGradient
            )
        });
        assert!(
            gradient.is_some(),
            "native background gradient was dropped before PaintArtifact"
        );
        assert!(gradient.unwrap().paint_shader.is_some());
    });
}

#[test]
fn injected_page_color_scheme_controls_javascript_css_and_pixels() {
    crate::test_thread::run(|| {
        use crate::page::PreferredColorScheme;
        let root =
            std::env::temp_dir().join(format!("layoutng-color-scheme-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><html><head><style>
            body { margin:0; height:96px; background:#ffffff; }
            @media (prefers-color-scheme:dark) { body { background:#202124; } }
            #box { width:20px; height:20px; background:#123456; }
            body[qqcom-theme=dark] #box { background:#abcdef; }
            </style></head><body><div id=box></div><script>
            var scheme=matchMedia('(prefers-color-scheme:dark)');
            if(scheme.matches){document.body.setAttribute('qqcom-theme','dark');
                document.documentElement.style.colorScheme='dark';}
            </script></body></html>"#,
        )
        .unwrap();
        for preference in [
            None,
            Some(PreferredColorScheme::kDark),
            Some(PreferredColorScheme::kLight),
        ] {
            let trace = Rc::new(RefCell::new(Vec::new()));
            let frames = Rc::new(RefCell::new(Vec::new()));
            let mut page = create_page(&root, &trace, &frames);
            if let Some(preference) = preference {
                page.SetPreferredColorScheme(preference);
            }
            page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
                .unwrap();

            let dark = preference == Some(PreferredColorScheme::kDark);
            let result = page.Evaluate(&format!(r#"
                if(!(scheme.matches === {dark} &&
                matchMedia('(prefers-color-scheme:light)').matches === {} &&
                matchMedia('screen and (prefers-color-scheme:dark) and (min-width:160px)').matches === {dark} &&
                (document.body.getAttribute('qqcom-theme')==='dark') === {dark})) throw Error('injected preference mismatch');
            "#, !dark), "fixture:color-scheme").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            let rgba = crate::paint_artifact_raster::RasterizePaintArtifact(
                &page.CurrentPaintArtifact().unwrap(),
                160,
                96,
            );
            let background = (50 * 160 + 80) * 4;
            assert_eq!(
                &rgba[background..background + 4],
                if dark {
                    &[32, 33, 36, 255]
                } else {
                    &[255, 255, 255, 255]
                },
                "{preference:?}"
            );
            let box_pixel = (10 * 160 + 10) * 4;
            assert_eq!(
                &rgba[box_pixel..box_pixel + 4],
                if dark {
                    &[171, 205, 239, 255]
                } else {
                    &[18, 52, 86, 255]
                },
                "{preference:?}"
            );
            assert!(
                !trace
                    .borrow()
                    .iter()
                    .any(|entry| entry.starts_with("script-error")),
                "{:?}",
                trace.borrow()
            );
        }
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let registry = crate::CreateLayoutRegistry();
        let mut page = Page::Create(
            Rc::new(RefCell::new(Loader(root.clone(), trace.clone()))),
            Rc::new(RefCell::new(SkiaImageDecoder)),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreatePageHostEnvironment(160, 96),
            None,
            Some(Rc::new(RefCell::new(Client {
                chrome: Default::default(),
                trace,
                frames,
            }))),
        );
        page.SetPreferredColorScheme(PreferredColorScheme::kDark);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let rgba =
            crate::paint_artifact_raster::RasterizePaintArtifact(&page.CurrentPaintArtifact().unwrap(), 160, 96);
        assert_eq!(
            &rgba[(50 * 160 + 80) * 4..(50 * 160 + 80) * 4 + 4],
            &[32, 33, 36, 255]
        );
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
#[ignore = "TODO(test-repair): the artifacts/qq-chromium-parity fixtures are not in the repository"]
#[cfg(target_os = "macos")]
fn css_semibold_font_selection_matches_repository_chromium() {
    crate::test_thread::run(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/qq-chromium-parity/font-fixture");
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let registry = crate::CreateLayoutRegistry();
        let mut page = Page::Create(
            Rc::new(RefCell::new(Loader(root.clone(), trace.clone()))),
            Rc::new(RefCell::new(SkiaImageDecoder)),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreatePageHostEnvironment(160, 96),
            Some(crate::page::ScriptEnvironment {
                runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                    4 * 1024 * 1024,
                )),
                xhr: Box::new(XHR),
                user_agent: "source-fixture".into(),
                user_agent_metadata: Default::default(),
            }),
            Some(Rc::new(RefCell::new(Client {
                chrome: Default::default(),
                trace,
                frames,
            }))),
        );
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let rgba =
            crate::paint_artifact_raster::RasterizePaintArtifact(&page.CurrentPaintArtifact().unwrap(), 160, 96);
        std::fs::write(root.join("rust.rgba"), &rgba).unwrap();
        let expected =
            std::fs::read(root.join("chromium.rgba")).expect("repository Chromium reference pixels");
        let count = rgba
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(count, 0, "repository Chromium semibold text");
    });
}

#[test]
#[ignore = "TODO(test-repair): the artifacts/qq-chromium-parity fixtures are not in the repository"]
fn image_mipmap_sampling_matches_repository_chromium() {
    crate::test_thread::run(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/qq-chromium-parity/image-fixture");
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let rgba =
            crate::paint_artifact_raster::RasterizePaintArtifact(&page.CurrentPaintArtifact().unwrap(), 160, 96);
        std::fs::write(root.join("rust.rgba"), &rgba).unwrap();
        let expected =
            std::fs::read(root.join("chromium.rgba")).expect("repository Chromium reference pixels");
        let count = rgba
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(count, 0, "repository Chromium image sampling");
    });
}

// html_select_element.cc ResetToDefaultSelection picks the first option that
// is not IsDisabledFormControl(); a select disabled by its fieldset (which
// makes the option match :disabled) still selects its first option.
#[test]
fn disabled_select_still_selects_first_option() {
    crate::test_thread::run(|| {
        let root =
            std::env::temp_dir().join(format!("disabled-select-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><fieldset disabled><select id=a><option>A</option></select></fieldset>
            <select id=b disabled><option>B</option></select>
            <select id=c><option disabled>X</option><option>C</option></select>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        let result = page.Evaluate(r#"
            var a=document.getElementById('a'),b=document.getElementById('b'),c=document.getElementById('c');
            if(a.selectedIndex!==0||a.value!=='A')throw Error('fieldset-disabled select '+a.selectedIndex);
            if(b.selectedIndex!==0||b.value!=='B')throw Error('disabled select '+b.selectedIndex);
            if(c.selectedIndex!==1||c.value!=='C')throw Error('disabled option skipped '+c.selectedIndex);
            var d=document.createElement('select');d.disabled=true;d.appendChild(new Option('D'));
            if(d.selectedIndex!==0)throw Error('inserted option '+d.selectedIndex);
        "#, "fixture:disabled-select").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn element_scroll_offsets_clamp_and_invalidate_cached_geometry() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!("layoutng-scroll-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
            body{margin:0}#scroller{width:100px;height:40px;overflow:hidden;zoom:80%}
            #content{width:200px;height:120px;background:red}
            </style><div id=scroller><div id=content></div></div>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let result = page.Evaluate(r#"
            var scroller=document.getElementById('scroller'),content=document.getElementById('content');
            var descriptor=Object.getOwnPropertyDescriptor(Element.prototype,'scrollTop');
            if(typeof descriptor.get!=='function'||typeof descriptor.set!=='function')throw Error('scroll descriptor');
            var before=content.getBoundingClientRect();
            scroller.scrollTo({left:25,top:30});
            if(scroller.scrollLeft!==25||scroller.scrollTop!==30)throw Error('scroll offsets');
            var after=content.getBoundingClientRect();
            if(Math.abs(before.x-after.x-20)>0.001||Math.abs(before.y-after.y-24)>0.001)throw Error('stale geometry');
            scroller.scrollBy(200,200);
            if(scroller.scrollLeft!==100||scroller.scrollTop!==80)throw Error('upper clamp');
            scroller.scrollTo(-100,-100);
            if(scroller.scrollLeft!==0||scroller.scrollTop!==0)throw Error('lower clamp');
            scroller.scrollTop=NaN;
            if(scroller.scrollTop!==0)throw Error('nonfinite scroll');
            if(document.createElement('video').canPlayType('video/mp4')!=='maybe')throw Error('media container without codecs');
        "#, "fixture:scroll").unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn scroll_event_updates_intersection_observer_after_geometry_commit() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!(
            "layoutng-scroll-intersection-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
            body{margin:0}#scroller{width:100px;height:40px;overflow:hidden}
            #spacer{height:80px}#target{width:20px;height:20px}
            </style><div id=scroller><div id=zero></div><div id=spacer></div><div id=target></div></div>
            <script>
            var scrollEvents=0, scrollRects=[], intersections=[], zeroIntersections=[], resizeWidths=[], scrollerElement=document.getElementById('scroller'),
              targetElement=document.getElementById('target');
            scrollerElement.addEventListener('scroll',()=>{scrollEvents++;scrollRects.push(targetElement.getBoundingClientRect().top)});
            var marginObserver=new IntersectionObserver(entries=>intersections.push(entries.at(-1).isIntersecting),
              {root:scrollerElement,rootMargin:'0px 0px 45px'});
            if(marginObserver.rootMargin!=='0px 0px 45px 0px')throw Error('root margin canonicalization');
            marginObserver.observe(targetElement);
            var zeroObserver=new IntersectionObserver(entries=>zeroIntersections.push({intersecting:entries.at(-1).isIntersecting,ratio:entries.at(-1).intersectionRatio}),
              {root:scrollerElement});
            zeroObserver.observe(document.getElementById('zero'));
            var resizeObserver=new ResizeObserver(entries=>resizeWidths.push(...entries.map(entry=>entry.contentRect.width)));
            resizeObserver.observe(targetElement);
            resizeObserver.observe(targetElement);
            </script>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        let initial = page
            .Evaluate(
                "if(!('intersectionRatio' in IntersectionObserverEntry.prototype)||!('isIntersecting' in IntersectionObserverEntry.prototype))throw Error('native observer feature detection');if(intersections.length!==1||intersections[0]!==true)throw Error('initial root-margin intersection '+JSON.stringify({intersections,target:targetElement.getBoundingClientRect(),root:scrollerElement.getBoundingClientRect()}));if(zeroIntersections.length!==1||!zeroIntersections[0].intersecting||zeroIntersections[0].ratio!==1)throw Error('zero-area sentinel '+JSON.stringify(zeroIntersections));if(resizeWidths.length!==1||Math.abs(resizeWidths[0]-20)>.01)throw Error('initial resize observation '+JSON.stringify(resizeWidths));if(new IntersectionObserver(()=>{},{rootMargin:'10%'}).rootMargin!=='10% 10% 10% 10%')throw Error('percent margin');try{new IntersectionObserver(()=>{},{rootMargin:'1em'});throw Error('invalid margin accepted')}catch(error){if(error.message==='invalid margin accepted')throw error}",
                "fixture:initial-intersection",
            )
            .unwrap();
        assert!(initial.Succeeded(), "{:?}", initial.exception);
        let repeated = page
            .Evaluate(
                "resizeObserver.observe(targetElement)",
                "fixture:repeat-resize-observe",
            )
            .unwrap();
        assert!(repeated.Succeeded(), "{:?}", repeated.exception);
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        let unchanged = page
            .Evaluate(
                "if(resizeWidths.length!==1)throw Error('unchanged resize redelivered '+JSON.stringify(resizeWidths))",
                "fixture:unchanged-resize-observe",
            )
            .unwrap();
        assert!(unchanged.Succeeded(), "{:?}", unchanged.exception);
        let resized = page
            .Evaluate(
                "targetElement.style.width='30px'",
                "fixture:resize-observer-change",
            )
            .unwrap();
        assert!(resized.Succeeded(), "{:?}", resized.exception);
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let resize_check = page
            .Evaluate(
                "if(resizeWidths.length!==2||Math.abs(resizeWidths[1]-30)>.01)throw Error('changed resize missing '+JSON.stringify(resizeWidths))",
                "fixture:resize-observer-change-check",
            )
            .unwrap();
        assert!(resize_check.Succeeded(), "{:?}", resize_check.exception);
        let layouts_before_scroll = page.FullLayoutLifecycleCount();

        let changed = page
            .Evaluate(
                "scrollerElement.scrollTop=80",
                "fixture:scroll-intersection",
            )
            .unwrap();
        assert!(changed.Succeeded(), "{:?}", changed.exception);
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let check = page
            .Evaluate(
                "if(scrollEvents!==1||Math.abs(scrollRects[0]-20)>.01||intersections.at(-1)!==true||zeroIntersections.at(-1).intersecting!==false||zeroIntersections.at(-1).ratio!==0)throw Error('scroll lifecycle '+JSON.stringify({scrollEvents,scrollRects,intersections,zeroIntersections}))",
                "fixture:scroll-intersection-check",
            )
            .unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        assert_eq!(
            page.FullLayoutLifecycleCount(),
            layouts_before_scroll,
            "scroll-event geometry must reuse retained layout"
        );
        let restored = page
            .Evaluate(
                "scrollerElement.scrollTop=0",
                "fixture:scroll-intersection-restore",
            )
            .unwrap();
        assert!(restored.Succeeded(), "{:?}", restored.exception);
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let restored = page.Evaluate(
            "if(scrollEvents!==2||zeroIntersections.at(-1).intersecting!==true||zeroIntersections.at(-1).ratio!==1)throw Error('zero sentinel did not restore '+JSON.stringify({scrollEvents,zeroIntersections}))",
            "fixture:scroll-intersection-restored-check",
        ).unwrap();
        assert!(restored.Succeeded(), "{:?}", restored.exception);

        // A layout-only change can move an observed load sentinel out of the
        // viewport. Refresh that state before a later direct scroll to the new
        // bottom, or stale inside->inside state suppresses the callback.
        let moved = page
            .Evaluate(
                "document.getElementById('spacer').style.height='160px'",
                "fixture:intersection-layout-change",
            )
            .unwrap();
        assert!(moved.Succeeded(), "{:?}", moved.exception);
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let outside = page
            .Evaluate(
                "if(intersections.at(-1)!==false)throw Error('layout did not update intersection '+JSON.stringify(intersections))",
                "fixture:intersection-layout-change-check",
            )
            .unwrap();
        assert!(outside.Succeeded(), "{:?}", outside.exception);

        let bottom = page
            .Evaluate(
                "scrollerElement.scrollTop=999",
                "fixture:intersection-direct-bottom",
            )
            .unwrap();
        assert!(bottom.Succeeded(), "{:?}", bottom.exception);
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let bottom = page
            .Evaluate(
                "if(intersections.at(-1)!==true)throw Error('direct bottom did not re-enter '+JSON.stringify(intersections))",
                "fixture:intersection-direct-bottom-check",
            )
            .unwrap();
        assert!(bottom.Succeeded(), "{:?}", bottom.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn viewport_scroll_reaches_window_and_updates_client_rects() {
    crate::test_thread::run(|| {
        use layout::values::Offset;
        use document::ScrollMutation;
        let root =
            std::env::temp_dir().join(format!("layoutng-viewport-scroll-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>body{margin:0;height:2200px}#anchor{position:absolute;top:1500px;width:20px;height:20px}#fixed{position:fixed;top:0;left:0;width:80px;height:20px}</style>
            <div id=fixed></div><div id=anchor></div><script>
            var windowScrolls=0, documentScrolls=0;
            window.addEventListener('scroll',()=>windowScrolls++);
            document.addEventListener('scroll',()=>documentScrolls++);
            </script>"#,
        ).unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        let root_element = {
            let owner = page.Document();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .find_map(|index| {
                    document
                        .Node(index)
                        .IsHTMLElement("html")
                        .then_some(document.Node(index).Id())
                })
                .unwrap()
        };
        page.SetScrollOffset(ScrollMutation {
            target_node_id: root_element,
            offset: Offset { x: 0.0, y: 1000.0 },
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        })
        .unwrap();
        for _ in 0..4 {
            page.RunTask().unwrap();
        }
        let result = page.Evaluate(
            "const r=document.getElementById('anchor').getBoundingClientRect(),f=document.getElementById('fixed').getBoundingClientRect();if(document.scrollingElement!==document.documentElement||document.documentElement.scrollTop!==1000||windowScrolls!==1||documentScrolls!==1||Math.abs(r.top-500)>0.01||Math.abs(f.top)>0.01)throw Error(JSON.stringify({scrollingElement:document.scrollingElement&&document.scrollingElement.tagName,scrollTop:document.documentElement.scrollTop,windowScrolls,documentScrolls,rect:r,fixed:f}));",
            "fixture:viewport-scroll",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn blocking_wheel_reaches_dom_once_and_propagates_cancellation() {
    crate::test_thread::run(|| {
        use interaction::input_events::{InputEvent, Offset, WheelEvent, WheelPhase};
        let root = std::env::temp_dir().join(format!("layoutng-blocking-wheel-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><div id="box" style="height:2000px">scroll</div>
            <script>
            var calls = 0;
            document.getElementById("box").addEventListener("wheel", e => {
                calls++;
                e.preventDefault();
            }, {passive:false});
            </script>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        let result = page
            .Dispatch(&InputEvent::Wheel(WheelEvent {
                compositor_owned: true,
                phase: WheelPhase::kBegan,
                position: Offset { x: 16., y: 16. },
                delta: Offset { x: 0., y: -64. },
                ..Default::default()
            }))
            .unwrap();
        let check = page
            .Evaluate("if (calls !== 1) throw Error(calls)", "fixture:wheel")
            .unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        assert!(result.default_prevented);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn mouse_move_dispatches_dom_boundary_events_in_chromium_order() {
    crate::test_thread::run(|| {
        let root =
            std::env::temp_dir().join(format!("layoutng-mouse-boundary-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>body{margin:0}div{display:inline-block;width:50px;height:50px}</style>
            <div id=a></div><div id=b></div><script>
            var boundary=[];
            for(const element of [document.getElementById('a'),document.getElementById('b')]) for(const type of ['mouseout','mouseleave','mouseover','mouseenter'])
              element.addEventListener(type,event=>boundary.push(type+':'+event.target.id));
            </script>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        for x in [25.0, 75.0] {
            page.Dispatch(&interaction::input_events::InputEvent::Mouse(
                interaction::input_events::MouseEvent {
                    r#type: interaction::input_events::MouseEventType::kMove,
                    position: interaction::input_events::Offset { x, y: 25.0 },
                    ..Default::default()
                },
            ))
            .unwrap();
        }
        let check = page
            .Evaluate(
                "if(boundary.join(',')!=='mouseover:a,mouseenter:a,mouseout:a,mouseleave:a,mouseover:b,mouseenter:b')throw Error(boundary.join(','))",
                "fixture:mouse-boundary",
            )
            .unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn begin_frame_recomputes_hover_after_layout_under_stationary_mouse() {
    crate::test_thread::run(|| {
        let root =
            std::env::temp_dir().join(format!("layoutng-layout-hover-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>body{margin:0}div{display:inline-block;width:50px;height:50px}</style>
            <div id=a></div><div id=b></div><script>
            var boundary=[];
            for(const element of [document.getElementById('a'),document.getElementById('b')]) for(const type of ['mouseout','mouseleave','mouseover','mouseenter'])
              element.addEventListener(type,event=>boundary.push(type+':'+event.target.id));
            </script>"#,
        ).unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        page.Dispatch(&interaction::input_events::InputEvent::Mouse(
            interaction::input_events::MouseEvent {
                r#type: interaction::input_events::MouseEventType::kMove,
                position: interaction::input_events::Offset { x: 25.0, y: 25.0 },
                ..Default::default()
            },
        ))
        .unwrap();
        assert!(page
            .Evaluate(
                "boundary=[];document.getElementById('a').style.display='none'",
                "fixture:layout-hover"
            )
            .unwrap()
            .Succeeded());
        let now = std::time::Instant::now();
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: 1,
            frame_time: now,
            deadline: now + std::time::Duration::from_millis(16),
            interval: std::time::Duration::from_millis(16),
        })
        .unwrap();
        let check = page.Evaluate(
            "if(boundary.join(',')!=='mouseout:a,mouseleave:a,mouseover:b,mouseenter:b')throw Error(boundary.join(','))",
            "fixture:layout-hover-check",
        ).unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn scrolling_preserves_old_fragment_snapshots_caret_and_late_resource_discovery() {
    crate::test_thread::run(|| {
        use interaction::input_events::{FocusEvent, InputEvent};
        use layout::values::Offset;
        use document::ScrollMutation;
        let root =
            std::env::temp_dir().join(format!("layoutng-scroll-retention-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
            body{margin:0}#s{width:150px;height:60px;overflow:hidden}
            #content{height:240px}input{display:block;width:90px;height:24px}
            </style><div id=s><div id=content><input id=edit value=abc>
            <img id=photo width=20 height=20 src=first.svg></div></div>"#,
        )
        .unwrap();
        for (name, color) in [("first.svg", "red"), ("second.svg", "blue")] {
            std::fs::write(root.join(name), format!("<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'><rect width='20' height='20' fill='{color}'/></svg>")).unwrap();
        }
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();
        let find = |page: &Page, name: &str| {
            let owner = page.Document();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .find_map(|i| {
                    document
                        .Node(i)
                        .FindAttribute("id")
                        .is_some_and(|a| a.value == name)
                        .then_some(document.Node(i).Id())
                })
                .unwrap()
        };
        page.SetActive(true).unwrap();
        page.Dispatch(&InputEvent::Focus(FocusEvent {
            target_node_id: find(&page, "edit"),
            ..Default::default()
        }))
        .unwrap();
        let before_caret = page.Caret().expect("focused active input has a caret");
        // Native presentation and headless readback use Page's resident tile resources.
        let mut target = vec![0; 160 * 96];
        page.PaintInto(
            160,
            96,
            1.0,
            &mut target,
            software_renderer::PixelFormat::Rgba8888,
            160,
        )
        .unwrap();
        let first_pixels = target.clone();
        page.PaintInto(
            160,
            96,
            1.0,
            &mut target,
            software_renderer::PixelFormat::Rgba8888,
            160,
        )
        .unwrap();
        assert_eq!(target, first_pixels);
        let snapshot = page.CurrentFrame().unwrap().fragments.clone();
        let requests = trace
            .borrow()
            .iter()
            .filter(|s| s.starts_with("request\t"))
            .count();
        page.SetScrollOffset(ScrollMutation {
            target_node_id: find(&page, "s"),
            offset: Offset { x: 0.0, y: 3.0 },
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        })
        .unwrap();
        assert!(snapshot.PtrEq(&page.CurrentFrame().unwrap().fragments));
        // The resident result is live: the scroll repaints from the same
        // fragments (a handle alone can no longer be painted; Paint borrows
        // the LayoutEngine's result).
        page.PaintInto(
            160,
            96,
            1.0,
            &mut target,
            software_renderer::PixelFormat::Rgba8888,
            160,
        )
        .unwrap();
        assert_ne!(
            target, first_pixels,
            "a fragment handle is a live pointer view, not a copied snapshot"
        );
        let after_caret = page.Caret().expect("scroll must retain caret paint state");
        assert!(after_caret.visible);
        assert_eq!(before_caret.rect.y - after_caret.rect.y, 3.0);
        drop(snapshot);
        let retained = page.CurrentFrame().unwrap().fragments.clone();
        page.SetScrollOffset(ScrollMutation {
            target_node_id: find(&page, "s"),
            offset: Offset { x: 0.0, y: 6.0 },
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        })
        .unwrap();
        assert!(
            retained.PtrEq(&page.CurrentFrame().unwrap().fragments),
            "engine and measurement ownership must not force a fragment tree copy on scroll"
        );
        assert_eq!(
            requests,
            trace
                .borrow()
                .iter()
                .filter(|s| s.starts_with("request\t"))
                .count()
        );
        let changed = page.Evaluate(r#"
            var loaded=[]; document.getElementById('photo').onload=function(){loaded.push('second')};
            document.getElementById('photo').src='second.svg';
            var sheet=document.createElement('style');
            sheet.textContent="@font-face{font-family:Downloaded;src:url(font.ttf)}#content{font-family:Downloaded}";
            document.head.appendChild(sheet);
            document.getElementById('content').getBoundingClientRect();
        "#, "fixture:late-scroll-resources").unwrap();
        assert!(changed.Succeeded(), "{:?}", changed.exception);
        for _ in 0..20 {
            page.RunTask().unwrap();
        }
        let check = page
            .Evaluate(
                "if(loaded.length!==1||loaded[0]!=='second')throw Error('late load event')",
                "fixture:late-scroll-check",
            )
            .unwrap();
        assert!(check.Succeeded(), "{:?}", check.exception);
        assert!(page
            .CurrentPaintArtifact()
            .unwrap()
            .resources
            .as_ref()
            .unwrap()
            .fonts
            .iter()
            .any(|font| font.family.eq_ignore_ascii_case("Downloaded")));
        for name in ["second.svg", "font.ttf"] {
            assert_eq!(
                trace
                    .borrow()
                    .iter()
                    .filter(|s| s.starts_with("request\t")
                        && s.split('\t').nth(2).is_some_and(|url| url.ends_with(name)))
                    .count(),
                1,
                "late reference {name}"
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
#[ignore = "TODO(test-repair): the artifacts/qq-chromium-parity fixtures are not in the repository"]
fn css_zoom_matches_repository_chromium_geometry_and_pixels() {
    crate::test_thread::run(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/qq-chromium-parity/zoom-fixture");
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let probe = std::fs::read_to_string(root.join("../../zoom-probe.js"))
            .expect("repository Chromium zoom probe");
        let expected = std::fs::read_to_string(root.join("chromium-metrics.json"))
            .expect("repository Chromium zoom metrics");
        let result = page
            .Evaluate(
                &format!(
                    r#"
            var actual = JSON.parse({probe});
            var expected = {expected};
            for(var i=0;i<expected.length;i++)for(var key of Object.keys(expected[i])){{
                var a=actual[i][key],b=expected[i][key];
                if(typeof b==='number' ? Math.abs(a-b)>0.0001 : a!==b)
                    throw Error(expected[i].id+'.'+key+': '+a+' != '+b);
            }}
        "#
                ),
                "fixture:repository-chromium-zoom",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        let rgba =
            crate::paint_artifact_raster::RasterizePaintArtifact(&page.CurrentPaintArtifact().unwrap(), 160, 96);
        assert_eq!(
            rgba,
            std::fs::read(root.join("chromium.rgba")).expect("repository Chromium zoom pixels")
        );
        assert!(!trace.borrow().iter().any(|s| s.starts_with("script-error")));
    });
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-apply-parse fixture directory"]
fn apply_parse_document_lifecycle_and_frames_match_cpp() {
    crate::test_thread::run(apply_parse_document);
}
fn apply_parse_document() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../artifacts/cpp-reference/page-apply-parse");
    let trace = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(RefCell::new(Vec::new()));
    let mut page = create_page(&root, &trace, &frames);
    assert!(page.CurrentFrame().is_none());
    record(&page, "empty", &trace);
    let prepare = std::fs::read_to_string(root.join("prepare.js")).unwrap();
    assert!(page
        .Evaluate(&prepare, "fixture:prepare")
        .unwrap()
        .exception
        .is_none());
    assert!(page.CurrentFrame().is_none());
    let markup = std::fs::read_to_string(root.join("page.html")).unwrap();
    assert!(
        !markup.is_char_boundary(16 * 1024),
        "exercise source default chunk boundary inside UTF8"
    );
    let parse = |value| dom::dom_mutation::DOMMutation {
        mutation_type: dom::dom_mutation::DOMMutationType::kParseDocument,
        value,
        ..Default::default()
    };
    page.ApplyDOMMutation(parse(markup)).unwrap();
    record(&page, "apply", &trace);
    page.RunTask().unwrap();
    record(&page, "tasks", &trace);
    let error = page
        .ApplyDOMMutation(parse("<body id=wrong>Wrong</body>".into()))
        .unwrap_err();
    trace.borrow_mut().push(format!("parse-error\t{error}"));
    record(&page, "rejected", &trace);
    let verify = std::fs::read_to_string(root.join("verify.js")).unwrap();
    assert!(page
        .Evaluate(&verify, "fixture:verify")
        .unwrap()
        .exception
        .is_none());
    record(&page, "evaluate", &trace);
    trace.borrow_mut().push(format!("url\t{}", page.URL()));
    let actual = trace.borrow().join("\n") + "\n";
    std::fs::write(root.join("results-rust.tsv"), &actual).unwrap();
    assert_eq!(actual, std::fs::read_to_string(root.join("results.tsv")).unwrap(),
        "direct Page mutation must preserve source lifecycle, resource and task order without navigation commit/finish");
    assert_eq!(frames.borrow().len(), 3);
    for (i, frame) in frames.borrow().iter().enumerate() {
        let expected = std::fs::read(root.join(format!("frame-{}.rgba", i + 1))).unwrap();
        std::fs::write(root.join(format!("frame-rust-{}.rgba", i + 1)), frame).unwrap();
        assert_eq!(frame.len(), expected.len());
        let differences = frame
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            differences,
            0,
            "Apply(ParseDocument) native frame {}",
            i + 1
        );
        eprintln!(
            "native Apply(ParseDocument) frame {}: 0/15360 pixels differ",
            i + 1
        );
    }
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-without-js fixture directory"]
fn page_without_javascript_open_and_apply_match_cpp() {
    crate::test_thread::run(|| {
        for mode in ["open", "apply", "open-alpha"] {
            without_javascript(mode);
        }
    });
}
fn without_javascript(mode: &str) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../artifacts/cpp-reference/page-without-js")
        .join(mode);
    let trace = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(RefCell::new(Vec::new()));
    let registry = crate::CreateLayoutRegistry();
    let mut space = crate::CreatePageHostEnvironment(160, 96);
    space.fonts = vec![FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader(root.clone(), trace.clone()))),
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
        space,
        None,
        Some(Rc::new(RefCell::new(Client {
            chrome: Default::default(),
            trace: trace.clone(),
            frames: frames.clone(),
        }))),
    );
    let record = |page: &Page, stage: &str| {
        self::record(page, stage, &trace);
        let owner = page.Document();
        let d = owner.GetDocument();
        fn checked(d: &Document, i: usize, trace: &Rc<RefCell<Vec<String>>>) {
            if d.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == "check")
            {
                trace
                    .borrow_mut()
                    .push(format!("checked\t{}", d.ControlChecked(i) as u8));
            }
            for &c in d.Node(i).Children() {
                checked(d, c, trace);
            }
        }
        checked(d, d.Root(), &trace);
    };
    let evaluate = |page: &mut Page| {
        let result = page
            .Evaluate("throw Error('must-not-run')", "fixture:disabled")
            .unwrap();
        let e = result.exception.expect("no-runtime Evaluate must fail");
        trace.borrow_mut().push(format!(
            "evaluate\t{}\t{}\t{}\t{}\t{}",
            e.kind as u8, e.message, e.source_name, e.line, e.column
        ));
    };
    record(&page, "empty");
    evaluate(&mut page);
    if mode.starts_with("open") {
        page.OpenSynchronously("https://page.test/entry", 7, 2)
            .unwrap();
    } else {
        page.AddParsedStyleSheet(document_resources::CSSOMMutation {
            style_sheet: style::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "body{margin:0;background:white}#box{width:30px;height:10px;background:#2458a6}"),base_url:String::new()
        }).unwrap();
        page.ApplyDOMMutation(
            dom::dom_mutation::DOMMutation {
                mutation_type: dom::dom_mutation::DOMMutationType::kParseDocument,
                value: std::fs::read_to_string(root.join("page.html")).unwrap(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    record(&page, "parsed");
    evaluate(&mut page);
    page.RunTask().unwrap();
    record(&page, "tasks");
    let find = |page: &Page, id: &str| {
        fn find(d: &Document, i: usize, id: &str) -> Option<u64> {
            if d.Node(i).FindAttribute("id").is_some_and(|a| a.value == id) {
                return Some(d.Node(i).Id());
            }
            d.Node(i).Children().iter().find_map(|&c| find(d, c, id))
        }
        let owner = page.Document();
        let d = owner.GetDocument();
        find(d, d.Root(), id).unwrap()
    };
    let position = {
        let layout = page.GetLayoutEngine();
        let rect = layout
            .Query().Output()
            .unwrap()
            .Node(find(&page, "check"))
            .unwrap()
            .HTMLBoundingClientRectNoLifecycleUpdate(1.0);
        interaction::input_events::Offset {
            x: f64::from(rect.x() + rect.width() / 2.0),
            y: f64::from(rect.y() + rect.height() / 2.0),
        }
    };
    for kind in [
        interaction::input_events::MouseEventType::kDown,
        interaction::input_events::MouseEventType::kUp,
    ] {
        page.Dispatch(&interaction::input_events::InputEvent::Mouse(
            interaction::input_events::MouseEvent {
                r#type: kind,
                position,
                button: interaction::input_events::MouseButton::kPrimary,
                buttons: if kind == interaction::input_events::MouseEventType::kDown {
                    1
                } else {
                    0
                },
                click_count: 1,
                ..Default::default()
            },
        ))
        .unwrap();
    }
    record(&page, "click");
    page.ApplyDOMMutation(
        dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
            target_node_id: find(&page, "box"),
            name: "style".into(),
            value: "width:50px;height:10px;background:#c02537".into(),
            ..Default::default()
        },
    )
    .unwrap();
    record(&page, "mutation");
    trace.borrow_mut().push(format!("url\t{}", page.URL()));
    let actual = trace.borrow().join("\n") + "\n";
    std::fs::write(root.join("results-rust.tsv"), &actual).unwrap();
    assert_eq!(
        actual,
        std::fs::read_to_string(root.join("results.tsv")).unwrap(),
        "source no-runtime {mode} lifecycle/state/resources"
    );
    assert_eq!(frames.borrow().len(), 3);
    for (i, frame) in frames.borrow().iter().enumerate() {
        let expected = std::fs::read(root.join(format!("frame-{}.rgba", i + 1))).unwrap();
        std::fs::write(root.join(format!("frame-rust-{}.rgba", i + 1)), frame).unwrap();
        assert_eq!(frame.len(), expected.len());
        let differences = frame
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differences, 0, "no-runtime {mode} frame {}", i + 1);
        eprintln!(
            "source no-runtime {mode} frame {}: 0/15360 pixels differ",
            i + 1
        );
    }
    // A missing PageClient resolves to the source NullPageClient, independently
    // of whether document parsing was requested.
    let mut silent = Page::Create(
        Rc::new(RefCell::new(Loader(root, trace))),
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
        crate::CreatePageHostEnvironment(160, 96),
        None,
        None,
    );
    assert!(silent.CurrentFrame().is_none());
    assert_eq!(
        silent.Evaluate("1", "").unwrap().exception.unwrap().message,
        "No JavaScript runtime"
    );
}

struct FixtureImageDecoder;
fn decode_image_fixture(
    input: &image_decoders::image_decoder::ImageDecodeInput<'_>,
) -> io::Result<image_decoders::image_decoder::DecodedImage> {
    use image_decoders::image_decoder::DecodedImage;
    match input.bytes {
        b"zero" => Ok(DecodedImage::default()),
        b"short" => Ok(DecodedImage {
            filename_extension: None,
            animation: Default::default(),
            alpha_type: Default::default(),
            width: 2,
            height: 2,
            orientation: Default::default(),
            hot_spot: None,
            animation_frames: Vec::new(),
            rgba8: vec![255, 0, 0, 255],
        }),
        b"failure" => Err(io::Error::other("fixture decoder failed")),
        b"good" => Ok(DecodedImage {
            filename_extension: None,
            animation: Default::default(),
            alpha_type: Default::default(),
            width: 2,
            height: 1,
            orientation: Default::default(),
            hot_spot: None,
            animation_frames: Vec::new(),
            rgba8: vec![255, 0, 0, 255, 0, 255, 0, 255],
        }),
        _ => Err(io::Error::other("unexpected image bytes")),
    }
}
impl image_decoders::image_decoder::ImageDecoder for FixtureImageDecoder {
    fn Decode(
        &mut self,
        input: &image_decoders::image_decoder::ImageDecodeInput<'_>,
    ) -> io::Result<image_decoders::image_decoder::DecodedImage> {
        decode_image_fixture(input)
    }
}
struct StaticFixtureDocumentImage;
impl image_resource::DocumentImage for StaticFixtureDocumentImage {
    fn apply_mutation(
        &mut self,
        _: image_resource::DocumentImageMutation,
    ) -> io::Result<Vec<image_resource::DocumentImageEffect>> {
        Ok(Vec::new())
    }
    fn has_active_animation(&self) -> bool {
        false
    }
}
impl image_resource::DocumentImageDecoder for FixtureImageDecoder {
    fn can_decode(&self, _: &[u8], mime_type: &str) -> bool {
        mime_type == "image/svg+xml"
    }
    fn create(
        &mut self,
        resource_id: image_resource::ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &image_resource::ContainerKey,
    ) -> io::Result<image_resource::CreatedDocumentImage> {
        let decoded = decode_image_fixture(&image_decoders::image_decoder::ImageDecodeInput {
            bytes,
            mime_type,
        })?;
        let expected = (decoded.width as usize)
            .checked_mul(decoded.height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if decoded.width == 0 || decoded.height == 0 || expected != Some(decoded.rgba8.len()) {
            return Err(io::Error::other("invalid fixture document image"));
        }
        let size = image_resource::IntrinsicSize {
            width: decoded.width,
            height: decoded.height,
        };
        let nested_image_id = 1;
        let artifact = paint::artifact::PaintArtifact {
            items: std::sync::Arc::new(vec![paint::artifact::DisplayItem {
                r#type: paint::artifact::DisplayItemType::kDrawImageRect,
                rect: paint::artifact::PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: decoded.width as f64,
                    height: decoded.height as f64,
                },
                source_rect: paint::artifact::PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: decoded.width as f64,
                    height: decoded.height as f64,
                },
                resource_id: nested_image_id,
                ..Default::default()
            }].into()),
            resources: Some(std::sync::Arc::new(
                layout::result::PaintResources {
                    images: vec![layout::values::PaintImage {
                        id: nested_image_id,
                        revision: 1,
                        width: decoded.width,
                        height: decoded.height,
                        content: image_resource::PaintImageContent::bitmap(decoded.rgba8),
                        ..Default::default()
                    }].into(),
                    ..Default::default()
                },
            )),
            ..Default::default()
        };
        let record = std::sync::Arc::new(paint::artifact::NewDocumentPaintArtifactRecord(
            std::sync::Arc::new(artifact),
            size,
            size,
            container.clone(),
        ));
        Ok(image_resource::CreatedDocumentImage {
            initial_frame: std::sync::Arc::new(image_resource::DocumentImageFrame {
                animation_info: image_resource::PaintImageAnimationInfo::confirmed_static(),
                completion_state: image_resource::PaintImageCompletionState::Done,
                resource_id,
                revision: 1,
                intrinsic_size: size,
                natural_sizing: None,
                container_key: container.clone(),
                record,
            }),
            image: Box::new(StaticFixtureDocumentImage),
            effects: Vec::new(),
        })
    }
}

fn create_image_fixture_page(
    root: &std::path::Path,
    trace: &Rc<RefCell<Vec<String>>>,
    frames: &Rc<RefCell<Vec<Vec<u8>>>>,
    javascript: bool,
) -> Page {
    let mut space = crate::CreatePageHostEnvironment(160, 96);
    space.fonts = vec![FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let loader = Rc::new(RefCell::new(Loader(root.to_path_buf(), trace.clone())));
    let images = Rc::new(RefCell::new(FixtureImageDecoder));
    let documents = Rc::new(RefCell::new(FixtureImageDecoder));
    let client = Rc::new(RefCell::new(Client {
        chrome: Default::default(),
        trace: trace.clone(),
        frames: frames.clone(),
    }));
    let environment = javascript.then(|| crate::page::ScriptEnvironment {
        runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
            4 * 1024 * 1024,
        )),
        xhr: Box::new(XHR),
        user_agent: "source-fixture".into(),
        user_agent_metadata: Default::default(),
    });
    Page::Create(loader, images, documents, space, environment, Some(client))
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-image-errors fixture directory"]
fn automatic_image_failures_events_and_frames_match_cpp() {
    crate::test_thread::run(|| {
        for mode in ["js", "no-js", "nested-events-pending"] {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../artifacts/cpp-reference/page-image-errors")
                .join(mode);
            let trace = Rc::new(RefCell::new(Vec::new()));
            let frames = Rc::new(RefCell::new(Vec::new()));
            let mut page = create_image_fixture_page(&root, &trace, &frames, mode != "no-js");
            page.OpenSynchronously("https://page.test/entry", 7, 2)
                .unwrap();

            record(&page, "open", &trace);
            {
                let owner = page.Document();
                for name in [
                    "zero.raster",
                    "short.svg",
                    "failure.raster",
                    "good.raster",
                    "good.svg",
                ] {
                    let value = owner
                        .GetDocument()
                        .ImageResourceFor(name)
                        .map_or("missing".into(), |r| {
                            format!("{}\t{}\t{}", r.id, r.natural_width, r.natural_height)
                        });
                    trace.borrow_mut().push(format!("image\t{name}\t{value}"));
                }
            }
            let actual = trace.borrow().join("\n") + "\n";
            std::fs::write(root.join("results-rust.tsv"), &actual).unwrap();
            // The later nested-events trace captured the extraction's erroneous
            // body.setAttribute subtree preparation, reentering duplicate load
            // before good's checkpoint. Use the preserved earlier task order;
            // keep both original traces intact as provenance.
            let expected = if mode == "nested-events-pending" {
                "results-before-synchronous.tsv"
            } else {
                "results.tsv"
            };
            assert_eq!(actual, std::fs::read_to_string(root.join(expected)).unwrap(),
                "{mode}: invalid decoded images must fail as resources, consume ids and complete each image DOM task checkpoint");
            assert_eq!(frames.borrow().len(), 1);
            let expected = std::fs::read(root.join("frame-1.rgba")).unwrap();
            let frames = frames.borrow();
            std::fs::write(root.join("frame-rust-1.rgba"), &frames[0]).unwrap();
            assert_eq!(frames[0].len(), expected.len());
            let differences = frames[0]
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differences, 0, "{mode}: native automatic-image frame");
            eprintln!("native automatic image {mode}: 0/15360 pixels differ");
        }
    });
}

#[test]
fn cached_image_host_mutations_and_external_apply_use_dom_tasks() {
    crate::test_thread::run(
        crate::streaming_page_tests::check_cached_image_external_apply_dom_tasks,
    );
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-mutation-observers fixture directory"]
fn mutation_observer_records_delivery_and_frames_match_cpp() {
    crate::test_thread::run(|| run_host_mutation_fixture("page-mutation-observers", 8));
}

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-synthetic-events fixture directory"]
fn synthetic_events_and_nested_host_mutations_match_cpp() {
    crate::test_thread::run(|| run_host_mutation_fixture("page-synthetic-events", 9));
}

// The historical page-modules oracle models synchronous resolver fetch/retry
// and URL-keyed inline-source reuse. Streaming module graphs intentionally
// replace those behaviors; production scheduling/frames are covered by the
// module cases in streaming_page_tests and engine records by document_loader.

#[test]
#[ignore = "TODO(test-repair): needs the untracked artifacts/cpp-reference/page-animation fixture directory"]
fn animation_sampling_cascade_lifecycle_and_frames_match_cpp() {
    crate::test_thread::run(|| {
        run_page_script_fixture(
            "page-animation",
            13,
            &[
                ("stage-1.js", "stage-1"),
                ("stage-2.js", "stage-2"),
                ("stage-3.js", "stage-3"),
                ("stage-4.js", "stage-4"),
                ("stage-5.js", "stage-5"),
                ("stage-6.js", "stage-6"),
            ],
        )
    });
}

fn run_host_mutation_fixture(fixture: &'static str, expected_frame_count: usize) {
    run_page_script_fixture(fixture, expected_frame_count, &[("mutate.js", "evaluate")]);
}

fn run_page_script_fixture(
    fixture: &'static str,
    expected_frame_count: usize,
    scripts: &[(&str, &str)],
) {
    use dom::dom_mutation::{DOMMutation, DOMMutationType};
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../artifacts/cpp-reference")
        .join(fixture);
    let trace = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(RefCell::new(Vec::new()));
    let mut page = create_image_fixture_page(&root, &trace, &frames, true);
    page.OpenSynchronously("https://page.test/entry", 7, 2)
        .unwrap();

    record(&page, "open", &trace);
    {
        let owner = page.Document();
        for name in [
            "zero.raster",
            "short.svg",
            "failure.raster",
            "good.raster",
            "good.svg",
        ] {
            let value = owner
                .GetDocument()
                .ImageResourceFor(name)
                .map_or("missing".into(), |r| {
                    format!("{}\t{}\t{}", r.id, r.natural_width, r.natural_height)
                });
            trace.borrow_mut().push(format!("image\t{name}\t{value}"));
        }
    }
    for &(name, stage) in scripts {
        let script = std::fs::read_to_string(root.join(name)).unwrap();
        assert!(page
            .Evaluate(&script, "fixture:cached-mutation")
            .unwrap()
            .Succeeded());
        record(&page, stage, &trace);
    }
    // Cached-image oracle records several ready callbacks as one task batch.
    // Other fixtures retain their existing single-turn scheduling assertions.
    if fixture == "page-cached-image-events" {
        page.RunFor(std::time::Duration::from_millis(100)).unwrap();
    } else {
        page.RunTask().unwrap();
    }
    assert!(page
        .Evaluate("flushEvents()", "fixture:flush")
        .unwrap()
        .Succeeded());
    record(&page, "tasks", &trace);
    let (body, document, id) = {
        fn find_body(d: &Document, i: usize) -> Option<u64> {
            if d.Node(i).IsHTMLElement("body") {
                return Some(d.Node(i).Id());
            }
            d.Node(i)
                .Children()
                .iter()
                .find_map(|&child| find_body(d, child))
        }
        let owner = page.Document();
        let d = owner.GetDocument();
        (
            find_body(d, d.Root()).unwrap(),
            d.Node(d.Root()).Id(),
            d.NextNodeId(),
        )
    };
    for mutation in [
        DOMMutation {
            mutation_type: DOMMutationType::kCreateElement,
            target_node_id: document,
            name: "img".into(),
            child_node_id: id,
            ..Default::default()
        },
        DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id,
            name: "id".into(),
            value: "external".into(),
            ..Default::default()
        },
        DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id,
            name: "src".into(),
            value: "good.raster".into(),
            ..Default::default()
        },
        DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: body,
            child_node_id: id,
            ..Default::default()
        },
    ] {
        page.ApplyDOMMutation(mutation).unwrap();
    }
    assert!(page
        .Evaluate("flushEvents()", "fixture:flush")
        .unwrap()
        .Succeeded());
    record(&page, "apply", &trace);
    let actual = trace.borrow().join("\n") + "\n";
    std::fs::write(root.join("results-rust.tsv"), &actual).unwrap();
    assert_eq!(actual, std::fs::read_to_string(root.join("results.tsv")).unwrap(),
            "cached image callbacks/checkpoints must happen inside mutation before later style/script preparation and caller continuation");
    let frames = frames.borrow();
    assert_eq!(
        frames.len(),
        expected_frame_count,
        "native Open, Evaluate, tasks, flush and external Apply frame sequence"
    );
    for (i, frame) in frames.iter().enumerate() {
        let expected = std::fs::read(root.join(format!("frame-{}.rgba", i + 1))).unwrap();
        std::fs::write(root.join(format!("frame-rust-{}.rgba", i + 1)), frame).unwrap();
        assert_eq!(frame.len(), expected.len());
        let differences = frame
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differences, 0, "native cached-image frame {}", i + 1);
        eprintln!("native cached image frame {}: 0/15360 pixels differ", i + 1);
    }
}

#[test]
fn ineffective_mutation_reuses_frame_data_and_preserves_presentation() {
    crate::test_thread::run(|| {
        use dom::dom_mutation::{DOMMutation, DOMMutationType};
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/persistent-style-refactor-20261001/frame-fixture");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("page.html"), "<html><body><div id=box style='width:40px;height:20px;background-color:red'></div></body></html>").unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/entry", 13, 3)
            .unwrap();

        let (id, fragments, display, sequence) = {
            let frame = page.CurrentFrame().unwrap();
            let d = page.Document();
            let d = d.GetDocument();
            let id = (0..d.NodeCount())
                .find_map(|i| {
                    d.Node(i)
                        .FindAttribute("id")
                        .filter(|a| a.value == "box")
                        .map(|_| d.Node(i).Id())
                })
                .unwrap();
            (
                id,
                frame.fragments.clone(),
                page.CurrentPaintArtifact().unwrap().items.as_ptr(),
                frame.sequence,
            )
        };
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id,
            name: "class".into(),
            value: "unused".into(),
            ..Default::default()
        })
        .unwrap();
        let frame = page.CurrentFrame().unwrap();
        assert_eq!(frame.sequence, sequence + 1);
        assert!(
            frame.fragments.PtrEq(&fragments),
            "ineffective edit must reuse exported fragments"
        );
        assert_eq!(
            page.CurrentPaintArtifact().unwrap().items.as_ptr(),
            display,
            "ineffective edit must reuse display list"
        );
        assert_eq!(
            frames.borrow()[frames.borrow().len() - 1],
            frames.borrow()[frames.borrow().len() - 2]
        );
    });
}

#[test]
fn unchanged_style_text_does_not_overwrite_cssom_rule_edits() {
    crate::test_thread::run(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../artifacts/persistent-style-refactor-20261001/cssom-fixture");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("page.html"), "<html><head><style id=sheet>#box{width:40px;height:20px}</style></head><body><div id=box></div></body></html>").unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/entry", 13, 3)
            .unwrap();

        assert!(page.Evaluate("var sheet=document.getElementById('sheet').sheet;sheet.insertRule('#box{width:70px}',sheet.cssRules.length);document.documentElement.className='unused';if(getComputedStyle(document.getElementById('box')).width!=='70px')throw Error('CSSOM edit lost');", "fixture:cssom-cache").unwrap().Succeeded());
        assert!(page.Evaluate("document.getElementById('sheet').textContent='#box{width:90px;height:20px}';if(getComputedStyle(document.getElementById('box')).width!=='90px')throw Error('style text edit ignored');", "fixture:cssom-source").unwrap().Succeeded());
    });
}

#[test]
fn css_animation_definition_samples_at_animation_origin_and_is_removed_with_name() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!(
            "rechrom-css-animation-definition-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
              @keyframes reveal { from { opacity:0 } to { opacity:1 } }
              #box { width:20px; height:20px; background:blue; opacity:0 }
              #box.run { animation:reveal 0s both }
            </style><div id=box class=run></div>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096)
            .unwrap();

        let visible = page
            .Evaluate(
                "if(getComputedStyle(document.getElementById('box')).opacity!=='1')throw Error('CSS animation sample missing')",
                "fixture:css-animation-sample",
            )
            .unwrap();
        assert!(visible.Succeeded(), "{:?}", visible.exception);
        let removed = page
            .Evaluate(
                "document.getElementById('box').className='';if(getComputedStyle(document.getElementById('box')).opacity!=='0')throw Error('removed CSS animation sample survived')",
                "fixture:css-animation-remove",
            )
            .unwrap();
        assert!(removed.Succeeded(), "{:?}", removed.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
#[ignore = "manual isolated real QQ loading trace; no network timing assertions"]
fn profile_qq_loading_stall() {
    crate::test_thread::run(|| {
        let options = loader::network::DefaultURLLoaderOptions::default();
        let registry = crate::CreateLayoutRegistry();
        let loader = Rc::new(RefCell::new(
            loader::network::DefaultURLLoader::new(options.clone()).unwrap(),
        ));
        let mut page = Page::Create(
            loader,
            Rc::new(RefCell::new(SkiaImageDecoder)),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreatePageHostEnvironment(1216, 704),
            Some(crate::page::ScriptEnvironment {
                runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                    8 * 1024 * 1024,
                )),
                xhr: loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&options).unwrap(),
                user_agent: options.user_agent,
                user_agent_metadata: Default::default(),
            }),
            None,
        );
        let started = std::time::Instant::now();
        page.Open("https://www.qq.com/", 16384, 4096).unwrap();
        let mut turns = Vec::new();
        let mut first = None;
        while started.elapsed() < std::time::Duration::from_secs(35) {
            let turn = std::time::Instant::now();
            page.RunTask().unwrap();
            let ms = turn.elapsed().as_secs_f64() * 1000.0;
            turns.push(ms);
            if first.is_none() && page.CurrentFrame().is_some() {
                first = Some(started.elapsed().as_secs_f64() * 1000.0);
            }
            if ms > 50.0 {
                eprintln!(
                    "qq-probe-task at_ms={:.3} ms={ms:.3} nodes={} sequence={}",
                    started.elapsed().as_secs_f64() * 1000.0,
                    page.Document().GetDocument().NodeCount(),
                    page.CurrentFrame().map_or(0, |f| f.sequence)
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        turns.sort_by(f64::total_cmp);
        eprintln!("qq-probe-summary first_frame_ms={first:?} turns={} p50_ms={:.3} p95_ms={:.3} max_ms={:.3} over50={} loading={} items={}",turns.len(),turns[turns.len()/2],turns[turns.len()*95/100],turns.last().unwrap(),turns.iter().filter(|&&ms|ms>50.0).count(),page.IsLoading(),page.CurrentPaintArtifact().map_or(0,|artifact|artifact.items.len()));
        {
            let owner = page.Document();
            let document = owner.GetDocument();
            for node in (0..document.NodeCount()).map(|index| document.Node(index)) {
                if node.Name() == "script" {
                    if let Some(src) = node
                        .FindAttribute("src")
                        .filter(|src| src.value.contains("static/js/index.js"))
                    {
                        eprintln!(
                            "qq-index-script-node id={} parent={:?} src={:?}",
                            node.Id(),
                            node.Parent(),
                            src.value
                        );
                    }
                }
            }
        }
        if let Some(artifact) = page.CurrentPaintArtifact() {
            for (width, height, scale) in [(1216, 704, 1.0), (2432, 1408, 2.0)] {
                for iteration in 0..5 {
                    let started = std::time::Instant::now();
                    let pixels = crate::paint_artifact_raster::RasterizePaintArtifactWithScale(
                        &artifact,
                        width,
                        height,
                        scale,
                    );
                    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                    let hash = pixels.iter().fold(0xcbf29ce484222325_u64, |value, &byte| {
                        (value ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                    });
                    eprintln!("qq-direct-raster-probe iteration={iteration} items={} viewport={width}x{height} scale={scale} ms={elapsed:.3} fnv1a64={hash:016x}",artifact.items.len());
                }
            }
            for iteration in 0..5 {
                let started = std::time::Instant::now();
                let pixels =
                    crate::paint_artifact_raster::RasterizePaintArtifactTransparent(&artifact, 1216, 704);
                let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                let hash = pixels.iter().fold(0xcbf29ce484222325_u64, |value, &byte| {
                    (value ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                });
                eprintln!("qq-raster-probe iteration={iteration} items={} viewport=1216x704 scale=1 ms={elapsed:.3} fnv1a64={hash:016x}",artifact.items.len());
            }
        };
    });
}

#[test]
fn css_animation_missing_endpoints_use_each_property_base_value() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!("rechrom-neutral-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
            @keyframes mixed { from {opacity: 1} to {transform:translateX(40px)} }
            #box { width:10px;height:10px;opacity:.5;transform:translateX(20px);
                   animation:mixed 2s linear -1s paused both }
            </style><div id=box></div>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096).unwrap();
        let result = page.Evaluate(
            r#"const el = document.getElementById('box');
               const opacity = getComputedStyle(el).opacity;
               const x = el.getBoundingClientRect().left;
               if (+opacity !== .75 || Math.abs(x - 38) > .01)
                   throw Error('opacity=' + opacity + ', x=' + x);"#,
            "fixture:neutral-endpoints",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn transparent_border_sides_keep_their_rounded_corner_wedges() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!("rechrom-round-join-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><style>
              body { margin:0; background:white }
              div { width:60px; height:60px; border:10px solid transparent;
                    border-top-color:black; border-radius:50% }
            </style><div></div>"#,
        ).unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096).unwrap();
        let pixels = crate::paint_artifact_raster::RasterizePaintArtifactTransparent(
            &page.CurrentPaintArtifact().unwrap(), 160, 96,
        );
        let channel = |x: usize, y: usize| pixels[4 * (160 * y + x)];
        assert!(channel(40, 5) < 10);
        assert!(channel(22, 13) < 10 && channel(57, 13) < 10);
        assert!(channel(40, 13) > 245 && channel(13, 22) > 245);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn listener_errors_use_the_throw_site_even_after_reading_stack() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!("rechrom-listener-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // Same listener code, two script origins. Neither a primitive nor
        // an Error with a materialized stack needs creation metadata.
        for name in ["local", "foreign"] {
            std::fs::write(
                root.join(format!("{name}.js")),
                r#"addEventListener('NAME', e => {
                    if (e.detail) throw 15;
                    const error = new TypeError();
                    void error.stack;
                    throw error;
                });"#.replace("NAME", name),
            ).unwrap();
        }
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><script>
            const seen = [];
            addEventListener('error', e => {
                e.preventDefault();
                seen.push([e.error === 15 || e.error instanceof TypeError,
                           e.filename, e.lineno, e.colno > 0, e.message === 'Script error.']);
            });
            </script><script src="/local.js"></script>
            <script src="https://cdn.test/foreign.js"></script>
            <script>
            for (const name of ['local','foreign']) {
                for (const detail of [false,true])
                    dispatchEvent(new CustomEvent(name, {detail}));
            }
            </script>"#,
        ).unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096).unwrap();
        let result = page.Evaluate(
            r#"const expected = [
                   [true,'https://page.test/local.js',5,true,false],
                   [true,'https://page.test/local.js',2,true,false],
                   [false,'',0,false,true],
                   [false,'',0,false,true]
               ];
               if (JSON.stringify(seen) !== JSON.stringify(expected)) throw Error(JSON.stringify(seen));"#,
            "fixture:listener-error",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn window_error_reports_the_original_exception_once_at_the_script_boundary() {
    crate::test_thread::run(|| {
        let root = std::env::temp_dir().join(format!("rechrom-errors-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("foreign.js"), "throw new Error('private');").unwrap();
        std::fs::write(
            root.join("page.html"),
            r#"<!doctype html><script>
            const seen = [];
            let expected, phase;
            window.onerror = function(message, url, line, column, error) {
                seen.push([phase, arguments.length, error === expected]);
                return true;
            };
            addEventListener('error', e => {
                seen.push([phase, e instanceof ErrorEvent, e.cancelable, e.error === expected,
                           e.target === window, e.defaultPrevented, e.isTrusted]);
                if (phase === 'report') throw new Error('nested');
                if (phase === 'foreign') seen.push([e.message,e.filename,e.lineno,e.colno]);
            });
            phase = 'report';
            reportError(expected = new TypeError());
            phase = 'undefined';
            reportError(expected = undefined);
            phase = 'script';
            throw expected = new TypeError('script');
            </script><script>
            phase = 'listener';
            addEventListener('custom', () => { throw expected = new TypeError('listener') });
            dispatchEvent(new Event('custom'));
            phase = 'foreign';
            expected = null;
            </script><script src="https://cdn.test/foreign.js"></script><script>
            queueMicrotask(() => { phase = 'microtask'; throw expected = new TypeError('job') });
            queueMicrotask(() => seen.push('next'));
            setTimeout(() => { phase = 'timer'; throw expected = new TypeError('timer') }, 0);
            </script>"#,
        )
        .unwrap();
        let trace = Rc::new(RefCell::new(Vec::new()));
        let frames = Rc::new(RefCell::new(Vec::new()));
        let mut page = create_page(&root, &trace, &frames);
        page.OpenSynchronously("https://page.test/page.html", 16384, 4096).unwrap();
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        let result = page.Evaluate(
            r#"const want = [];
               for (const key of ['report','undefined','script','listener','foreign','microtask','timer']) {
                   want.push([key,5,true], [key,true,true,true,true,true,true]);
                   if (key === 'foreign') want.push(['Script error.','',0,0]);
                   if (key === 'microtask') want.push('next');
               }
               if (JSON.stringify(want) !== JSON.stringify(seen)) throw Error(JSON.stringify(seen));"#,
            "fixture:window-error",
        ).unwrap();
        assert!(result.Succeeded(), "{:?} {:?}", result.exception, trace.borrow());
        let errors: Vec<_> = trace.borrow().iter()
            .filter(|s| s.starts_with("script-error")).cloned().collect();
        assert_eq!(errors, ["script-error\tError: nested"]);
        std::fs::remove_dir_all(root).unwrap();
    });
}
