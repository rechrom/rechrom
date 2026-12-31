#![allow(non_snake_case)]
use dom::Document;
use html_parser::html_parser::{HTMLParserResult, HTMLParserStatus, ParserSynchronizationPolicy};
use html_parser::{
    document_parser::{DocumentParser, DocumentParserEngine, IDocumentParserEngine, ScriptableDocumentParser},
    HTMLParserHost,
};
use loader_fetch::IResourceFetchEngine;
use std::{cell::RefCell, io, rc::Rc, time::Duration};
// Bound unread decoded input while scripts block the tree builder. The stream
// can continue delivery and preload discovery without unbounded parser storage.
const MAX_BUFFERED_INPUT_CHARACTERS: usize = 1024 * 1024;
// GetDefaultTimedBudget (html_document_parser.cc:210-215). A parser
// continuation is an ordinary loading task, leaving the next BeginFrame free
// to paint mutations produced by the completed task. The parser itself
// widens it to kLongParserBudget once it has yielded often enough
// (GetTimedBudget, html_document_parser.cc:217-230).
const PARSER_TIME_BUDGET: Duration = Duration::from_millis(10);

use loader_network::{
    RequestDestination, URLLoadEvent, URLLoader, URLRequest, URLResponseHead, URLStreamOperation,
    URLWakeCallback,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentLoaderStatus {
    kIdle,
    kLoading,
    kResponseReady,
    kParsing,
    kFinished,
    kFailed,
    kCancelled,
}
#[derive(Clone, Copy, Debug)]
pub struct DocumentLoadBudget {
    pub body_bytes: usize,
    pub parser_tokens: usize,
}
impl Default for DocumentLoadBudget {
    fn default() -> Self {
        Self {
            body_bytes: 16 * 1024,
            parser_tokens: 4096,
        }
    }
}
// The existing standalone parser adapters specify a token budget only.
impl From<usize> for DocumentLoadBudget {
    fn from(parser_tokens: usize) -> Self {
        Self {
            parser_tokens,
            ..Self::default()
        }
    }
}
pub struct DocumentLoadProgress {
    pub body_finished: bool,
    pub made_progress: bool,
    /// Appending speculative input while paused makes loading progress but
    /// does not change DOM or invalidate the rendering lifecycle.
    pub parser_made_progress: bool,
    /// The parser still has buffered tokens, or the byte budget was exhausted
    /// while the stream remained readable. The embedder can run another
    /// parser task before spending a rendering opportunity on the partial DOM.
    pub immediate_work_pending: bool,
    pub parser: HTMLParserResult,
}
/// One main-document byte stream and its resident parser. Page owns the DOM,
/// navigation commit, JavaScript environment, lifecycle events and rendering.
/// No method waits for IO or retains a borrow of the document between calls.
/// Original DocumentLoader::InitialScrollState (document_loader.h:337-345).
/// Page retains only an alias to this loader-owned state for synchronous edits.
#[derive(Default)]
pub struct InitialScrollState {
    pub was_scrolled_by_user: std::cell::Cell<bool>,
    pub did_restore_from_history: std::cell::Cell<bool>,
}
/// A resident HTML body has no response endpoint. Only a JavaScript
/// replacement forces synchronous parsing and preserves the old policies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StaticResponseKind {
    About,
    JavaScriptURL,
}

pub struct DocumentLoader {
    document_policy: crate::document_loader::document_policy::DocumentPolicyLoader,
    static_response: Option<StaticResponseKind>,
    navigation_state: Rc<crate::document_loader::DocumentLoaderNavigationState>,
    resources: Rc<dyn IResourceFetchEngine>,
    stream: Option<Box<dyn URLStreamOperation>>,
    response: Option<URLResponseHead>,
    requested_url: String,
    pub(super) parser_engine: Rc<dyn IDocumentParserEngine>,
    parser: Option<Box<dyn ScriptableDocumentParser>>,
    status: DocumentLoaderStatus,
    body_finished: bool,
    received_bytes: u64,
    needs_input: bool,
    failure: Option<(io::ErrorKind, String)>,
    wake: Option<URLWakeCallback>,
    preload_scripting: Option<bool>,
    diagnostic_scripting: Option<bool>,
    diagnostic: Option<crate::document_loader::diagnostic_read_ahead::DiagnosticReadAhead>,
}
impl DocumentLoader {
    /// FrameLoader::Init cc:251-306: the initial empty Document uses the same
    /// DocumentLoader/parser path with static empty bytes, never a transport
    /// request or a fabricated response from another Frame.
    pub(crate) fn InitializeLocalFrameDocument(
        &mut self,
        document: &mut Document,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        if self.status != DocumentLoaderStatus::kIdle {
            return Err(io::Error::other("initial document requires an idle loader"));
        }
        self.BindRequiredDocumentPolicy(policy);
        self.navigation_state
            .SetLoadType(navigation_history::FrameLoadType::Standard);
        self.navigation_state
            .SetNavigationType(navigation_history::WebNavigationType::Other);
        self.SetStaticResponse(StaticResponseKind::About, URLResponseHead::default(), [].into());
        // ScriptForbiddenScope: no document observers or script execution.
        struct InitialEmptyDocumentHost;
        impl HTMLParserHost for InitialEmptyDocumentHost {
            fn HandleParserElement(&mut self, _: html_parser::ParserElementEvent<'_>) {}
        }
        let mut host = InitialEmptyDocumentHost;
        self.BeginParsing(document, &mut host)?;
        while self.status != DocumentLoaderStatus::kFinished {
            let progress = self.Pump(
                document,
                &mut host,
                DocumentLoadBudget {
                    body_bytes: usize::MAX,
                    parser_tokens: usize::MAX,
                },
            )?;
            if !progress.made_progress && self.status != DocumentLoaderStatus::kFinished {
                return Err(io::Error::other(
                    "initial empty Frame document did not finish synchronously",
                ));
            }
        }
        let mut cancellation = document.BeginCancelParsing(true);
        while !matches!(
            cancellation.Next(),
            dom::document_parser_lifecycle::CancelParsingStage::Done
        ) {}
        self.navigation_state.SetSentDidFinishLoad();
        Ok(())
    }
    pub fn new(loader: Rc<RefCell<dyn URLLoader>>) -> Self {
        let resources = loader_fetch::resource_fetch_engine_with_transport(loader, String::new());
        Self::WithResourceEngine(resources)
    }

    pub fn WithResourceEngine(resources: Rc<dyn IResourceFetchEngine>) -> Self {
        Self::WithParserEngine(resources, Rc::new(DocumentParserEngine::default()))
    }

    pub fn WithParserEngine(
        resources: Rc<dyn IResourceFetchEngine>,
        parser_engine: Rc<dyn IDocumentParserEngine>,
    ) -> Self {
        let navigation = crate::document_loader::DocumentLoaderNavigationState::new(
            Rc::new(InitialScrollState::default()),
        );
        Self::WithNavigation(resources, parser_engine, navigation)
    }

    /// Static responses already own a navigation. Adopt it directly so
    /// loading, history and the DOM all observe one timing and scroll state.
    fn WithNavigation(
        resources: Rc<dyn IResourceFetchEngine>,
        parser_engine: Rc<dyn IDocumentParserEngine>,
        navigation_state: Rc<crate::document_loader::DocumentLoaderNavigationState>,
    ) -> Self {
        Self {
            document_policy: Default::default(),
            static_response: None,
            navigation_state,
            resources,
            stream: None,
            response: None,
            requested_url: String::new(),
            parser_engine,
            parser: None,
            status: DocumentLoaderStatus::kIdle,
            body_finished: false,
            received_bytes: 0,
            needs_input: true,
            failure: None,
            wake: None,
            preload_scripting: None,
            diagnostic_scripting: None,
            diagnostic: None,
        }
    }
    pub(super) fn Resources(&self) -> Rc<dyn IResourceFetchEngine> {
        self.resources.clone()
    }
    /// The embedding supplies the same scripting flag as the document parser.
    /// HTML owns speculative tokenization; the parser host owns resource admission.
    pub fn EnablePreloadScanning(&mut self, scripting: bool) {
        assert!(self.parser.is_none(), "configure preloads before parsing");
        self.preload_scripting = Some(scripting);
    }
    /// Explicit embedding-only diagnostic. Disabled by default and never admits
    /// a speculative resource. Configure before BeginParsing.
    pub fn EnableDiagnosticReadAhead(&mut self, scripting: bool) {
        assert!(self.parser.is_none(), "configure diagnostic before parsing");
        self.diagnostic_scripting = Some(scripting);
    }
    /// FrameLoader.cc1508-1525; WebNavigationParams.cc98-107. Static data
    /// starts a fresh loader. No URLRequest, transport, or old parser is reused.
    pub fn ForStaticDocumentCommit(
        resources: Rc<dyn IResourceFetchEngine>,
        commit: &crate::document_loader::StaticDocumentCommit,
    ) -> Self {
        Self::WithStaticResponse(resources, Rc::new(DocumentParserEngine::default()), commit)
    }

    pub(super) fn WithStaticResponse(
        resources: Rc<dyn IResourceFetchEngine>,
        parser_engine: Rc<dyn IDocumentParserEngine>,
        commit: &crate::document_loader::StaticDocumentCommit,
    ) -> Self {
        let mut loader = Self::WithNavigation(resources, parser_engine, commit.NavigationState());
        loader.requested_url = loader.navigation_state.URL();
        loader.SetStaticResponse(
            StaticResponseKind::JavaScriptURL,
            URLResponseHead {
                final_url: loader.requested_url.clone(),
                status_code: commit.ClonedHttpStatus(),
                request_referrer: Some(commit.Referrer()),
                ..Default::default()
            },
            commit.Body(),
        );
        loader.navigation_state.SetProvisional();
        loader.navigation_state.LoadTiming().MarkNavigationStart();
        loader
    }
    fn SetStaticResponse(
        &mut self,
        kind: StaticResponseKind,
        mut head: URLResponseHead,
        bytes: std::sync::Arc<[u8]>,
    ) {
        use crate::document_loader::navigation::StaticDataNavigationBodyLoader;
        head.mime_type = "text/html".into();
        head.text_encoding = "UTF-8".into();
        self.static_response = Some(kind);
        self.response = Some(head);
        self.stream = Some(Box::new(StaticDataNavigationBodyLoader::new(bytes)));
        self.status = DocumentLoaderStatus::kResponseReady;
    }
    pub fn NavigationState(&self) -> Rc<crate::document_loader::DocumentLoaderNavigationState> {
        self.navigation_state.clone()
    }
    pub fn BindRequiredDocumentPolicy(
        &mut self,
        required: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) {
        self.document_policy.BindRequiredPolicy(required);
    }
    pub fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        self.navigation_state.InitialScrollState()
    }
    pub fn ForcesSynchronousParsing(&self) -> bool {
        self.static_response == Some(StaticResponseKind::JavaScriptURL)
    }
    pub fn IsWaitingForParserBlockingScript(&self) -> bool {
        self.parser
            .as_ref()
            .is_some_and(|parser| parser.IsPaused())
    }
    // ProgressTracker::IncrementProgress. A missing length gets a 1 MiB
    // estimate. Decoded bytes can outgrow the advertised transfer length.
    pub(crate) fn BodyProgress(&self) -> f64 {
        if self.body_finished {
            return 1.0;
        }
        let estimate = self.response.as_ref()
            .and_then(|head| head.expected_content_length)
            .filter(|&length| length > 0)
            .unwrap_or(1024 * 1024);
        let received = self.received_bytes as f64;
        if self.received_bytes > estimate { 0.5 } else { received / estimate as f64 }
    }

    pub fn Status(&self) -> DocumentLoaderStatus {
        self.status
    }
    pub fn URL(&self) -> String {
        // Response headers remain immutable. Same-document commits mutate the
        // original DocumentLoader navigation owner, not that response record.
        if self.navigation_state.CurrentHistoryItem().is_some() {
            self.navigation_state.URL()
        } else {
            self.response
                .as_ref()
                .map_or_else(String::new, |head| head.final_url.clone())
        }
    }
    pub fn SetWakeCallback(&mut self, callback: URLWakeCallback) {
        self.wake = Some(callback.clone());
        if let Some(stream) = &mut self.stream {
            stream.SetWakeCallback(callback);
        }
    }
    /// The original request supplies the navigation identity, history
    /// and structured state before a transport or local response is opened.
    fn AdmitNavigationRequest(&mut self, request: &URLRequest) -> io::Result<()> {
        if self.status != DocumentLoaderStatus::kIdle {
            return Err(io::Error::other("document loading has already started"));
        }
        if request.url.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Open URL is empty",
            ));
        }
        if request.navigation.as_ref().is_some_and(|navigation| {
            navigation.load_type.IsTraversal() && navigation.history_item.is_none()
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "back/forward and restore require the destination history item",
            ));
        }
        let timing = self.navigation_state.LoadTiming();
        timing.MarkNavigationStart();
        use browser_tracing::timeline as tl;
        let at = timing.navigation_start.get();
        tl::instant_at("blink.user_timing", "navigationStart", at, &|| {
            let frame = tl::frame();
            let main = frame.id == frame.root;
            tl::json!({"frame":frame.id.to_string(), "data":{
                "navigationId":tl::navigation_id(frame.id, at.unwrap()),
                "documentLoaderURL":request.url, "isLoadingMainFrame":main, "isOutermostMainFrame":main
            }})
        });
        self.navigation_state.SetRequest(request);
        self.requested_url = request.url.clone();
        Ok(())
    }
    /// RenderFrameImpl::CommitNavigationWithParams (render_frame_impl.cc:
    /// 3004–3008) supplies srcdoc as a static UTF-8 response. Other about:
    /// URLs use InitializeEmptyResponse (document_loader.cc:2080–2102).
    /// Both allow deferred parsing (document_loader.cc:3518–3528).
    pub(super) fn StartLoadingAbout(&mut self, request: &URLRequest, source: String) -> io::Result<()> {
        if !request.url.starts_with("about:") {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected an about: URL"));
        }
        self.AdmitNavigationRequest(request)?;
        self.SetStaticResponse(
            StaticResponseKind::About,
            URLResponseHead { final_url: request.url.clone(), ..Default::default() },
            source.into_bytes().into(),
        );
        Ok(())
    }

    pub fn StartLoading(&mut self, request: &URLRequest) -> io::Result<()> {
        self.AdmitNavigationRequest(request)?;
        let mut request = request.clone();
        request.destination = RequestDestination::kDocument;
        // StartStream synchronously enters URLLoader. Share the navigation
        // identity with that one request, never a later subresource.
        let result = browser_tracing::timeline::with_navigation(
            self.navigation_state.LoadTiming().navigation_start.get(),
            || self.resources.StartStream(request.clone()),
        );
        let mut stream = match result {
            Ok(result) => result,
            Err(error) => return self.Fail(error),
        };
        if let Some(wake) = &self.wake {
            stream.SetWakeCallback(wake.clone());
        }
        self.requested_url = request.url;
        self.stream = Some(stream);
        self.status = DocumentLoaderStatus::kLoading;
        Ok(())
    }
    /// Deliver headers exactly once. Body consumption starts only after Page
    /// has installed its document/environment and called BeginParsing.
    pub fn PollResponse(&mut self) -> io::Result<Option<URLResponseHead>> {
        self.CheckFailure()?;
        if self.status != DocumentLoaderStatus::kLoading {
            return Ok(None);
        }
        match self.stream.as_mut().expect("loading stream exists").Poll(1) {
            Ok(None) => Ok(None),
            Ok(Some(URLLoadEvent::Response(mut head))) => {
                if head.final_url.is_empty() {
                    head.final_url = self.requested_url.clone();
                }
                // The network followed the navigation's redirects inside this
                // one request (NavigationRequest::OnRequestRedirected); the
                // DocumentLoader replays the chain before commit
                // (DocumentLoader::StartLoadingInternal, document_loader.cc:
                // 2147-2149), so one navigation commits the final URL.
                for redirect in &head.redirects {
                    self.navigation_state.HandleRedirect(redirect);
                }
                self.document_policy.Initialize(
                    &head.final_url,
                    &head.document_policy,
                    &head.document_policy_report_only,
                    &head.require_document_policy,
                );
                if self.document_policy.WasBlocked() {
                    // ReplaceWithEmptyDocument, cc1622-1629. The original
                    // response body never reaches parser/preload/script entry.
                    self.stream.take();
                    self.body_finished = true;
                    head = URLResponseHead {
                        final_url: "data:,".into(),
                        status_code: 200,
                        mime_type: "text/html".into(),
                        text_encoding: "UTF-8".into(),
                        ..Default::default()
                    };
                }
                if let Some(policy) = head.referrer_policy {
                    self.resources.Context().SetReferrerPolicy(policy);
                }
                self.response = Some(head.clone());
                self.status = DocumentLoaderStatus::kResponseReady;
                Ok(Some(head))
            }
            Ok(Some(_)) => self.Fail(io::Error::new(
                io::ErrorKind::InvalidData,
                "document body precedes response headers",
            )),
            Err(error) => self.Fail(error),
        }
    }
    /// Bind one resident parser to the Page-owned document. Idle permits the
    /// existing caller-supplied HTML adapter; network loads require headers.
    pub fn BeginParsing(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
    ) -> io::Result<()> {
        self.CheckFailure()?;
        if !matches!(
            self.status,
            DocumentLoaderStatus::kIdle | DocumentLoaderStatus::kResponseReady
        ) {
            return Err(io::Error::other("document is not ready to begin parsing"));
        }
        if let Some(scripting) = self.preload_scripting {
            document.SetScriptingEnabled(scripting);
        }
        // ExecutionContextCSPDelegate cc:147-167 reads the original Loader
        // response and Document.referrer. An idle supplied-document loader has
        // ResourceResponse's source status-code constructor value, zero.
        document.ContentSecurityPolicy().BindReportContext(
            Some(
                self.response
                    .as_ref()
                    .map_or(0, |head| head.status_code as u16),
            ),
            self.response
                .as_ref()
                .map_or_else(|| Some(String::new()), |head| head.request_referrer.clone()),
        );
        // DocumentLoader.cc3144-3172: JavaScript documents inherit the
        // previous Window's policies during installation. Parsing must not
        // replace them with the empty static response's header policies.
        if self.static_response != Some(StaticResponseKind::JavaScriptURL) {
            if let Some(head) = &self.response {
                // DocumentLoader.cc2312-2322. Only the first language is used,
                // stripped with HTML-space semantics; an empty value does not set
                // the Document's retained ContentLanguage.
                let language = head
                    .content_language
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim_matches(|c| matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' '));
                if !language.is_empty() {
                    document.SetContentLanguage(&language.encode_utf16().collect::<Vec<_>>());
                }
                if self.static_response.is_none() {
                    document.SetResponseAddressSpace(head.response_address_space);
                }
                document.AddResponseContentSecurityPolicies(
                    &head.final_url,
                    &head.content_security_policy,
                    &head.content_security_policy_report_only,
                );
            }
            document.ApplyResponsePolicySandbox();
            if !self.document_policy.Initialized() {
                self.document_policy
                    .Initialize(document.DocumentURL(), "", "", "");
            }
            self.document_policy.Commit(document);
            self.navigation_state.CommitDocumentPolicy(
                document
                    .SecurityContext()
                    .DocumentPolicy()
                    .expect("source committed policy"),
            );
            if let Some(head) = &self.response {
                let context = document.SecurityContext();
                context
                    .NetworkPermissionsPolicy()
                    .SetHeaderPoliciesForOutermostDocument(
                        &head.feature_policy,
                        &head.permissions_policy,
                        context.Origin(),
                        &head.final_url,
                    );
            }
        } else if let Some(policy) = document.SecurityContext().DocumentPolicy() {
            self.navigation_state.CommitDocumentPolicy(policy);
        }
        self.navigation_state
            .InitializeForDocument(document, self.response.as_ref())?;
        document.AttachDocumentLoader(
            self.navigation_state.Referrer(),
            self.navigation_state.MimeType(),
        );
        // DocumentInit::ComputeDocumentType cc:169-173 and Document::CreateParser
        // cc:3653-3685: the response owner selects SVG/XML before parsing bytes.
        let svg = self.response.as_ref().is_some_and(|head| {
            head.mime_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("image/svg+xml")
        });
        let xml_parser = if svg {
            let Some(engine) = self.parser_engine.XMLParser() else {
                return self.Fail(io::Error::new(io::ErrorKind::Unsupported, "XML parsing unavailable"));
            };
            document.SetDocumentType(
                document.Root(),
                dom::persistent_document::DOMDocumentType::kSVG,
            );
            Some(engine)
        } else {
            None
        };
        // DocumentLoader.cc:3335-3349, kPaintHolding is enabled by default
        // (blink/common/features.cc:1706). kInitialWebUISurfaceSync is disabled
        // and this ordinary navigation has no WebUI FrameClient admission.
        document.SetDeferredCompositorCommitIsAllowed(
            document
                .DocumentClasses(document.Root())
                .Has(dom::document_metadata::DocumentClass::HTML)
                && self.response.as_ref().is_some_and(|head| {
                    url::Url::parse(&head.final_url)
                        .is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
                }),
        );
        let timing = self.navigation_state.LoadTiming();
        if timing.navigation_start.get().is_none() {
            timing.MarkNavigationStart();
        }
        document.BindRenderBlockingLoadTiming(timing);
        let parser = if let Some(engine) = xml_parser {
            engine.CreateParser(document)
        } else {
            // DocumentLoader::StartLoadingResponse, document_loader.cc:3519–3523.
            let policy = if self.ForcesSynchronousParsing() {
                ParserSynchronizationPolicy::ForceSynchronousParsing
            } else {
                ParserSynchronizationPolicy::AllowDeferredParsing
            };
            self.parser_engine.CreateHTMLParser(document, host, policy)
        };
        let mut parser = match parser {
            Ok(parser) => parser,
            Err(error) => return self.Fail(error),
        };
        if self.document_policy.WasBlocked() {
            parser.FinishInput();
        } else if let Some(head) = &self.response {
            // DocumentLoader.cc:3557-3559. The new parser owns the loading
            // document before any markup can schedule another refresh.
            if !head.refresh.is_empty() {
                document.MaybeHandleHttpRefresh(&head.refresh, true);
            }
        }
        if let Some(head) = &self.response {
            if let Err(error) = parser.SetTextEncoding(&head.text_encoding) {
                return self.Fail(error);
            }
        }
        // Until a CSP owner can admit speculative requests, do not speculate
        // past HTTP policy. The scanner similarly stops at a meta CSP boundary.
        if let (Some(scripting), Some(scanner)) = (self.preload_scripting, parser.PreloadScanner()) {
            scanner.EnablePreloadScanning(scripting);
            if self
                .response
                .as_ref()
                .is_some_and(|head| !head.content_security_policy.is_empty())
            {
                scanner.DisablePreloadScanning();
            }
        }
        if let Some(scripting) = self.diagnostic_scripting.filter(|_| !svg) {
            let encoding = self
                .response
                .as_ref()
                .map_or("utf-8", |head| head.text_encoding.as_str());
            self.diagnostic = Some(crate::document_loader::diagnostic_read_ahead::DiagnosticReadAhead::new(
                encoding, scripting,
            )?);
        }
        self.parser = Some(parser);
        self.status = DocumentLoaderStatus::kParsing;
        Ok(())
    }
    pub fn Pump(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        budget: impl Into<DocumentLoadBudget>,
    ) -> io::Result<DocumentLoadProgress> {
        let mut trace = browser_tracing::span("loading", "DocumentLoader.Pump");
        let mut body_bytes = 0usize;
        let budget = budget.into();
        let budget = if self.ForcesSynchronousParsing() {
            DocumentLoadBudget {
                body_bytes: usize::MAX,
                parser_tokens: usize::MAX,
            }
        } else {
            budget
        };
        if budget.body_bytes == 0 || budget.parser_tokens == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document loading budgets must be positive",
            ));
        }
        self.CheckFailure()?;
        if self.status == DocumentLoaderStatus::kFinished {
            return Ok(DocumentLoadProgress {
                body_finished: self.body_finished,
                made_progress: false,
                parser_made_progress: false,
                immediate_work_pending: false,
                parser: HTMLParserResult {
                    status: HTMLParserStatus::kFinished,
                    script: None,
                },
            });
        }
        self.Parser()?;
        let needed_input_at_start = self.needs_input;
        let mut made_progress = !self.needs_input && !self.parser.as_ref().unwrap().IsPaused();
        let mut body_budget_exhausted = false;
        let parser_paused = self.parser.as_ref().unwrap().IsPaused();
        let allow_paused_read = parser_paused && self.preload_scripting.is_some();
        if parser_paused && !allow_paused_read {
            if let (Some(diagnostic), Some(stream)) = (&mut self.diagnostic, &mut self.stream) {
                if diagnostic.read_ahead(stream.as_mut()) {
                    if let Some(wake) = &self.wake {
                        wake();
                    }
                }
            }
        }
        let room = if self.ForcesSynchronousParsing() {
            usize::MAX
        } else {
            MAX_BUFFERED_INPUT_CHARACTERS
                .saturating_sub(self.parser.as_ref().unwrap().BufferedInputCharacters())
        };
        // HTMLDocumentParser::Append continues network input while paused.
        // Only AppendBytes and speculative tokenization run here; the tree
        // builder still waits for its blocking script, including at EOF.
        if (self.needs_input || allow_paused_read)
            && room != 0
            && !self.body_finished
            && self.stream.is_some()
        {
            let mut remaining = budget.body_bytes.min(room);
            while remaining > 0 {
                let queued = self
                    .diagnostic
                    .as_mut()
                    .and_then(|d| d.poll_queued(remaining));
                let from_stream = queued.is_none();
                let event = match queued
                    .map(|event| event.map(Some))
                    .unwrap_or_else(|| self.stream.as_mut().unwrap().Poll(remaining))
                {
                    Ok(event) => event,
                    Err(error) => return self.Fail(error),
                };
                match event {
                    None => break,
                    Some(URLLoadEvent::Data(bytes)) => {
                        if bytes.is_empty() || bytes.len() > remaining {
                            return self.Fail(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid document body chunk",
                            ));
                        }
                        self.received_bytes += bytes.len() as u64;
                        remaining -= bytes.len();
                        body_bytes += bytes.len();
                        made_progress = true;
                        if let Some(diagnostic) = &mut self.diagnostic {
                            if from_stream {
                                diagnostic.observe(&bytes, parser_paused);
                            }
                            diagnostic.appended += bytes.len();
                        }
                        if let Err(error) = self.parser.as_mut().unwrap().AppendBytes(&bytes) {
                            return self.Fail(error);
                        }
                        self.parser
                            .as_ref()
                            .unwrap()
                            .CommitDecodedEncodingData(document);
                    }
                    Some(URLLoadEvent::Finished) => {
                        if let Err(error) = self.parser.as_mut().unwrap().FinishBytes() {
                            return self.Fail(error);
                        }
                        self.parser
                            .as_ref()
                            .unwrap()
                            .CommitDecodedEncodingData(document);
                        self.body_finished = true;
                        made_progress = true;
                        self.stream.take();
                        break;
                    }
                    Some(URLLoadEvent::Response(_)) => {
                        return self.Fail(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "duplicate document response headers",
                        ));
                    }
                }
            }
            body_budget_exhausted = remaining == 0 && self.stream.is_some();
        }
        let parser = self.parser.as_mut().unwrap();
        let mut preload_work_pending = false;
        if let Some(scanner) = parser.PreloadScanner() {
            let scan = scanner.ScanPreloads(budget.parser_tokens);
            for candidate in &scan.candidates {
                host.HandlePreloadCandidate(candidate);
            }
            preload_work_pending = scan.work_pending;
            if scan.stopped_for_csp {
                scanner.DisablePreloadScanning();
            }
        }
        let result = match parser.PumpWithTimeBudget(
            document,
            host,
            budget.parser_tokens,
            PARSER_TIME_BUDGET,
        ) {
            Ok(result) => result,
            Err(error) => return self.Fail(error),
        };
        self.needs_input = result.status == HTMLParserStatus::kNeedMoreInput;
        // ResumeParsingAfterPause schedules another tokenizer pump in Blink.
        // Our parser can consume its resident input after a blocking script and
        // only then discover that it needs the next stream chunk.  That chunk
        // may already be queued, so its edge-triggered wake has already fired.
        // Post one recheck turn for this false -> true transition.  If the
        // stream is still empty that turn stops normally and the producer's
        // next wake owns further progress.
        let parser_input_recheck = !needed_input_at_start
            && self.needs_input
            && !self.body_finished
            && self.stream.is_some();
        if result.status == HTMLParserStatus::kFinished {
            self.status = DocumentLoaderStatus::kFinished;
        }
        if result.status == HTMLParserStatus::kYielded
            || preload_work_pending
            || (body_budget_exhausted && (self.needs_input || allow_paused_read))
            || parser_input_recheck
        {
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        if let Some(diagnostic) = &self.diagnostic {
            diagnostic.report();
        }
        trace.set("body_bytes", body_bytes as f64);
        trace.set("parser_status", result.status as u8 as f64);
        trace.set("script_node", result.script.map_or(0, |s| s.node_id) as f64);
        trace.set("body_finished", self.body_finished as u8 as f64);
        trace.set("made_progress", made_progress as u8 as f64);
        trace.set("needs_input", self.needs_input as u8 as f64);
        trace.set("parser_input_recheck", parser_input_recheck as u8 as f64);
        Ok(DocumentLoadProgress {
            body_finished: self.body_finished,
            made_progress,
            parser_made_progress: made_progress && !parser_paused,
            immediate_work_pending: result.status == HTMLParserStatus::kYielded
                || preload_work_pending
                || parser_input_recheck
                || ((self.needs_input || allow_paused_read)
                    && body_budget_exhausted
                    && self.parser.as_ref().unwrap().BufferedInputCharacters()
                        < MAX_BUFFERED_INPUT_CHARACTERS),
            parser: result,
        })
    }
    pub fn StopLoading(&mut self) {
        self.diagnostic.take();
        self.stream.take();
        self.parser.take();
        if !matches!(
            self.status,
            DocumentLoaderStatus::kFinished | DocumentLoaderStatus::kFailed
        ) {
            self.status = DocumentLoaderStatus::kCancelled;
        }
    }
    fn CheckFailure(&self) -> io::Result<()> {
        match &self.failure {
            Some((kind, message)) => Err(io::Error::new(*kind, message.clone())),
            None => Ok(()),
        }
    }
    fn Fail<T>(&mut self, error: io::Error) -> io::Result<T> {
        self.failure = Some((error.kind(), error.to_string()));
        self.diagnostic.take();
        self.stream.take();
        self.parser.take();
        self.status = DocumentLoaderStatus::kFailed;
        Err(error)
    }
    fn Parser(&mut self) -> io::Result<&mut (dyn ScriptableDocumentParser + 'static)> {
        self.CheckFailure()?;
        if self.status != DocumentLoaderStatus::kParsing {
            return Err(io::Error::other("document parser is not active"));
        }
        Ok(self.parser.as_deref_mut().expect("active parser exists"))
    }
    // Caller-supplied HTML and parser script adapters. Ordinary navigation uses
    // only StartLoading/PollResponse/BeginParsing/Pump/StopLoading above.
    pub fn Append(&mut self, text: &str) -> io::Result<()> {
        if self.stream.is_some() {
            return Err(io::Error::other("network document input is loader-owned"));
        }
        self.Parser()?.Append(text);
        if !text.is_empty() {
            self.needs_input = false;
        }
        Ok(())
    }
    pub fn FinishInput(&mut self) -> io::Result<()> {
        if self.stream.is_some() {
            return Err(io::Error::other("network document EOF is loader-owned"));
        }
        self.Parser()?.FinishInput();
        self.body_finished = true;
        self.needs_input = false;
        Ok(())
    }
    pub fn RunParserTask(
        &mut self,
        document: &mut Document,
        host: &mut dyn HTMLParserHost,
        task: &mut dyn FnMut(&mut DocumentParser<'_, '_>) -> io::Result<()>,
    ) -> io::Result<()> {
        // EOF has been parsed, but deferred scripts may still need scoped access.
        self.CheckFailure()?;
        let parser = self
            .parser
            .as_mut()
            .ok_or_else(|| io::Error::other("document parser is not active"))?;
        let was_paused = parser.IsPaused();
        let input_before = self
            .diagnostic
            .as_ref()
            .map(|_| parser.BufferedInputCharacters());
        let result = parser.RunParserTask(document, host, task);
        if was_paused
            && input_before.is_some_and(|before| {
                !parser.IsPaused() || parser.BufferedInputCharacters() != before
            })
        {
            if let Some(diagnostic) = &mut self.diagnostic {
                diagnostic.cancel_scan(1);
            }
        }
        if parser.IsFinished() {
            self.status = DocumentLoaderStatus::kFinished;
        }
        if was_paused && !parser.IsPaused() {
            self.needs_input = false;
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        result
    }
    pub fn InsertFromScript(&mut self, text: &str) -> io::Result<()> {
        if let Some(diagnostic) = &mut self.diagnostic {
            diagnostic.cancel_scan(2);
        }
        self.Parser()?
            .InsertFromScript(text)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.message))
    }
    pub fn ResumeAfterScript(&mut self) -> io::Result<()> {
        if let Some(diagnostic) = &mut self.diagnostic {
            diagnostic.cancel_scan(1);
        }
        self.Parser()?.ResumeAfterScript();
        self.needs_input = false;
        if let Some(wake) = &self.wake {
            wake();
        }
        Ok(())
    }
}
