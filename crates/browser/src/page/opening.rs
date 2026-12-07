use super::*;
use document_resources::DocumentResourceFetcher;
use javascript::script_engine::ScriptExecutor;
use super::frame_loader::{FrameDocumentServices, LoaderHost};
use loader::{LoaderCommitRequest, LoaderDocumentServices, LoaderResourceReport};
use script_runner::{
    dynamic_scripts::DynamicScriptTasks,
    script_scheduler::{ScriptLoadClient, ScriptScheduler},
    ScriptLoadingHost,
};
use std::{cell::RefCell, io, rc::Rc};

pub(super) fn ResetRootDocumentInputForCommit(state: &Rc<PageState>) {
    // Commit owns the document-token transition. Cancel the old detection
    // and ACK/timer state on the same source queue; a provisional request
    // must leave the current document's active gesture intact.
    let generation = state
        .interaction_engine.Current()
        .EventHandling()
        .MainThreadEventQueue()
        .ResetGestureDetectionForDocumentCommit();
    // Posted behind every earlier compositor-thread task of the old
    // document; the input router stamps the gestures it forwards with the
    // old generation, which the replacement document discards.
    if state.external_presentation.get() {
        state.PostCompositorTask(super::CompositorThreadTask::DocumentDetached { generation });
    }
}

pub(super) fn CreateRootDocumentResources(
    state: &Rc<PageState>,
    resource_engine: Rc<ResourceFetcher>,
) -> Rc<DocumentResourceFetcher> {
    let resources = Rc::new(DocumentResourceFetcher::WithEngine(
        resource_engine.clone(),
        state.main.Current().document.Handle(),
        state.constraints.clone(),
    ));
    InstallFrameFetchSecurity(&resources, state.main.Current().document.Handle());
    let responsive_state = Rc::downgrade(&state);
    resources.SetResponsiveImageSelector(Rc::new(move |document, node, constraints, is_loaded| {
        let state = responsive_state.upgrade()?;
        let media = crate::page::lifecycle::style_step::MediaValuesForLayout(
            constraints,
            state.preferred_color_scheme.get(),
            state.forced_colors.get(),
        );
        document_resources::responsive_image::SelectResponsiveImage(
            document,
            node,
            &style::media_queries::MediaValuesCached::new(&media),
            is_loaded,
        )
    }));
    let responsive_state = Rc::downgrade(&state);
    resources.SetPreloadImageSelector(Rc::new(move |input, constraints, is_loaded| {
        let state = responsive_state.upgrade()?;
        let media = crate::page::lifecycle::style_step::MediaValuesForLayout(
            constraints,
            state.preferred_color_scheme.get(),
            state.forced_colors.get(),
        );
        document_resources::responsive_image::SelectResponsiveImageFromAttributes(
            input,
            &style::media_queries::MediaValuesCached::new(&media),
            is_loaded,
        )
    }));
    let responsive_state = Rc::downgrade(&state);
    resources.SetPreloadMediaMatcher(Rc::new(move |query, constraints| {
        let Some(state) = responsive_state.upgrade() else {
            return false;
        };
        let media = crate::page::lifecycle::style_step::MediaValuesForLayout(
            constraints,
            state.preferred_color_scheme.get(),
            state.forced_colors.get(),
        );
        let values = style::media_queries::MediaValuesCached::new(&media);
        document_resources::responsive_image::ResponsiveMediaMatches(query, &values)
    }));
    state.ConnectResources(resources.clone());
    resources
}

pub(super) fn InstallRootDocumentInteraction(
    state: &Rc<PageState>,
    scripts: &Option<Box<PageScripts>>,
) -> (
    interaction::Interaction<'static>,
    Option<Rc<interaction::embedder::forms::PageFormController>>,
) {
    let interaction = if let Some(scripts) = &scripts {
        scripts.Engine()
    } else {
        let mutate = state.clone();
        let interaction = ::interaction::Interaction::WithSelectionState(
            Rc::new(move |output| mutate.ApplyInteractionOutput(output)),
            None,
            state.main.Current().editing.selections.clone(),
            state.InteractionEventClock(),
        );
        interaction
            .FormControlState()
            .SetValidationPatternEngine(webapi::form_validation::CreateValidationPatternEngine());
        // LocalFrame::DidAttachDocument: the engine fans the new Document out
        // to every unit before anything binds over it. A Window's Interaction
        // was attached and bound when its script owners were created.
        let domain = state.FrameTree();
        state
            .interaction_engine.Current()
            .AttachFrame(domain.root, interaction.clone());
        state
            .interaction_engine.Current()
            .DidBindDocument(domain.root, true, &state.main.Current().document.Handle());
        interaction
    };
    interaction.Bind(interaction::mutation::InteractionBinding::WindowPerformance(
        state.MainWindowPerformanceTiming().EventTimingSource(),
    ));
    let form_controller = if scripts.is_none() {
        let controller = interaction::embedder::forms::PageFormController::Install(
            state.main.Current().document.Handle(),
            interaction.clone(),
        );
        // The controller belongs to this main Document: once a navigation
        // replaces it, its restore tasks are no longer posted.
        let page = MainDocumentPage::new(&state);
        let identity = state.main.Current().document.borrow().GetDocument().RootHandle();
        controller.SetTaskRunner(Rc::new(move |task| {
            if let Some(page) = page.upgrade() {
                page.popup_tasks.Post(
                    identity,
                    0.0,
                    popup_tasks::PageInteractionTask::FormRestore(Rc::new(RefCell::new(Some(
                        task,
                    )))),
                );
            }
        }));
        Some(controller)
    } else {
        None
    };
    let interaction_geometry = state.InteractionMouseFrameGeometry();
    interaction.Bind(interaction::mutation::InteractionBinding::MouseFrameGeometry(Some(
        interaction_geometry.clone(),
    )));
    interaction.Bind(interaction::mutation::InteractionBinding::PointerInput {
        geometry: Rc::new(pointer_geometry::PagePointerGeometryProvider(Rc::downgrade(&state))),
        controls: Rc::new(pointer_scroll_controls::PagePointerScrollControlsProvider::new(
            Rc::downgrade(&state),
            interaction.SourceInputOwners().mouse.clone(),
        )),
    });
    // The main frame's FrameClient: its select-control, focus host and
    // focus embedder services.
    let frame_client = FrameClient::For(&state.FrameTree().main_frame);
    select_control_host::ResidentSelectControlHost::Install(
        frame_client.clone(),
        &interaction,
        &state.main.Current(),
    );
    let focus_effect_state = Rc::downgrade(&state);
    let focus_effects: interaction::embedder::focus::FocusEffectEmitter =
        Rc::new(move |_effect| {
            if let Some(state) = focus_effect_state.upgrade() {
                // FocusController's current emitted effect is active-state
                // custom-scrollbar invalidation. Until Paint exports that
                // narrower mutation, retain correctness with one paint frame.
                state.ScheduleFrame();
            }
        });
    lifecycle::FrameLifecycleHost::Install(
        lifecycle::FrameLifecycleHost::Root(MainDocumentPage::new(&state)),
        &state.DocumentLifecycle(),
    );
    assert!(interaction.Bind(interaction::mutation::InteractionBinding::FocusNavigation {
        host: frame_client.clone(),
        embedder: frame_client,
        policy: interaction::embedder::focus::FocusNavigationPolicy {
            tabs_to_links: true,
            spatial_navigation_enabled: false,
        },
        effects: focus_effects,
    }));
    interaction.Bind(interaction::mutation::InteractionBinding::FormNavigationPreparation(Some(
        Rc::new(local_frame_navigation::FormNavigationPreparation::new(
            state.FrameTree(),
            state.FrameTree().root,
        )),
    )));
    state
        .interaction_engine.Current()
        .Focus()
        .SetController(interaction.FocusControllerOwner());
    if let Some(controller) = interaction.FocusControllerOwner() {
        let domain = state.FrameTree();
        controller.SetFocusedFrame(domain.FocusFrame(domain.root), false);
    }
    {
        let domain = state.FrameTree();
        interaction.SetEventHandlerEmbedding(
            &state.main.Current().document.Handle(),
            native_event_handler_host::NativeEventHandlerEmbedding::new(domain, domain.root),
        );
        interaction.Bind(interaction::mutation::InteractionBinding::AnchorNavigationHost(
            domain
                .AnchorNavigationHost(domain.root)
                .map(|host| host as Rc<dyn interaction::mutation::AnchorNavigationHost>),
        ));
    }
    interaction.Bind(interaction::mutation::InteractionBinding::FrameViewScrollableAreas(
        Rc::new(popup_tasks::PageFrameViewScrollableAreas::new(&state)),
    ));
    (interaction, form_controller)
}

pub(super) fn ResolvePageStylesAndLoadResources(
    state: &Rc<PageState>,
    resources: &Rc<DocumentResourceFetcher>,
    scripts: &mut Option<Box<PageScripts>>,
    allowance: usize,
    rendering_opportunity: bool,
    drain_render_blocking_styles: bool,
) -> io::Result<usize> {
    let mut trace = browser_tracing::span("lifecycle", "Page.ResolveStylesAndLoadResources");
    trace.set(
        "drain_render_blocking_styles",
        drain_render_blocking_styles as u8 as f64,
    );
    // Synchronous JS geometry queries may resolve styles before this pass;
    // resource discovery has its own dirty state and cannot use style-cache
    // validity as a proxy. Clear before callbacks so reentrant mutations
    // remain dirty for the next discovery pass.
    // The diagnostic switch is process-wide; read the environment once, not
    // on every rendering opportunity.
    static PROFILE_RESOURCES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let profile = PROFILE_RESOURCES
        .get_or_init(|| std::env::var_os("BROWSER_PROFILE_RESOURCES").is_some())
        .then(std::time::Instant::now);
    let elapsed = || profile.map(|start| start.elapsed()).unwrap_or_default();
    // Network/parser task turns may complete resources, but they are not a
    // rendering opportunity.  Blink batches parser mutations until the next
    // lifecycle update; resolving the whole growing document after every
    // bounded parser pump makes streaming input quadratic and publishes
    // arbitrary intermediate frames.  Keep discovery dirty until Page enters
    // UpdateFrameIfNeeded from BeginFrame.
    let mut discovery = rendering_opportunity
        .then(|| {
            state
                .main.Current().resource_references_dirty
                .replace(ResourceReferenceDirty::default())
        })
        .unwrap_or_default();
    if rendering_opportunity {
        state.ResolveStyles();
        // ElementStyleResources::LoadPendingImages
        // (core/css/resolver/element_style_resources.cc:393-518) requests a resolved
        // style's images from that element's recalc. Style recorded whether
        // any element (including one recalculated by a synchronous script
        // query since the last pass) newly references image sources; only
        // then does a style-only mutation need image admission.
        let revision = state
            .main.Current().document
            .borrow()
            .GetDocument()
            .StyleImageReferenceRevision();
        if state.main.Current().discovered_style_image_revision.replace(revision) != revision {
            discovery.Insert(ResourceReferenceDirty(ResourceReferenceDirty::IMAGES));
        }
    }
    let discover = !discovery.IsEmpty();
    trace.set("discover", discover as u8 as f64);
    trace.set("discovery_flags", discovery.0 as f64);
    let style_before_done = elapsed();
    let mut images_discovered_done = style_before_done;
    if discovery.Contains(ResourceReferenceDirty::STYLE_SHEETS) {
        // Scroll/caret/unchanged hover updates leave all resource references
        // intact. DOM and stylesheet changes still discover resources;
        // image completion only refreshes consumers. Completions are polled on
        // every pass with the existing event and admission budget.
        let style_discovery = browser_tracing::span("lifecycle", "Page.DiscoverStyleSheets");
        if let Err(error) = resources.QueueReferencedStyleSheets() {
            state.MarkResourceReferencesDirty(discovery);
            return Err(error);
        }
        drop(style_discovery);
    }
    if discovery.Contains(ResourceReferenceDirty::IMAGES) {
        let image_discovery = browser_tracing::span("lifecycle", "Page.DiscoverImages");
        if let Err(error) = resources.QueueReferencedImages() {
            state.MarkResourceReferencesDirty(ResourceReferenceDirty(
                ResourceReferenceDirty::IMAGES,
            ));
            return Err(error);
        }
        drop(image_discovery);
        images_discovered_done = elapsed();
    }
    // Web font admission (FontFaceSetDocument / CSSFontSelector demand) runs
    // in PollPendingFontsWithBudget below on every pass; a separate
    // PrepareFontFaces + StartPendingFonts here only repeated that work.
    let fonts_discovered_done = images_discovered_done;
    // Raw keepalive fetches share the general resource completion turn without
    // entering image discovery, decoding, events or load-event accounting.
    let raw_resources = resources.PollPendingRawResources();
    trace.set("raw_resource_completions", raw_resources as f64);
    let mut client = ResourceClient {
        state: state.clone(),
        scripts: scripts.as_deref_mut(),
    };
    let style_allowance = if drain_render_blocking_styles {
        usize::MAX
    } else {
        allowance
    };
    let style_sheets = {
        let _trace = browser_tracing::span("lifecycle", "Page.PollStyleSheets");
        resources.PollPendingStyleSheetsWithBudget(&mut client, style_allowance)
    };
    // A render-blocking stylesheet drain consumes this task's ordinary
    // completion opportunity, but never borrows image/font budget from a
    // future task turn.
    let remaining_allowance = allowance.saturating_sub(style_sheets.min(allowance));
    let images = {
        let _trace = browser_tracing::span("lifecycle", "Page.PollImages");
        resources.PollPendingImagesWithBudget(&mut client, remaining_allowance)
    };
    let images_polled_done = elapsed();
    let fonts = {
        let _trace = browser_tracing::span("lifecycle", "Page.PollFonts");
        resources
            .PollPendingFontsWithBudget(&mut client, remaining_allowance.saturating_sub(images))
    };
    trace.set("image_completions", images as f64);
    trace.set("font_completions", fonts as f64);
    trace.set("stylesheet_completions", style_sheets as f64);
    let fonts_polled_done = elapsed();
    drop(client);
    if rendering_opportunity {
        state.ResolveStyles();
    }
    let style_after_done = elapsed();
    if let Some(scripts) = scripts.as_deref() {
        let _trace = browser_tracing::span("lifecycle", "Page.FlushScriptTasks");
        scripts.FlushTasks();
    }
    if let Some(start) = profile {
        let total = start.elapsed();
        if total.as_millis() >= 16 {
            eprintln!(
                "page-resources-profile discover={discover} style_before_ms={:.3} image_discovery_ms={:.3} font_discovery_ms={:.3} image_poll_ms={:.3} font_poll_ms={:.3} style_after_ms={:.3} flush_tasks_ms={:.3} total_ms={:.3}",
                style_before_done.as_secs_f64() * 1000.0,
                (images_discovered_done - style_before_done).as_secs_f64() * 1000.0,
                (fonts_discovered_done - images_discovered_done).as_secs_f64() * 1000.0,
                (images_polled_done - fonts_discovered_done).as_secs_f64() * 1000.0,
                (fonts_polled_done - images_polled_done).as_secs_f64() * 1000.0,
                (style_after_done - fonts_polled_done).as_secs_f64() * 1000.0,
                (total - style_after_done).as_secs_f64() * 1000.0,
                total.as_secs_f64() * 1000.0
            );
        }
    }
    Ok(style_sheets + images + fonts)
}

/// Page-owned host for the main frame's `LoaderEngine`. It holds the Page
/// fields a document commit replaces.
pub(super) struct PageLoaderHost<'a> {
    state: &'a Rc<PageState>,
    resources: &'a mut Rc<DocumentResourceFetcher>,
    interaction: &'a mut interaction::Interaction<'static>,
    form_controller:
        &'a mut Option<Rc<interaction::embedder::forms::PageFormController>>,
    scripts: &'a mut Option<Box<PageScripts>>,
    script_client: &'a mut Rc<RefCell<dyn ScriptLoadClient>>,
}

impl<'a> PageLoaderHost<'a> {
    pub(super) fn new(
        state: &'a Rc<PageState>,
        resources: &'a mut Rc<DocumentResourceFetcher>,
        interaction: &'a mut interaction::Interaction<'static>,
        form_controller: &'a mut Option<
            Rc<interaction::embedder::forms::PageFormController>,
        >,
        scripts: &'a mut Option<Box<PageScripts>>,
        script_client: &'a mut Rc<RefCell<dyn ScriptLoadClient>>,
    ) -> Self {
        Self {
            state,
            resources,
            interaction,
            form_controller,
            scripts,
            script_client,
        }
    }
}

impl ScriptLoadingHost for PageLoaderHost<'_> {
    fn WithScriptLoadClient(&mut self, callback: &mut dyn FnMut(&mut dyn ScriptLoadClient)) {
        callback(&mut *self.script_client.borrow_mut());
    }

    fn InstallDynamicScriptHooks(&mut self, dynamic: &Rc<DynamicScriptTasks>) {
        self.scripts
            .as_deref_mut()
            .expect("dynamic scripts require a Page script environment")
            .InstallDynamicScriptHooks(dynamic);
    }

    fn DispatchLoadEvent(&mut self, scheduler: &mut ScriptScheduler, executor: &dyn ScriptExecutor) {
        self.scripts
            .as_deref_mut()
            .expect("script pipeline requires Page scripts")
            .FinishLoad(scheduler, executor);
    }
}

impl LoaderHost for PageLoaderHost<'_> {
    fn InstallNewDocument(
        &mut self,
        request: &LoaderCommitRequest,
    ) -> io::Result<Option<loader::LoaderDocumentWindowInstallation>> {
        if !request.initialize_document {
            return Ok(None);
        }
        let created = request.document.as_deref().ok_or_else(|| {
            io::Error::other("Page commit requires the Loader-created document")
        })?;
        self.InitializeDocument(created, request.resources.clone(), request.owners.clone())
    }

    fn InitializeWindowNavigation(
        &mut self,
        loader: Rc<loader::document_loader::DocumentLoaderNavigationState>,
    ) {
        loader.EnsureHistoryItemForWindow(self.state.main.Current().document.borrow().GetDocument());
        let domain = self.state.FrameTree();
        domain.InstallHistoryRestore(domain.root, &loader);
        if let Some(scripts) = self.scripts.as_ref() {
            scripts.InitializeWindowNavigation(loader);
        } else if let Some(item) = loader.CurrentHistoryItem() {
            let snapshot = self.state.SnapshotCurrentHistoryItem(&item);
            self.state.client.borrow_mut().DidCommitHistory(
                snapshot,
                loader
                    .LoadType()
                    .unwrap_or(navigation_history::FrameLoadType::Standard),
            );
        }
    }

    fn CommitURL(&mut self, url: &str) {
        self.state.HideValidationMessage();
        // InitializeDocument selected the immutable origin before bindings
        // and fetch contexts retained it. URL publication keeps that owner.
        self.state.main.Current().CommitNavigationDocumentURL(url);
        self.state
            .main.Current().document
            .borrow_mut()
            .GetDocumentMut()
            .SetDocumentURL(url.to_owned());
        if let Some(scripts) = self.scripts.as_ref() {
            scripts.SetURL(url.to_owned());
        }
        self.state.client.borrow_mut().DidCommit(url);
    }

    fn PrepareDocumentServices(&mut self, document_url: &str) -> LoaderDocumentServices {
        self.state.InstallPopupTaskServices();
        super::select_control_host::ResidentSelectControlHost::Root(&self.state, &self.interaction);
        if !self
            .state
            .main.Current().document
            .borrow()
            .GetDocument()
            .HasNavigationSecurityContext()
        {
            let origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
                document_url,
                None,
                Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
            );
            self.state
                .main.Current().document
                .borrow_mut()
                .GetDocumentMut()
                .InitializeSecurityContextForNavigation(origin, false);
        }
        self.state.main.Current().CancelImageEvents();
        self.state.InvalidateLayoutOutput();
        FrameDocumentServices(
            self.state.main.Current().document.Handle(),
            self.resources.clone(),
            self.scripts.as_deref().map(PageScripts::LoaderServices),
            Rc::downgrade(&self.state.FrameTree().main_frame),
            self.state.constraints.clone(),
        )
    }

    fn UpdateDocumentResources(
        &mut self,
        allowance: usize,
        drain_render_blocking_styles: bool,
    ) -> io::Result<LoaderResourceReport> {
        let completed = ResolvePageStylesAndLoadResources(
            &self.state,
            &self.resources,
            self.scripts,
            allowance,
            false,
            drain_render_blocking_styles,
        )?;
        Ok(LoaderResourceReport {
            completed,
            pending_image_events: self.state.main.Current().HasPendingImageEvents(),
            pending_load_blocking_images: self.resources.HasPendingLoadBlockingImages(),
        })
    }

    fn DidFinishLoad(&mut self) {
        // LoaderEngine already marked the document complete; Page also
        // records the parser as finished before notifying its client.
        self.state
            .main.Current().document
            .borrow()
            .GetDocument()
            .SetParsingState(dom::document_parser_lifecycle::DocumentParsingState::Finished);
        self.state.client.borrow_mut().DidFinishLoad();
    }

    /// LocalFrameClient::DispatchDidFail.
    fn DidFailLoad(&mut self, message: &str) {
        self.state.client.borrow_mut().DidFail(message);
    }
}

impl PageLoaderHost<'_> {
    /// The Page half of InstallNewDocument for the Document the Loader
    /// created: prepare the main frame's replacement FrameDocument, retire
    /// the previous Document's engines, install the replacement as the main
    /// frame's Document, then the selected Window and the new Document's
    /// interaction owners. The Page and its Frame tree survive.
    fn InitializeDocument(
        &mut self,
        created: &loader::NavigationDocument,
        resource_engine: Rc<ResourceFetcher>,
        owners: loader::LoaderDocumentOwners,
    ) -> io::Result<Option<loader::LoaderDocumentWindowInstallation>> {
        let state = self.state.clone();
        let document = Rc::new(DocumentEngine::FromHandle(created.document.clone()));
        let choice = &created.window_choice;
        let timing = if created.ReusesInitialWindow() {
            state.MainWindowPerformanceTiming()
        } else {
            Rc::new(webapi::realm_global::WindowPerformanceTiming::new())
        };
        let prepared = state.PrepareMainDocument(document, timing);
        *prepared.main.document_loader_owners.borrow_mut() = Some(owners);
        // The previous Document is still the main frame's while it retires.
        let previous = state.main.Current();
        state.HideValidationMessage();
        let previous_resources = previous.resources.borrow().clone();
        if let Some(resources) = previous_resources {
            resources.DetachDocumentFetchContext()?;
        }
        previous.CancelImageEvents();
        previous.CancelStyleSheetEvents();
        state.FrameTree().DetachChildren();
        let previous_interaction = state.RootInteraction();
        if let Some(interaction) = previous_interaction {
            interaction
                .Apply(
                    interaction::mutation::InteractionMutation::CaptureMouseEventsToWidget(false),
                    interaction::mutation::TurnScope::Document(&previous.document.Handle()),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        // Document::Shutdown detaches the resident LayoutObject tree before
        // disposing StyleEngine's resolver and selector owners. The Page
        // survives navigation, but these document engines do not.
        PageState::ShutdownDocumentEngines(&previous);
        if choice.Disposition()
            == loader::document_loader::StaticDocumentWindowDisposition::ReuseInitialWindow
        {
            previous
                .document
                .borrow()
                .GetDocument()
                .ShutdownForWindowReuse();
        } else {
            previous
                .document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
        }
        drop(previous);
        // The replacement becomes the main frame's Document.
        state.InstallPreparedMainDocument(prepared);
        let resources = CreateRootDocumentResources(&state, resource_engine);
        ResetRootDocumentInputForCommit(&state);
        let script_client: Rc<RefCell<dyn ScriptLoadClient>> = Rc::new(RefCell::new(ScriptClient(
            state.client.clone(),
            MainDocumentPage::new(&state),
        )));
        if let Some(scripts) = self.scripts.as_deref_mut() {
            let installed = if choice.Disposition()
                == loader::document_loader::StaticDocumentWindowDisposition::ReuseInitialWindow
            {
                scripts.ReuseInitialWindow(state.clone(), choice)
            } else {
                scripts
                    .PrepareNewWindow(state.clone())
                    .and_then(|prepared| scripts.CreateNewWindowRealm(prepared, choice))
            }
            .map_err(|error| io::Error::other(format!("Window installation failed: {error:?}")))?;
            for error in installed.BootstrapErrors() {
                state.client.borrow_mut().DidReportScriptError(error);
            }
            scripts.SetScriptLoadClient(script_client.clone());
            // InstallNewDocument publishes only after all new native services
            // exist; no parser or author script can observe partial owners.
            scripts.PublishNewWindow(installed).map_err(|error| {
                io::Error::other(format!("Window publication failed: {error:?}"))
            })?;
        } else {
            state.PublishPreparedDocumentInputs();
        }
        // Surviving child frames read the new Document's CSSFontSelector and
        // media facts (before, their next style update compared and re-sent
        // them).
        state
            .FrameTree()
            .ChildFramesAttachStyleEnvironment(&state);
        let (interaction, form_controller) = InstallRootDocumentInteraction(&state, self.scripts);
        *self.resources = resources;
        *self.script_client = script_client;
        *self.interaction = interaction;
        *self.form_controller = form_controller;
        Ok(Some(loader::LoaderDocumentWindowInstallation {
            script_executor: self
                .scripts
                .as_ref()
                .map(|scripts| script_runner::LoaderScriptExecutor(scripts.Executor())),
        }))
    }
}
