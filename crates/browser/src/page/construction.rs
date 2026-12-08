//! Page and PageState construction, the main frame's Document font owners
//! and the local root's resets at a main-frame commit.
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
        // communicate through their existing typed inputs; Page only owns
        // their lifetime and routing.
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
            resource_engine,
            paint::PaintEngine::new(),
            compositor_executors,
            constraints,
            client,
            scripting,
        );
        let begin_frame = begin_frame::PageBeginFrame::default();
        Self {
            previous_document_frame_sequence: 0,
            begin_frame,
            committed_main: state.MainDocument(),
            state,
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

/// PageState construction, the main frame's Document font owners and the
/// local root's resets at a main-frame commit.
impl PageState {
    /// Page::Page: the Page's owners and its main LocalFrame, initialized as
    /// FrameTree::Create initializes a child (FrameLoader::Init on the
    /// frame's initial empty Document, the Document's install and the
    /// frame's Interaction attach), plus the host binding: the main frame's
    /// LocalFrameClientImpl wraps the host's WebLocalFrameClient. A
    /// scripting Page's WindowAgent then creates the main frame's initial
    /// Window (FrameLoader::Init's InitializeWindow for the initial empty
    /// Document; a child frame's initial Window is created when script first
    /// reaches it).
    pub(super) fn WithEngines(
        resource_engine: Rc<ResourceFetcher>,
        paint_engine: paint::PaintEngine,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        mut constraints: ConstraintSpace,
        client: Rc<RefCell<dyn PageClient>>,
        scripting: Option<ScriptEnvironment>,
    ) -> Rc<Self> {
        // The main frame's initial empty Document (FrameLoader::Init:
        // about:blank with the initial empty document's security context).
        let document = Rc::new(DocumentEngine::new());
        {
            let mut owner = document.borrow_mut();
            let document = owner.GetDocumentMut();
            document.SetIsInitialEmptyDocument(true);
            document.SetDocumentURL("about:blank".into());
            let origin = document.SecurityContext().Origin().clone();
            document.InitializeSecurityContextForNavigation(origin, false);
        }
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
        // widget_base.cc:264-269). Every frame's Interaction attaches to it
        // at its Document's install (InteractionEngine::Attach).
        let interaction_engine =
            interaction::InteractionEngine::ForWidget(compositor_executor.clone());
        // WindowAgent: the Agent's ScriptController and Window factory.
        let window_agent = scripting.map(|environment| {
            let ScriptEnvironment {
                runtime,
                xhr,
                user_agent,
            } = environment;
            script_runner::window_agent::WindowAgent::new(
                runtime,
                script_runner::local_dom_window::WindowScriptFactory::new(xhr, user_agent),
            )
        });
        let state = Rc::new_cyclic(|page: &Weak<Self>| Self {
            web_view_zoom: Default::default(),
            native_event_handler_host: Default::default(),
            native_file_reader: RefCell::new(None),
            kill_ring: RefCell::new(None),
            context_menu_widget_geometry: Cell::new(None),
            // The Frame tree lives for the Page; navigations replace only a
            // frame's Document.
            local_frames: local_frame::FrameTree::new(page.clone()),
            window_agent,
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
            constraints: constraints.clone(),
            platform_fonts,
            // The host's one object serves as the Page's ChromeClient and,
            // through the main frame's LocalFrameClientImpl, the main frame's
            // WebLocalFrameClient (trait upcasts of the same owner).
            view_client: client.clone(),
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
            scroll_finished_hover_dirty: Cell::new(false),
            dirty: Cell::new(true),
            scroll_only: Cell::new(false),
            paint_resources_dirty: Cell::new(false),
            animation_begin_frame_requested: Cell::new(false),
        });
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
        // The Page's one Interaction output sink: each frame's EventHandler
        // and Editor outputs reach the frame that produced them.
        let output_tree = Rc::downgrade(state.FrameTree());
        state.interaction_engine.SetOutput(Rc::new(
            move |frame: u64, output: interaction::output::InteractionOutput| {
                if let Some(frame) = output_tree.upgrade().and_then(|tree| tree.FrameOrMain(frame)) {
                    frame.DispatchInteractionOutput(output);
                }
            },
        ));
        // The main LocalFrame: FrameLoader::Init with the host binding, then
        // its initial empty Document installed as a child frame's is.
        let main_frame = state.MainFrame().clone();
        let web_client: Rc<RefCell<dyn WebLocalFrameClient>> = client;
        main_frame.InitLoader(resource_engine.clone(), &document, web_client);
        let resources =
            FrameDocument::CreateFetcher(&main_frame, &document, resource_engine, constraints.clone());
        let main = Self::CreateMainFrameDocument(
            document,
            style_engine,
            layout::LayoutEngine::new(&crate::CreateLayoutRegistry()),
            main_frame.View(),
            constraints,
            fonts,
            BTreeSet::new(),
        );
        main_frame.ConnectDocument(&main, resources);
        main_frame.InstallPreparedDocument(main.clone(), true);
        main_frame.DidAttachDocument(&main);
        if state.window_agent.is_some() {
            let window = main_frame
                .InitializeWindow(
                    &main,
                    None,
                    loader::document_loader::StaticDocumentWindowDisposition::NewWindow,
                )
                .unwrap_or_else(|error| panic!("initial main-frame Window: {error}"));
            if let Some(window) = window {
                main.SetWindow(window);
            }
        }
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

    /// DocumentLoader::CommitNavigation's new Document for the main frame
    /// (LocalFrame::PrepareDocument's outermost-frame step), built while the
    /// previous Document is still current: its engines over the Page's
    /// surviving ConstraintSpace and its own FontEngine, whose inputs the
    /// Page publishes when the Document is installed.
    pub(super) fn PrepareMainDocument(
        &self,
        document: Rc<DocumentEngine>,
        view: Rc<local_frame::LocalFrameView>,
    ) -> Rc<FrameDocument> {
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
        let previous = self.MainDocument();
        let mut removals = previous.pending_property_animation_removals.borrow().clone();
        removals.extend(
            previous
                .compositor_driven_animations
                .borrow()
                .values()
                .map(|installed| installed.identity),
        );
        Self::CreateMainFrameDocument(
            document,
            style_engine,
            layout_engine,
            view,
            self.constraints.clone(),
            fonts,
            removals,
        )
    }

    /// The local root's half of a main-frame commit
    /// (LocalFrame::InstallPreparedDocument of the outermost frame): the new
    /// Document's FontCache session and font inputs, a fresh root
    /// PaintController, the widget's input reset for the Document change,
    /// the Page's validation bubble and frame flags, then every frame's
    /// StyleEngine binds the new main Document's CSSFontSelector.
    pub(super) fn DidCommitMainFrameDocument(self: &Rc<Self>) {
        let main = self.MainDocument();
        let session = self
            .system_fonts
            .borrow()
            .ForDocument(main.DocumentFontInputs().engine.clone());
        *self.system_fonts.borrow_mut() = session;
        self.PublishPreparedDocumentInputs();
        self.HideValidationMessage();
        *self.validation_message.borrow_mut() = None;
        *self.validation_message_visibility.borrow_mut() = None;
        // The FocusController is handed over by the new Document's frame
        // Interaction (LocalFrame::DidAttachDocument).
        self.interaction_engine.Focus().SetController(None);
        *self.paint_engine.borrow_mut() = paint::PaintEngine::new();
        self.scroll_finished_hover_dirty.set(false);
        self.dirty.set(true);
        self.scroll_only.set(false);
        self.paint_resources_dirty.set(false);
        self.animation_begin_frame_requested.set(false);
        // Commit owns the document-token transition. Cancel the old detection
        // and ACK/timer state on the same source queue; a provisional request
        // must leave the current document's active gesture intact.
        let generation = self
            .interaction_engine
            .EventHandling()
            .MainThreadEventQueue()
            .ResetGestureDetectionForDocumentCommit();
        // Posted behind every earlier compositor-thread task of the old
        // document; the input router stamps the gestures it forwards with the
        // old generation, which the replacement document discards.
        if self.external_presentation.get() {
            self.PostCompositorTask(CompositorThreadTask::DocumentDetached { generation });
        }
        self.FrameTree().AttachStyleEnvironment();
        self.InstallPopupTaskServices();
    }

    #[cfg(test)]
    pub(super) fn new(constraints: ConstraintSpace, client: Rc<RefCell<dyn PageClient>>) -> Rc<Self> {
        struct NoNetwork;
        impl URLLoader for NoNetwork {
            fn Load(
                &mut self,
                _: &URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Err(io::Error::other("unexpected fixture network request"))
            }
        }
        Self::WithEngines(
            Rc::new(ResourceFetcher::new(
                Rc::new(RefCell::new(NoNetwork)),
                String::new(),
            )),
            paint::PaintEngine::new(),
            (executor::inline(), executor::inline()),
            constraints,
            client,
            None,
        )
    }
}
