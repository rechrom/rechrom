use crate::document_loader::*;
use dom::{Document, DOM};
use html_parser::html_parser::HTMLParserStatus;
use html_parser::{HTMLParserHost, ParserElementEvent};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use transport::{RequestDestination, URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Operation {
    pending: usize,
    response: Option<io::Result<URLResponse>>,
    drops: Rc<Cell<usize>>,
}
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        if self.pending > 0 {
            self.pending -= 1;
            return Ok(None);
        }
        self.response.take().transpose()
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
struct Loader {
    requests: Rc<RefCell<Vec<URLRequest>>>,
    pending: usize,
    response: Option<io::Result<URLResponse>>,
    drops: Rc<Cell<usize>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.requests.borrow_mut().push(request.clone());
        Ok(Box::new(Operation {
            pending: self.pending,
            response: self.response.take(),
            drops: self.drops.clone(),
        }))
    }
}
fn backend(
    response: io::Result<URLResponse>,
    pending: usize,
) -> (Rc<RefCell<Loader>>, Rc<Cell<usize>>) {
    let drops = Rc::new(Cell::new(0));
    (
        Rc::new(RefCell::new(Loader {
            requests: Rc::new(RefCell::new(vec![])),
            pending,
            response: Some(response),
            drops: drops.clone(),
        })),
        drops,
    )
}
#[derive(Default)]
struct Host;
impl HTMLParserHost for Host {
    fn HandleParserElement(&mut self, _: ParserElementEvent<'_>) {}
}
fn has_id(d: &Document, id: &str) -> bool {
    fn visit(d: &Document, i: usize, id: &str) -> bool {
        d.Node(i).FindAttribute("id").is_some_and(|a| a.value == id)
            || d.Node(i).Children().iter().any(|&c| visit(d, c, id))
    }
    visit(d, d.Root(), id)
}

#[test]
fn resource_completion_remains_terminal_after_consumption_and_releases_operation() {
    let (backend, drops) = backend(
        Ok(URLResponse {
            body: vec![0, 255],
            ..Default::default()
        }),
        1,
    );
    let mut resource = ResourceLoader::Start(&mut *backend.borrow_mut(), &URLRequest::default());
    assert!(!resource.Poll());
    assert!(resource.Poll());
    assert_eq!(resource.Status(), ResourceLoadStatus::kComplete);
    assert_eq!(drops.get(), 1);
    assert_eq!(
        RequireResponse(resource.TakeResult()).unwrap().body,
        [0, 255]
    );
    assert!(resource.Poll());
    assert!(resource.TakeResult().response.is_none());
    resource.Cancel();
    assert_eq!(resource.Status(), ResourceLoadStatus::kComplete);
    assert_eq!(drops.get(), 1);
}

#[test]
fn resource_failure_and_cancellation_are_terminal_without_repolling_backend() {
    let (backend, drops) = backend(Err(io::Error::other("network failure")), 0);
    let mut resource = ResourceLoader::Start(&mut *backend.borrow_mut(), &URLRequest::default());
    assert!(resource.Poll());
    resource.Cancel();
    assert_eq!(resource.Status(), ResourceLoadStatus::kFailed);
    assert_eq!(resource.TakeResult().error, "network failure");
    assert!(resource.Poll());
    assert_eq!(drops.get(), 1);
    let (backend, drops) = self::backend(Ok(URLResponse::default()), 10);
    let mut resource = ResourceLoader::Start(&mut *backend.borrow_mut(), &URLRequest::default());
    resource.Cancel();
    assert!(resource.Poll());
    assert_eq!(resource.Status(), ResourceLoadStatus::kCancelled);
    assert_eq!(drops.get(), 1);
    assert!(resource.TakeResult().error.contains("cancelled"));
}

#[test]
fn main_document_redirect_encoding_and_one_shot_headers_precede_parsing() {
    let (backend, drops) = backend(
        Ok(URLResponse {
            final_url: "https://cdn.test/page".into(),
            mime_type: "text/html".into(),
            text_encoding: "windows-1252".into(),
            body: vec![0x80],
            ..Default::default()
        }),
        1,
    );
    let mut loader = standalone(backend.clone());
    loader
        .StartLoading(&URLRequest {
            url: "https://test/page".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        backend.borrow().requests.borrow()[0].destination,
        RequestDestination::kDocument
    );
    assert_eq!(loader.Status(), DocumentLoaderStatus::kLoading);
    assert!(loader.PollResponse().unwrap().is_none());
    let document = loader.PollResponse().unwrap().unwrap();
    assert_eq!(document.final_url, "https://cdn.test/page");
    assert_eq!(loader.URL(), document.final_url);
    assert_eq!(loader.Status(), DocumentLoaderStatus::kResponseReady);
    assert_eq!(drops.get(), 1);
    assert!(loader.PollResponse().unwrap().is_none());
    assert!(loader
        .StartLoading(&URLRequest {
            url: "https://another.test".into(),
            ..Default::default()
        })
        .is_err());
}

#[test]
fn document_failures_and_cancelled_loads_do_not_enter_parsing() {
    let (backend, drops) = backend(Err(io::Error::other("response failed")), 0);
    let mut loader = standalone(backend);
    loader
        .StartLoading(&URLRequest {
            url: "https://test/page".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        loader.PollResponse().unwrap_err().to_string(),
        "response failed"
    );
    assert_eq!(loader.Status(), DocumentLoaderStatus::kFailed);
    assert_eq!(drops.get(), 1);
    assert!(loader.PollResponse().is_err());
    assert!(loader
        .BeginParsing(DOM::new().GetDocumentMut(), &mut Host)
        .is_err());
    let (backend, drops) = self::backend(Ok(URLResponse::default()), 10);
    let mut loader = standalone(backend);
    loader
        .StartLoading(&URLRequest {
            url: "https://test/page".into(),
            ..Default::default()
        })
        .unwrap();
    loader.StopLoading();
    assert_eq!(loader.Status(), DocumentLoaderStatus::kCancelled);
    assert_eq!(drops.get(), 1);
    assert!(loader.PollResponse().unwrap().is_none());
    assert!(loader
        .BeginParsing(DOM::new().GetDocumentMut(), &mut Host)
        .is_err());

    // An engine without XML must fail SVG admission before touching the
    // parser lifecycle. A present XML parser must reject document.write.
    use html_parser::document_parser::{
        DocumentParserEngine, HTMLParserEngine, IXMLParserEngine, ScriptableDocumentParser,
        XMLParserEngine, XML_PARSER,
    };
    struct XML {
        calls: Rc<RefCell<Vec<dom::Node>>>,
    }
    impl IXMLParserEngine for XML {
        fn CreateParser(
            &self,
            document: &Document,
            target: dom::Node,
        ) -> io::Result<Box<dyn ScriptableDocumentParser>> {
            assert_eq!(target, document.RootHandle());
            let mut calls = self.calls.borrow_mut();
            calls.push(document.RootHandle());
            if calls.len() == 1 {
                return Err(io::Error::other("rejected XML parser"));
            }
            drop(calls);
            XMLParserEngine.CreateParser(document, target)
        }
    }
    let url = "https://test/page.svg";
    let resources = || {
        let (backend, _) = self::backend(
            Ok(URLResponse {
                final_url: url.into(),
                mime_type: "image/svg+xml; charset=UTF-8".into(),
                text_encoding: "utf-8".into(),
                status_code: 200,
                body: br#"<svg xmlns="http://www.w3.org/2000/svg"><g id="group"/></svg>"#.to_vec(),
                ..Default::default()
            }),
            0,
        );
        crate::fetch::resource_fetch_engine_with_transport(backend, String::new())
    };
    let svg = |parser| DocumentLoader::WithParserEngine(resources(), Rc::new(parser));
    let start = |loader: &mut DocumentLoader| {
        loader
            .StartLoading(&URLRequest {
                url: url.into(),
                ..Default::default()
            })
            .unwrap();
        assert!(loader.PollResponse().unwrap().is_some());
    };
    let mut owner = DOM::new();
    let mut unavailable = svg(DocumentParserEngine::HTMLOnly(Box::new(HTMLParserEngine)));
    start(&mut unavailable);
    let error = unavailable
        .BeginParsing(owner.GetDocumentMut(), &mut Host)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(unavailable.Status(), DocumentLoaderStatus::kFailed);
    assert!(owner.GetDocument().GetDocumentParser().is_none());
    if XML_PARSER.is_some() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut loader = svg(DocumentParserEngine::new(
            Box::new(HTMLParserEngine),
            Box::new(XML { calls: calls.clone() }),
        ));
        let mut rejected = DOM::new();
        start(&mut loader);
        let error = loader.BeginParsing(rejected.GetDocumentMut(), &mut Host).unwrap_err();
        assert_eq!(error.to_string(), "rejected XML parser");
        assert_eq!(loader.Status(), DocumentLoaderStatus::kFailed);
        assert!(rejected.GetDocument().GetDocumentParser().is_none());

        loader.StopLoading();
        loader.ReplaceForNavigation(resources());
        start(&mut loader);
        let mut owner = DOM::new();
        loader
            .BeginParsing(owner.GetDocumentMut(), &mut Host)
            .unwrap();
        assert_eq!(*calls.borrow(), [
            rejected.GetDocument().RootHandle(), owner.GetDocument().RootHandle(),
        ]);
        assert_eq!(
            loader.InsertFromScript("text").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let progress = loader.Pump(owner.GetDocumentMut(), &mut Host, 100).unwrap();
        assert_eq!(progress.parser.status, HTMLParserStatus::kFinished);
        assert!(has_id(owner.GetDocument(), "group"));
    }
}

#[test]
fn resident_document_parser_keeps_identity_script_pause_and_input_between_turns() {
    use html_parser::{
        document_parser::{
            DocumentParserEngine, HTMLParserEngine, IHTMLParserEngine, ScriptableDocumentParser,
        },
        html_parser::ParserSynchronizationPolicy,
    };

    struct Parser(Rc<RefCell<Vec<ParserSynchronizationPolicy>>>);
    impl IHTMLParserEngine for Parser {
        fn CreateParser(
            &self,
            document: &mut Document,
            host: &mut dyn HTMLParserHost,
            policy: ParserSynchronizationPolicy,
        ) -> io::Result<Box<dyn ScriptableDocumentParser>> {
            self.0.borrow_mut().push(policy);
            HTMLParserEngine.CreateParser(document, host, policy)
        }
    }

    let (backend, _) = backend(Ok(URLResponse::default()), 0);
    let resources =
        crate::fetch::resource_fetch_engine_with_transport(backend.clone(), String::new());
    let policies = Rc::new(RefCell::new(Vec::new()));
    let parser = DocumentParserEngine::HTMLOnly(Box::new(Parser(policies.clone())));
    let mut loader = DocumentLoader::WithParserEngine(resources.clone(), Rc::new(parser));
    let mut owner = DOM::new();
    let mut host = Host;
    let root = owner.GetDocument().RootHandle();
    loader
        .BeginParsing(owner.GetDocumentMut(), &mut host)
        .unwrap();
    loader
        .Append("<body><p id=early>你好</p><script>blocking()</script>\n")
        .unwrap();
    assert!(loader.Pump(owner.GetDocumentMut(), &mut host, 0).is_err());
    let status = loop {
        let status = loader
            .Pump(owner.GetDocumentMut(), &mut host, 1)
            .unwrap()
            .parser
            .status;
        if status != HTMLParserStatus::kYielded {
            break status;
        }
    };
    assert_eq!(status, HTMLParserStatus::kWaitingForScript);
    assert!(has_id(owner.GetDocument(), "early"));
    loader.Append("<div id=later>later</div>").unwrap();
    loader.FinishInput().unwrap();
    assert_eq!(
        loader
            .Pump(owner.GetDocumentMut(), &mut host, 64)
            .unwrap()
            .parser
            .status,
        HTMLParserStatus::kWaitingForScript
    );
    assert!(!has_id(owner.GetDocument(), "later"));
    // The script borrow must unwind without resuming the tokenizer or
    // replacing the parser's persistent document (html_document_parser.cc:
    // 664–684, 1146–1150). A later task still owns the insertion point.
    let lifecycle = owner.GetDocument().GetDocumentParser().unwrap();
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        loader.RunParserTask(owner.GetDocumentMut(), &mut |parser| {
            parser.WithPausedDocument(|document| {
                assert_eq!(document.RootHandle(), root);
                assert!(lifecycle.IsExecutingScript());
                std::panic::panic_any("interrupted script")
            })
        }).unwrap();
    }));
    assert_eq!(interrupted.unwrap_err().downcast_ref::<&str>(), Some(&"interrupted script"));
    assert!(!lifecycle.IsExecutingScript());
    assert!(lifecycle.IsWaitingForScripts());
    loader.RunParserTask(owner.GetDocumentMut(), &mut |parser| {
        parser.WithPausedDocument(|document| {
            assert_eq!(document.RootHandle(), root);
            assert!(Rc::ptr_eq(&lifecycle, &document.GetDocumentParser().unwrap()));
            assert!(lifecycle.IsExecutingScript());
        });
        assert!(!lifecycle.IsExecutingScript());
        parser.InsertFromScript("<b id=written>written</b>");
        parser.ResumeAfterScript();
        Ok(())
    }).unwrap();
    assert!(!lifecycle.IsWaitingForScripts());
    loop {
        if loader
            .Pump(owner.GetDocumentMut(), &mut host, 1)
            .unwrap()
            .parser
            .status
            == HTMLParserStatus::kFinished
        {
            break;
        }
    }
    assert_eq!(loader.Status(), DocumentLoaderStatus::kFinished);
    assert_eq!(owner.GetDocument().RootHandle(), root);
    assert!(has_id(owner.GetDocument(), "written"));
    assert!(has_id(owner.GetDocument(), "later"));
    assert!(loader.Append("tail").is_err());
    // Deferred scripts still borrow the same arena after parser EOF.
    loader.RunParserTask(owner.GetDocumentMut(), &mut |parser| {
        parser.WithDocument(|document| {
            assert_eq!(document.RootHandle(), root);
            assert!(!lifecycle.IsExecutingScript());
            assert!(has_id(document, "written"));
        });
        Ok(())
    }).unwrap();

    // A static replacement has another arena and a synchronous body. The
    // selected engine remains the same. No second transport is started.
    let commit = StaticDocumentCommit::ForJavaScriptURL(
        &loader.NavigationState(),
        owner.GetDocument(),
        &"<section id=replacement>next</section>"
            .encode_utf16()
            .collect::<Vec<_>>(),
    );
    let previous = loader.NavigationState();
    loader.StopLoading();
    loader.ReplaceForStaticCommit(
        resources.ForDocument(commit.NavigationState().URL()),
        &commit,
    );
    commit.SetHistoryItemStateForCommit();
    let navigation = loader.NavigationState();
    assert!(Rc::ptr_eq(&navigation, &commit.NavigationState()));
    assert!(!Rc::ptr_eq(&previous.InitialScrollState(), &loader.InitialScrollState()));
    assert!(Rc::ptr_eq(&navigation.InitialScrollState(), &loader.InitialScrollState()));
    let timing = navigation.LoadTiming();
    assert!(timing.commit_navigation_end.get().is_none());
    let event_start = timing.Now();
    let event_end = timing.Now();
    navigation.ApplyPreviousDocumentUnloadTiming(navigation_history::UnloadEventTiming {
        can_request_from_previous_document: true,
        event_start,
        event_end,
    });
    assert!(previous.LoadTiming().unload_event.get().is_none());
    let mut next = DOM::new();
    commit.PrepareDocumentSecurity(next.GetDocumentMut());
    commit.InstallDocumentSecurity(next.GetDocumentMut());
    loader
        .BeginParsing(next.GetDocumentMut(), &mut host)
        .unwrap();
    let bound = next.GetDocument().DocumentLoaderLoadTiming().unwrap();
    assert!(Rc::ptr_eq(&timing, &bound));
    let unload = bound.unload_event.get().unwrap();
    assert_eq!((unload.event_start, unload.event_end), (event_start, event_end));
    assert!(bound.commit_navigation_end.get().unwrap() >= event_end);
    let result = loader.Pump(next.GetDocumentMut(), &mut host, 1).unwrap();
    assert_eq!(result.parser.status, HTMLParserStatus::kFinished);
    assert_ne!(root, next.GetDocument().RootHandle());
    assert!(has_id(next.GetDocument(), "replacement"));
    assert!(!has_id(next.GetDocument(), "written"));
    assert!(has_id(owner.GetDocument(), "written"));
    assert_eq!(
        *policies.borrow(),
        [
            ParserSynchronizationPolicy::AllowDeferredParsing,
            ParserSynchronizationPolicy::ForceSynchronousParsing,
        ]
    );
    assert!(backend.borrow().requests.borrow().is_empty());
}
