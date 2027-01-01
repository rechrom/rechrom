//! The host's loading doors over the main frame's FrameLoader
//! (WebLocalFrame::CommitNavigation and the loading-state queries), the
//! Page's task-turn loader step and supplied-document parsing.
use super::*;

/// Opening, loading state, pumping and parsing documents.
impl Page {
    /// Select the LocalFrame for document tasks, independent of cc frame ids.
    pub fn TraceFrameScope(&self) -> browser_tracing::timeline::FrameScope {
        let root = self.state.MainFrame().state.Identity();
        browser_tracing::timeline::enter(root, root)
    }

    /// Start a standard URL navigation with the loader's default task budget.
    pub fn Navigate(&mut self, url: &str) -> io::Result<()> {
        let budget = DocumentLoadBudget::default();
        self.Open(url, budget.body_bytes, budget.parser_tokens)
    }

    /// Navigate a fully specified request using the loader's default task budget.
    pub fn NavigateRequest(&mut self, request: &URLRequest) -> io::Result<()> {
        let budget = DocumentLoadBudget::default();
        self.OpenRequest(request, budget.body_bytes, budget.parser_tokens)
    }

    pub fn Open(&mut self, url: &str, chunk_size: usize, token_budget: usize) -> io::Result<()> {
        self.OpenRequest(
            &URLRequest {
                url: url.into(),
                ..Default::default()
            },
            chunk_size,
            token_budget,
        )
    }
    /// WebLocalFrame::CommitNavigation for the main frame: the browser's
    /// navigation commits into the main frame's FrameLoader
    /// (FrameLoader::CommitNavigation saves the current history item first
    /// and reports a failure through LocalFrameClient::DispatchDidFailLoad).
    pub fn OpenRequest(
        &mut self,
        request: &URLRequest,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        let mut trace = browser_tracing::span("navigation", "OpenRequest");
        trace.set("chunk_size", chunk_size as f64);
        trace.set("token_budget", token_budget as f64);
        let result = self.state.MainFrameLoader().CommitNavigation(
            request.clone(),
            DocumentLoadBudget {
                body_bytes: chunk_size,
                parser_tokens: token_budget,
            },
        );
        trace.set("failed", result.is_err() as u8 as f64);
        result
    }
    /// Serialize the loader's live HistoryItem on its document sequence before
    /// the host continues navigation (LocalFrameClient::
    /// DidUpdateCurrentHistoryItem). FormController remains the lazy owner.
    pub fn SaveHistoryState(&self) {
        use loader::LocalFrameClient as _;
        self.state.MainFrame().Client().DidUpdateCurrentHistoryItem();
    }
    /// Drive the main frame's FrameLoader to completion for serialized
    /// fixtures. This method supplies only the host loop; URL loading,
    /// parsing, resource readiness and load completion remain the Loader's.
    #[cfg(test)]
    pub(crate) fn OpenSynchronously(
        &mut self,
        url: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.Open(url, chunk_size, token_budget)?;
        while self.state.MainFrameLoader().Query().IsLoading() {
            self.RunTask()?;
        }
        Ok(())
    }
    pub fn IsLoading(&self) -> bool {
        self.state.MainFrameLoader().Query().IsLoading()
            || self.state.MainFrame().HasPendingNavigations()
    }
    /// A body-stream failure after parser initialization keeps this document.
    /// The host can report the failure without replacing its received content.
    pub fn HasCommittedDocument(&self) -> bool {
        self.state.MainFrameLoader().Query().HasCommittedDocument()
    }
    pub fn LoadingFailure(&self) -> Option<String> {
        self.state
            .MainFrameLoader()
            .Query()
            .LoadingFailure()
            .map(str::to_owned)
    }
    /// Blink ProgressTracker::MaybeSendProgress, in percent. Count the
    /// main resource here. Subresources still gate IsLoading completion.
    pub fn EstimatedLoadProgress(&self) -> u8 {
        let frame = self.state.MainFrame();
        let loader = frame.Loader().Query();
        if !loader.HasCommittedDocument() {
            return 10;
        }
        let parsed = matches!(loader.Status(), LoaderStatus::WaitingForCompletion | LoaderStatus::Finished);
        let painted = frame.CurrentDocument()
            .is_some_and(|doc| doc.paint_timing.HasFirstContentfulPaint());
        20 + 10 * u8::from(parsed) + 10 * u8::from(painted) + (50.0 * loader.BodyProgress()) as u8
    }

    pub fn LoaderStatus(&self) -> LoaderStatus {
        self.state.MainFrameLoader().Query().Status()
    }
    /// The host's loader wake, given to every frame's FrameLoader (frames
    /// created later take it at FrameLoader::Init) and to every Window's
    /// XMLHttpRequest / fetch() loader, whose transports post their
    /// completions as networking tasks and wake the document thread with it
    /// (each frame's loading task runner is the document thread's).
    pub(crate) fn SetLoadingWakeCallback(&mut self, callback: URLWakeCallback) {
        if let Some(agent) = self.state.WindowAgent() {
            agent.Factory().SetDocumentThreadWake(callback.clone());
        }
        let tree = self.state.MainFrame();
        *self.state.loading_wake.borrow_mut() = Some(callback.clone());
        for frame in tree.FramesInTreeOrder() {
            frame.Loader().SetWakeCallback(callback.clone());
        }
    }
    /// FrameLoader::StopAllLoaders for the main frame (WebLocalFrame::
    /// StopLoading).
    pub fn StopLoading(&mut self) {
        self.state.MainFrame().StopAllLoaders(None);
    }
    /// The main frame's loader step of a Page task turn: its DocumentLoader
    /// advances (body bytes, parser, resources, load completion) and routes
    /// its commits through the frame's LocalFrameClient.
    pub(super) fn PumpLoading(&mut self) -> io::Result<()> {
        let loader = self.state.MainFrameLoader().clone();
        let mut trace = browser_tracing::span("lifecycle", "Page.PumpLoading");
        let loading = loader.Query().IsLoading();
        trace.set("loading", loading as u8 as f64);
        if !loading {
            return Ok(());
        }
        // LocalFrame::SetDocument advances the frame's generation when a
        // commit replaces its Document.
        let generation = self.state.MainFrame().generation.get();
        let result = loader.Advance();
        if self.state.MainFrame().generation.get() != generation {
            self.DidInstallNewDocument();
        }
        result
    }

    /// The main frame committed a Document in this `&mut self` call: the
    /// Page's per-Document UI caches start over. Frame-owned adapters carry no retained pointer into the
    /// old Document; their next use binds the replacement's Layout and
    /// Interaction.
    pub(super) fn DidInstallNewDocument(&mut self) {
        self.presentation.DidCommitDocument();
        if let Some(engine) = self.state.InteractionEngine() {
            engine.MayUpdateHoverWhenContentUnderMouseChanged(self.state.MainFrame().state.Identity());
        }
        self.state.widget.DidCommitNavigation();
    }
}

impl super::lifecycle::PageLifecycle<'_> {
    /// Each local frame Document's FontFaceSet effects (FontFaceSetDocument:
    /// its tasks, layout checks and face changes run against that frame's
    /// own Document).
    pub(super) fn ProcessFontLoadingEffects(&mut self) {
        if !dom::font_loading::WEB_FONT_RESOURCES {
            return;
        }
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            self.ProcessFrameFontLoadingEffects(&frame);
        }
    }
    fn ProcessFrameFontLoadingEffects(&self, frame: &local_frame::LocalFrame) {
        loop {
            let Some(doc) = frame.CurrentDocument() else {
                break;
            };
            let font_loading = doc.document.borrow().GetDocument().FontLoading();
            let effects = font_loading.TakeEffects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                match effect {
                    dom::font_loading::FontLoadingEffect::Task { run, .. } => run(),
                    dom::font_loading::FontLoadingEffect::CheckStyleAndLayout { set } => {
                        let _ = self.state.UpdateStyleAndLayoutForFrame(frame.state.Identity());
                        set.CompleteLayoutCheck();
                    }
                    dom::font_loading::FontLoadingEffect::FaceDescriptorChanged { face } => {
                        if let Some(resources) = doc.Resources() {
                            resources.FontFaceMembershipChanged(&face);
                        }
                    }
                    dom::font_loading::FontLoadingEffect::ConsoleWarning(message) => {
                        browser_tracing::instant_with_text(
                            "loading",
                            "FontLoadingWarning",
                            &message,
                            &[],
                        );
                    }
                    dom::font_loading::FontLoadingEffect::SetEvent { .. }
                    | dom::font_loading::FontLoadingEffect::LinkPreloadEvent { .. }
                    | dom::font_loading::FontLoadingEffect::SetReady { .. } => {}
                }
            }
        }
    }
}

impl Page {
    // cpp: browser/browser.cc:1646-1680
    /// An embedding-supplied body for the main frame
    /// (FrameLoader::ParseSuppliedDocument: the commit creates the next
    /// Document, then `source` is parsed to completion in one turn).
    pub(super) fn ParseDocument(
        &mut self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        let loader = self.state.MainFrameLoader().clone();
        // LocalFrame::SetDocument advances the frame's generation when a
        // commit replaces its Document.
        let generation = self.state.MainFrame().generation.get();
        let result = loader.ParseSuppliedDocument(source, chunk_size, token_budget);
        if self.state.MainFrame().generation.get() != generation {
            self.DidInstallNewDocument();
        }
        result
    }
    /// A host or test DOM edit, run in the main frame Window's script turn
    /// when it has one. `kParseDocument` replaces the document through the
    /// parser.
    // cpp: browser/browser.cc:922-929
    pub fn ApplyDOMMutation(&mut self, mutation: dom::dom_mutation::DOMMutation) -> io::Result<()> {
        if mutation.mutation_type == DOMMutationType::kParseDocument {
            return self.ParseDocumentSource(&mutation.value);
        }
        if let Some(window) = self.state.MainFrame().DomWindow() {
            window.ApplyDOMMutation(&mutation)?;
        } else {
            self.state.MainFrame().ApplyDOMMutationWithoutScript(&mutation);
        }
        self.RunReadyNativeScripts()?;
        self.Lifecycle().UpdateFrameIfNeeded()
    }
    /// Replace the document with `source`, parsed as the supplied document.
    pub(crate) fn ParseDocumentSource(&mut self, source: &str) -> io::Result<()> {
        self.ParseDocument(source, 16 * 1024, 4096)?;
        if let Some(window) = self.state.MainFrame().DomWindow() {
            window.FlushTasks();
        }
        self.FinishSuppliedDocumentResources()?;
        self.Lifecycle().UpdateFrameIfNeeded()
    }
}
