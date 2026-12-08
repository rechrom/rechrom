//! Page and PageState construction and the per-document engine set.
use super::*;

/// Page construction.
impl Page {
    // cpp: browser/browser.cc:610-737,1834-1856
    pub fn Create(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Rc<RefCell<dyn ImageDecoder>>,
        document_images: Rc<RefCell<dyn DocumentImageDecoder>>,
        constraints: ConstraintSpace,
        scripting: Option<ScriptEnvironment>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
    ) -> Self {
        Self::CreateWithThreads(
            loader,
            images,
            document_images,
            constraints,
            scripting,
            client,
            PageThreads::default(),
        )
    }

    pub fn CreateWithThreads(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Rc<RefCell<dyn ImageDecoder>>,
        document_images: Rc<RefCell<dyn DocumentImageDecoder>>,
        constraints: ConstraintSpace,
        mut scripting: Option<ScriptEnvironment>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        threads: PageThreads,
    ) -> Self {
        // Keep the complete Page dependency graph visible in this one
        // composition root. The individual services remain independent and
        // communicate through their existing typed inputs and immutable
        // snapshots; Page only owns their lifetime and routing.
        let client = client.unwrap_or_else(|| Rc::new(RefCell::new(NullPageClient::default())));
        let mut decode_engine = loader::fetch::decode::DecodeEngine::WithDecoders(images.clone(), document_images);
        decode_engine.SetImageBitmapRasterizer(Rc::new(
            crate::image_bitmap_service::RasterImageBitmapService,
        ));
        if threads.decode {
            let factory = images
                .borrow()
                .BackgroundFactory()
                .expect("threaded decode requires an image decoder factory");
            decode_engine.SetExecutor(threads.executor.clone(), factory);
        }
        if let Some(scripting) = &mut scripting {
            // Source: third_party/blink/renderer/bindings/core/v8/
            // script_streamer.cc:1104-1109. Streaming compilation is posted
            // to Chromium's worker pool independently of resource decoding.
            scripting.runtime.SetCompilationExecutor(
                threads
                    .scriptCompile
                    .then(|| threads.script_compile_executor.clone()),
            );
        }
        let decode_engine = Rc::new(decode_engine);
        let resource_engine = Rc::new(ResourceFetcher::WithDecodeEngine(
            loader.clone(),
            decode_engine,
            String::new(),
        ));
        let document = Rc::new(DocumentEngine::new());
        let layout_engine =
            layout::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let paint_engine = paint::PaintEngine::new();
        let compositor_executors = (
            if threads.raster {
                threads.compositor_executor.clone()
            } else {
                executor::inline()
            },
            if threads.raster {
                threads.raster_executor.clone()
            } else {
                executor::inline()
            },
        );
        let state = PageState::WithEngines(
            document,
            layout_engine,
            paint_engine,
            compositor_executors,
            constraints,
            client.clone(),
        );
        let resources = opening::CreateRootDocumentResources(&state, resource_engine.clone());
        let script_client: Rc<RefCell<dyn ScriptLoadClient>> =
            Rc::new(RefCell::new(ScriptClient(state.client.clone(), MainDocumentPage::new(&state))));
        let scripts = scripting.map(|environment| {
            Box::new(PageScripts::new(
                state.clone(),
                environment,
                script_client.clone(),
            ))
        });
        let mut loader_engine = LoaderEngine::new(
            resource_engine.clone(),
            scripts
                .as_ref()
                .map(|scripts| script_runner::LoaderScriptExecutor(scripts.Executor())),
        );
        loader_engine
            .Apply(loader::LoaderMutation::BindDocument(state.MainDocument().document.Handle()))
            .expect("binding the initial document cannot fail");
        state.InstallDocumentLoaderOwners(loader_engine.Query().DocumentOwners());
        let (interaction, form_controller) =
            opening::InstallRootDocumentInteraction(&state, &scripts);
        let begin_frame = begin_frame::PageBeginFrame::default();
        Self {
            previous_document_frame_sequence: 0,
            form_controller,
            threads,
            begin_frame,
            committed_main: state.MainDocument(),
            state,
            interaction,
            loader_engine,
            resources,
            scripts,
            script_client,
            frame: None,
            cursor_position: None,
            hover_state_dirty: false,
            wheel_scroll_active: false,
            external_compositor: false,
            processed_compositor_scroll_sequence: 0,
            cursor_hit_test: None,
            #[cfg(test)]
            cursor_hit_test_queries: 0,
            active: true,
            active_state_published: false,
            selection_revision: 0,
            document_selection: None,
            caret_focused_node: None,
            editing_paint_dirty: false,
            document_image_environment_dirty: false,
        }
    }
}

/// A main-frame Document's own font owners: its FontEngine, the
/// CSSFontSelector over it and the inputs the Page publishes into the
/// surviving ConstraintSpace once the Document is installed.
struct MainDocumentFonts {
    font_engine: font_engine::FontEngineHandle,
    style_font_metrics: Rc<crate::page::lifecycle::style_step::StyleFontMetricsResolver>,
    document_font_inputs: PageDocumentFontInputs,
}

/// The replacement main-frame Document a commit installs
/// (`PageState::PrepareMainDocument`, then `InstallPreparedMainDocument`):
/// built while the previous Document is still the main frame's.
pub(super) struct PreparedMainDocument {
    pub(super) main: Rc<FrameDocument>,
    system_fonts: crate::page::lifecycle::font_step::SystemFontSession,
    /// The Window's WindowPerformance clock the main LocalFrame holds
    /// once the Document is installed: the previous Document's when the
    /// commit reuses its Window, else a fresh one.
    window_performance_timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
}

/// PageState construction and the main frame's Document commit.
impl PageState {
    pub(super) fn WithEngines(
        document: Rc<DocumentEngine>,
        layout_engine: layout::LayoutEngine,
        paint_engine: paint::PaintEngine,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        constraints: ConstraintSpace,
        client: Rc<RefCell<dyn PageClient>>,
    ) -> Rc<Self> {
        {
            let mut owner = document.borrow_mut();
            let document = owner.GetDocumentMut();
            document.SetIsInitialEmptyDocument(true);
            document.SetDocumentURL("about:blank".into());
            let origin = document.SecurityContext().Origin().clone();
            document.InitializeSecurityContextForNavigation(origin, false);
        }
        Self::WithDocumentEngines(
            document,
            layout_engine,
            paint_engine,
            compositor_executors,
            constraints,
            client,
            Rc::new(webapi::realm_global::WindowPerformanceTiming::new()),
        )
    }

    /// The Page with its initial main-frame Document.
    fn WithDocumentEngines(
        document: Rc<DocumentEngine>,
        layout_engine: layout::LayoutEngine,
        paint_engine: paint::PaintEngine,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        mut constraints: ConstraintSpace,
        client: Rc<RefCell<dyn PageClient>>,
        window_performance_timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) -> Rc<Self> {
        let platform_fonts = constraints.fonts.clone();
        let (style_engine, fonts) = Self::PrepareMainDocumentEngines(
            &document,
            &mut constraints,
            font_engine::mutation::FontContextVersion::default(),
            false,
        );
        let preferred_color_scheme = if constraints.preferred_color_scheme == 1 {
            PreferredColorScheme::kDark
        } else {
            PreferredColorScheme::kLight
        };
        let system_fonts = crate::page::lifecycle::font_step::SystemFontSession::with_engine(
            fonts.font_engine.clone(),
            Box::new(platform::system_font_provider::BrowserSystemFontProvider::default()),
        );
        // The Page's stable owners, created in their former order before the
        // first Document.
        let main_frame_view = Rc::new(local_frame::LocalFrameView::new());
        let visual_viewport_identity = foundation::NewUniqueObjectId();
        let compositor_executor = Arc::new(PageCompositorExecutor::new(
            compositor_executors.0.clone(),
        ));
        let compositor_raster_executor = Arc::new(PageCompositorExecutor::new(
            compositor_executors.1.clone(),
        ));
        let raster_engine = compositor_input::NewPageRasterEngine();
        let constraints = Rc::new(RefCell::new(constraints));
        // The Page's one InteractionEngine, created with the Page as Blink's
        // Page-level controllers are (Page::Page: FocusController,
        // DragController, AutoscrollController; ChromeClient). Its
        // EventHandlingUnit constructs the widget's MainThreadEventQueue over
        // the embedding's input clock (WidgetBase::InitializeCompositing,
        // widget_base.cc:264-269). Main-frame commits keep it: the replaced
        // Document's frame entry leaves through `DetachFrame` and the new
        // Document's attaches (InstallPreparedMainDocument).
        let interaction_engine =
            interaction::InteractionEngine::ForWidget(compositor_executor.clone());
        let main = Self::CreateMainFrameDocument(
            document,
            style_engine,
            layout_engine,
            main_frame_view.clone(),
            constraints.clone(),
            fonts,
            BTreeSet::new(),
        );
        let state = Rc::new_cyclic(|page: &Weak<Self>| Self {
            web_view_zoom: Default::default(),
            native_event_handler_host: Default::default(),
            native_file_reader: RefCell::new(None),
            kill_ring: RefCell::new(None),
            context_menu_widget_geometry: Cell::new(None),
            frame_owner_loading_client: Default::default(),
            // The Frame tree lives for the Page; main-frame navigations replace
            // only the main frame's Document.
            local_frames: local_frame::FrameTree::new(
                frame_api::LocalFramePageOwner::new(page.clone()),
                main_frame_view.clone(),
            ),
            main_frame_view,
            visual_viewport_identity,
            compositor_executor,
            compositor_raster_executor,
            raster_engine,
            external_presentation: Cell::new(false),
            proxy_main: Default::default(),
            proxy_main_state: Default::default(),
            layerize: Default::default(),
            main_property_tree_features: Default::default(),
            main_compositor_shut_down: Cell::new(false),
            pending_main_compositor_visible: Cell::new(None),
            main_compositor_mutated_outside_lifecycle: Cell::new(false),
            in_main_compositor_frame: Cell::new(false),
            main_compositor_effects: RefCell::new(Vec::new()),
            compositor_task_runner: RefCell::new(CompositorTaskRunner::default()),
            compositor_input_blocking_task_runner: RefCell::new(None),
            compositor_local_surface_id: Cell::new(None),
            compositor_surface_parameters: Cell::new(None),
            compositor_page_scale: Cell::new((1.0, 1.0, 1.0)),
            pushed_paint_artifact: RefCell::new(None),
            compositor_input_scale: Cell::new(1.0),
            video_surfaces: RefCell::new(HashMap::new()),
            video_frame_token: Cell::new(0),
            outbound_child_frames: RefCell::new(Default::default()),
            synchronous_presenter: RefCell::new(None),
            constraints,
            platform_fonts,
            // The host's one object serves as the Page's ChromeClient and the
            // main frame's LocalFrameClient (trait upcasts of the same owner).
            view_client: client.clone(),
            client: client.clone(),
            should_paint_base_background_color: Rc::new(Cell::new(true)),
            base_background_color: Rc::new(Cell::new(Color {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            })),
            should_clear_document_background: Rc::new(Cell::new(true)),
            event_timing_widget: Default::default(),
            external_compositor_clock: RefCell::new(None),
            performance_visible: Cell::new(true),
            performance_visibility_changed_at: Cell::new(None),
            has_begin_frame_source: Rc::new(Cell::new(false)),
            begin_frame_source: RefCell::new(None),
            preferred_color_scheme: Rc::new(Cell::new(preferred_color_scheme)),
            forced_colors: Rc::new(Cell::new(ForcedColors::kNone)),
            page_focused: Cell::new(true),
            validation_message: Default::default(),
            validation_message_visibility: Default::default(),
            popup_tasks: Default::default(),
            interaction_engine,
            paint_engine: RefCell::new(paint_engine),
            system_fonts: RefCell::new(system_fonts),
            // Editing behavior and the UI locale are Page/embedder settings,
            // not Document state; navigation keeps the live values.
            interaction_text_settings: RefCell::new(None),
            autoscroll_cursor_overridden: Cell::new(false),
            scroll_finished_hover_dirty: Cell::new(false),
            dirty: Cell::new(true),
            scroll_only: Cell::new(false),
            paint_resources_dirty: Cell::new(false),
            animation_begin_frame_requested: Cell::new(false),
        });
        let domain = state.local_frames.clone();
        let frame_client: Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient> =
            Rc::new(frame_owner_loading::PageFrameOwnerLoadingClient {
                domain: Rc::downgrade(&domain),
                parent: domain.root,
            });
        assert!(state.frame_owner_loading_client.set(frame_client).is_ok());
        // The main LocalFrame's Window clock for its first Document.
        *state.FrameTree().main_frame.window_performance_timing.borrow_mut() = window_performance_timing;
        // WebFrameWidgetImpl::SetCursor: cursor changes reach the embedder.
        let cursor_state = Rc::downgrade(&state);
        state
            .interaction_engine
            .HitTesting()
            .SetCursorSink(Rc::new(move |cursor| {
                if let Some(state) = cursor_state.upgrade() {
                    state.view_client.borrow_mut().DidChangeCursor(cursor);
                }
            }));
        // ChromeClientImpl: the engine's ChromeClient effects reach the
        // embedder's ChromeClient as they are emitted.
        let chrome_state = Rc::downgrade(&state);
        state
            .interaction_engine
            .Output()
            .SetChromeEffectSink(Rc::new(move |effect| {
                if let Some(state) = chrome_state.upgrade() {
                    state.ApplyChromeOutput(effect);
                }
            }));
        // LocalFrame::SetDocument: the main frame's first Document.
        *state.FrameTree().main_frame.runtime.borrow_mut() = Some(main);
        state.InstallMainDocument();
        state
    }

    /// The per-Document half of a main-frame Document's creation: the
    /// Document binds its Window and becomes active, its StyleEngine is
    /// created, and its FontEngine and CSSFontSelector are built over
    /// `constraints`, which keeps the Document's font owner.
    fn PrepareMainDocumentEngines(
        document: &Rc<DocumentEngine>,
        constraints: &mut ConstraintSpace,
        font_context: font_engine::mutation::FontContextVersion,
        replacing: bool,
    ) -> (style::StyleEngine, MainDocumentFonts) {
        document
            .borrow()
            .GetDocument()
            .InitializeCanvasRuntimeFeatures(
                constraints.canvas_draw_element_enabled,
                foundation::RuntimeEnabledFeatures::ElementCanvasTransformEnabled(),
            );
        document.borrow_mut().GetDocumentMut().BindDOMWindow();
        document.borrow().GetDocument().SetLifecycleActive(true);
        let style_engine = style::StyleEngine::new(&document.borrow());
        let mut font_engine = font_engine::FontEngine::new(
            font_context,
            constraints.font_backend_factory.clone(),
        );
        font_engine
            .Apply(font_engine::mutation::FontMutation::DeviceScaleFactorChanged(
            (constraints.device_pixel_ratio / constraints.layout_zoom_factor.max(f64::MIN_POSITIVE))
                as f32,
            ))
            .expect("device scale factor mutation");
        font_engine
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                constraints.fonts.iter().cloned().collect(),
            ))
            .expect("initial font catalog mutation");
        // WebViewImpl::UpdateFontRenderingFromRendererPrefs
        // (web_view_impl.cc:3647-3668) stores the renderer preferences' system
        // fonts and text rendering in FontCache before the document styles.
        font_engine
            .Apply(font_engine::mutation::FontMutation::SystemSettingsChanged(
                platform::system_font_provider::PlatformSystemFontSettings().clone(),
            ))
            .expect("system font settings mutation");
        font_engine
            .Apply(font_engine::mutation::FontMutation::BindQueryCollector(
                constraints.font_queries.clone(),
            ))
            .expect("query collector binding");
        let font_engine = font_engine::FontEngineHandle::new(font_engine);
        constraints.font_engine = Some(font_engine.clone());
        let style_font_metrics = Rc::new(crate::page::lifecycle::style_step::StyleFontMetricsResolver::new(
            constraints,
        ));
        let document_font_inputs = PageDocumentFontInputs::Initial(constraints);
        document_font_inputs.pending.set(replacing);
        (
            style_engine,
            MainDocumentFonts {
                font_engine,
                style_font_metrics,
                document_font_inputs,
            },
        )
    }

    /// The main frame's FrameDocument for `document`, with its own
    /// CSSFontSelector and the compositor animation removals it inherits.
    fn CreateMainFrameDocument(
        document: Rc<DocumentEngine>,
        style_engine: style::StyleEngine,
        layout_engine: layout::LayoutEngine,
        view: Rc<local_frame::LocalFrameView>,
        constraints: Rc<RefCell<ConstraintSpace>>,
        fonts: MainDocumentFonts,
        pending_property_animation_removals: BTreeSet<u64>,
    ) -> Rc<FrameDocument> {
        Rc::new(FrameDocument {
            style_font_metrics: Some(fonts.style_font_metrics),
            document_font_inputs: Some(fonts.document_font_inputs),
            pending_property_animation_removals: RefCell::new(pending_property_animation_removals),
            ..FrameDocument::new(document, style_engine, layout_engine, view, constraints)
        })
    }

    /// DocumentLoader::CommitNavigation's new Document for the main frame,
    /// built while the previous Document is still current: its engines and
    /// FontEngine session.
    pub(super) fn PrepareMainDocument(
        &self,
        document: Rc<DocumentEngine>,
        timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) -> PreparedMainDocument {
        let layout_engine = layout::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let mut constraints = self.constraints.borrow().clone();
        constraints.fonts = self.platform_fonts.clone();
        constraints.font_queries = Some(font_engine::system::FontQueryCollector::default());
        let (style_engine, fonts) = Self::PrepareMainDocumentEngines(
            &document,
            &mut constraints,
            self.system_fonts.borrow().ContextVersion(),
            true,
        );
        // A navigation replaces the document-owned AnimationEngine while the
        // Page-domain compositor intentionally survives. Carry the old
        // KeyframeModel identities into the replacement document's first
        // transaction so animations cannot keep ticking against retired
        // property-tree element ids.
        let mut removals = self
            .MainDocument()
            .pending_property_animation_removals
            .borrow()
            .clone();
        removals.extend(
            self.MainDocument()
                .compositor_driven_animations
                .borrow()
                .values()
                .map(|installed| installed.identity),
        );
        let system_fonts = self.system_fonts.borrow().ForDocument(fonts.font_engine.clone());
        let main = Self::CreateMainFrameDocument(
            document,
            style_engine,
            layout_engine,
            self.main_frame_view.clone(),
            self.constraints.clone(),
            fonts,
            removals,
        );
        PreparedMainDocument {
            main,
            system_fonts,
            window_performance_timing: timing,
        }
    }

    /// LocalFrame's Document replacement for the main frame: `prepared`
    /// becomes the main frame's Document, served by its own FontEngine
    /// session and a fresh root PaintController; the Page's InteractionEngine
    /// drops the replaced Document's frame entry and the Page's per-Document
    /// UI state starts over. Returns the previous FrameDocument, which the
    /// caller has already shut down.
    pub(super) fn InstallPreparedMainDocument(
        self: &Rc<Self>,
        prepared: PreparedMainDocument,
    ) -> Rc<FrameDocument> {
        let PreparedMainDocument {
            main,
            system_fonts,
            window_performance_timing,
        } = prepared;
        // LocalFrame::SetDocument: the main frame's runtime is swapped in
        // place; the returned `previous` keeps the replaced Document alive
        // for the caller, and every reader up the stack holds its own Rc.
        let previous = self
            .FrameTree()
            .main_frame
            .runtime
            .replace(Some(main))
            .expect("the main frame has a current Document");
        *self.FrameTree().main_frame.window_performance_timing.borrow_mut() = window_performance_timing;
        // The replaced Document leaves its Window (LocalDOMWindow::
        // InstallNewDocument); the Window's DOM host holds that
        // FrameDocument.
        previous.TakeWindow();
        // The Page's InteractionEngine survives the commit, as Blink's
        // Page-level controllers do (Page::Page). LocalFrame::Detach's
        // per-frame half for the replaced Document: its observer leaves the
        // Document and every unit drops the main frame's entry
        // (DragController::ContextDestroyed included). The new Document's
        // Interaction attaches in InstallRootDocumentInteraction
        // (FrameDocument::AttachInteraction -> DidBindDocument), where the
        // root Document's focus navigation also hands over its
        // FocusController again.
        self.interaction_engine.DetachFrame(&self.MainFrameIdentity());
        self.interaction_engine.Focus().SetController(None);
        *self.system_fonts.borrow_mut() = system_fonts;
        *self.paint_engine.borrow_mut() = paint::PaintEngine::new();
        *self.validation_message.borrow_mut() = None;
        *self.validation_message_visibility.borrow_mut() = None;
        self.autoscroll_cursor_overridden.set(false);
        self.scroll_finished_hover_dirty.set(false);
        self.dirty.set(true);
        self.scroll_only.set(false);
        self.paint_resources_dirty.set(false);
        self.animation_begin_frame_requested.set(false);
        self.InstallMainDocument();
        previous
    }

    /// The Page services the current main Document binds when it becomes
    /// the main frame's.
    fn InstallMainDocument(self: &Rc<Self>) {
        // The main frame's current Document, as a child frame's runtime is.
        let main_frame = self.FrameTree().main_frame.clone();
        self.MainDocument().BindFrame(&main_frame);
        // StyleEngine::StyleEngine: the new Document's StyleEngine binds its
        // CSSFontSelector and reads the frame's MediaValues and LayoutTheme.
        // The ConstraintSpace is the Page domain's live owner, which survives
        // navigation.
        self.AttachStyleEnvironment();
        // After the frame tree exists: the animators are keyed by the main
        // frame's identity.
        self.InstallProgrammaticScroll();
        self.BindWindowEventTiming(
            self.FrameTree().root,
            &self.MainDocument().document,
            &self.MainWindowPerformanceTiming(),
        );
        dom::frame_owner_loading::BindFrameOwnerLoadingClient(
            &self.MainDocument().document.Handle(),
            self.frame_owner_loading_client.get().unwrap(),
        );
        self.InstallPopupTaskServices();
    }

    #[cfg(test)]
    pub(super) fn new(constraints: ConstraintSpace, client: Rc<RefCell<dyn PageClient>>) -> Rc<Self> {
        Self::WithEngines(
            Rc::new(DocumentEngine::new()),
            layout::LayoutEngine::new(&crate::CreateLayoutRegistry()),
            paint::PaintEngine::new(),
            (executor::inline(), executor::inline()),
            constraints,
            client,
        )
    }

}
