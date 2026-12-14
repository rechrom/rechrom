//! javascript: URL navigations of a LocalFrame: FrameLoader::StartNavigation's
//! javascript: branch queues the URL on the frame's Document
//! (Document::ProcessJavaScriptUrl), and the frame's next task runs them in
//! the frame's Window (Document::ExecuteJavaScriptUrls ->
//! ScriptController::ExecuteJavaScriptURL). The main frame and every iframe
//! take this path; a javascript: URL never reaches the network loader.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/loader/frame_loader.cc:880-911, core/dom/document.cc:9758-9788,
//! bindings/core/v8/script_controller.cc ExecuteJavaScriptURL,
//! core/frame/local_dom_window.cc CheckAndGetJavascriptUrl.
use super::local_frame::LocalFrame;
use super::*;
use weborigin::content_security_policy::{CSPRequestPolicy, CSPWorld};

/// KURL::ProtocolIsJavaScript over a navigation URL string.
pub(super) fn IsJavaScriptURL(url: &str) -> bool {
    url.get(..11)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("javascript:"))
}

impl LocalFrame {
    /// FrameLoader::StartNavigation's javascript: branch
    /// (frame_loader.cc:880-911) -> Document::ProcessJavaScriptUrl
    /// (document.cc:9775-9788): the URL is queued on the frame's current
    /// Document and runs in a later task of this frame; nothing is fetched.
    pub(super) fn ProcessJavaScriptUrl(&self, url: &str) {
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        {
            let owner = doc.document.borrow();
            // Document::ProcessJavaScriptUrl rewinds an initial empty
            // Document's load_event_progress_ so ExecuteJavaScriptUrls'
            // CheckCompleted fires its load event again. Rechrom has no
            // Document::CheckCompleted after the URLs run, so the rewind is
            // not applied: it would leave that load event unrun.
            owner.GetDocument().QueueJavaScriptUrl(
                dom::document_parser_lifecycle::PendingJavaScriptURL {
                    url: url.to_owned(),
                    world: None,
                },
                false,
            );
        }
        // The kNetworking task runs at the frame's next task turn.
        self.ScheduleVisualUpdate();
    }

    /// The frame's Document has javascript: URLs waiting for their task.
    pub(super) fn HasPendingJavaScriptUrls(&self) -> bool {
        self.CurrentDocument().is_some_and(|doc| {
            doc.document
                .borrow()
                .GetDocument()
                .HasPendingJavaScriptUrls()
        })
    }

    /// Document::ExecuteJavaScriptUrls (document.cc:9758-9773): the queued
    /// URLs run in order in the Document's Window; a URL that detached the
    /// frame ends the task.
    pub(super) fn ExecuteJavaScriptUrls(self: &Rc<Self>) {
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        let urls = doc
            .document
            .borrow()
            .GetDocument()
            .TakePendingJavaScriptUrls();
        for pending in urls {
            self.ExecuteJavaScriptURL(&doc, &pending.url);
            if self.state.Lifecycle().GetState()
                != dom::frame_lifecycle::FrameLifecycleState::Attached
            {
                break;
            }
        }
    }

    /// ScriptController::ExecuteJavaScriptURL (script_controller.cc) in the
    /// Window of `doc`, the frame's Document when the URL was queued.
    fn ExecuteJavaScriptURL(self: &Rc<Self>, doc: &Rc<FrameDocument>, url: &str) {
        // A navigation that replaced the Document drops the URL with it
        // (DocumentLoader commit cancels the old Document's task).
        if !self
            .CurrentDocument()
            .is_some_and(|current| Rc::ptr_eq(&current, doc))
        {
            return;
        }
        // The Document's Window. A child frame's initial empty Document
        // gets its Window here if script never reached it before
        // (LocalWindowProxy::Initialize); a Page without script has none and
        // cannot execute the URL.
        let window = match doc.Window() {
            Some(window) => window,
            None => match self.InitializeWindow(
                doc,
                None,
                loader::document_loader::StaticDocumentWindowDisposition::NewWindow,
            ) {
                Ok(Some(window)) => {
                    doc.SetWindow(window.clone());
                    window
                }
                Ok(None) => return,
                Err(error) => {
                    eprintln!("rechrom-javascript-url-error\tWindow: {error}");
                    return;
                }
            },
        };
        let had_navigation_before = self.Loader().HasProvisionalNavigation();

        // LocalDOMWindow::CheckAndGetJavascriptUrl: the decoded URL, checked
        // against the Window's CSP (CSPDisposition::CHECK), without its
        // "javascript:" scheme.
        let decoded = loader::DecodeJavaScriptURL(url);
        let (csp, base_url) = {
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            (
                document.ContentSecurityPolicy(),
                document.DocumentURL().to_owned(),
            )
        };
        if !csp
            .AllowInlineNavigation(&decoded, CSPWorld::Main, Default::default())
            .allowed
        {
            return;
        }
        let source: Vec<u16> = decoded
            .get("javascript:".len()..)
            .unwrap_or("")
            .encode_utf16()
            .collect();

        // ClassicScript::Create(script_source, NullUrl(), base_url, ...)
        // ->RunScriptAndReturnValue(window).
        let mut exception = None;
        let mut string_result: Option<Rc<[u16]>> = None;
        let entered = window.WithHostRuntime(&mut |host| {
            let result = host.EvaluateClassicScript(&source, &base_url);
            exception = if let Some(thrown) = &result.thrown {
                let diagnostic = host.ExceptionMessage(thrown);
                let location = diagnostic.location;
                Some(JavaScriptException {
                    message: String::from_utf16_lossy(&diagnostic.message),
                    source_name: location
                        .as_ref()
                        .map_or_else(|| base_url.clone(), |location| location.source_name.clone()),
                    line: location.as_ref().map_or(0, |location| location.line),
                    column: location.as_ref().map_or(0, |location| location.column),
                    ..Default::default()
                })
            } else {
                result.exception
            };
            if exception.is_none() {
                string_result = host.PrimitiveString(&result.value);
            }
        });
        if let Err(error) = &entered {
            window.ReportScriptError(&JavaScriptException {
                message: error.to_string(),
                ..Default::default()
            });
        }
        if let Some(error) = &exception {
            window.ReportScriptError(error);
        }
        // The task's microtask checkpoint.
        window.PerformMicrotaskCheckpoint();

        // If executing script removed this frame, its Document is not
        // replaced.
        if self.state.Lifecycle().GetState()
            != dom::frame_lifecycle::FrameLifecycleState::Attached
        {
            return;
        }
        // A navigation begun by the script wins over its return value.
        if !had_navigation_before && self.Loader().HasProvisionalNavigation() {
            return;
        }
        let Some(result) = string_result else {
            return;
        };
        // A string result replaces the Document (CreateWebNavigationParams
        // ToCloneDocument, FillStaticResponse("text/html"), CommitNavigation
        // with CommitReason::kJavascriptUrl). The loader's static commit
        // (loader::document_loader::StaticDocumentCommit::ForJavaScriptURL,
        // LoaderEngine::BeginStaticDocumentCommit / CommitStaticDocument) is
        // not yet driven by the frame; the current Document stays.
        browser_tracing::instant(
            "loader",
            "JavaScriptURL.ReplaceDocumentUnsupported",
            &[("result_length", result.len() as f64)],
        );
    }
}
