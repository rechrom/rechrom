//! Author properties and native input properties coexist through production Page.
//! Native HTML construction keeps fragment-parser namespace concerns out of this fixture.
//! https://webidl.spec.whatwg.org/#es-attributes
mod support;
use support::test_thread;

use browser::page::{Page, WebViewClient, WebLocalFrameClient, ScriptEnvironment};
use javascript::{
    javascript_runtime::JavaScriptException, quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
};
use layout::result::{FragmentPaintData, LayoutResultHandle, PaintFragmentCursor};
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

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
            body: b"<!doctype html><html><head><style>body{margin:0;font:16px/20px sans-serif}</style></head><body><x-property-styles id=host></x-property-styles></body></html>".to_vec(),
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
        Err(io::Error::other("unexpected property fixture XHR"))
    }
}
struct ErrorClient(Rc<RefCell<Vec<String>>>, browser::page::PageChromeState);
impl WebViewClient for ErrorClient {
    fn DidEventHandlerChromeEffect(&mut self, effect: browser::page::EventHandlerChromeEffect) {
        self.1.Apply(effect);
    }
}
impl WebLocalFrameClient for ErrorClient {
    fn DidReportScriptError(&mut self, error: &JavaScriptException) {
        self.0.borrow_mut().push(error.message.clone());
    }
}

fn evaluate(page: &mut Page, script: &str) {
    let result = page
        .Evaluate(script, "test:host-property-style-delivery")
        .unwrap();
    assert!(
        result.Succeeded(),
        "property fixture JavaScript failed: {}",
        result
            .exception
            .as_ref()
            .map(|error| error.message.as_str())
            .unwrap_or("")
    );
}

fn fixture() -> (Page, Rc<RefCell<Vec<String>>>) {
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(640, 800);
    constraints.fonts = vec![layout::values::FontFace {
        family: "sans-serif".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let errors = Rc::new(RefCell::new(Vec::new()));
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader)),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        constraints,
        Some(ScriptEnvironment {
            runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                4 * 1024 * 1024,
            )),
            xhr: Box::new(XHR),
            user_agent: "host-property-style-delivery-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        Some(Rc::new(RefCell::new(ErrorClient(
            errors.clone(),
            Default::default(),
        )))),
    );
    page.Open("https://host-property-style-delivery.test/", 16384, 4096)
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() && page.CurrentFrame().is_some() {
            break;
        }
    }
    assert!(!page.IsLoading());
    assert!(page.CurrentFrame().is_some());
    assert!(
        errors.borrow().is_empty(),
        "load errors: {:?}",
        errors.borrow()
    );
    (page, errors)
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
        .unwrap_or_else(|| panic!("missing native DOM node {name}"))
}

fn find(handle: &LayoutResultHandle, id: u64) -> Option<&FragmentPaintData> {
    fn visit(node: PaintFragmentCursor<'_>, id: u64) -> Option<PaintFragmentCursor<'_>> {
        if node.PaintData().ViewNodeId() == id {
            Some(node)
        } else {
            node.Children().find_map(|child| visit(child, id))
        }
    }
    visit(PaintFragmentCursor::FromHandle(handle), id).map(PaintFragmentCursor::PaintData)
}

fn assert_control_state(page: &Page, control_id: u64, checked: bool, value: &str) {
    let owner = page.Document();
    let document = owner.GetDocument();
    let index = document
        .FindNodeById(control_id)
        .expect("native input identity retained");
    assert!(document.Node(index).IsHTMLElement("input"));
    assert_eq!(document.ControlChecked(index), checked);
    assert_eq!(document.ControlValue(index), value);
}

#[test]
fn position_try_detection_agrees_across_style_and_supports_queries() {
    test_thread::run(|| {
        let (mut page, _) = fixture();
        evaluate(
            &mut page,
            r#"
            const style = document.documentElement.style;
            if (!('position' in style) || !CSS.supports('position', 'fixed'))
                throw new Error('missing fixed positioning');
            for (const [name, property, value] of [
                ['positionTry', 'position-try', 'flip-block'],
                ['positionTryFallbacks', 'position-try-fallbacks', 'flip-block'],
                ['positionTryOrder', 'position-try-order', 'most-height']
            ]) {
                if (name in style || property in style || name in getComputedStyle(document.body)
                    || CSS.supports(property, value) || CSS.supports(property + ': ' + value))
                    throw new Error('advertised unavailable fallback placement: ' + property);
            }
            "#,
        );
    });
}

#[test]
fn author_checked_and_value_accessors_deliver_shadow_style_and_source_control_state() {
    test_thread::run(|| {
        let (mut page, errors) = fixture();
        evaluate(
            &mut page,
            r#"
            function check(value, message) { if (!value) throw new Error(message); }
            function near(actual, expected, message) {
                check(Math.abs(actual - expected) < 0.05,
                      message + ': expected ' + expected + ', got ' + actual);
            }
            var writes = [];
            const checkedState = Symbol('checked'), valueState = Symbol('value');
            class PropertyStyles extends HTMLElement {
                constructor() {
                    super();
                    this.checked = false;
                    this.value = 'initial value';
                    this.attachShadow({mode: 'open'});
                }
                get checked() { return this[checkedState]; }
                set checked(value) {
                    writes.push(['checked', this, value]);
                    this[checkedState] = value;
                    this.updateControl();
                }
                get value() { return this[valueState]; }
                set value(value) {
                    writes.push(['value', this, value]);
                    this[valueState] = value;
                    this.updateControl();
                }
                updateControl() {
                    const input = this.shadowRoot && this.shadowRoot.querySelector('input');
                    if (!input) return;
                    input.checked = this.checked;
                    input.value = this.value;
                }
                connectedCallback() {
                    const style = document.createElement('style');
                    style.id = 'fallback-style';
                    style.appendChild(document.createTextNode(
                        'button { display:block; box-sizing:border-box; width:120px; height:40px; padding:0; border:0; margin:0; }' +
                        'input { display:block; width:16px; height:16px; margin:0; }'
                    ));
                    const button = document.createElement('button');
                    button.id = 'styled-button';
                    button.appendChild(document.createTextNode('Toggle'));
                    const input = document.createElement('input');
                    input.id = 'native-control';
                    input.setAttribute('type', 'checkbox');
                    this.shadowRoot.appendChild(style);
                    this.shadowRoot.appendChild(button);
                    this.shadowRoot.appendChild(input);
                    this.updateControl();
                }
            }
            var host = document.getElementById('host');
            customElements.define('x-property-styles', PropertyStyles);
            check(host instanceof PropertyStyles, 'existing host upgraded');
            check(writes.length === 2 && writes[0][0] === 'checked' && writes[1][0] === 'value',
                  'constructor used author checked and value setters exactly once');
            check(writes.every(write => write[1] === host), 'constructor setters preserve host receiver');
            check(host.checked === false && host.value === 'initial value', 'author state retained');
            check(!host.hasAttribute('checked') && !host.hasAttribute('value'), 'author state is not a host attribute');
            var control = host.shadowRoot.querySelector('input');
            var button = host.shadowRoot.querySelector('button');
            var fallbackStyle = host.shadowRoot.querySelector('style');
            check(control instanceof HTMLInputElement && fallbackStyle instanceof HTMLStyleElement,
                  'shadow children retain native interface brands');
            check(control.checked === false && control.value === 'initial value', 'initial native control state');
            check(host.shadowRoot.querySelectorAll('style').length === 1, 'one fallback style delivered');
            var rect = button.getBoundingClientRect();
            near(rect.width, 120, 'fallback style button width');
            near(rect.height, 40, 'fallback style button height');
            check(getComputedStyle(button).width === '120px' && getComputedStyle(button).height === '40px',
                  'fallback style reaches production computed style');
            var contents = document.createElement('main');
            contents.id = 'computed-contents';
            contents.style.display = 'contents';
            document.body.appendChild(contents);
            check(getComputedStyle(contents).display === 'contents',
                  'display:contents computed value is preserved without an own box');
        "#,
        );
        let control_id = id(&page, "native-control");
        assert_control_state(&page, control_id, false, "initial value");
        assert!(
            errors.borrow().is_empty(),
            "upgrade errors: {:?}",
            errors.borrow()
        );
        evaluate(
            &mut page,
            r#"
            host.checked = true;
            host.value = 'updated value';
            check(writes.length === 4 && writes[2][0] === 'checked' && writes[3][0] === 'value',
                  'reactive author writes each invoke one setter');
            check(writes.every(write => write[1] === host), 'reactive setters preserve host receiver');
            check(host.checked === true && host.value === 'updated value', 'reactive author state');
            check(control === host.shadowRoot.querySelector('input'), 'native input identity retained');
            check(control.checked === true && control.value === 'updated value', 'author setters update native control');
            check(host.shadowRoot.querySelectorAll('style').length === 1, 'reactive update does not duplicate fallback style');
            var updatedRect = button.getBoundingClientRect();
            near(updatedRect.width, 120, 'retained button width');
            near(updatedRect.height, 40, 'retained button height');
        "#,
        );
        assert_control_state(&page, control_id, true, "updated value");
        let button_id = id(&page, "styled-button");
        let style_id = id(&page, "fallback-style");
        let frame = page.CurrentFrame().expect("production frame is published");
        let button = find(&frame.fragments, button_id).expect("styled shadow button is published");
        assert_eq!(button.ViewSize().width, 120.0);
        assert_eq!(button.ViewSize().height, 40.0);
        assert!(
            find(&frame.fragments, control_id).is_some(),
            "native input is published in the retained fragment tree"
        );
        assert!(
            find(&frame.fragments, style_id).is_none(),
            "fallback style does not create a layout box"
        );
        assert!(
            errors.borrow().is_empty(),
            "property fixture reported JavaScript errors: {:?}",
            errors.borrow()
        );
    });
}

#[test]
fn author_event_handler_shadow_preserves_real_source_dispatch_until_explicit_removal() {
    test_thread::run(|| {
        let (mut page, errors) = fixture();
        evaluate(
            &mut page,
            r#"
            function check(value, message) { if (!value) throw new Error(message); }
            function equal(actual, expected, message) { check(Object.is(actual, expected), message); }
            const element = document.createElement('button'), events = [], authorWrites = [];
            document.body.appendChild(element);
            const nativeHandler = function(event) { events.push([this, event.type]); };
            element.onclick = nativeHandler;
            equal(element.onclick, nativeHandler, 'native handler getter retains function identity');
            let authorState = 'author initial';
            Object.defineProperty(element, 'onclick', {
                configurable: true,
                get() { return authorState; },
                set(value) { authorWrites.push([this, value]); authorState = value; }
            });
            const authorHandler = function() { throw new Error('author expando must not become a native listener'); };
            element.onclick = authorHandler;
            equal(element.onclick, authorHandler, 'own author getter and setter override native handler attribute');
            check(authorWrites.length === 1 && authorWrites[0][0] === element,
                  'own handler setter executes once with receiver');
            element.dispatchEvent(new Event('click'));
            check(events.length === 1 && events[0][0] === element && events[0][1] === 'click',
                  'native handler remains registered behind author shadow');
            delete element.onclick;
            equal(element.onclick, nativeHandler, 'deleting shadow exposes retained native handler');
            element.onclick = null;
            equal(element.onclick, null, 'native null assignment removes handler');
            element.dispatchEvent(new Event('click'));
            equal(events.length, 1, 'removed native handler does not dispatch');
            const text = document.createTextNode('text');
            check(!('onclick' in text), 'CharacterData does not inherit GlobalEventHandlers');
            text.onclick = authorHandler;
            equal(text.onclick, authorHandler, 'unrelated onclick property is an ordinary expando');
        "#,
        );
        assert!(
            errors.borrow().is_empty(),
            "event dispatch reported JavaScript errors: {:?}",
            errors.borrow()
        );
    });
}

// Element::RebuildLayoutTree and ContainerNode::RebuildLayoutTreeForChild
// (element.cc:6096-6186 and container_node.cc:1622-1661).
#[test]
fn appended_sibling_does_not_keep_hidden_descendant_boxes() {
    test_thread::run(|| {
        let (mut page, _) = fixture();
        evaluate(&mut page, r#"
            document.body.innerHTML = `<style>
                #row, .item { display:flex }
                .item { position:relative; width:100px; height:40px }
                .badge { display:none; position:absolute; left:-12px; width:12px; height:12px }
                .selected .badge { display:block }
                .selected { background:blue }
            </style><div id="row"><div class="item selected" id="first">
                <span class="badge" id="old"></span></div></div>`;
            if (document.querySelector('#old').getBoundingClientRect().width !== 12)
                throw Error('missing initial box');
        "#);
        evaluate(&mut page, r#"
            document.querySelector('#first').className = 'item';
            document.querySelector('#row').insertAdjacentHTML('beforeend',
                '<div class="item selected"><span class="badge" id="new"></span></div>');
            const badge = document.querySelector('#old');
            if (getComputedStyle(badge).display !== 'none' || badge.getBoundingClientRect().width !== 0)
                throw Error('hidden box retained ' + getComputedStyle(badge).display + ' ' + badge.getBoundingClientRect().width);
            if (document.querySelector('#new').getBoundingClientRect().width !== 12)
                throw Error('new box not attached');
        "#);
    });
}
