//! Document loading: open, pump, parse and loading state.
use super::*;

/// Opening, loading state, pumping and parsing documents.
impl Page {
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
    pub fn OpenRequest(
        &mut self,
        request: &URLRequest,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        let mut trace = browser_tracing::span("navigation", "OpenRequest");
        trace.set("chunk_size", chunk_size as f64);
        trace.set("token_budget", token_budget as f64);
        self.SaveHistoryState();
        let result = self.OpenDocument(request, chunk_size, token_budget);
        trace.set("failed", result.is_err() as u8 as f64);
        if let Err(error) = &result {
            if let Some(LoaderEffect::LoadFailed(message)) = self.loader_engine
                .Apply(loader::LoaderMutation::Fail { kind: error.kind(), message: error.to_string() })
                .expect("recording a navigation failure cannot fail")
                .pop() {
                self.state.client.borrow_mut().DidFail(&message);
            }
        }
        result
    }
    /// Serialize the loader's live HistoryItem on its document sequence before
    /// the host continues navigation. FormController remains the lazy owner.
    pub fn SaveHistoryState(&self) {
        self.state.SaveHistoryState();
    }
    pub(super) fn OpenDocument(
        &mut self,
        request: &URLRequest,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.loader_engine.Apply(loader::LoaderMutation::PrepareForDocumentNavigation).expect("loader input cannot fail");
        self.loader_engine
            .Apply(loader::LoaderMutation::BindDocument(
                self.state.main.document.Handle(),
            ))?;
        self.loader_engine
            .Apply(loader::LoaderMutation::Open {
                request: request.clone(),
                budget: DocumentLoadBudget {
                    body_bytes: chunk_size,
                    parser_tokens: token_budget,
                },
            })
            .map(|_| ())
    }
    /// Drive the ordinary LoaderEngine path to completion for serialized fixtures.
    /// This method supplies only the host loop; URL loading, parsing, resource
    /// readiness and load completion remain owned by LoaderEngine.
    #[cfg(test)]
    pub(crate) fn OpenSynchronously(
        &mut self,
        url: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.Open(url, chunk_size, token_budget)?;
        while self.loader_engine.Query().IsLoading() {
            self.RunTask()?;
        }
        Ok(())
    }
    pub fn IsLoading(&self) -> bool {
        self.loader_engine.Query().IsLoading()
            || self
                .state
                .local_frames
                .get()
                .unwrap()
                .HasPendingNavigations()
    }
    /// A body-stream failure after parser initialization keeps this document.
    /// The host can report the failure without replacing its received content.
    pub fn HasCommittedDocument(&self) -> bool {
        self.loader_engine.Query().HasCommittedDocument()
    }
    pub fn LoadingFailure(&self) -> Option<&str> {
        self.loader_engine.Query().LoadingFailure()
    }
    pub fn LoaderStatus(&self) -> LoaderStatus {
        self.loader_engine.Query().Status()
    }
    pub(crate) fn Threads(&self) -> &PageThreads {
        &self.threads
    }

    pub(crate) fn SetLoadingWakeCallback(&mut self, callback: URLWakeCallback) {
        *self
            .state
            .local_frames
            .get()
            .unwrap()
            .loading_wake
            .borrow_mut() = Some(callback.clone());
        self.loader_engine.Apply(loader::LoaderMutation::SetWakeCallback(callback)).expect("loader input cannot fail");
    }
    pub fn StopLoading(&mut self) {
        self.loader_engine.Apply(loader::LoaderMutation::Stop).expect("stopping a navigation cannot fail");
    }
    /// LoaderEngine owns navigation admission and completion state. Page adapts
    /// the selected parser/script implementation and routes lifecycle effects.
    pub(super) fn PumpLoading(&mut self) -> io::Result<()> {
        let mut trace = browser_tracing::span("lifecycle", "Page.PumpLoading");
        trace.set("loading", self.loader_engine.Query().IsLoading() as u8 as f64);
        if !self.loader_engine.Query().IsLoading() {
            return Ok(());
        }
        let previous_document = self.state.main.document.clone();
        let mut host = PageLoaderHost::new(
            &mut self.state,
            &mut self.resources,
            &mut self.interaction,
            &mut self.form_controller,
            &mut self.scripts,
            &mut self.script_client,
        );
        let result = match self.loader_engine.Update(&mut LoaderScriptHost(&mut host), loader::LoaderUpdate::Advance) {
            Ok(effects) => RouteLoaderEffects(&mut self.loader_engine, &mut host, effects),
            Err(error) => Err(error),
        };
        if let Err(error) = &result {
            if let Some(LoaderEffect::LoadFailed(message)) = self.loader_engine
                .Apply(loader::LoaderMutation::Fail { kind: error.kind(), message: error.to_string() })
                .expect("recording a navigation failure cannot fail")
                .pop() {
                host.DidFailLoad(&message);
            }
        }
        if !Rc::ptr_eq(&previous_document, &self.state.main.document) {
            self.DidInstallNewDocument();
        }
        result?;
        Ok(())
    }

    /// Frame-owned adapters carry no retained pointer into the old Document.
    /// Their next use binds the replacement's canonical Layout/Interaction.
    pub(super) fn DidInstallNewDocument(&mut self) {
        if let Some(frame) = self.frame.take() {
            self.previous_document_frame_sequence = frame.sequence;
        }
        self.cursor_hit_test = None;
        self.hover_state_dirty = self.cursor_position.is_some();
        self.wheel_scroll_active = false;
        // The engine's units reset when the new Document bound
        // (InteractionEngine::DidBindDocument in InstallRootDocumentInteraction).
        self.selection_revision = 0;
        self.document_selection = None;
        self.caret_focused_node = None;
        self.editing_paint_dirty = false;
        self.document_image_environment_dirty = false;
    }
    pub(super) fn ProcessFontLoadingEffects(&mut self) {
        loop {
            let font_loading = {
                let owner = self.state.main.document.borrow();
                owner.GetDocument().FontLoading()
            };
            let effects = font_loading.TakeEffects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                match effect {
                    dom::font_loading::FontLoadingEffect::Task { run, .. } => run(),
                    dom::font_loading::FontLoadingEffect::CheckStyleAndLayout { set } => {
                        self.state.EnsureLayoutOutput();
                        set.CompleteLayoutCheck();
                    }
                    dom::font_loading::FontLoadingEffect::FaceDescriptorChanged { face } => {
                        self.resources.FontFaceMembershipChanged(&face);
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
    pub fn IsRenderingReady(&self) -> bool {
        // The Page lifecycle owns the first-content barrier. Parser/resource
        // scheduling reports Blink-style render-blocking sheets discovered
        // before body insertion; renderer and host presentation never infer
        // loading policy. Once the first frame exists, later sheets restyle
        // normally without freezing input, matching rendering_has_begun_.
        if self.frame.is_some() {
            return true;
        }
        if !self.loader_engine.Query().HasCommittedDocument() {
            return false;
        }
        if !self
            .state
            .main.document
            .borrow()
            .GetDocument()
            .HaveRenderBlockingResourcesLoaded()
        {
            return false;
        }
        self.state.main.document.HasRenderableRoot()
    }
    // cpp: browser/browser.cc:1646-1680
    pub(super) fn ParseDocument(
        &mut self,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
    ) -> io::Result<()> {
        self.loader_engine.Apply(loader::LoaderMutation::PrepareForDocumentNavigation).expect("loader input cannot fail");
        self.loader_engine
            .Apply(loader::LoaderMutation::BindDocument(
                self.state.main.document.Handle(),
            ))?;
        let previous_document = self.state.main.document.clone();
        let mut host = PageLoaderHost::new(
            &mut self.state,
            &mut self.resources,
            &mut self.interaction,
            &mut self.form_controller,
            &mut self.scripts,
            &mut self.script_client,
        );
        let mut result = self
            .loader_engine
            .Apply(loader::LoaderMutation::PrepareSuppliedDocument)
            .and_then(|effects| RouteLoaderEffects(&mut self.loader_engine, &mut host, effects));
        if result.is_ok() {
            result = self
                .loader_engine
                .Update(
                    &mut LoaderScriptHost(&mut host),
                    loader::LoaderUpdate::ParseSuppliedDocument {
                        source,
                        chunk_size,
                        token_budget,
                    },
                )
                .map(|_| ());
        }
        if !Rc::ptr_eq(&previous_document, &self.state.main.document) {
            self.DidInstallNewDocument();
        }
        result
    }
    /// A host or test DOM edit, run in the Page's script turn when a runtime
    /// exists. `kParseDocument` replaces the document through the parser.
    // cpp: browser/browser.cc:922-929
    pub fn ApplyDOMMutation(&mut self, mutation: dom::dom_mutation::DOMMutation) -> io::Result<()> {
        if mutation.mutation_type == DOMMutationType::kParseDocument {
            return self.ParseDocumentSource(&mutation.value);
        }
        if let Some(scripts) = &mut self.scripts {
            scripts.ApplyDOMMutation(mutation)?;
        } else {
            self.state.ApplyDOMMutationWithoutScript(&mutation);
        }
        self.UpdateFrameIfNeeded()
    }
    /// Replace the document with `source`, parsed as the supplied document.
    pub(crate) fn ParseDocumentSource(&mut self, source: &str) -> io::Result<()> {
        self.ParseDocument(source, 16 * 1024, 4096)?;
        if let Some(scripts) = &self.scripts {
            scripts.FlushTasks();
        }
        self.FinishSuppliedDocumentResources()?;
        self.UpdateFrameIfNeeded()
    }
}
