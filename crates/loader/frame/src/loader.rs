//! FrameLoader (core/loader/frame_loader.cc): one per LocalFrame, the main
//! frame's and every child frame's alike. It owns the frame's one
//! `ILoaderEngine` (its DocumentLoader for the frame's life, replaced
//! DocumentLoader by DocumentLoader as navigations commit), the provisional
//! navigation, the parent Document's load-event delay and the frame's
//! loading state, and talks up only through the frame's `LocalFrameClient`
//! (core/frame/local_frame_client.h). `ILoaderEngine` decides when a commit, a
//! resource delivery or a load notification happens; the client does the
//! frame-owned work it names. Every step goes through the engine's doors
//! (`Apply` / `Update` / `Query`).
//!
//! What differs between frames (the owner element and its policy, the
//! parent Document, session history publication, the host binding) is data:
//! a child's `ProvisionalNavigation` carries its owner, and each frame's
//! client wraps its own embedder binding.
use document_state::{
    DocumentLoadBudget, DocumentLoaderNavigationState, InitialScrollState,
};
use document_loader::document_loader_with_parser;
use document_parser::{DocumentParserEngine, IDocumentParserEngine};
use load_loop::loader_engine_with_document;
use loader_contracts::{
    ChildFrameOwner, ILoaderEngine,
    LoaderCommitReason, LoaderCommitRequest, LoaderCommittedDocument, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderEffect, LoaderMutation, LoaderResourceCompletionScope, LoaderUpdate,
    ModuleTaskClient,
};
use dom::document_base_url::DocumentURLValue;
use dom::frame_owner_loading::{FrameOwnerNavigation, FrameOwnerNavigationReason};
use dom::load_event_delay_count::LoadEventDelayLease;
use dom::persistent_document::{PersistentDocument, SecurityOrigin};
use dom::public_url_manager::PublicURLManager;
use dom::DOM;
use resources::IResourceFetchEngine;
use url_loader::{URLRequest, URLWakeCallback};
use navigation_history::{FrameLoadType, HistoryItemSnapshot};
use std::{
    cell::{Cell, OnceCell, Ref, RefCell},
    io,
    rc::Rc,
};

use frame_contracts::{
    FrameLoaderQuery, IFrameLoaderEngine, LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};

/// core/loader/frame_loader.h: one LocalFrame's loader.
pub struct FrameLoader {
    /// The frame's DocumentLoader and its commit/resource/load state.
    parser: Rc<dyn IDocumentParserEngine>,
    engine: OnceCell<RefCell<Box<dyn ILoaderEngine>>>,
    client: OnceCell<Rc<dyn LocalFrameClient>>,
    /// The engine's current DocumentLoader owners, readable while the engine
    /// runs a parser-blocking script (its `RefCell` is then borrowed).
    owners: OnceCell<RefCell<LoaderDocumentOwners>>,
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

impl Default for FrameLoader {
    fn default() -> Self {
        Self::new(Rc::new(DocumentParserEngine::default()))
    }
}

impl FrameLoader {
    pub fn new(parser: Rc<dyn IDocumentParserEngine>) -> Self {
        Self {
            parser,
            engine: OnceCell::new(),
            client: OnceCell::new(),
            owners: OnceCell::new(),
            provisional: RefCell::new(None),
            stop_requested: Cell::new(false),
            parent_load_delay: RefCell::new(None),
            on_initial_empty_document: Cell::new(true),
            is_loading: Cell::new(false),
            committed_document: RefCell::new(None),
        }
    }

    /// Embedders supplying a custom load loop use the same one-time binding.
    pub fn InitWithEngine(
        &self,
        mut engine: Box<dyn ILoaderEngine>,
        initial: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> io::Result<()> {
        if self.client.get().is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "loader already attached"));
        }
        engine.Apply(LoaderMutation::BindDocument(initial))?;
        let owners = engine.Query().DocumentOwners();
        assert!(self.client.set(client).is_ok());
        assert!(self.owners.set(RefCell::new(owners)).is_ok());
        assert!(self.engine.set(RefCell::new(engine)).is_ok());
        Ok(())
    }

    fn Engine(&self) -> &RefCell<Box<dyn ILoaderEngine>> {
        self.engine.get().expect("FrameLoader::Init")
    }

    fn Owners(&self) -> &RefCell<LoaderDocumentOwners> {
        self.owners.get().expect("FrameLoader::Init")
    }

    fn FrameClient(&self) -> &Rc<dyn LocalFrameClient> {
        self.client.get().expect("FrameLoader::Init")
    }

    /// FrameLoader::Init (frame_loader.cc:251-306). A child has its owner
    /// policy before the frame publishes its initial empty document.
    pub fn InitializeLocalFrameDocument(
        &self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        self.Apply(LoaderMutation::InitializeLocalFrameDocument(policy))?;
        Ok(())
    }

    pub fn Client(&self) -> Rc<dyn LocalFrameClient> {
        self.FrameClient().clone()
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
    /// provisional navigation. The owner-created blank document commits
    /// before returning to the script that inserted the iframe. Ordinary
    /// navigations start at the frame's next `RunTaskTurn`.
    pub fn StartNavigation(&self, mut navigation: ProvisionalNavigation) {
        // FrameLoader::StartNavigation (frame_loader.cc:773-776). Replace the
        // initial entry even when its about:blank Window was already accessed.
        if navigation.load_type == FrameLoadType::Standard && self.on_initial_empty_document.get() {
            navigation.load_type = FrameLoadType::ReplaceCurrentItem;
            if let Some(metadata) = navigation.request.navigation.as_mut() {
                metadata.load_type = navigation.load_type;
            }
        }
        // RenderFrameImpl::BeginNavigation (render_frame_impl.cc:5873-5925)
        // and DocumentLoader::WillLoadUrlAsEmpty (document_loader.cc:2081-2091).
        // InitialFrameNavigation comes from the owner in the parent Document.
        // A later src change, history restore or nonempty srcdoc must not run
        // inside the inserting script. A new frame has its own idle loader.
        let synchronous = navigation.owner.as_ref().is_some_and(|owner| {
            self.IsSynchronousEmptyNavigation(&owner.navigation)
        });
        if synchronous {
            // SynchronouslyCommitAboutBlankForBug778318 (render_frame_impl.cc:
            // 5948-5999). Commit and parse through the child's existing
            // DocumentLoader. Do not pump unrelated script tasks here.
            if self.BeginProvisionalNavigation(navigation).is_ok() {
                self.BeginTaskTurn(0.0);
                let _ = self.Advance(); // Advance reports load failures to the frame.
                self.EndTaskTurn();
            }
        } else {
            *self.provisional.borrow_mut() = Some(navigation);
        }
    }

    // RenderFrameImpl::BeginNavigation, render_frame_impl.cc:5873-5925.
    // Only the creation request comes directly from the embedding parent.
    // An empty owner URL has already been resolved to about:blank by DOM.
    fn IsSynchronousEmptyNavigation(&self, owner: &FrameOwnerNavigation) -> bool {
        let url = owner.request.url.AsStr().split(['?', '#']).next().unwrap_or_default();
        self.on_initial_empty_document.get()
            && self.committed_document.borrow().is_none()
            && self.provisional.borrow().is_none()
            && owner.reason == FrameOwnerNavigationReason::InitialFrameNavigation
            && owner.is_container_initiated
            && owner.request.method == "GET"
            && !owner.load_type.IsTraversal()
            && url.starts_with("about:")
            && url != "about:srcdoc"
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
        self.FrameClient().DidUpdateCurrentHistoryItem();
        let result = self.OpenRequest(request, budget);
        match &result {
            Ok(()) => self.is_loading.set(true),
            Err(error) => self.RecordFailure(error),
        }
        result
    }

    /// ScriptController::ExecuteJavaScriptURL (script_controller.cc:270–301).
    /// The script has unwound. Install the resident response, then route its
    /// ordinary commit and resource effects in the same networking task.
    pub fn CommitJavaScriptURL(
        &self,
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    ) -> io::Result<()> {
        self.ApplyDeferredStop();
        self.FrameClient().DidUpdateCurrentHistoryItem();
        let effects = self.Apply(LoaderMutation::CommitJavaScriptURL {
            source,
            result,
            credentialless,
        })?;
        self.provisional.borrow_mut().take();
        self.is_loading.set(true);
        let result = self.RouteEffects(effects, None);
        if let Err(error) = &result {
            self.RecordFailure(error);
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
        })?;
        self.FinishedParsing();
        Ok(())
    }

    /// A Document the embedding built without the network loader starts
    /// parsing.
    pub fn AdoptDocument(&self) -> io::Result<()> {
        self.Apply(LoaderMutation::AdoptDocument).map(|_| ())
    }

    /// One host task turn of this frame's loader: a pending stop, the
    /// provisional navigation's start (as the browser's commit is a new
    /// task), the turn's admission budget, the navigation step, the
    /// module steps in the pipeline's own realm and the end of the turn.
    /// A child frame has no separate Window task flush around those steps.
    pub fn RunTaskTurn(&self, milliseconds: f64) -> io::Result<()> {
        let _trace = browser_tracing::span("loader", "FrameLoader.RunTaskTurn");
        self.ApplyDeferredStop();
        let provisional = self.provisional.borrow_mut().take();
        if let Some(navigation) = provisional {
            self.BeginProvisionalNavigation(navigation)?;
        }
        self.BeginTaskTurn(milliseconds);
        let result = self.Advance().and_then(|()| {
            self.RunScriptTaskTurn(milliseconds, None).map(|_| ())
        });
        self.EndTaskTurn();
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
    ) -> io::Result<loader_contracts::ImageDownloadId> {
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
        // Both Page's split main-frame turn and a child's RunTaskTurn end
        // here, including on error. A parser callback may have requested stop.
        self.ApplyDeferredStop();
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
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        if self.stop_requested.get() {
            return Ok(false);
        }
        self.Engine().borrow_mut().RunScriptTaskTurn(milliseconds, client)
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
        let engine = self.Engine().try_borrow_mut();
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
        self.Engine().borrow_mut().BeginRenderingOpportunity()
    }

    pub fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope) {
        self.Engine().borrow_mut().EndRenderingOpportunity(scope);
    }

    /// FrameLoader::GetDocumentLoader: the current DocumentLoader's
    /// navigation state (HistoryItem, load type, navigation API facts).
    pub fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState> {
        self.Owners().borrow().navigation.clone()
    }

    pub fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        self.Owners().borrow().initial_scroll.clone()
    }

    /// The current DocumentLoader's open/load state (Document::IsLoading
    /// readers retain it).
    pub fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        self.Owners().borrow().lifecycle.clone()
    }

    /// The current DocumentLoader's owners as one snapshot of aliases.
    pub fn DocumentOwners(&self) -> LoaderDocumentOwners {
        self.Owners().borrow().clone()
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
        self.Owners()
            .borrow()
            .navigation
            .LoadType()
            .unwrap_or(FrameLoadType::Standard)
    }

    /// The borrowed read view of the DocumentLoader (status, failure, URL).
    pub fn Query(&self) -> FrameLoaderQuery<'_> {
        Ref::map(self.Engine().borrow(), |engine| engine.Query())
    }

    /// Whether this host task turn may still deliver a resource completion
    /// (`FrameLoaderQueries::HasResourceCompletionAllowance`). A lifecycle the
    /// loader itself is driving (script run from its own turn) keeps the
    /// turn's allowance.
    pub fn HasResourceCompletionAllowance(&self) -> bool {
        self.Engine()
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
            self.FrameClient()
                .DidCommitSameDocumentNavigation(&current, FrameLoadType::BackForward);
        }
    }

    /// One engine input; the cached DocumentLoader owners follow the engine
    /// (PrepareForDocumentNavigation installs a new DocumentLoader).
    fn Apply(&self, mutation: LoaderMutation) -> io::Result<Vec<LoaderEffect>> {
        let mut engine = self.Engine().borrow_mut();
        let effects = engine.Apply(mutation);
        *self.Owners().borrow_mut() = engine.Query().DocumentOwners();
        effects
    }

    /// The selected pipeline borrows its client only inside a parser step.
    /// Release the engine before routing the effects back to the frame.
    fn Update(&self, update: LoaderUpdate<'_>) -> io::Result<Vec<LoaderEffect>> {
        self.Engine().borrow_mut().Update(update)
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
                        // A synchronous about: commit precedes BeginTaskTurn.
                        // Its parser runs in that turn's Advance, once the
                        // resource and script budgets have been installed.
                        resume = synchronous_owner.is_none();
                    }
                    LoaderEffect::UpdateDocumentResources {
                        allowance,
                        drain_render_blocking_styles,
                    } => {
                        let report = self.FrameClient()
                            .UpdateDocumentResources(allowance, drain_render_blocking_styles)?;
                        self.Apply(LoaderMutation::DocumentResourcesUpdated(report))?;
                        resume = true;
                    }
                    LoaderEffect::FinishedParsing => self.FinishedParsing(),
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
        let synchronous_empty = synchronous_owner
            .is_some_and(|owner| self.IsSynchronousEmptyNavigation(owner));
        let initial_blank = synchronous_empty
            && request.url.split(['?', '#']).next() == Some("about:blank");
        let replacement = if let LoaderCommitReason::JavaScriptURL(commit) = &request.reason {
            let created = request
                .document
                .as_ref()
                .ok_or_else(|| io::Error::other("replacement needs a new Document"))?;
            if !created.window_choice.IsFor(commit)
                || !Rc::ptr_eq(&request.owners.navigation, &commit.NavigationState())
            {
                return Err(io::Error::other("replacement belongs to another navigation"));
            }
            Some((commit, created))
        } else {
            None
        };
        let installation = self.FrameClient().InstallNewDocument(&request, synchronous_empty)?;
        self.on_initial_empty_document.set(initial_blank);
        if let Some((commit, created)) = replacement {
            commit.InstallDocumentSecurity(created.document.borrow_mut().GetDocumentMut());
        }
        if !matches!(request.reason, LoaderCommitReason::Supplied) {
            self.FrameClient().DidCommitNavigation(&request);
        }
        let services = self.FrameClient().PrepareDocumentServices(&request.url);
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
            self.FrameClient().DidUpdateCurrentHistoryItem();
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
        let Some(owner) = owner.filter(|_| request.url.starts_with("about:")) else {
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
            AboutDocumentSource(&request.url, parent.GetDocument(), owner.navigation.owner)?
        };
        let effects = self.Apply(LoaderMutation::OpenAbout { request, source })?;
        self.RouteEffects(effects, Some(&owner.navigation))
    }

    fn OpenRequest(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()> {
        self.Apply(LoaderMutation::PrepareForDocumentNavigation)?;
        self.Apply(LoaderMutation::Open { request, budget })
            .map(|_| ())
    }

    /// FrameLoader::FinishedParsing and ProcessFragment for a different
    /// Document (frame_loader.cc:469-511,1656-1701). History restoration
    /// and Document Policy suppress scrolling, but :target still changes.
    fn FinishedParsing(&self) {
        let loader = self.GetDocumentLoader();
        let manual = self.LoadType().IsTraversal()
            && loader.CurrentHistoryItem().is_some_and(|item| {
                item.ScrollRestorationType() == navigation_history::ScrollRestorationType::Manual
            });
        let should_scroll = loader.NavigationScrollAllowed() != Some(false)
            && !self.InitialScrollState().did_restore_from_history.get()
            && !manual;
        self.FrameClient().ProcessUrlFragment(should_scroll);
    }

    /// LocalFrameClient::DispatchDidFinishLoad after the engine completed the
    /// load (Document::CheckCompleted).
    fn DidFinishLoad(&self) {
        self.is_loading.set(false);
        self.FrameClient().DispatchDidFinishLoad();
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
            self.FrameClient().DispatchDidFailLoad(&message);
        }
    }

    /// Stop the DocumentLoader now, or when the frame's own parser step that
    /// holds the engine returns.
    fn StopEngine(&self) {
        match self.Engine().try_borrow_mut() {
            Ok(mut engine) => {
                engine
                    .Apply(LoaderMutation::Stop)
                    .expect("stopping a navigation cannot fail");
                *self.Owners().borrow_mut() = engine.Query().DocumentOwners();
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

impl IFrameLoaderEngine for FrameLoader {
    fn Init(
        &self,
        fetcher: Rc<dyn IResourceFetchEngine>,
        owner: Rc<RefCell<DOM>>,
        client: Rc<dyn LocalFrameClient>,
    ) -> io::Result<()> {
        let document = document_loader_with_parser(fetcher, self.parser.clone());
        self.InitWithEngine(loader_engine_with_document(document), owner, client)
    }

    /// FrameLoader::AllowRequestForThisFrame (frame_loader.cc:600-630) over
    /// the requesting Document's origin: a javascript: URL needs the origin
    /// Window's AllowInlineJavascriptUrl (its CSP over the decoded URL) and
    /// an owner whose sandbox keeps the origin; then, as any other URL, it
    /// must be displayable by the origin (SecurityOrigin::CanDisplay, with a
    /// blob URL's registered origin).
    fn AllowRequestForThisFrame(
        &self,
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

    fn InitializeLocalFrameDocument(
        &self,
        policy: Rc<dom::document_policy::DocumentPolicyFeatureState>,
    ) -> io::Result<()> {
        FrameLoader::InitializeLocalFrameDocument(self, policy)
    }

    #[inline]
    fn Client(&self) -> Rc<dyn LocalFrameClient> {
        FrameLoader::Client(self)
    }
    #[inline]
    fn SetWakeCallback(&self, callback: URLWakeCallback) {
        FrameLoader::SetWakeCallback(self, callback)
    }
    #[inline]
    fn EnableDiagnosticReadAhead(&self, scripting: bool) {
        FrameLoader::EnableDiagnosticReadAhead(self, scripting)
    }
    #[inline]
    fn StartNavigation(&self, navigation: ProvisionalNavigation) {
        FrameLoader::StartNavigation(self, navigation)
    }
    #[inline]
    fn CommitNavigation(&self, request: URLRequest, budget: DocumentLoadBudget) -> io::Result<()> {
        FrameLoader::CommitNavigation(self, request, budget)
    }
    #[inline]
    fn CommitJavaScriptURL(
        &self,
        source: dom::Node,
        result: Rc<[u16]>,
        credentialless: bool,
    ) -> io::Result<()> {
        FrameLoader::CommitJavaScriptURL(self, source, result, credentialless)
    }
    #[inline]
    fn ParseSuppliedDocument(
        &self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        FrameLoader::ParseSuppliedDocument(self, source, chunk_size, token_budget)
    }
    #[inline]
    fn AdoptDocument(&self) -> io::Result<()> {
        FrameLoader::AdoptDocument(self)
    }
    #[inline]
    fn RunTaskTurn(&self, milliseconds: f64) -> io::Result<()> {
        FrameLoader::RunTaskTurn(self, milliseconds)
    }
    #[inline]
    fn RegisterEmbeddedImage(&self) -> io::Result<u64> {
        FrameLoader::RegisterEmbeddedImage(self)
    }
    #[inline]
    fn DownloadImage(
        &self,
        request: URLRequest,
        preferred_size: u32,
    ) -> io::Result<loader_contracts::ImageDownloadId> {
        FrameLoader::DownloadImage(self, request, preferred_size)
    }
    #[inline]
    fn BeginTaskTurn(&self, milliseconds: f64) {
        FrameLoader::BeginTaskTurn(self, milliseconds)
    }
    #[inline]
    fn EndTaskTurn(&self) {
        FrameLoader::EndTaskTurn(self)
    }
    #[inline]
    fn Advance(&self) -> io::Result<()> {
        FrameLoader::Advance(self)
    }
    #[inline]
    fn RunScriptTaskTurn(
        &self,
        milliseconds: f64,
        client: Option<&dyn ModuleTaskClient>,
    ) -> io::Result<bool> {
        FrameLoader::RunScriptTaskTurn(self, milliseconds, client)
    }
    #[inline]
    fn StopAllLoaders(&self) {
        FrameLoader::StopAllLoaders(self)
    }
    #[inline]
    fn DidBeginRendering(&self) {
        FrameLoader::DidBeginRendering(self)
    }
    #[inline]
    fn BeginRenderingOpportunity(&self) -> LoaderResourceCompletionScope {
        FrameLoader::BeginRenderingOpportunity(self)
    }
    #[inline]
    fn EndRenderingOpportunity(&self, scope: LoaderResourceCompletionScope) {
        FrameLoader::EndRenderingOpportunity(self, scope)
    }
    #[inline]
    fn GetDocumentLoader(&self) -> Rc<DocumentLoaderNavigationState> {
        FrameLoader::GetDocumentLoader(self)
    }
    #[inline]
    fn InitialScrollState(&self) -> Rc<InitialScrollState> {
        FrameLoader::InitialScrollState(self)
    }
    #[inline]
    fn LifecycleState(&self) -> Rc<LoaderDocumentLifecycleState> {
        FrameLoader::LifecycleState(self)
    }
    #[inline]
    fn DocumentOwners(&self) -> LoaderDocumentOwners {
        FrameLoader::DocumentOwners(self)
    }
    #[inline]
    fn IsLoading(&self) -> bool {
        FrameLoader::IsLoading(self)
    }
    #[inline]
    fn SetIsLoading(&self, loading: bool) {
        FrameLoader::SetIsLoading(self, loading)
    }
    #[inline]
    fn HasProvisionalNavigation(&self) -> bool {
        FrameLoader::HasProvisionalNavigation(self)
    }
    #[inline]
    fn LoadType(&self) -> FrameLoadType {
        FrameLoader::LoadType(self)
    }
    #[inline]
    fn Query(&self) -> FrameLoaderQuery<'_> {
        FrameLoader::Query(self)
    }
    #[inline]
    fn HasResourceCompletionAllowance(&self) -> bool {
        FrameLoader::HasResourceCompletionAllowance(self)
    }
    #[inline]
    fn SetParentLoadEventDelay(&self, delay: Option<LoadEventDelayLease>) {
        FrameLoader::SetParentLoadEventDelay(self, delay)
    }
    #[inline]
    fn HasParentLoadEventDelay(&self) -> bool {
        FrameLoader::HasParentLoadEventDelay(self)
    }
    #[inline]
    fn TakeParentLoadEventDelay(&self) -> Option<LoadEventDelayLease> {
        FrameLoader::TakeParentLoadEventDelay(self)
    }
    #[inline]
    fn CommitSameDocumentHistoryTraversal(&self, dom: &mut DOM, item: &HistoryItemSnapshot) {
        FrameLoader::CommitSameDocumentHistoryTraversal(self, dom, item)
    }
}
