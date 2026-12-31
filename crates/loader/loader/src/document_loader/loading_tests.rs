use super::*;
use dom::{Document, DOM};
use html_parser::html_parser::HTMLParserStatus;
use html_parser::{HTMLParserHost, ParserElementEvent};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use loader_network::{RequestDestination, URLLoadOperation, URLLoader, URLRequest, URLResponse};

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
    let mut loader = DocumentLoader::new(backend.clone());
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
    let (backend, drops) = backend(
        Ok(URLResponse {
            text_encoding: "unsupported".into(),
            ..Default::default()
        }),
        0,
    );
    let mut loader = DocumentLoader::new(backend);
    loader
        .StartLoading(&URLRequest {
            url: "https://test/page".into(),
            ..Default::default()
        })
        .unwrap();
    loader.PollResponse().unwrap().unwrap();
    assert!(loader
        .BeginParsing(DOM::new().GetDocumentMut(), &mut Host)
        .is_err());
    assert_eq!(loader.Status(), DocumentLoaderStatus::kFailed);
    assert_eq!(drops.get(), 1);
    assert!(loader.PollResponse().is_err());
    assert!(loader
        .BeginParsing(DOM::new().GetDocumentMut(), &mut Host)
        .is_err());
    let (backend, drops) = self::backend(Ok(URLResponse::default()), 10);
    let mut loader = DocumentLoader::new(backend);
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
}

#[test]
fn resident_document_parser_keeps_identity_script_pause_and_input_between_turns() {
    let (backend, _) = backend(Ok(URLResponse::default()), 0);
    let mut loader = DocumentLoader::new(backend);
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
    loader
        .InsertFromScript("<b id=written>written</b>")
        .unwrap();
    loader.ResumeAfterScript().unwrap();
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
}
