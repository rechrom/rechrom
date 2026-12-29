//! FrameLoader (core/loader/frame_loader.cc): one per LocalFrame, the main
//! frame's and every child frame's alike. It owns the frame's one
//! `LoaderEngine` (its DocumentLoader for the frame's life, replaced
//! DocumentLoader by DocumentLoader as navigations commit), the provisional
//! navigation, the parent Document's load-event delay and the frame's
//! loading state, and talks up only through the frame's `LocalFrameClient`
//! (core/frame/local_frame_client.h). `LoaderEngine` decides when a commit, a
//! resource delivery or a load notification happens; the client does the
//! frame-owned work it names. Every step goes through the engine's doors
//! (`Apply` / `Update` / `Query`).
//!
//! What differs between frames (the owner element and its policy, the
//! parent Document, session history publication, the host binding) is data:
//! a child's `ProvisionalNavigation` carries its owner, and each frame's
//! client wraps its own embedder binding.
//!
//! The `FrameLoaderClient` trait and the free functions at the end of this
//! file are the previous per-call drive the embedding still uses; they go
//! once every frame holds a `FrameLoader`.
use crate::document_loader::{
    DocumentLoadBudget, DocumentLoaderNavigationState, DocumentLoaderStatus, InitialScrollState,
};
use crate::navigation_document::ChildFrameOwner;
use crate::{
    LoaderCommitRequest, LoaderCommittedDocument, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderDocumentPipeline, LoaderDocumentServices,
    LoaderDocumentWindowInstallation, LoaderEffect, LoaderEngine, LoaderMutation,
    LoaderResourceCompletionScope, LoaderResourceReport, LoaderStatus, LoaderUpdate, ScriptHost,
};
use dom::document_base_url::DocumentURLValue;
use dom::frame_owner_loading::{FrameOwnerNavigation, FrameOwnerNavigationReason};
use dom::load_event_delay_count::LoadEventDelayLease;
use dom::persistent_document::{PersistentDocument, SecurityOrigin};
use dom::public_url_manager::PublicURLManager;
use dom::DOM;
use loader_fetch::ResourceFetcher;
use loader_network::{RequestDestination, URLRequest, URLWakeCallback};
use navigation_history::{FrameLoadType, HistoryItemOwner, HistoryItemSnapshot, SessionHistoryState};
use std::{
    cell::{Cell, Ref, RefCell},
    io,
    rc::{Rc, Weak},
};

/// core/frame/local_frame_client.h: the frame's up-interface, owned by its
/// FrameLoader. The embedding implements it once (LocalFrameClientImpl,
/// core/exported/local_frame_client_impl.h); the main frame's instance wraps
/// the host's client, a child's wraps the child's binding. It also carries
/// the frame-owned steps of DocumentLoader::CommitNavigation
/// (document_loader.cc InitializeWindow / InstallNewDocument), which Blink
/// runs on the LocalFrame the client stands for.
// Kept: core/frame/local_frame_client.h, Blink's virtual LocalFrameClient
// (implemented by the embedding's LocalFrameClientImpl).
pub trait LocalFrameClient {
    /// Lend the frame's `ScriptHost` (its LocalDOMWindow) for one
    /// `LoaderEngine::Update` call: a parser-blocking script runs mid-parse
    /// in it.
    fn WithScriptHost(&self, run: &mut dyn FnMut(&mut dyn ScriptHost));
    /// document_loader.cc CommitNavigation → InitializeWindow /
    /// InstallNewDocument: retire the previous Document, install the
    /// Document this commit created (`commit.document`) and its new or reused
    /// Window. Returns the script executor the committed Window selected.
    fn InstallNewDocument(
        &self,
        commit: &LoaderCommitRequest,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>>;
    /// DocumentLoader::CommitNavigation's URL step
    /// (LocalFrameClient::DispatchDidCommitLoad) and InitializeWindow's
    /// navigation state: the committed HistoryItem and the Window's
    /// Navigation API.
    fn DidCommitNavigation(&self, url: &str, loader: &Rc<DocumentLoaderNavigationState>);
    /// The committed Document's parser services (DocumentLoader::
    /// StartLoadingResponse hands the body to this Document's parser).
    fn PrepareDocumentServices(&self, url: &str) -> LoaderDocumentServices;
    /// Deliver resource completions within `allowance`.
    fn UpdateDocumentResources(
        &self,
        allowance: usize,
        drain_render_blocking: bool,
    ) -> io::Result<LoaderResourceReport>;
    /// LocalFrameClient::DispatchDidFinishLoad. A child's implementation
    /// takes the parent's load-event delay (`FrameLoader::
    /// TakeParentLoadEventDelay`) for the owner element's load event
    /// (HTMLFrameOwnerElement::DispatchLoad releases it after dispatch).
    fn DispatchDidFinishLoad(&self);
    /// LocalFrameClient::DispatchDidFailLoad.
    fn DispatchDidFailLoad(&self, message: &str);
    /// LocalFrameClient::DidUpdateCurrentHistoryItem (FrameLoader::
    /// SaveScrollState before a navigation replaces the current item).
    fn DidUpdateCurrentHistoryItem(&self);
    /// A same-document commit (History.pushState, a fragment, the Navigation
    /// API, a scriptless history traversal):
    /// LocalFrameClient::DidFinishSameDocumentNavigation.
    fn DidCommitSameDocumentNavigation(&self, item: &Rc<HistoryItemOwner>, load: FrameLoadType);
    /// LocalFrameClient::NavigateBackForward (History.go).
    fn NavigateBackForward(&self, delta: i32);
    /// LocalFrameClient::BackForwardLength / the browser's history offset
    /// (History.length, Navigation API entries).
    fn SessionHistoryState(&self) -> SessionHistoryState;
}

/// A child frame's owner for its provisional navigation: the owner's request
/// and policy (FrameOwnerNavigation) and the parent frame's current Document
/// the child's Document is created from (a `dom::Node` does not reach its
/// Document).
pub struct ProvisionalFrameOwner {
    pub navigation: FrameOwnerNavigation,
    pub parent: Weak<RefCell<DOM>>,
}

/// FrameLoader's provisional request (frame_loader.cc StartNavigation's
/// `client_navigation_`): recorded by `StartNavigation` and started at the
/// frame's next task turn, as the browser's commit enters the renderer as a
/// new task.
pub struct ProvisionalNavigation {
    pub request: URLRequest,
    pub load_type: FrameLoadType,
    /// A child frame's owner policy and parent Document; `None` for the
    /// outermost frame.
    pub owner: Option<ProvisionalFrameOwner>,
}

impl ProvisionalNavigation {
    /// FrameLoader::StartNavigation for a frame-owner navigation: the owner's
    /// resource request as a document request, with the owner's load type.
    pub fn ForFrameOwner(navigation: FrameOwnerNavigation, parent: Weak<RefCell<DOM>>) -> Self {
        Self {
            request: ChildFrameDocumentRequest(&navigation),
            load_type: navigation.load_type,
            owner: Some(ProvisionalFrameOwner { navigation, parent }),
        }
    }
}

/// core/loader/frame_loader.h: one LocalFrame's loader.
pub struct FrameLoader {
    /// The frame's DocumentLoader and its commit/resource/load state.
    engine: RefCell<LoaderEngine>,
    client: Rc<dyn LocalFrameClient>,
    /// The engine's current DocumentLoader owners, readable while the engine
    /// runs a parser-blocking script (its `RefCell` is then borrowed).
    owners: RefCell<LoaderDocumentOwners>,
    provisional: RefCell<Option<ProvisionalNavigation>>,
    /// StopAllLoaders ran while the engine was borrowed (a script inside the
    /// frame's own parser); the stop applies when the borrow returns.
    stop_requested: Cell<bool>,
    /// The parent Document's load-event delay while this child loads
    /// (HTMLFrameOwnerElement's IncrementLoadEventDelayCount).
    parent_load_delay: RefCell<Option<LoadEventDelayLease>>,
    /// FrameLoader::IsOnInitialEmptyDocument (frame_loader.h:326-347).
    /// This survives the first synchronous about:blank commit. The Document's
    /// own initial flag only describes the actual initialization Document.
    on_initial_empty_document: Cell<bool>,
    /// LocalFrame::IsLoading.
    is_loading: Cell<bool>,
    /// The frame's current committed Document (Document::CancelParsing in
    /// StopAllLoaders).
    committed_document: RefCell<Option<Rc<RefCell<DOM>>>>,
}

/// The borrowed read view of a FrameLoader's DocumentLoader. Not available
/// while the frame's own parser runs a script; the cached owners
/// (`GetDocumentLoader`, `LifecycleState`, `InitialScrollState`) are.
pub struct FrameLoaderQuery<'a>(Ref<'a, LoaderEngine>);

impl FrameLoaderQuery<'_> {
    pub fn IsLoading(&self) -> bool {
        self.0.Query().IsLoading()
    }
    pub fn Status(&self) -> LoaderStatus {
        self.0.Query().Status()
    }
    pub fn BodyProgress(&self) -> f64 {
        self.0.Query().BodyProgress()
    }
    pub fn LoaderStatus(&self) -> DocumentLoaderStatus {
        self.0.Query().LoaderStatus()
    }
    pub fn HasCommittedDocument(&self) -> bool {
        self.0.Query().HasCommittedDocument()
    }
    pub fn LoadingFailure(&self) -> Option<&str> {
        self.0.Query().LoadingFailure()
    }
    pub fn CurrentURL(&self) -> &str {
        self.0.Query().CurrentURL()
    }
    pub fn ImageDownloadResult(&self, id: &crate::ImageDownloadId) -> crate::ImageDownloadResult {
        self.0.Query().ImageDownloadResult(id)
    }
    pub fn Resources(&self) -> Rc<ResourceFetcher> {
        self.0.Query().Resources()
    }
    pub fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.0.Query().HasPendingRenderBlockingStyleSheets()
    }
}

impl FrameLoader {
    /// FrameLoader::Init (frame_loader.cc): the frame's loader over its
    /// initial empty Document, fetching through `fetcher` until its first
    /// navigation derives the navigation's own FetchContext. The script
    /// executor is chosen at each commit by the committed Window.
    pub fn Init(
        fetcher: Rc<ResourceFetcher>,
        initial: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> Rc<Self> {
        let mut engine = LoaderEngine::new(fetcher, None);
        engine
            .Apply(LoaderMutation::BindDocument(initial))
            .expect("binding the initial document cannot fail");
        let owners = engine.DocumentOwners();
        Rc::new(Self {
            engine: RefCell::new(engine),
            client,
            owners: RefCell::new(owners),
            provisional: RefCell::new(None),
            stop_requested: Cell::new(false),
            parent_load_delay: RefCell::new(None),
            on_initial_empty_document: Cell::new(true),
            is_loading: Cell::new(false),
            committed_document: RefCell::new(None),
        })
    }

    pub fn Client(&self) -> Rc<dyn LocalFrameClient> {
        self.client.clone()
    }

    /// The task-runner wake the URL loaders and module compilation post to.
    pub fn SetWakeCallback(&self, callback: URLWakeCallback) {
        self.Apply(LoaderMutation::SetWakeCallback(callback))
            .expect("loader input cannot fail");
    }

    /// Diagnostic read-ahead of the body (Rechrom tracing only).
    pub fn EnableDiagnosticReadAhead(&self, scripting: bool) {
        self.Apply(LoaderMutation::EnableDiagnosticReadAhead { scripting })
            .expect("loader input cannot fail");
    }

    /// FrameLoader::StartNavigation (frame_loader.cc): record the frame's
    /// provisional navigation, replacing any earlier one. It starts at the
    /// frame's next `RunTaskTurn`, after the current script has unwound.
    pub fn StartNavigation(&self, mut navigation: ProvisionalNavigation) {
        // FrameLoader::StartNavigation (frame_loader.cc:773-776). Replace the
        // initial entry even when its about:blank Window was already accessed.
        if navigation.load_type == FrameLoadType::Standard && self.on_initial_empty_document.get() {
            navigation.load_type = FrameLoadType::ReplaceCurrentItem;
            if let Some(metadata) = navigation.request.navigation.as_mut() {
                metadata.load_type = navigation.load_type;
            }
        }
        *self.provisional.borrow_mut() = Some(navigation);
    }

    /// FrameLoader::CommitNavigation (frame_loader.cc) for a
    /// browser-driven navigation of this frame: save the current history
    /// item, detach the previous DocumentLoader (keeping its history item)
    /// and start loading `request`. A failure is reported through
    /// LocalFrameClient::DispatchDidFailLoad.
    pub fn CommitNavigation(
        &self,
        request: URLRequest,
        budget: DocumentLoadBudget,
    ) -> io::Result<()> {
        self.ApplyDeferredStop();
        self.provisional.borrow_mut().take();
        self.client.DidUpdateCurrentHistoryItem();
        let result = self.OpenRequest(request, budget);
        match &result {
            Ok(()) => self.is_loading.set(true),
            Err(error) => self.RecordFailure(error),
        }
        result
    }

    /// An embedding-supplied body for the frame's current Document
    /// (DocumentLoader::CommitData over a body the frame already has): detach
    /// the previous DocumentLoader, request the commit for the current URL,
    /// then parse `source` to completion in one blocking turn.
    pub fn ParseSuppliedDocument(
        &self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.Apply(LoaderMutation::PrepareForDocumentNavigation)?;
        let effects = self.Apply(LoaderMutation::PrepareSuppliedDocument)?;
        self.RouteEffects(effects, None)?;
        self.Update(LoaderUpdate::ParseSuppliedDocument {
            source,
            chunk_size,
            token_budget,
        })
        .map(|_| ())
    }

    /// A Document the embedding built without the network loader starts
    /// parsing.
    pub fn AdoptDocument(&self) -> io::Result<()> {
        self.Apply(LoaderMutation::AdoptDocument).map(|_| ())
    }

    /// One host task turn of this frame's loader: a pending stop, the
    /// provisional navigation's start (as the browser's commit is a new
    /// task), the turn's admission budget, the navigation step, the
    /// loader-owned module script work (`pump` runs the document pipeline's
    /// module steps in the frame's realm) and the end of the turn.
    pub fn RunTaskTurn(
        &self,
        milliseconds: f64,
        pump: impl FnOnce(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
    ) -> io::Result<()> {
        let _trace = browser_tracing::span("loader", "FrameLoader.RunTaskTurn");
        self.ApplyDeferredStop();
        let provisional = self.provisional.borrow_mut().take();
        if let Some(navigation) = provisional {
            self.BeginProvisionalNavigation(navigation)?;
        }
        self.BeginTaskTurn(milliseconds);
        let result = self.Advance().and_then(|()| {
            if self.stop_requested.get() {
                return Ok(());
            }
            self.RunScriptTaskTurn(milliseconds, pump).map(|_| ())
        });
        self.EndTaskTurn();
        self.ApplyDeferredStop();
        result
    }

    pub fn RegisterEmbeddedImage(&self) -> io::Result<u64> {
        let mut effects = self.Apply(LoaderMutation::RegisterEmbeddedImage)?;
        match effects.pop() {
            Some(LoaderEffect::EmbeddedImageRegistered(id)) => Ok(id),
            _ => unreachable!("RegisterEmbeddedImage returns one resource identity"),
        }
    }

    /// Request a non-load-blocking image for a frame client. The loader
    /// retains the operation and its current document's decode context.
    pub fn DownloadImage(
        &self,
        request: URLRequest,
        preferred_size: u32,
    ) -> io::Result<crate::ImageDownloadId> {
        let mut effects = self.Apply(LoaderMutation::DownloadImage { request, preferred_size })?;
        match effects.pop() {
            Some(LoaderEffect::ImageDownloadStarted(id)) => Ok(id),
            _ => unreachable!("DownloadImage returns one client identity"),
        }
    }

    /// A host task turn begins (`milliseconds` is its budget; 0 = one step).
    pub fn BeginTaskTurn(&self, milliseconds: f64) {
        self.Apply(LoaderMutation::BeginTaskTurn { milliseconds })
            .expect("loader input cannot fail");
    }

    pub fn EndTaskTurn(&self) {
        self.Apply(LoaderMutation::EndTaskTurn)
            .expect("loader input cannot fail");
    }

    /// One navigation step: advance the DocumentLoader (body bytes, parser,
    /// resources, load completion) and route its effects; a failure is
    /// recorded and reported (DocumentLoader::LoadFailed →
    /// LocalFrameClient::DispatchDidFailLoad).
    pub fn Advance(&self) -> io::Result<()> {
        let result = self
            .Update(LoaderUpdate::Advance)
            .and_then(|effects| self.RouteEffects(effects, None));
        if let Err(error) = &result {
            self.RecordFailure(error);
        }
        result
    }

    /// The loader-owned module script work of this task turn; false when
    /// ordinary host tasks must wait for a later turn.
    pub fn RunScriptTaskTurn(
        &self,
        milliseconds: f64,
        pump: impl FnOnce(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
    ) -> io::Result<bool> {
        self.engine
            .borrow_mut()
            .RunScriptTaskTurn(milliseconds, pump)
    }

    /// FrameLoader::StopAllLoaders (frame_loader.cc): drop the provisional
    /// navigation, cancel the current Document's parsing
    /// (Document::CancelParsing), stop the DocumentLoader and finish the
    /// frame's load (DidFinishNavigation releases the parent's load-event
    /// delay). Called from a script inside this frame's own parser, the
    /// DocumentLoader stop runs when that parser step returns.
    pub fn StopAllLoaders(&self) {
        self.provisional.borrow_mut().take();
        let delay = self.parent_load_delay.borrow_mut().take();
        drop(delay);
        let committed = self.committed_document.borrow().clone();
        if let Some(document) = committed {
            if let Ok(document) = document.try_borrow() {
                document.GetDocument().DetachParser();
            }
        }
        self.StopEngine();
        self.is_loading.set(false);
    }

    /// Document::BeginLifecycleUpdatesIfRenderingReady: the frame took its
    /// first rendering opportunity. Skipped while the frame's own parser
    /// runs (the next opportunity repeats it).
    pub fn DidBeginRendering(&self) {
        let engine = self.engine.try_borrow_mut();
        browser_tracing::instant(
            "loader",
            "FrameRenderingOpportunity",
            &[("engine_available", engine.is_ok() as u8 as f64)],
        );
        if let Ok(mut engine) = engine {
            engine
                .Apply(LoaderMutation::DidBeginRendering)
                .expect("loader input cannot fail");
        }
    }

    /// Rendering may resolve styles, but it must not admit unrelated network
    /// completions: hold the resource admission until `EndRenderingOpportunity`.
    pub fn BeginRenderingOpportunity(&self) -> LoaderResourceCompletionScope {
        self.engine.borrow_mut().BeginRenderingOpportunity()
    }

    pub fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope) {
        self.engine.borrow_mut().EndRenderingOpportunity(scope);
    }

    /// FrameLoader::GetDocumentLoader: the current DocumentLoader's
    /// navigation state (HistoryItem, load type, navigation API facts).
    pub fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState> {
        self.owners.borrow().navigation.clone()
    }

    pub fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        self.owners.borrow().initial_scroll.clone()
    }

    /// The current DocumentLoader's open/load state (Document::IsLoading
    /// readers retain it).
    pub fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.owners.borrow().lifecycle.clone()
    }

    /// The current DocumentLoader's owners as one snapshot of aliases.
    pub fn DocumentOwners(&self) -> LoaderDocumentOwners {
        self.owners.borrow().clone()
    }

    /// LocalFrame::IsLoading.
    pub fn IsLoading(&self) -> bool {
        self.is_loading.get()
    }

    pub fn SetIsLoading(&self, loading: bool) {
        self.is_loading.set(loading);
    }

    pub fn HasProvisionalNavigation(&self) -> bool {
        self.provisional.borrow().is_some()
    }

    /// FrameLoader::GetDocumentLoader()->LoadType(); `Standard` before the
    /// frame's first navigation.
    pub fn LoadType(&self) -> FrameLoadType {
        self.owners
            .borrow()
            .navigation
            .LoadType()
            .unwrap_or(FrameLoadType::Standard)
    }

    /// The borrowed read view of the DocumentLoader (status, failure, URL).
    pub fn Query(&self) -> FrameLoaderQuery<'_> {
        FrameLoaderQuery(self.engine.borrow())
    }

    /// Whether this host task turn may still deliver a resource completion
    /// (`LoaderQuery::HasResourceCompletionAllowance`). A lifecycle the
    /// loader itself is driving (script run from its own turn) keeps the
    /// turn's allowance.
    pub fn HasResourceCompletionAllowance(&self) -> bool {
        self.engine
            .try_borrow()
            .map_or(true, |engine| engine.Query().HasResourceCompletionAllowance())
    }

    /// The parent Document's load-event delay held while this child loads.
    pub fn SetParentLoadEventDelay(&self, delay: Option<LoadEventDelayLease>) {
        let previous = std::mem::replace(&mut *self.parent_load_delay.borrow_mut(), delay);
        drop(previous);
    }

    pub fn HasParentLoadEventDelay(&self) -> bool {
        self.parent_load_delay.borrow().is_some()
    }

    /// The delay the owner element's load event releases
    /// (LocalFrameClient::DispatchDidFinishLoad takes it).
    pub fn TakeParentLoadEventDelay(&self) -> Option<LoadEventDelayLease> {
        self.parent_load_delay.borrow_mut().take()
    }

    /// FrameLoader::CommitSameDocumentNavigation for a browser-initiated
    /// history traversal of a Document without a script realm
    /// (document_loader.cc CommitSameDocumentNavigationInternal), then the
    /// client's same-document publication.
    pub fn CommitSameDocumentHistoryTraversal(&self, dom: &mut DOM, item: &HistoryItemSnapshot) {
        let loader = self.GetDocumentLoader();
        loader.CommitHistoryTraversalWithoutScript(dom, item);
        if let Some(current) = loader.CurrentHistoryItem() {
            self.client
                .DidCommitSameDocumentNavigation(&current, FrameLoadType::BackForward);
        }
    }

    /// FrameLoader::AllowRequestForThisFrame (frame_loader.cc:600-630) over
    /// the requesting Document's origin: a javascript: URL needs the origin
    /// Window's AllowInlineJavascriptUrl (its CSP over the decoded URL) and
    /// an owner whose sandbox keeps the origin; then, as any other URL, it
    /// must be displayable by the origin (SecurityOrigin::CanDisplay, with a
    /// blob URL's registered origin).
    pub fn AllowRequestForThisFrame(
        origin: &SecurityOrigin,
        url: &DocumentURLValue,
        public_urls: &PublicURLManager,
        origin_csp: &dyn weborigin::content_security_policy::CSPRequestPolicy,
        owner_sandbox: weborigin::security::SandboxFlags,
    ) -> bool {
        let Some(url) = url.ParsedURL() else {
            return true;
        };
        if url.scheme() == "javascript" {
            // LocalDOMWindow::AllowInlineJavascriptUrl
            // (local_dom_window.cc): the main world's CSP over the
            // decoded URL.
            if !origin_csp
                .AllowInlineNavigation(
                    &DecodeJavaScriptURL(url.as_str()),
                    weborigin::content_security_policy::CSPWorld::Main,
                    Default::default(),
                )
                .allowed
            {
                return false;
            }
            if owner_sandbox.Contains(weborigin::security::SandboxFlags::ORIGIN) {
                return false;
            }
        }
        origin.CanDisplay(url, public_urls.OriginForURL(url.as_str()).as_ref())
    }

    /// One engine input; the cached DocumentLoader owners follow the engine
    /// (PrepareForDocumentNavigation installs a new DocumentLoader).
    fn Apply(&self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        let mut engine = self.engine.borrow_mut();
        let effects = engine.Apply(mutation);
        *self.owners.borrow_mut() = engine.DocumentOwners();
        effects
    }

    /// `LoaderEngine::Update` with the client's `ScriptHost` lent for the
    /// call. The engine stays borrowed only inside it.
    fn Update(&self, update: LoaderUpdate<'_>) -> io::Result<Vec<LoaderEffect>> {
        let mut update = Some(update);
        let mut result = None;
        self.client.WithScriptHost(&mut |host| {
            result = Some(
                self.engine
                    .borrow_mut()
                    .Update(host, update.take().expect("one Update per lent ScriptHost")),
            );
        });
        result.expect("the frame client lends its ScriptHost")
    }

    /// Route one batch of engine effects. A commit or resource request is
    /// answered in the same task and the engine resumes, preserving
    /// Chromium's single-task order; everything else is a notification. The
    /// client runs with the engine released.
    fn RouteEffects(
        &self,
        mut effects: Vec<LoaderEffect>,
        synchronous_owner: Option<&FrameOwnerNavigation>,
    ) -> io::Result<()> {
        loop {
            let mut resume = false;
            for effect in effects {
                match effect {
                    LoaderEffect::CommitNavigation(request) => {
                        let committed = self.CommitDocument(request, synchronous_owner)?;
                        self.Apply(LoaderMutation::DocumentCommitted(committed))?;
                        resume = true;
                    }
                    LoaderEffect::UpdateDocumentResources {
                        allowance,
                        drain_render_blocking_styles,
                    } => {
                        let report = self
                            .client
                            .UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
                        self.Apply(LoaderMutation::DocumentResourcesUpdated(report))?;
                        resume = true;
                    }
                    LoaderEffect::LoadFinished => self.DidFinishLoad(),
                    _ => {}
                }
            }
            if !resume {
                return Ok(());
            }
            effects = self.Update(LoaderUpdate::Advance)?;
        }
    }

    /// document_loader.cc CommitNavigation, in its order for every frame:
    /// InstallNewDocument (previous Document retired, new Document and Window
    /// installed), then for a navigation commit the URL and the Window's
    /// navigation state, then the parser services.
    fn CommitDocument(
        &self,
        request: LoaderCommitRequest,
        synchronous_owner: Option<&FrameOwnerNavigation>,
    ) -> io::Result<LoaderCommittedDocument> {
        // RenderFrameImpl::BeginNavigation (render_frame_impl.cc:5876-5916)
        // and FrameLoader::CommitNavigation (frame_loader.cc:1298-1320).
        // Only the owner's first synchronous blank load preserves this state.
        // Later explicit blank loads and restored entries are ordinary commits.
        let initial_blank = self.committed_document.borrow().is_none()
            && synchronous_owner.is_some_and(|owner| {
                owner.reason == FrameOwnerNavigationReason::InitialFrameNavigation
                    && owner.request.method == "GET"
                    && !owner.load_type.IsTraversal()
                    && request.url.split(['?', '#']).next() == Some("about:blank")
            });
        let installation = self.client.InstallNewDocument(&request)?;
        self.on_initial_empty_document.set(initial_blank);
        if request.commit_url {
            self.client
                .DidCommitNavigation(&request.url, &request.owners.navigation);
        }
        let services = self.client.PrepareDocumentServices(&request.url);
        *self.committed_document.borrow_mut() = Some(services.document.clone());
        Ok(LoaderCommittedDocument {
            installation,
            services,
        })
    }

    /// FrameLoader::StartNavigation's provisional request starting at a task
    /// turn: save the current item (not for a history traversal), detach the
    /// previous DocumentLoader, bind a child's owner policy, then start
    /// loading. An about: child navigation commits synchronously with a
    /// supplied body (the owner's srcdoc or empty) and finishes its load in
    /// this task; any other URL starts the network load later turns advance.
    fn BeginProvisionalNavigation(&self, navigation: ProvisionalNavigation) -> io::Result<()> {
        let ProvisionalNavigation {
            request,
            load_type,
            owner,
        } = navigation;
        if !load_type.IsTraversal() {
            self.client.DidUpdateCurrentHistoryItem();
        }
        self.Apply(LoaderMutation::PrepareForDocumentNavigation)?;
        if let Some(owner) = &owner {
            self.Apply(LoaderMutation::BindRequiredDocumentPolicy(
                owner.navigation.policy.required_document.clone(),
            ))?;
            self.Apply(LoaderMutation::BindFrameOwner(ChildFrameOwner {
                owner: owner.navigation.owner,
                policy: owner.navigation.policy.clone(),
                parent: owner.parent.clone(),
            }))?;
        }
        self.GetDocumentLoader().SetLoadType(load_type);
        self.is_loading.set(true);
        let result = self.StartLoading(request, owner.as_ref());
        if let Err(error) = &result {
            self.RecordFailure(error);
        }
        result
    }

    fn StartLoading(
        &self,
        request: URLRequest,
        owner: Option<&ProvisionalFrameOwner>,
    ) -> io::Result<()> {
        let url = request.url.clone();
        let Some(owner) = owner.filter(|_| url.starts_with("about:")) else {
            self.Apply(LoaderMutation::Open {
                request,
                budget: DocumentLoadBudget::default(),
            })?;
            return Ok(());
        };
        // The srcdoc source is read from the owner now; the parent Document
        // is not borrowed while the child commits.
        let source = {
            let parent = owner
                .parent
                .upgrade()
                .ok_or_else(|| io::Error::other("detached owner Document"))?;
            let parent = parent.borrow();
            AboutDocumentSource(&url, parent.GetDocument(), owner.navigation.owner)?
        };
        self.Apply(LoaderMutation::AdmitSuppliedDocumentRequest(request))?;
        let committed = self.Apply(LoaderMutation::CommitURL(url))?;
        self.RouteEffects(committed, Some(&owner.navigation))?;
        self.Update(LoaderUpdate::ParseSuppliedDocument {
            source: &source,
            chunk_size: 4096,
            token_budget: 4096,
        })?;
        self.Update(LoaderUpdate::FinishSuppliedStyleSheets)?;
        let finished = self.Update(LoaderUpdate::FinishSuppliedLoad)?;
        self.RouteEffects(finished, None)
    }

    fn OpenRequest(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()> {
        self.Apply(LoaderMutation::PrepareForDocumentNavigation)?;
        self.Apply(LoaderMutation::Open { request, budget })
            .map(|_| ())
    }

    /// LocalFrameClient::DispatchDidFinishLoad after the engine completed the
    /// load (Document::CheckCompleted).
    fn DidFinishLoad(&self) {
        self.is_loading.set(false);
        self.client.DispatchDidFinishLoad();
    }

    /// DocumentLoader::LoadFailed: record the failure on the engine and, when
    /// it turns into a load failure, release the parent's delay and notify
    /// the client (LocalFrameClient::DispatchDidFailLoad).
    fn RecordFailure(&self, error: &io::Error) {
        let effect = self
            .Apply(LoaderMutation::Fail {
                kind: error.kind(),
                message: error.to_string(),
            })
            .expect("recording a navigation failure cannot fail")
            .pop();
        if let Some(LoaderEffect::LoadFailed(message)) = effect {
            self.is_loading.set(false);
            let delay = self.parent_load_delay.borrow_mut().take();
            drop(delay);
            self.client.DispatchDidFailLoad(&message);
        }
    }

    /// Stop the DocumentLoader now, or when the frame's own parser step that
    /// holds the engine returns.
    fn StopEngine(&self) {
        match self.engine.try_borrow_mut() {
            Ok(mut engine) => {
                engine
                    .Apply(LoaderMutation::Stop)
                    .expect("stopping a navigation cannot fail");
                *self.owners.borrow_mut() = engine.DocumentOwners();
            }
            Err(_) => self.stop_requested.set(true),
        }
    }

    fn ApplyDeferredStop(&self) {
        if self.stop_requested.replace(false) {
            self.StopEngine();
        }
    }
}

/// The frame side of a `LoaderEngine` effect (Blink LocalFrameClient plus the
/// frame-owned steps of DocumentLoader::CommitNavigation), driven by the free
/// functions below. Superseded by `LocalFrameClient`, owned by each frame's
/// `FrameLoader`; it goes once the embedding holds a `FrameLoader` per frame.
pub trait FrameLoaderClient {
    /// Lend the frame's `ScriptHost` for one `LoaderEngine::Update` call (a
    /// parser-blocking script runs mid-parse in it).
    fn WithScriptHost(&mut self, run: &mut dyn FnMut(&mut dyn ScriptHost));
    /// document_loader.cc CommitNavigation → InitializeWindow /
    /// InstallNewDocument: install the Document this commit creates (if it
    /// creates one) and its Window; returns the script executor the
    /// committed Window selected.
    fn InstallNewDocument(
        &mut self,
        request: &LoaderCommitRequest,
    ) -> io::Result<Option<LoaderDocumentWindowInstallation>>;
    /// DocumentLoader::CommitNavigation's URL publication
    /// (DispatchDidCommitLoad for the frame).
    fn CommitURL(&mut self, url: &str);
    /// DocumentLoader::InitializeWindow's navigation state: the committed
    /// HistoryItem and the Window's Navigation API.
    fn InitializeWindowNavigation(&mut self, loader: Rc<DocumentLoaderNavigationState>);
    /// The committed Document's parser services (DocumentLoader::
    /// StartLoadingResponse hands the body to this Document's parser).
    fn PrepareDocumentServices(&mut self, document_url: &str) -> LoaderDocumentServices;
    /// Deliver resource completions within `allowance`.
    fn UpdateDocumentResources(
        &mut self,
        allowance: usize,
        drain_render_blocking_styles: bool,
    ) -> io::Result<LoaderResourceReport>;
    /// LocalFrameClient::DispatchDidFinishLoad.
    fn DidFinishLoad(&mut self);
    /// LocalFrameClient::DispatchDidFailLoad.
    fn DidFailLoad(&mut self, message: &str);
}

/// `LoaderEngine::Update` with the client's `ScriptHost` lent for the call.
pub fn UpdateWithClient<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    update: LoaderUpdate<'_>,
) -> io::Result<Vec<LoaderEffect>> {
    let mut update = Some(update);
    let mut result = None;
    client.WithScriptHost(&mut |host| {
        result = Some(engine.Update(host, update.take().expect("one Update per lent ScriptHost")));
    });
    result.expect("the frame client lends its ScriptHost")
}

/// document_loader.cc CommitNavigation, in its order for every frame:
/// InstallNewDocument, then (for a navigation commit) URL publication and
/// InitializeWindow's navigation state, then the parser services.
fn CommitNavigation<C: FrameLoaderClient + ?Sized>(
    client: &mut C,
    request: LoaderCommitRequest,
) -> io::Result<LoaderCommittedDocument> {
    let installation = client.InstallNewDocument(&request)?;
    if request.commit_url {
        client.CommitURL(&request.url);
        client.InitializeWindowNavigation(request.owners.navigation.clone());
    }
    let services = client.PrepareDocumentServices(&request.url);
    Ok(LoaderCommittedDocument {
        installation,
        services,
    })
}

/// Route one batch of `LoaderEngine` effects. A commit or resource request is
/// answered in the same task and the engine resumes, preserving Chromium's
/// single-task order; everything else is a notification.
pub fn RouteLoaderEffects<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    mut effects: Vec<LoaderEffect>,
) -> io::Result<()> {
    loop {
        let mut resume = false;
        for effect in effects {
            match effect {
                LoaderEffect::CommitNavigation(request) => {
                    let committed = CommitNavigation(client, request)?;
                    engine.Apply(LoaderMutation::DocumentCommitted(committed))?;
                    resume = true;
                }
                LoaderEffect::UpdateDocumentResources {
                    allowance,
                    drain_render_blocking_styles,
                } => {
                    let report =
                        client.UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
                    engine.Apply(LoaderMutation::DocumentResourcesUpdated(report))?;
                    resume = true;
                }
                LoaderEffect::LoadFinished => client.DidFinishLoad(),
                _ => {}
            }
        }
        if !resume {
            return Ok(());
        }
        effects = UpdateWithClient(engine, client, LoaderUpdate::Advance)?;
    }
}

/// One loader step of a frame's task turn: advance the engine (body bytes,
/// parser, resources, load completion), route its effects, and report a
/// failure through the frame's client (DocumentLoader::LoadFailed →
/// LocalFrameClient::DispatchDidFailLoad).
pub fn AdvanceLoader<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
) -> io::Result<()> {
    let result = match UpdateWithClient(engine, client, LoaderUpdate::Advance) {
        Ok(effects) => RouteLoaderEffects(engine, client, effects),
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        if let Some(message) = RecordLoadFailure(engine, error) {
            client.DidFailLoad(&message);
        }
    }
    result
}

/// Record a navigation failure on the engine; returns the message the
/// frame's client reports when the engine turns it into a load failure.
pub fn RecordLoadFailure(engine: &mut LoaderEngine, error: &io::Error) -> Option<String> {
    match engine
        .Apply(LoaderMutation::Fail {
            kind: error.kind(),
            message: error.to_string(),
        })
        .expect("recording a navigation failure cannot fail")
        .pop()
    {
        Some(LoaderEffect::LoadFailed(message)) => Some(message),
        _ => None,
    }
}

/// One host task turn of a frame's loader: the turn's admission budget, the
/// navigation step, the loader-owned module script work (`pump` runs the
/// document pipeline's module steps in its realm) and the end of the turn.
pub fn RunLoaderTaskTurn<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    milliseconds: f64,
    pump: impl FnOnce(&mut dyn LoaderDocumentPipeline, usize) -> io::Result<usize>,
) -> io::Result<()> {
    engine
        .Apply(LoaderMutation::BeginTaskTurn { milliseconds })
        .expect("loader input cannot fail");
    AdvanceLoader(engine, client)?;
    engine.RunScriptTaskTurn(milliseconds, pump)?;
    engine
        .Apply(LoaderMutation::EndTaskTurn)
        .expect("loader input cannot fail");
    Ok(())
}

/// FrameLoader::DetachDocumentLoader before the frame's next navigation
/// reuses its loader (keeping the previous history item), then the frame's
/// current Document bound as the one the commit replaces.
pub fn PrepareForNavigation(
    engine: &mut LoaderEngine,
    current: Rc<std::cell::RefCell<dom::DOM>>,
) -> io::Result<()> {
    engine
        .Apply(LoaderMutation::PrepareForDocumentNavigation)
        .expect("loader input cannot fail");
    engine.Apply(LoaderMutation::BindDocument(current)).map(|_| ())
}

/// An embedding-supplied body for the frame's bound Document
/// (DocumentLoader::CommitData over a body the frame already has): request
/// the commit for the current URL, then parse `source` to completion in one
/// blocking turn.
pub fn ParseSuppliedDocument<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    source: &str,
    chunk_size: usize,
    token_budget: usize,
) -> io::Result<()> {
    let effects = engine.Apply(LoaderMutation::PrepareSuppliedDocument)?;
    RouteLoaderEffects(engine, client, effects)?;
    UpdateWithClient(
        engine,
        client,
        LoaderUpdate::ParseSuppliedDocument {
            source,
            chunk_size,
            token_budget,
        },
    )
    .map(|_| ())
}

/// FrameLoader::StartNavigation's request for a frame-owner child navigation:
/// the owner's resource request as a document request.
pub fn ChildFrameDocumentRequest(navigation: &FrameOwnerNavigation) -> URLRequest {
    URLRequest {
        url: navigation.request.url.AsStr().to_owned(),
        method: navigation.request.method.clone(),
        referrer: navigation.request.referrer.clone(),
        referrer_policy: Some(crate::LoaderReferrerPolicy(navigation.request.referrer_policy)),
        headers: navigation.request.headers.clone(),
        body: navigation.request.body.clone(),
        encoded_body: navigation.request.encoded_body.clone(),
        navigation: navigation.request.navigation.clone(),
        destination: RequestDestination::kDocument,
        ..Default::default()
    }
}

/// DecodeURLEscapeSequences(url, DecodeURLMode::kUTF8OrIsomorphic) of a
/// javascript: URL (LocalDOMWindow::CheckAndGetJavascriptUrl and
/// AllowInlineJavascriptUrl, local_dom_window.cc): percent escapes decoded as
/// UTF-8, or byte-per-character when the decoded bytes are not UTF-8.
pub fn DecodeJavaScriptURL(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded)
        .unwrap_or_else(|error| error.into_bytes().iter().map(|&b| b as char).collect())
}

/// The body of an about: child navigation: an `about:srcdoc` commit parses
/// the owner element's srcdoc attribute (FrameLoader::CommitNavigation →
/// DocumentLoader's srcdoc data, html_frame_owner_element srcdoc), every
/// other about: URL an empty Document.
pub fn AboutDocumentSource(
    url: &str,
    parent: &PersistentDocument,
    owner: dom::Node,
) -> io::Result<String> {
    if url != "about:srcdoc" {
        return Ok(String::new());
    }
    let node = parent
        .FindNodeById(owner.Id())
        .ok_or_else(|| io::Error::other("removed frame owner"))?;
    Ok(parent
        .Node(node)
        .FindAttribute("srcdoc")
        .map_or_else(String::new, |attribute| attribute.value.clone()))
}

/// Start a child frame's navigation (FrameLoader::StartNavigation →
/// DocumentLoader::StartLoading). An about: URL commits synchronously with a
/// supplied body (`about_source` reads it: the owner's srcdoc or empty) and
/// finishes its load in this task; any other URL starts the network load,
/// which later task turns advance.
pub fn StartChildFrameNavigation<C: FrameLoaderClient + ?Sized>(
    engine: &mut LoaderEngine,
    client: &mut C,
    navigation: &FrameOwnerNavigation,
    about_source: impl FnOnce(&str) -> io::Result<String>,
) -> io::Result<()> {
    let request = ChildFrameDocumentRequest(navigation);
    let url = request.url.clone();
    if !url.starts_with("about:") {
        engine.Apply(LoaderMutation::Open {
            request,
            budget: DocumentLoadBudget::default(),
        })?;
        return Ok(());
    }
    let source = about_source(&url)?;
    engine.Apply(LoaderMutation::AdmitSuppliedDocumentRequest(request))?;
    let committed = engine.Apply(LoaderMutation::CommitURL(url))?;
    RouteLoaderEffects(engine, client, committed)?;
    UpdateWithClient(
        engine,
        client,
        LoaderUpdate::ParseSuppliedDocument {
            source: &source,
            chunk_size: 4096,
            token_budget: 4096,
        },
    )?;
    UpdateWithClient(engine, client, LoaderUpdate::FinishSuppliedStyleSheets)?;
    let finished = UpdateWithClient(engine, client, LoaderUpdate::FinishSuppliedLoad)?;
    RouteLoaderEffects(engine, client, finished)
}
