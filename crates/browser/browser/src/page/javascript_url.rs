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
use weborigin::content_security_policy::{CSPInlineNavigation, CSPRequestPolicy, CSPWorld};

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
            let document = owner.GetDocument();
            document.QueueJavaScriptUrl(
                dom::document_parser_lifecycle::PendingJavaScriptURL {
                    url: url.to_owned(),
                    world: None,
                },
                document.IsInitialEmptyDocument(),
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

    // A script may have started a blocking resource or child navigation.
    // Recheck completion on later turns without re-executing the URL.
    pub(super) fn NeedsJavaScriptUrlTask(&self) -> bool {
        self.HasPendingJavaScriptUrls() || self.Loader().Query().InitialDocumentNeedsLoadEvent()
    }

    /// Document::ExecuteJavaScriptUrls (document.cc:9758-9773): the queued
    /// URLs run in order in the Document's Window; a URL that detached the
    /// frame ends the task.
    pub(super) fn ExecuteJavaScriptUrls(self: &Rc<Self>) -> io::Result<()> {
        let Some(doc) = self.CurrentDocument() else {
            return Ok(());
        };
        let urls = doc
            .document
            .borrow()
            .GetDocument()
            .TakePendingJavaScriptUrls();
        for pending in urls {
            self.ExecuteJavaScriptURL(&doc, &pending.url)?;
            if self.state.Lifecycle().GetState()
                != dom::frame_lifecycle::FrameLifecycleState::Attached
            {
                break;
            }
        }
        // CheckCompleted applies to the source Document only. The loader
        // query must be released before entering script or the parent Window.
        if self.state.Lifecycle().GetState() == dom::frame_lifecycle::FrameLifecycleState::Attached
            && self.CurrentDocument().is_some_and(|current| Rc::ptr_eq(&current.clients, &doc.clients))
            && self.Loader().Query().InitialDocumentNeedsLoadEvent()
        {
            let dispatched = if let Some(window) = doc.Window() {
                window.DispatchInitialDocumentLoadEvent() && window.IsCurrent()
            } else {
                doc.document.borrow().GetDocument().SetLoadEventProgress(
                    dom::document_parser_lifecycle::DocumentLoadEventProgress::Completed,
                );
                true
            };
            if dispatched {
                self.DispatchOwnerLoad();
            }
        }
        Ok(())
    }

    /// ScriptController::ExecuteJavaScriptURL (script_controller.cc) in the
    /// Window of `doc`, the frame's Document when the URL was queued.
    fn ExecuteJavaScriptURL(self: &Rc<Self>, doc: &DocumentEngines, url: &str) -> io::Result<()> {
        // A navigation that replaced the Document drops the URL with it
        // (DocumentLoader commit cancels the old Document's task).
        if !self
            .CurrentDocument()
            .is_some_and(|current| Rc::ptr_eq(&current.clients, &doc.clients))
        {
            return Ok(());
        }
        // The Document's Window. An initial empty Document (the main
        // frame's or a child frame's) gets its Window here if script never
        // reached it before (LocalWindowProxy::Initialize); a Page without
        // script has none and cannot execute the URL.
        let Some(window) = self.EnsureDomWindow(doc)? else {
            return Ok(());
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
            return Ok(());
        }
        let source: Vec<u16> = decoded.DecodedURL()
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

        // ScriptController::ExecuteJavaScriptURL, script_controller.cc:
        // 270–301. Script or its microtasks can remove the frame, replace
        // the Document, start navigation or schedule a form submission.
        let Some(result) = string_result else {
            return Ok(());
        };
        if !window.IsCurrent()
            || self.state.Lifecycle().GetState()
                != dom::frame_lifecycle::FrameLifecycleState::Attached
            || !self
                .CurrentDocument()
                .is_some_and(|current| Rc::ptr_eq(&current.clients, &doc.clients))
        {
            return Ok(());
        }
        if !had_navigation_before
            && (self.Loader().HasProvisionalNavigation()
                || !doc.pending_form_submissions.borrow().is_empty()
                || self.Page().is_some_and(|page| {
                    page.InteractionEngine().is_some_and(|engine| {
                        engine.HasPendingFormSubmissions(self.state.Identity())
                    })
                }))
        {
            return Ok(());
        }
        let source = doc.document.borrow().GetDocument().RootHandle();
        self.Loader()
            .CommitJavaScriptURL(source, result, window.credentialless)
    }
}
