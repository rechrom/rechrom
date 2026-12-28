//! Location conformance uses the complete browser layout providers.
use javascript::javascript_runtime::*;
use javascript::quickjs_javascript_runtime::{JsValue, QuickJsJavaScriptRuntime};
use std::{cell::RefCell, io, rc::Rc};
use loader::fetch::xhr_transport::*;
struct MockTransport(Rc<RefCell<Vec<XMLHttpRequestData>>>);
impl XMLHttpRequestTransport for MockTransport {
    fn Start(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
        self.0.borrow_mut().push(request.clone());
        Err(io::Error::other("unexpected network access"))
    }
}

#[test]
#[ignore = "manual cold/warm full Page creation profile; no timing assertions"]
fn profile_full_page_creation_and_bootstrap_isolation() {
    crate::test_thread::run(|| {
        struct NoNetwork;
        impl loader::network::URLLoader for NoNetwork {
            fn Load(
                &mut self,
                _: &loader::network::URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Err(io::Error::other("creation profile does not navigate"))
            }
        }
        let mut samples = Vec::new();
        for iteration in 0..5 {
            let start = std::time::Instant::now();
            let registry = crate::CreateLayoutRegistry();
            let mut page = crate::page::Page::Create(
                Rc::new(RefCell::new(NoNetwork)),
                Rc::new(RefCell::new(
                    image_decoders::skia_image_decoder::SkiaImageDecoder,
                )),
                Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
                crate::CreatePageHostEnvironment(1280, 720),
                Some(crate::page::ScriptEnvironment {
                    runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                        8 * 1024 * 1024,
                    )),
                    xhr: Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
                    user_agent: "Mozilla/5.0 creation-profile".into(),
                    user_agent_metadata: Default::default(),
                }),
                None,
            );
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            samples.push(elapsed_ms);
            eprintln!(
                "page-create-profile iteration={iteration} cold={} ms={elapsed_ms:.3}",
                iteration == 0
            );
            let result = page.Evaluate(r#"
                if (globalThis.previousRealmMarker !== undefined) throw Error('global leaked between realms');
                if (Node.prototype.previousRealmMarker !== undefined) throw Error('prototype leaked between realms');
                globalThis.previousRealmMarker = 1;
                Node.prototype.previousRealmMarker = 1;
                if (document !== window.document || typeof document.createElement !== 'function') throw Error('DOM bootstrap missing');
                if (typeof location.assign !== 'function' || typeof location.replace !== 'function') throw Error('Window bootstrap missing');
                true
            "#, "fixture:bootstrap-isolation").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                result
                    .value
                    .Implementation::<JsValue>()
                    .unwrap()
                    .as_boolean(),
                Some(true)
            );
        }
        eprintln!(
            "page-create-profile summary count={} max_ms={:.3} over16={}",
            samples.len(),
            samples.iter().copied().fold(0.0_f64, f64::max),
            samples.iter().filter(|&&ms| ms >= 16.0).count()
        );
    });
}
fn assert_script(runtime: &mut QuickJsJavaScriptRuntime, realm: &JavaScriptRealm, script: &str) {
    let result = runtime.Evaluate(realm, script, "location-test.js");
    assert!(result.Succeeded(), "{:?}", result.exception);
    assert_eq!(
        result
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_boolean(),
        Some(true)
    );
}

#[test]
fn native_history_retains_window_state_and_restores_host_entry_owners() {
    crate::test_thread::run(|| {
        use navigation_history::{
            FrameLoadType, HistoryItemSnapshot, NavigationRequestMetadata, WebNavigationType,
        };
        use std::sync::Arc;
        struct Response(Option<loader::network::URLResponse>);
        impl loader::network::URLLoadOperation for Response {
            fn Poll(&mut self) -> io::Result<Option<loader::network::URLResponse>> {
                Ok(self.0.take())
            }
        }
        struct Loader;
        impl loader::network::URLLoader for Loader {
            fn Load(
                &mut self,
                request: &loader::network::URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Ok(Box::new(Response(Some(loader::network::URLResponse {
                    final_url: request.url.clone(),
                    body:
                        b"<!doctype html><title>native history fixture</title><body>history</body>"
                            .to_vec(),
                    mime_type: "text/html".into(),
                    status_code: 200,
                    ..Default::default()
                }))))
            }
        }
        struct Client(
            Rc<RefCell<Vec<Arc<HistoryItemSnapshot>>>>,
            crate::page::PageChromeState,
        );
        impl crate::page::WebViewClient for Client {
            fn DidEventHandlerChromeEffect(
                &mut self,
                effect: crate::page::EventHandlerChromeEffect,
            ) {
                self.1.Apply(effect);
            }
        }
        impl crate::page::WebLocalFrameClient for Client {
            fn DidCommitHistory(&mut self, item: Arc<HistoryItemSnapshot>, _: FrameLoadType) {
                self.0.borrow_mut().push(item);
            }
        }
        let create = |commits: Rc<RefCell<Vec<Arc<HistoryItemSnapshot>>>>| {
            let registry = crate::CreateLayoutRegistry();
            crate::page::Page::Create(
                Rc::new(RefCell::new(Loader)),
                Rc::new(RefCell::new(
                    image_decoders::skia_image_decoder::SkiaImageDecoder,
                )),
                Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
                crate::CreatePageHostEnvironment(160, 96),
                Some(crate::page::ScriptEnvironment {
                    runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                        8 * 1024 * 1024,
                    )),
                    xhr: Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
                    user_agent: "native-history-test".into(),
                    user_agent_metadata: Default::default(),
                }),
                Some(Rc::new(RefCell::new(Client(commits, Default::default())))),
            )
        };
        let check = |page: &mut crate::page::Page, script: &str| {
            let result = page.Evaluate(script, "fixture:native-history").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                result
                    .value
                    .Implementation::<JsValue>()
                    .unwrap()
                    .as_boolean(),
                Some(true),
                "check returned false: {script}"
            );
        };
        let commits = Rc::new(RefCell::new(Vec::new()));
        let mut page = create(commits.clone());
        page.OpenSynchronously("https://history.test/start", 4096, 4096)
            .unwrap();
        let initial = commits.borrow().last().unwrap().clone();
        check(
            &mut page,
            r#"
            globalThis.savedHistory = history;
            globalThis.historyEvents = [];
            navigation.addEventListener('navigate', event => historyEvents.push([event.navigationType,event.destination.url]));
            const original = {n:1};
            history.pushState(original, '', '#one');
            original.n = 99;
            navigation.updateCurrentEntry({state:{nav:1}});
            history instanceof History && history.state.n === 1 && history.state === history.state &&
                history.length === 2 && navigation.entries().length === 2 && historyEvents[0][0] === 'push'
        "#,
        );
        let one = commits.borrow().last().unwrap().clone();
        page.CollectJavaScriptGarbage();
        check(
            &mut page,
            "history.state.n===1 && history.state===history.state",
        );
        check(
            &mut page,
            r#"
            history.pushState({n:2}, '', '#two');
            const prior = history.state;
            history.replaceState({n:3}, '', '#three');
            globalThis.popAlias = false;
            globalThis.retainedPop = null;
            addEventListener('popstate', event => {popAlias = event.state === history.state; retainedPop = event;});
            let security = false; try {history.pushState({}, '', 'https://other.test/');} catch(error) {security=error.name==='SecurityError';}
            let clone = false; try {history.replaceState(()=>{}, '');} catch(error) {clone=error.name==='DataCloneError';}
            prior.n === 2 && history.state.n === 3 && prior !== history.state &&
                history.length === 3 && historyEvents.at(-1)[0] === 'replace' && security && clone
        "#,
        );
        let three = commits.borrow().last().unwrap().clone();
        assert!(page.TraverseToHistoryEntry(&one.navigation_api_key));
        page.RunTask().unwrap();
        check(&mut page, "popAlias && history.state.n===1 && navigation.currentEntry.getState().nav===1 && history===savedHistory && retainedPop.state===history.state");
        check(
            &mut page,
            r#"
            const before = retainedPop.state;
            history.replaceState({n:4}, '', '#four');
            globalThis.savedFourth = history.state;
            before === retainedPop.state && retainedPop.state !== history.state && retainedPop.state.n === 1
        "#,
        );
        check(&mut page, "document.open();document.write('<!doctype html><title>reused window</title><body>reused</body>');document.close();history===savedHistory && history.length===3 && history.state===savedFourth");

        let metadata = NavigationRequestMetadata {
            load_type: FrameLoadType::BackForward,
            history_item: Some(one.clone()),
            back_entries: Arc::from([initial.clone()]),
            forward_entries: Arc::from([three.clone()]),
            navigation_api_state: None,
            navigation_type: WebNavigationType::BackForward,
            is_browser_initiated: true,
            had_transient_user_activation: false,
            requestor_origin: one.requestor_origin.clone(),
            propagated_text_fragment_token: None,
            internal_scroll_to_text_fragment: None,
        };
        let mut restored = create(Default::default());
        restored
            .OpenRequest(
                &loader::network::URLRequest {
                    url: one.url.clone(),
                    navigation: Some(metadata.clone()),
                    ..Default::default()
                },
                4096,
                4096,
            )
            .unwrap();
        while restored.IsLoading() {
            restored.RunTask().unwrap();
        }
        check(
            &mut restored,
            r#"
            globalThis.restoredEntries = navigation.entries();
            globalThis.restoredPopAlias = false;
            addEventListener('popstate', event => restoredPopAlias=event.state===history.state);
            history.state.n===1 && history.state===history.state && navigation.currentEntry.getState().nav===1 &&
                history.length===3 && restoredEntries.length===3 && restoredEntries[1]===navigation.currentEntry &&
                navigation.canGoBack && navigation.canGoForward
        "#,
        );
        let entries = restored
            .Evaluate(
                "JSON.stringify(navigation.entries().map(entry=>[entry.key,entry.id]))",
                "fixture:entry-identities",
            )
            .unwrap();
        assert!(entries.Succeeded(), "{:?}", entries.exception);
        let text = entries
            .value
            .Implementation::<JsValue>()
            .unwrap()
            .as_string()
            .unwrap()
            .to_string_lossy();
        assert!(text.contains(&one.navigation_api_key) && text.contains(&one.navigation_api_id));
        assert!(
            text.contains(&initial.navigation_api_key) && text.contains(&three.navigation_api_key)
        );
        assert!(restored.TraverseToHistoryEntry(&three.navigation_api_key));
        restored.RunTask().unwrap();
        check(&mut restored, "restoredPopAlias && history.state.n===3 && navigation.currentEntry===restoredEntries[2] && !navigation.canGoForward");

        let mut foreign = (*initial).clone();
        foreign.url = "https://foreign.test/".into();
        foreign.committed_origin = Some(navigation_history::RequestorOrigin::Tuple {
            scheme: "https".into(),
            host: "foreign.test".into(),
            port: 443,
        });
        let mut filtered = create(Default::default());
        filtered
            .OpenRequest(
                &loader::network::URLRequest {
                    url: one.url.clone(),
                    navigation: Some(NavigationRequestMetadata {
                        back_entries: Arc::from([initial, Arc::new(foreign)]),
                        ..metadata
                    }),
                    ..Default::default()
                },
                4096,
                4096,
            )
            .unwrap();
        while filtered.IsLoading() {
            filtered.RunTask().unwrap();
        }
        check(&mut filtered, "history.length===4 && navigation.entries().length===2 && navigation.currentEntry.index===0 && !navigation.canGoBack && navigation.canGoForward");

        // Navigation and History are installed on these bindings. Neither
        // should keep the loader's script pipeline alive after closing the Page.
        let bindings = Rc::downgrade(filtered.MainDocument().Window().unwrap().web_api.DOMBindings());
        drop(filtered);
        assert!(bindings.upgrade().is_none(), "closed Page retained its DOM bindings");

        // Exercise the ordinary response commit on the same Page domain.
        // Retaining the native owners proves that publication replaces them,
        // rather than rewriting the outgoing Window's Document in place.
        check(
            &mut page,
            r#"
            globalThis.outgoingWindowMarker = 42;
            Node.prototype.outgoingPrototypeMarker = 43;
            document.body.setAttribute('data-outgoing-document', 'retained');
            true
        "#,
        );
        let (outgoing_document, outgoing_window, outgoing_timing) = page.WindowOwnersForTesting();
        let outgoing_performance = outgoing_timing.EventTimingSource();
        let outgoing_form = outgoing_document
            .borrow()
            .GetDocument()
            .FormController()
            .unwrap();
        let outgoing_document_identity = outgoing_document.borrow().GetDocument().RootHandle();
        let outgoing_url = outgoing_document
            .borrow()
            .GetDocument()
            .DocumentURL()
            .to_owned();
        let outgoing_history = commits.borrow().last().unwrap().clone();
        let outgoing_sequence = page.CurrentFrame().unwrap().sequence;

        page.OpenSynchronously("https://history.test/second-document", 4096, 4096)
            .unwrap();
        let (incoming_document, incoming_window, incoming_timing) = page.WindowOwnersForTesting();
        let incoming_form = incoming_document
            .borrow()
            .GetDocument()
            .FormController()
            .unwrap();
        assert!(!Rc::ptr_eq(&outgoing_document, &incoming_document));
        assert!(!Rc::ptr_eq(&outgoing_window, &incoming_window));
        assert!(!Rc::ptr_eq(&outgoing_timing, &incoming_timing));
        assert!(!Rc::ptr_eq(
            &outgoing_performance,
            &incoming_timing.EventTimingSource()
        ));
        assert!(!Rc::ptr_eq(&outgoing_form, &incoming_form));
        {
            let outgoing = outgoing_document.borrow();
            let outgoing = outgoing.GetDocument();
            assert!(!outgoing.IsActive());
            assert!(outgoing.IsContextDestroyed());
            assert_eq!(outgoing.RootHandle(), outgoing_document_identity);
            assert_eq!(outgoing.DocumentURL(), outgoing_url);
            assert_eq!(
                outgoing
                    .Node(outgoing.BodyElement().unwrap())
                    .FindAttribute("data-outgoing-document")
                    .unwrap()
                    .value,
                "retained"
            );
        }
        assert!(incoming_document.borrow().GetDocument().IsActive());
        assert!(page.CurrentFrame().unwrap().sequence > outgoing_sequence);
        let incoming_history = commits.borrow().last().unwrap().clone();
        assert_eq!(incoming_history.url, "https://history.test/second-document");
        assert_ne!(
            incoming_history.document_sequence_number,
            outgoing_history.document_sequence_number
        );
        assert_ne!(
            incoming_history.navigation_api_key,
            outgoing_history.navigation_api_key
        );
        assert_ne!(
            incoming_history.navigation_api_id,
            outgoing_history.navigation_api_id
        );
        check(
            &mut page,
            r#"
            typeof outgoingWindowMarker === 'undefined' &&
                Node.prototype.outgoingPrototypeMarker === undefined &&
                document.title === 'native history fixture' &&
                document.body.getAttribute('data-outgoing-document') === null &&
                document === window.document && history.state === null &&
                history.length === 3 && navigation.entries().length === 3 &&
                navigation.currentEntry.index === 2 && navigation.canGoBack && !navigation.canGoForward
        "#,
        );
    });
}
#[test]
fn location_navigation_resolves_urls_and_preserves_outgoing_document() {
    // A Window as LocalDOMWindow::Create builds it (WebApiEngine: the
    // Document bindings, the Window bindings and their wrapper store), its
    // realm installed by LocalWindowProxy::Initialize (InstallWindowRealm:
    // the host-object namespace, then the bootstrap IDL), so the Location
    // members reach the Window's native Location.
    let owner = Rc::new(RefCell::new(dom::DOM::new()));
    // LocalDOMWindow::InstallNewDocument: the Document is the Window's, so
    // Document::location reaches the Window's Location (document.cc
    // Document::location returns null only for a window-less Document), as
    // LocalFrame::InstallPreparedDocument binds it for a Page.
    owner.borrow_mut().GetDocumentMut().BindDOMWindow();
    let engine = webapi::web_api_engine::WebApiEngine::new(
        owner,
        webapi::dom_bindings::DOMBindingsHost::default(),
        Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
        "Mozilla/5.0 TEST".into(),
        Rc::new(|_| {}),
    );
    let window = engine.WindowBindings().clone();
    window
        .borrow_mut()
        .SetURL("https://example.test/a/b?old=1".into());
    let navigations = Rc::new(RefCell::new(Vec::new()));
    let output = navigations.clone();
    window
        .borrow_mut()
        .SetLocationNavigator(Rc::new(move |request, _runtime| output.borrow_mut().push(request)));
    let mut runtime = QuickJsJavaScriptRuntime::new();
    let realm = runtime.CreateRealm(engine.RealmGlobalHost());
    let bootstrap_errors = engine
        .InstallWindowRealm(&mut runtime, &realm)
        .expect("window realm host-object namespace");
    assert!(bootstrap_errors.is_empty(), "{bootstrap_errors:?}");
    assert_script(
        &mut runtime,
        &realm,
        r#"
            const outgoing = location;
            location.assign('../next?q=hello world');
            location.replace({toString() { return '/replacement#' + location.pathname; }});
            location.href = '?href=1';
            window.location = '/window';
            document.location = '/document';
            location.assign(12);
            let missing=false; try { location.assign(); } catch(e) { missing=e instanceof TypeError; }
            let invalid=false; try { location.replace('http://[bad'); } catch(e) { invalid=e instanceof DOMException && e.name==='SyntaxError'; }
            let conversion=false; try { location.href={toString(){throw new TypeError('conversion')}}; } catch(e) { conversion=e instanceof TypeError; }
            missing && invalid && conversion && location === outgoing &&
                location.href === 'https://example.test/a/b?old=1' && document.location === location
        "#,
    );
    let requests = navigations.borrow();
    assert_eq!(requests.len(), 6);
    let expected = [
        ("https://example.test/next?q=hello%20world", false),
        ("https://example.test/replacement#/a/b", true),
        ("https://example.test/a/b?href=1", false),
        ("https://example.test/window", false),
        ("https://example.test/document", false),
        ("https://example.test/a/12", false),
    ];
    for (request, (url, replace)) in requests.iter().zip(expected) {
        assert_eq!(request.url, url);
        assert_eq!(request.replace_history, replace);
        assert_eq!(request.referrer, "https://example.test/a/b?old=1");
    }
}

/// UIEvent::view_ is a traced Member naming the Window. Collecting the
/// Events (and so their view Member) must not retire the Window's listeners:
/// the global lives as long as its realm, and only Document replacement or
/// frame detach clears its EventTargetData.
#[test]
fn window_listeners_survive_collection_of_event_view_members() {
    crate::test_thread::run(|| {
        struct Response(Option<loader::network::URLResponse>);
        impl loader::network::URLLoadOperation for Response {
            fn Poll(&mut self) -> io::Result<Option<loader::network::URLResponse>> {
                Ok(self.0.take())
            }
        }
        struct Loader;
        impl loader::network::URLLoader for Loader {
            fn Load(
                &mut self,
                request: &loader::network::URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Ok(Box::new(Response(Some(loader::network::URLResponse {
                    final_url: request.url.clone(),
                    body: b"<!doctype html><body><p id=p>view</p></body>".to_vec(),
                    mime_type: "text/html".into(),
                    status_code: 200,
                    ..Default::default()
                }))))
            }
        }
        let registry = crate::CreateLayoutRegistry();
        let mut page = crate::page::Page::Create(
            Rc::new(RefCell::new(Loader)),
            Rc::new(RefCell::new(
                image_decoders::skia_image_decoder::SkiaImageDecoder,
            )),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreatePageHostEnvironment(160, 96),
            Some(crate::page::ScriptEnvironment {
                runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                    8 * 1024 * 1024,
                )),
                xhr: Box::new(MockTransport(Rc::new(RefCell::new(Vec::new())))),
                user_agent: "window-view-gc-test".into(),
                user_agent_metadata: Default::default(),
            }),
            None,
        );
        page.OpenSynchronously("https://view.test/", 4096, 4096)
            .unwrap();
        let check = |page: &mut crate::page::Page, script: &str| {
            let result = page.Evaluate(script, "fixture:window-view-gc").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert_eq!(
                result
                    .value
                    .Implementation::<JsValue>()
                    .unwrap()
                    .as_boolean(),
                Some(true),
                "check returned false: {script}"
            );
        };
        check(
            &mut page,
            r#"
            globalThis.windowHits = 0;
            globalThis.documentHits = 0;
            addEventListener('stp', () => windowHits++, true);
            document.addEventListener('stp', () => documentHits++, true);
            // No script binding outlives this turn: every Event (and its
            // view Member) becomes garbage.
            (() => {
                let same = true;
                for (let i = 0; i < 500; i++) {
                    const event = new UIEvent('x', {view: window});
                    same = same && event.view === window;
                }
                const mouse = new MouseEvent('click', {view: window, bubbles: true});
                document.getElementById('p').dispatchEvent(mouse);
                return same && mouse.view === window;
            })()
        "#,
        );
        page.CollectJavaScriptGarbage();
        check(
            &mut page,
            r#"
            (() => {
                const garbage = [];
                for (let i = 0; i < 20000; i++) garbage.push({i, s: 'g' + i});
                return garbage.length === 20000;
            })()
        "#,
        );
        page.CollectJavaScriptGarbage();
        check(
            &mut page,
            r#"
            document.documentElement.dispatchEvent(new Event('stp'));
            windowHits === 1 && documentHits === 1 && document.defaultView === window
        "#,
        );
    });
}

/// [ActiveScriptWrappable] objects with no script reference stay alive
/// while their native owner HasPendingActivity: a MediaQueryList with a
/// `change` listener (media_query_list.cc HasPendingActivity) and an
/// XMLHttpRequest in flight (xml_http_request.cc HasPendingActivity).
#[test]
fn active_script_wrappables_outlive_their_dropped_wrappers() {
    crate::test_thread::run(|| {
        struct Response(Option<loader::network::URLResponse>);
        impl loader::network::URLLoadOperation for Response {
            fn Poll(&mut self) -> io::Result<Option<loader::network::URLResponse>> {
                Ok(self.0.take())
            }
        }
        struct Loader;
        impl loader::network::URLLoader for Loader {
            fn Load(
                &mut self,
                request: &loader::network::URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Ok(Box::new(Response(Some(loader::network::URLResponse {
                    final_url: request.url.clone(),
                    body: b"<!doctype html><body>active</body>".to_vec(),
                    mime_type: "text/html".into(),
                    status_code: 200,
                    ..Default::default()
                }))))
            }
        }
        struct Loaded(Option<XMLHttpResponseData>);
        impl XMLHttpRequestOperation for Loaded {
            fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
                Ok(self.0.take())
            }
        }
        struct Transport;
        impl XMLHttpRequestTransport for Transport {
            fn Start(
                &mut self,
                request: &XMLHttpRequestData,
            ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
                Ok(Box::new(Loaded(Some(XMLHttpResponseData {
                    status: 200,
                    final_url: request.url.clone(),
                    mime_type: "text/plain".into(),
                    body: b"payload".to_vec(),
                    ..Default::default()
                }))))
            }
        }
        let registry = crate::CreateLayoutRegistry();
        let mut page = crate::page::Page::Create(
            Rc::new(RefCell::new(Loader)),
            Rc::new(RefCell::new(
                image_decoders::skia_image_decoder::SkiaImageDecoder,
            )),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
            crate::CreatePageHostEnvironment(160, 96),
            Some(crate::page::ScriptEnvironment {
                runtime: Box::new(QuickJsJavaScriptRuntime::with_max_stack_size(
                    8 * 1024 * 1024,
                )),
                xhr: Box::new(Transport),
                user_agent: "active-script-wrappable-test".into(),
                user_agent_metadata: Default::default(),
            }),
            None,
        );
        page.OpenSynchronously("https://active.test/", 4096, 4096)
            .unwrap();
        let evaluate = |page: &mut crate::page::Page, script: &str| -> bool {
            let result = page.Evaluate(script, "fixture:active-script-wrappable").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            result
                .value
                .Implementation::<JsValue>()
                .unwrap()
                .as_boolean()
                == Some(true)
        };
        assert!(evaluate(
            &mut page,
            r#"
            globalThis.mediaChanges = [];
            globalThis.loads = [];
            // Neither object is reachable from script after this turn.
            (() => {
                const list = matchMedia('(prefers-color-scheme: dark)');
                list.addEventListener('change', event => mediaChanges.push(event.matches));
                const request = new XMLHttpRequest();
                request.onload = () => loads.push(request.responseText);
                request.open('GET', 'https://active.test/data');
                request.send();
                return list.matches === false;
            })()
        "#,
        ));
        page.CollectJavaScriptGarbage();
        assert!(evaluate(
            &mut page,
            r#"
            (() => {
                const garbage = [];
                for (let i = 0; i < 20000; i++) garbage.push({i, s: 'g' + i});
                return garbage.length === 20000;
            })()
        "#,
        ));
        page.CollectJavaScriptGarbage();
        // The request completes in a later task and still reaches onload.
        let mut loaded = false;
        for _ in 0..200 {
            page.RunTask().unwrap();
            if evaluate(&mut page, "loads.length === 1 && loads[0] === 'payload'") {
                loaded = true;
                break;
            }
        }
        assert!(loaded, "a request in flight lost its onload with its wrapper");
        // The media value flips; the queued `change` event dispatches before
        // the next frame's animation frame callbacks.
        page.CollectJavaScriptGarbage();
        page.SetPreferredColorScheme(crate::page::PreferredColorScheme::kDark);
        let now = std::time::Instant::now();
        for frame in 0..3u64 {
            page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
                source_id: 1,
                sequence_number: frame + 1,
                frame_time: now + std::time::Duration::from_millis(16 * frame),
                deadline: now + std::time::Duration::from_millis(16 * (frame + 1)),
                interval: std::time::Duration::from_millis(16),
            })
            .unwrap();
        }
        assert!(
            evaluate(&mut page, "mediaChanges.length === 1 && mediaChanges[0] === true"),
            "a MediaQueryList with a change listener was collected"
        );
    });
}
