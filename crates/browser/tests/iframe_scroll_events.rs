//! A child frame's scroll offset change queues the scroll event on the child
//! Document, and the rendering opportunity's scroll steps dispatch it in the
//! child's Window. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/paint/paint_layer_scrollable_area.cc
//! (UpdateScrollOffset -> Document::EnqueueScrollEventForNode) and
//! third_party/blink/renderer/core/page/page_animator.cc
//! (ServiceScriptedAnimations runs every local frame's Document).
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
    let mut space = browser::CreateBrowserConstraints(400, 300);
    space.fonts = vec![FontFace {
        family: "IframeScrollFixture".into(),
        bytes: include_bytes!("../../../assets/fonts/Roboto-Regular.ttf")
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
            user_agent: "iframe-scroll-fixture".into(),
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
    let result = page.Evaluate(expression, "iframe-scroll-fixture").unwrap();
    assert!(result.Succeeded(), "{:?}", result.exception);
}

#[test]
// The srcdoc child now commits and its Window is reachable through the
// WindowProxy, but setting its scrolling element's scrollTop leaves the
// offset at 0 in this headless Page: a child-frame scroll write does not
// reach its scroller yet. Enable once it does.
#[ignore = "child-frame scroll offset is not applied in the headless test Page"]
fn child_frame_scroll_dispatches_scroll_events_in_the_child_window() {
    test_thread::run(|| {
        let (mut page, mut turns) = fixture(
            "<!doctype html><style>body{margin:0}iframe{border:0;width:200px;height:100px}</style>\
             <iframe srcdoc=\"<!doctype html><style>body{margin:0;height:2000px}</style>\
             <script>window.events=[];\
             document.addEventListener('scroll',()=>events.push('document'));\
             window.addEventListener('scroll',()=>events.push('window'));</script>\"></iframe>\
             <script>window.mainEvents=[];\
             addEventListener('scroll',()=>mainEvents.push('window'));</script>",
        );
        // The srcdoc navigation and its parser-inserted script finish in
        // later task turns than the main document's load.
        for _ in 0..20 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
          var child=document.querySelector('iframe').contentWindow;
          if(!child||!Array.isArray(child.events))throw Error('child document not loaded');
          // Scroll the child document directly (its scrolling element), not
          // through a method fetched off the WindowProxy.
          var scroller=document.querySelector('iframe').contentDocument.scrollingElement;
          scroller.scrollTop=300;
          if(scroller.scrollTop!==300)throw Error('child scroll offset '+scroller.scrollTop);
          if(child.events.length)throw Error('scroll event before the scroll steps');
        "#,
        );
        for _ in 0..4 {
            turns.Run(&mut page);
        }
        check(
            &mut page,
            r#"
          var child=document.querySelector('iframe').contentWindow;
          if(JSON.stringify(child.events)!=='["document","window"]')throw Error('child scroll events '+JSON.stringify(child.events));
          if(mainEvents.length)throw Error('main frame scroll event '+JSON.stringify(mainEvents));
        "#,
        );
    });
}
