//! Page and PageState construction and the local root's resets at a
//! main-frame commit. The main frame installs its Documents through the
//! LocalFrame path every frame takes (local_frame.rs).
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
        let begin_frame = widget::PageBeginFrame::default();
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
            active: true,
            active_state_published: false,
            editing_paint_dirty: false,
            document_image_environment_dirty: false,
        }
    }
}

/// PageState construction and the local root's resets at a main-frame
/// commit.
impl PageState {
    /// Page::Page: the Page's owners and its main LocalFrame, initialized as
    /// FrameTree::Create initializes a child (LocalFrame::InitMainFrame:
    /// FrameLoader::Init on the frame's initial empty Document, the
    /// Document's install and the frame's Interaction attach), plus the host
    /// binding: the main frame's LocalFrameClientImpl wraps the host's
    /// WebLocalFrameClient. A scripting Page's WindowAgent then creates the
    /// main frame's initial Window (FrameLoader::Init's InitializeWindow for
    /// the initial empty Document; a child frame's initial Window is created
    /// when script first reaches it).
    pub(super) fn WithEngines(
        resource_engine: Rc<ResourceFetcher>,
        paint_engine: paint::PaintEngine,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        constraints: ConstraintSpace,
        client: Rc<RefCell<dyn PageClient>>,
        scripting: Option<ScriptEnvironment>,
    ) -> Rc<Self> {
        let platform_fonts = constraints.fonts.clone();
        let preferred_color_scheme = if constraints.preferred_color_scheme == 1 {
            PreferredColorScheme::kDark
        } else {
            PreferredColorScheme::kLight
        };
        // FontCache's platform session; the main frame's first Document binds
        // its own CSSFontSelector engine at its install
        // (DidCommitMainFrameDocument).
        let system_fonts = crate::page::lifecycle::font_step::SystemFontSession::with_engine(
            font_engine::FontEngineHandle::new(font_engine::FontEngine::new(
                font_engine::mutation::FontContextVersion::default(),
                constraints.font_backend_factory.clone(),
            )),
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
            plugins: Default::default(),
            system_cursor_size_dip: Cell::new(None),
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
            popup_tasks: Default::default(),
            interaction_engine,
            paint_engine: RefCell::new(paint_engine),
            system_fonts: RefCell::new(system_fonts),
            // Editing behavior and the UI locale are Page/embedder settings,
            // not Document state; navigation keeps the live values.
            interaction_text_settings: RefCell::new(None),
            dirty: Cell::new(true),
            scroll_only: Cell::new(false),
            paint_resources_dirty: Cell::new(false),
            animation_begin_frame_requested: Cell::new(false),
            chrome_client: Default::default(),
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
        let output_state = Rc::downgrade(&state);
        state.interaction_engine.SetOutput(Rc::new(
            move |frame: u64, output: interaction::output::InteractionOutput| {
                if let Some(state) = output_state.upgrade() {
                    state.ApplyInteractionOutput(frame, output);
                }
            },
        ));
        // The Page's ValidationMessageClient host and StyledMarkupSerializer,
        // before the first frame attaches.
        state.InstallValidationMessageSink();
        frame_selection_host::InstallMarkupSerializer(&state.interaction_engine, state.FrameTree());
        // The main LocalFrame: FrameLoader::Init with the host binding, then
        // its initial empty Document installed as a child frame's is.
        let main_frame = state.MainFrame().clone();
        let web_client: Rc<RefCell<dyn WebLocalFrameClient>> = client;
        let main = main_frame
            .InitMainFrame(resource_engine, constraints, web_client)
            .unwrap_or_else(|error| panic!("main LocalFrame initialization: {error:?}"));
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
        self.interaction_engine
            .Focus()
            .ValidationMessageClient()
            .HideValidationMessageImmediately();
        *self.paint_engine.borrow_mut() = paint::PaintEngine::new();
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
        // The previous main Document's posted tasks run nothing; the new
        // Document's popup task runner was installed when it attached
        // (InteractionEngine::Attach).
        let document = self.MainDocument().document.borrow().GetDocument().RootHandle();
        self.popup_tasks.RetainDocument(document);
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
