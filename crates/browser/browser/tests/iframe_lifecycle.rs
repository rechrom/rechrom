//! Iframe lifecycle guards: a child frame lays out, re-lays out after a
//! script or size change, and navigates through the same per-frame lifecycle
//! as the main frame. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/frame/local_frame_view.cc
//! (UpdateLifecyclePhases runs every local frame view of the local root) and
//! core/dom/document.cc (UpdateStyleAndLayout for a node updates its frame).
mod support;
use support::test_thread;

use browser::page::Page;
use layout::values::FontFace;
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
            mime_type: "text/html".into(),
            body: self.0.clone(),
            ..Default::default()
        }))))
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

fn fixture(html: &str) -> (Page, Turns) {
    let registry = browser::CreateLayoutRegistry();
    let mut space = browser::CreatePageHostEnvironment(400, 300);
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
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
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
    page.Open("https://page.test/frame.html", 16384, 4096)
        .unwrap();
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
/// (`FrameTree::DidBeginRendering`, reached only from `UpdateRendering`)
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
    let result = page.Evaluate(expression, "iframe-lifecycle-fixture").unwrap();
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
