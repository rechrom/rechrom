mod support;
use support::test_thread;

use browser::page::{Page, ScriptEnvironment};
use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};
use std::{cell::RefCell, io, rc::Rc};

struct Response(Option<URLResponse>);
impl URLLoadOperation for Response {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct Loader;
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Response(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: b"<!doctype html><html><body></body></html>".to_vec(),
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
        Err(io::Error::other("unexpected constructed stylesheet XHR"))
    }
}

fn fixture() -> Page {
    fixture_with_host(browser::CreatePageHostEnvironment(640, 480))
}

fn fixture_with_host(host: browser::PageHostEnvironment) -> Page {
    let registry = browser::CreateLayoutRegistry();
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader)),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        host,
        Some(ScriptEnvironment {
            runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                4 * 1024 * 1024,
            )),
            xhr: Box::new(XHR),
            user_agent: "constructed-stylesheet-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        None,
    );
    page.Open("https://constructed-stylesheet.test/", 16384, 4096)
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

#[test]
fn replace_sync_and_shadow_adoption_use_the_native_sheet_path() {
    test_thread::run(|| {
        let mut page = fixture();
        let result = page
            .Evaluate(
                r#"
                const check=(value,message)=>{if(!value)throw Error(message)};
                const near=(actual,expected,message)=>check(Math.abs(actual-expected)<.05,message+': '+actual);
                const host=document.createElement('x-constructed');
                document.body.appendChild(host);
                const root=host.attachShadow({mode:'closed'});
                const target=document.createElement('div');
                target.id='target';
                target.textContent='native sheet';
                root.appendChild(target);
                const sheet=new CSSStyleSheet();
                sheet.replaceSync(':host{display:block} #target{display:block;width:123px;height:37px;background:green}');
                check(sheet.ownerNode===null,'constructed owner');
                check(sheet.cssRules.length===2,'parsed rule list');
                root.adoptedStyleSheets=[sheet];
                check(root.adoptedStyleSheets.length===1&&root.adoptedStyleSheets[0]===sheet,'wrapper identity');
                near(target.getBoundingClientRect().width,123,'adopted width');
                near(target.getBoundingClientRect().height,37,'adopted height');
                check(root.querySelectorAll('style').length===0,'fallback style node');
                sheet.replaceSync('#target{display:block;width:147px;height:41px}');
                near(target.getBoundingClientRect().width,147,'replacement width');
                near(target.getBoundingClientRect().height,41,'replacement height');
                "#,
                "test:constructed-stylesheet",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn inline_sheets_follow_their_owner_and_tree_scope() {
    test_thread::run(|| {
        let mut page = fixture();
        let result = page.Evaluate(
            r#"
            const host = document.createElement('div');
            document.body.appendChild(host);
            const root = host.attachShadow({mode: 'open'});
            const count = document.styleSheets.length;
            const s = document.createElement('style');
            root.appendChild(s);
            const original = s.sheet;
            if (!original || original !== root.styleSheets[0] || document.styleSheets.length !== count)
                throw Error('wrong tree scope');
            original.insertRule('p { color: red }', 0);
            s.textContent = 'div { color: blue }';
            if (s.sheet === original || original.ownerNode !== null || original.cssRules.length !== 1)
                throw Error('old sheet was reused or lost its rules');
            s.sheet.insertRule('p { color: green }', 0);
            if (s.sheet.cssRules.length !== 2) throw Error('rule insertion');
            s.remove();
            if (s.sheet !== null || root.styleSheets.length !== 0) throw Error('sheet remains attached');
            document.head.appendChild(s);
            if (s.sheet.cssRules.length !== 1) throw Error('reinserted style kept CSSOM edits');
            const first = document.createElement('style');
            document.head.insertBefore(first, document.head.firstChild);
            if (!first.sheet || first.sheet !== document.styleSheets[0]) throw Error('wrong tree order');
            "#,
            "test:inline-sheet-lifecycle",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn inline_css_animation_survives_without_web_animations_until_page_shutdown() {
    use style_values::css_registry::{CSSModule, CSS_REGISTRY};
    if !animation::CSS_ANIMATIONS_ENABLED || !CSS_REGISTRY.Contains(CSSModule::Effects) {
        return;
    }
    test_thread::run(|| {
        let mut host = browser::CreatePageHostEnvironment(640, 480);
        host.web_api = browser::WebApiFeatures::new();
        let mut page = fixture_with_host(host);
        let result = page.Evaluate(
            r#"
            if ('Animation' in globalThis || 'AnimationPlaybackEvent' in globalThis ||
                'animate' in Element.prototype || 'getAnimations' in Element.prototype ||
                'timeline' in document || 'getAnimations' in document)
                throw Error('Web Animations installed in a core Window');
            const sheet = document.createElement('style');
            sheet.textContent = '@keyframes fade { from { opacity: .2 } to { opacity: .8 } }' +
                '#target { animation: fade 20s linear -10s paused both }';
            document.head.appendChild(sheet);
            const target = document.createElement('div');
            target.id = 'target';
            document.body.appendChild(target);
            if (!(Math.abs(Number(getComputedStyle(target).getPropertyValue('opacity')) - .5) < .01))
                throw Error('CSS animation did not sample');
            "#,
            "test:css-animation-without-waapi",
        ).unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
        let frame_time = std::time::Instant::now();
        let interval = std::time::Duration::from_millis(16);
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: 1,
            frame_time,
            deadline: frame_time + interval,
            interval,
        }).unwrap();
        // Leave the property animation attached. Teardown must detach it
        // from the element and timeline before releasing the last owner.
        drop(page);
    });
}
