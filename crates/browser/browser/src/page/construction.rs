//! Page and PageState construction and the local root's resets at a
//! main-frame commit. The main frame installs its Documents through the
//! LocalFrame path every frame takes (local_frame.rs).
use super::*;

type AttachInteraction = fn(
    &Rc<local_frame::LocalFrame>,
    &Rc<FrameDocument>,
    &dyn interaction::embedder::IInteractionEngine,
);

/// Register the Page controllers and the per-Document interaction services
/// together. A preview retains neither constructor. The input, focus and
/// editing implementations stay in their respective interaction packages.
pub struct InteractionModule {
    source: InteractionSource,
    entries: &'static InteractionEntries,
}

type CreateInteraction = fn(
    Arc<PageCompositorExecutor>,
    platform::InputPreferences,
) -> Box<dyn interaction::embedder::IInteractionEngine>;

enum InteractionSource {
    Widget(CreateInteraction),
    Components(Box<dyn FnOnce(Arc<PageCompositorExecutor>, platform::InputPreferences)
        -> Box<dyn interaction::embedder::IInteractionEngine>>),
    Instance(Box<dyn interaction::embedder::IInteractionEngine>),
}

struct InteractionEntries {
    bind: fn(&Rc<PageState, crate::MemoryAllocator>, &dyn interaction::embedder::IInteractionEngine),
    attach: AttachInteraction,
    service: input::ServiceInput,
    sample_top_edge: fn(&Page, &dyn interaction::embedder::IInteractionEngine) -> io::Result<()>,
}

// The host supplies the actual component instances. Only the widget clock
// and platform preferences become available later, during Page construction.
impl From<interaction::embedder::components::InteractionComponents> for InteractionModule {
    fn from(components: interaction::embedder::components::InteractionComponents) -> Self {
        Self {
            source: InteractionSource::Components(Box::new(move |clock, preferences| {
                Box::new(interaction::InteractionEngine::new_for_widget(components, clock, preferences))
            })),
            entries: &Self::ENTRIES,
        }
    }
}

impl InteractionModule {
    pub fn new(engine: Box<dyn interaction::embedder::IInteractionEngine>) -> Self {
        Self {
            source: InteractionSource::Instance(engine),
            entries: &Self::ENTRIES,
        }
    }

    pub const FULL: Self = Self {
        source: InteractionSource::Widget(|clock, preferences| {
            Box::new(interaction::InteractionEngine::ForWidget(clock, preferences))
        }),
        entries: &Self::ENTRIES,
    };

    const ENTRIES: InteractionEntries = InteractionEntries {
        bind: PageState::BindInteraction,
        attach: local_frame::LocalFrame::AttachInteraction,
        service: |handler, input| handler.DispatchScheduledInput(input),
        sample_top_edge: Page::UpdateTopFixedColor,
    };
}

/// Child frames and later navigations share the Page engine and its entries.
pub(super) struct InstalledInteraction {
    engine: Box<dyn interaction::embedder::IInteractionEngine>,
    entries: &'static InteractionEntries,
}

impl InstalledInteraction {
    pub(super) fn Input<'turn, 'page>(
        &'page self,
        lifecycle: &'turn mut lifecycle::PageLifecycle<'page>,
    ) -> input::WidgetInputHandler<'turn, 'page> {
        input::WidgetInputHandler {
            lifecycle,
            engine: self.engine.as_ref(),
            queue: self.engine.WidgetInput(),
            service: self.entries.service,
        }
    }

    pub(super) fn Attach(&self, frame: &Rc<local_frame::LocalFrame>, doc: &Rc<FrameDocument>) {
        (self.entries.attach)(frame, doc, self.engine.as_ref());
    }

    pub(super) fn SampleTopEdge(&self, page: &Page) -> io::Result<()> {
        (self.entries.sample_top_edge)(page, self.engine.as_ref())
    }
}

/// Page construction.
impl Page {
    // cpp: browser/browser.cc:610-737,1834-1856
    pub fn Create(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Rc<RefCell<dyn ImageDecoder>>,
        document_images: Rc<RefCell<dyn DocumentImageDecoder>>,
        host: crate::PageHostEnvironment,
        scripting: Option<ScriptEnvironment>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
    ) -> Self {
        Self::CreateWithThreads(
            loader,
            Some(images),
            Some(document_images),
            host,
            scripting,
            client,
            PageThreads::default(),
        )
    }

    #[inline]
    pub fn CreateWithThreads(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Option<Rc<RefCell<dyn ImageDecoder>>>,
        document_images: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
        host: crate::PageHostEnvironment,
        scripting: Option<ScriptEnvironment>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        threads: PageThreads,
    ) -> Self {
        let scripting = scripting.map(|environment| (environment, &WindowBindings::SCRIPTED));
        let rendering = PageRendering::new(&host.memory_allocator);
        Self::Assemble(loader, images, document_images, host, scripting, client, threads,
            Some(InteractionModule::FULL), rendering)
    }

    pub(crate) fn Assemble(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Option<Rc<RefCell<dyn ImageDecoder>>>,
        document_images: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
        host: crate::PageHostEnvironment,
        mut scripting: Option<Scripted<ScriptEnvironment>>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        threads: PageThreads,
        interaction: Option<InteractionModule>,
        rendering: PageRendering,
    ) -> Self {
        // Keep the complete Page dependency graph visible in this one
        // composition root. The individual services remain independent and
        // communicate through their existing typed inputs; Page only owns
        // their lifetime and routing.
        let client = client.unwrap_or_else(|| Rc::new(RefCell::new(NullPageClient::default())));
        let decode_engine = rendering.loader.decoder(loader::fetch::decode::DecodeServices {
            bitmap_decoder: images,
            document_image_decoder: document_images,
            web_fonts: host.font_services.web_fonts.clone(),
            video_frame_decoder: if host.web_api.media.has_video() {
                host.media.first_frame.clone()
            } else {
                None
            },
            bitmap_rasterizer: rendering.paint.as_ref().map(|paint| paint.image_bitmap_rasterizer()),
            executor: threads.decode.then(|| threads.executor.clone()),
        });
        if let Some((scripting, _)) = &mut scripting {
            if let Some(signal) = client.borrow().ScriptTerminationSignal() {
                scripting.runtime.SetTerminationSignal(signal);
            }
            // Source: third_party/blink/renderer/bindings/core/v8/
            // script_streamer.cc:1104-1109. Streaming compilation is posted
            // to Chromium's worker pool independently of resource decoding.
            scripting.runtime.SetCompilationExecutor(
                threads
                    .scriptCompile
                    .then(|| threads.script_compile_executor.clone()),
            );
        }
        let resource_engine = rendering.loader.fetcher(
            ResourceFetchContext::new(
                loader.clone(),
                decode_engine,
                String::new(),
                host.memory_allocator.child("Resources"),
            )
            .WithFontAllocator(host.font_services.decoded_allocator.clone()),
        );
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
            compositor_executors,
            host,
            client,
            scripting,
            threads.workers.clone(),
            interaction,
            rendering,
        );
        let begin_frame = widget::PageBeginFrame::default();
        Self {
            begin_frame,
            state,
            presentation: Default::default(),
        }
    }
}

/// PageState construction and the local root's resets at a main-frame
/// commit.
impl PageState {
    pub(super) fn InteractionEngine(&self) -> Option<&dyn interaction::embedder::IInteractionEngine> {
        self.interaction.as_ref().map(|registered| registered.engine.as_ref())
    }

    pub(super) fn ApplyPageInteraction(&self, mutation: interaction::mutation::PageInteractionMutation<'_>) {
        if let Some(engine) = self.InteractionEngine() {
            engine.ApplyPage(mutation);
        }
    }

    pub(super) fn BindInteraction(
        state: &Rc<Self, crate::MemoryAllocator>,
        engine: &dyn interaction::embedder::IInteractionEngine,
    ) {
        // WebFrameWidgetImpl::SetCursor: cursor changes reach the embedder.
        let cursor_state = Rc::downgrade(state);
        engine
            .Bind(interaction::mutation::PageBinding::Cursor(Rc::new(move |cursor| {
                if let Some(state) = cursor_state.upgrade() {
                    state.view_client.borrow_mut().DidChangeCursor(cursor);
                }
            })));
        // ChromeClientImpl: the engine's ChromeClient effects reach the
        // embedder's ChromeClient as they are emitted.
        let chrome_state = Rc::downgrade(state);
        engine
            .Bind(interaction::mutation::PageBinding::Chrome(Rc::new(move |effect| {
                if let Some(state) = chrome_state.upgrade() {
                    state.ApplyChromeOutput(effect);
                }
            })));
        // The Page's one Interaction output sink: each frame's EventHandler
        // and Editor outputs reach the frame that produced them.
        let output_state = Rc::downgrade(state);
        engine.SetOutput(Rc::new(
            move |frame: u64, output: interaction::output::InteractionOutput| {
                if let Some(state) = output_state.upgrade() {
                    state.ApplyInteractionOutput(frame, output);
                }
            },
        ));
        // The Page's ValidationMessageClient host and markup host,
        // before the first frame attaches.
        Self::InstallValidationMessageSink(state, engine);
        frame_selection_host::InstallMarkupHost(
            engine, state.FrameTree(), state.FrameEnvironment().font_components.clone(),
        );
    }

    /// Page::Page: the Page's owners and its main LocalFrame, initialized as
    /// FrameTree::Create initializes a child (LocalFrame::InitMainFrame:
    /// FrameLoader::Init on the frame's initial empty Document, the
    /// Document's install and the frame's Interaction attach), plus the host
    /// binding: the main frame's LocalFrameClientImpl wraps the host's
    /// WebLocalFrameClient. The initial empty Document's Window, the main
    /// frame's as a child frame's, is created when script first reaches it
    /// (LocalFrame::EnsureDomWindow) or by the first commit.
    pub(super) fn WithEngines(
        resource_engine: Rc<dyn IResourceFetchEngine>,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        host: crate::PageHostEnvironment,
        client: Rc<RefCell<dyn PageClient>>,
        scripting: Option<Scripted<ScriptEnvironment>>,
        workers: Option<Arc<dyn WorkerThreadHost>>,
        module: Option<InteractionModule>,
        rendering: PageRendering,
    ) -> Rc<Self, crate::MemoryAllocator> {
        let crate::PageHostEnvironment {
            memory_allocator,
            code_cache,
            web_api,
            environment,
            layout_size: main_layout_size,
            viewport: main_layout_viewport,
            fonts: platform_fonts,
            font_services,
            word_break,
            collation,
            input,
            compositor,
            navigator_platform,
            execution_context,
            media,
            pointer_device,
        } = host;
        let preferred_color_scheme = if environment.preferred_color_scheme == 1 {
            PreferredColorScheme::kDark
        } else {
            PreferredColorScheme::kLight
        };
        let compositor_executor = Arc::new(PageCompositorExecutor::new(
            compositor_executors.0.clone(),
        ));
        let compositor_raster_executor = Arc::new(PageCompositorExecutor::new(
            compositor_executors.1.clone(),
        ));
        let raster_allocator = memory_allocator.child("Raster");
        // The host's initial values: the Page's environment (one Arc every
        // frame's Layout holds) and the main LocalFrameView's widget size.
        let frame_environment = Arc::new(layout::values::FrameEnvironment {
            page_overlap_limit: input.scroll.page_overlap_limit,
            raster_inducing_scroll: compositor.raster_inducing_scroll,
            ..environment
        });
        // The Page's one InteractionEngine, created with the Page as Blink's
        // Page-level controllers are (Page::Page: FocusController,
        // DragController, AutoscrollController; ChromeClient). Its
        // EventHandlingUnit constructs the widget's MainThreadEventQueue over
        // the embedding's input clock (WidgetBase::InitializeCompositing,
        // widget_base.cc:264-269). Every frame's Interaction attaches to it
        // at its Document's install (InteractionEngine::Attach).
        let interaction = module.map(|module| {
            let engine = match module.source {
                InteractionSource::Widget(create) => create(compositor_executor.clone(), input),
                InteractionSource::Components(create) => create(compositor_executor.clone(), input),
                InteractionSource::Instance(engine) => engine,
            };
            if let Some(screen) = frame_environment.screen_info {
                engine.WidgetInput().SetGestureDisplaySize(screen.rect.width, screen.rect.height);
            }
            Box::new(InstalledInteraction { engine, entries: module.entries })
        });
        // The Page's CodeCacheHost (CodeCacheHostImpl, bound for the
        // Page's frames): its scripts consume and produce through it.
        let code_cache_host = scripting
            .as_ref()
            .map(|_| Arc::new(code_cache_host::PageCodeCacheHost::new(code_cache)));
        // WindowAgent: the Agent's ScriptController and Window factory.
        let window_agent = scripting.map(|(environment, bindings)| {
            let ScriptEnvironment {
                mut runtime,
                xhr,
                user_agent,
                user_agent_metadata,
            } = environment;
            runtime.SetCodeCacheHost(code_cache_host.clone().map(
                |host| -> Arc<dyn javascript::code_cache::CodeCacheHost> { host },
            ));
            let agent = script_runner::window_agent::WindowAgent::new(
                runtime,
                script_runner::local_dom_window::WindowScriptFactory::new(
                    xhr,
                    user_agent,
                    user_agent_metadata,
                    navigator_platform,
                    execution_context,
                )
                .WithWebApi(web_api)
                // Dedicated workers' threads (PageThreads::workers).
                .WithWorkerThreadHost(workers),
            );
            (agent, bindings)
        });
        let dom_allocator = memory_allocator.child("DOM");
        let layout_allocator = memory_allocator.child("Layout");
        let engines = DocumentEngines {
            document: rendering.document,
            style: rendering.style,
            layout: rendering.layout,
        };
        let has_style = engines.style.is_some();
        let timing_allocator = memory_allocator.child("EventTiming");
        // LocalFrame::LocalFrame creates one EventHandlerRegistry per
        // interactive local root. All child frames consult that root.
        let registry = interaction.as_ref().map(|_| Rc::new(
            interaction::events::EventHandlerRegistryTargets::default(),
        ));
        let state = Rc::new_cyclic_in(|page: &frame_api::WeakPage| Self {
            plugins: Default::default(),
            system_cursor_size_dip: Cell::new(None),
            // The Frame tree lives for the Page; navigations replace only a
            // frame's Document.
            local_frames: local_frame::FrameTree::new(page.clone(), registry),
            window_agent,
            code_cache_host,
            widget: widget::WebFrameWidget::new(
                compositor_executor.clone(),
                compositor_raster_executor.clone(),
                font_services.settings.LcdTextEnabled(),
                font_services.render,
                raster_allocator,
                rendering.compositor,
            ),
            compositor_executor,
            compositor_raster_executor,
            visual_viewport: visual_viewport::VisualViewport::new(),
            frame_environment: RefCell::new(frame_environment),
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
            dom_allocator,
            has_style,
            loader: rendering.loader,
            layout_allocator,
            paint: rendering.paint,
            event_timing_widget: Rc::new_in(Default::default(), timing_allocator),
            page_visible: Cell::new(true),
            performance_visibility_changed_at: Cell::new(None),
            has_begin_frame_source: Rc::new(Cell::new(false)),
            begin_frame_source: RefCell::new(None),
            settings: PageSettings {
                input,
                compositor,
                preferred_color_scheme: Cell::new(preferred_color_scheme),
                forced_colors: Cell::new(ForcedColors::kNone),
                // Editing behavior and the UI locale are Page/embedder
                // settings, not Document state; navigation keeps the live
                // values.
                word_break,
                collation,
                interaction_text_settings: RefCell::new(None),
                temporal_input_locale: RefCell::new(None),
                scroll_animator_enabled: Cell::new(true),
                main_frame_clips_content: Cell::new(true),
                // WebViewImpl::ApplyWebPreferences: the host's pointer and
                // hover types and touch points.
                pointer_device: Cell::new(pointer_device),
            },
            interaction,
            link_highlight: Default::default(),
            system_fonts: RefCell::new((font_services.create_provider)()),
            font_data_factory: font_services.create_from_data,
            font_settings: font_services.settings,
            font_render: font_services.render,
            media,
            paint_resources_dirty: Cell::new(false),
            animation_begin_frame_requested: Cell::new(false),
            // Page::GetChromeClient: the Page's one ChromeClientImpl.
            chrome_client: chrome_client::ChromeClientImpl::new(page.clone()),
        }, memory_allocator);
        // The local root's WebFrameWidget (WebFrameWidgetImpl::BindLocalRoot).
        state.widget.BindLocalRoot(state.MainFrame());
        if let Some(installed) = &state.interaction {
            (installed.entries.bind)(&state, installed.engine.as_ref());
        }
        // The main LocalFrame: FrameLoader::Init with the host binding, then
        // its initial empty Document installed as a child frame's is.
        let main_frame = state.MainFrame().clone();
        // WebFrameWidgetImpl::Resize: the widget sizes the local root's
        // LocalFrameView before its first Document lays out.
        main_frame.View().layout_size.set(main_layout_size);
        main_frame.View().layout_viewport.set(main_layout_viewport);
        let web_client: Rc<RefCell<dyn WebLocalFrameClient>> = client;
        // The initial empty Document's Window is not created here: Blink
        // initializes a Window's script context only when script first
        // needs it (WindowProxy::InitializeIfNeeded, window_proxy.cc:151-156;
        // LocalWindowProxy::UpdateDocument skips an uninitialized context,
        // local_window_proxy.cc:537-541). A navigation's commit then creates
        // the committed Document's Window (DocumentLoader::InitializeWindow),
        // so a new Page bootstraps the WebIDL realm once, not once for
        // about:blank and again for the committed Document. Script that
        // reaches the initial empty Document first (an embedder evaluation,
        // a javascript: URL) creates its Window through
        // LocalFrame::EnsureDomWindow.
        main_frame
            .InitMainFrame(engines, resource_engine, web_client)
            .unwrap_or_else(|error| panic!("main LocalFrame initialization: {error:?}"));
        state
    }

    /// The local root's half of a main-frame commit
    /// (LocalFrame::InstallPreparedDocument of the outermost frame): the new
    /// Document's FontCache session and font inputs, a fresh root
    /// PaintController, the widget's input reset for the Document change,
    /// the Page's validation bubble and frame flags, then every frame's
    /// StyleEngine binds the new main Document's CSSFontSelector.
    pub(super) fn DidCommitMainFrameDocument(&self) {
        self.SetTapHighlight(None);
        self.visual_viewport.Reset();
        self.widget.UpdatePageScale(&self.visual_viewport.zoom.borrow());
        // The new outermost Document's FontCache becomes the Page
        // environment's, which every frame's Layout reads.
        let main = self
            .MainFrame()
            .CurrentDocument()
            .expect("a committed main frame has its Document");
        self.SetFrameEnvironment(self.EnvironmentForDocument(&main));
        // The code cache partition follows the new top-level site.
        if let Some(code_cache_host) = &self.code_cache_host {
            code_cache_host
                .DidCommitMainFrameDocument(main.document.borrow().GetDocument().DocumentURL());
        }
        self.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::HideValidationMessageImmediately);
        if let Some(paint) = &self.paint { paint.ResetForDocument(); }
        self.ScheduleFrame();
        self.paint_resources_dirty.set(false);
        self.animation_begin_frame_requested.set(false);
        // Commit owns the document-token transition. Cancel the old detection
        // and ACK/timer state on the same source queue; a provisional request
        // must leave the current document's active gesture intact.
        let generation = self.InteractionEngine().map(|engine| {
            engine.WidgetInput().ResetGestureDetectionForDocumentCommit()
        });
        // Posted behind every earlier compositor-thread task of the old
        // document; the input router stamps the gestures it forwards with the
        // old generation, which the replacement document discards.
        if let Some(generation) = generation.filter(|_| self.widget.IsExternal()) {
            self.widget.PostCompositorTask(CompositorThreadTask::DocumentDetached { generation });
        }
        self.FrameTree().AttachStyleEnvironment();
        // The previous main Document's posted tasks run nothing; the new
        // Document's popup task runner was installed when it attached
        // (InteractionEngine::Attach).
        let Some(main) = self.MainFrame().CurrentDocument() else {
            return;
        };
        let document = main.document.borrow().GetDocument().RootHandle();
        self.chrome_client.popup_tasks.RetainDocument(document);
    }

    #[cfg(test)]
    pub(super) fn new(host: crate::PageHostEnvironment, client: Rc<RefCell<dyn PageClient>>) -> Rc<Self, crate::MemoryAllocator> {
        struct NoNetwork;
        impl URLLoader for NoNetwork {
            fn Load(
                &mut self,
                _: &URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                Err(io::Error::other("unexpected fixture network request"))
            }
        }
        let rendering = PageRendering::new(&host.memory_allocator);
        Self::WithEngines(
            loader::fetch::resource_fetch_engine_with_transport(
                Rc::new(RefCell::new(NoNetwork)),
                String::new(),
            ),
            (executor::inline(), executor::inline()),
            host,
            client,
            None,
            None,
            Some(InteractionModule::FULL),
            rendering,
        )
    }
}

/// A fixture loader: unit tests make no network request.
#[cfg(test)]
struct NoNetwork;
#[cfg(test)]
impl URLLoader for NoNetwork {
    fn Load(
        &mut self,
        _: &URLRequest,
    ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
        Err(io::Error::other("unexpected fixture network request"))
    }
}

#[cfg(test)]
impl Page {
    /// A scriptless Page over `host` with no network and the null
    /// host client (unit fixtures of the Page's owners).
    pub(super) fn ForTesting(host: crate::PageHostEnvironment) -> Self {
        let registry = crate::CreateLayoutRegistry();
        Self::Create(
            Rc::new(RefCell::new(NoNetwork)),
            Rc::new(RefCell::new(image_decoders::skia_image_decoder::SkiaImageDecoder)),
            Rc::new(RefCell::new(crate::CreateSVGImageDecoderWithEnvironment(&registry, &host))),
            host,
            None,
            None,
        )
    }
}
