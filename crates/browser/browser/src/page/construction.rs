//! Page and PageState construction and the local root's resets at a
//! main-frame commit. The main frame installs its Documents through the
//! LocalFrame path every frame takes (local_frame.rs).
use super::*;

/// The only Interaction output binding installed by the Page. A receiver
/// can wrap this one object to inspect all mutations, including reentrant ones.
struct PageInteractionOutput(super::frame_api::WeakPage);

impl interaction::output::IInteractionOutput for PageInteractionOutput {
    fn Apply(&self, mutation: interaction::output::OutputMutation<'_>) {
        use interaction::output::OutputMutation as M;
        let Some(page) = self.0.upgrade() else { return };
        match mutation {
            M::Frame { frame, mutation } => page.ApplyInteractionOutput(frame, mutation),
            M::Host(output) => {
                if let Some(doc) = page.FindFrame(output.frame).and_then(|f| f.CurrentDocument()) {
                    output.Apply(doc.document.Cell());
                }
            }
            M::Editing { frame, output } => {
                if let Some(doc) = page.FindFrame(frame).and_then(|f| f.CurrentDocument()) {
                    output.Apply(&doc.editing);
                }
            }
            M::Chrome(effect) => page.ApplyChromeOutput(effect),
            M::Cursor(cursor) => page.view_client.borrow_mut().DidChangeCursor(cursor),
            M::Validation(output) => page.ApplyValidationMessage(output),
        }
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
        let rendering = PageRendering::default_in(
            &host.memory_allocator,
            host.font_services.render,
            Some(InteractionModule::default()),
        );
        Self::Assemble(loader, images, document_images, host, scripting, client, threads, rendering)
            .expect("initialize the default Page")
    }

    pub(crate) fn Assemble(
        loader: Rc<RefCell<dyn URLLoader>>,
        images: Option<Rc<RefCell<dyn ImageDecoder>>>,
        document_images: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
        host: crate::PageHostEnvironment,
        mut scripting: Option<Scripted<ScriptEnvironment>>,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        threads: PageThreads,
        rendering: PageRendering,
    ) -> io::Result<Self> {
        // Keep the complete Page dependency graph visible in this one
        // composition root. The individual services remain independent and
        // communicate through their existing typed inputs; Page only owns
        // their lifetime and routing.
        let client = client.unwrap_or_else(|| Rc::new(RefCell::new(NullPageClient::default())));
        // Preserve the selected raster across commits. A Page without layers
        // needs no command buffer until it actually requests pixels.
        let raster = rendering
            .compositor
            .as_ref()
            .and_then(|compositor| compositor.Layers())
            .map(|tree| tree.RasterEngine());
        let image_bitmaps = Rc::new(crate::image_bitmap_service::RasterImageBitmapService::new(
            raster,
            host.font_services.render,
            &host.memory_allocator,
        ));
        let decode = loader::fetch::decode::DecodeServices {
            bitmap_decoder: images,
            document_image_decoder: document_images,
            web_fonts: host.font_services.web_fonts.clone(),
            video_frame_decoder: if host.web_api.media.has_video() {
                host.media.first_frame.clone()
            } else {
                None
            },
            bitmap_rasterizer: rendering.paint.as_ref().map(|_| {
                image_bitmaps.clone() as Rc<dyn image_resource::ImageBitmapRasterizer>
            }),
            executor: threads.decode.then(|| threads.executor.clone()),
        };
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
            loader,
            decode,
            compositor_executors,
            host,
            client,
            scripting,
            threads.workers.clone(),
            rendering,
        )?;
        Ok(Self {
            image_bitmaps,
            begin_frame: widget::PageBeginFrame::default(),
            state,
            presentation: Default::default(),
        })
    }
}

/// PageState construction and the local root's resets at a main-frame
/// commit.
impl PageState {
    /// Page::Page: the Page's owners and its main LocalFrame, initialized as
    /// LocalFrame::CreateChild initializes a child (LocalFrame::InitMainFrame:
    /// FrameLoader::Init on the frame's initial empty Document, the
    /// Document's install and the frame's Interaction attach), plus the host
    /// binding: the main frame's LocalFrameClientImpl wraps the host's
    /// WebLocalFrameClient. The initial empty Document's Window, the main
    /// frame's as a child frame's, is created when script first reaches it
    /// (LocalFrame::EnsureDomWindow) or by the first commit.
    pub(super) fn WithEngines(
        transport: Rc<RefCell<dyn URLLoader>>,
        decode: loader::fetch::decode::DecodeServices,
        compositor_executors: (Arc<dyn executor::Executor>, Arc<dyn executor::Executor>),
        host: crate::PageHostEnvironment,
        client: Rc<RefCell<dyn PageClient>>,
        scripting: Option<Scripted<ScriptEnvironment>>,
        workers: Option<Arc<dyn WorkerThreadHost>>,
        mut rendering: PageRendering,
    ) -> io::Result<Rc<Self, crate::MemoryAllocator>> {
        // Bind host services once. Each later document derives a fresh
        // request context retaining this decoder and transport.
        rendering.decoder.BindServices(decode);
        let context = loader::fetch::ResourceFetchContext::new(
            transport,
            Rc::from(rendering.decoder),
            String::new(),
            host.memory_allocator.child("Resources"),
        ).WithFontAllocator(host.font_services.decoded_allocator.clone());
        rendering.fetcher.BindContext(context)?;
        let resource_engine: Rc<dyn IResourceFetchEngine> = Rc::from(rendering.fetcher);
        let crate::PageHostEnvironment {
            memory_allocator,
            discardable_memory,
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
        let interaction = rendering.interaction.map(|module| {
            let display = frame_environment.screen_info.map(|s| (s.rect.width, s.rect.height));
            module.BindWidget(compositor_executor.clone(), input, display);
            Box::new(module)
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
        let engines = rendering.initial;
        let timing_allocator = memory_allocator.child("EventTiming");
        // LocalFrame::LocalFrame creates one EventHandlerRegistry per
        // local root with listeners. All child frames consult that root.
        let registry = (interaction.is_some() || window_agent.is_some()).then(|| Rc::new(
            interaction::events::EventHandlerRegistryTargets::default(),
        ));
        let state = Rc::new_cyclic_in(|page: &frame_api::WeakPage| Self {
            plugins: Default::default(),
            system_cursor_size_dip: Cell::new(None),
            // The Frame tree lives for the Page; navigations replace only a
            // frame's Document.
            main_frame: local_frame::LocalFrame::new_main(page.clone(), registry),
            subframes_by_id: Default::default(),
            session_entry_id: Cell::new(None),
            session_history_state: Default::default(),
            frames_dirty: Cell::new(false),
            intersection_tasks: Default::default(),
            intersection_error: Default::default(),
            intersection_deadline: Cell::new(None),
            effective_connection_type: Cell::new(
                weborigin::network_connection_type::WebEffectiveConnectionType::Unknown,
            ),
            loading_wake: Default::default(),
            session_storage: RefCell::new(webapi::dom_storage::SessionStorageNamespace::new()),
            window_agent,
            document_events: rendering.document_events.map(Into::into).unwrap_or_default(),
            code_cache_host,
            widget: widget::WebFrameWidget::new(
                compositor_executor.clone(),
                compositor_raster_executor.clone(),
                font_services.settings.LcdTextEnabled(),
                rendering.compositor,
                rendering.synchronous,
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
            parser: rendering.parser,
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
            discardable_memory,
            media,
            paint_resources_dirty: Cell::new(false),
            animation_begin_frame_requested: Cell::new(false),
            // Page::GetChromeClient: the Page's one ChromeClientImpl.
            chrome_client: chrome_client::ChromeClientImpl::new(page.clone()),
        }, memory_allocator);
        // The local root's WebFrameWidget (WebFrameWidgetImpl::BindLocalRoot).
        state.widget.BindLocalRoot(state.MainFrame());
        if let Some(engine) = state.InteractionEngine() {
            Self::BindInteraction(&state, engine);
        }
        // The main LocalFrame: FrameLoader::Init with the host binding, then
        // its initial empty Document installed as a child frame's is.
        let main_frame = state.MainFrame().clone();
        // WebFrameWidgetImpl::Resize: the widget sizes the local root's
        // LocalFrameView before its first Document lays out.
        main_frame.SetLayoutSize(main_layout_size, main_layout_viewport);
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
            .map_err(|error| io::Error::other(format!("main LocalFrame initialization: {error:?}")))?;
        Ok(state)
    }

    fn BindInteraction(
        state: &Rc<Self, crate::MemoryAllocator>,
        engine: &dyn interaction::embedder::IInteractionEngine,
    ) {
        engine.SetOutput(Rc::new(PageInteractionOutput(Rc::downgrade(state))));
        frame_selection_host::InstallMarkupHost(
            engine,
            state.MainFrame(),
            state.FrameEnvironment().font_components.clone(),
        );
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
        // Commit the main Document's font binding. Child Documents keep
        // their own selectors when the Page's environment changes.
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
        self.MainFrame().AttachStyleEnvironment();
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
        let rendering = PageRendering::default_in(
            &host.memory_allocator,
            host.font_services.render,
            Some(InteractionModule::default()),
        );
        Self::WithEngines(
            Rc::new(RefCell::new(NoNetwork)),
            Default::default(),
            (executor::inline(), executor::inline()),
            host,
            client,
            None,
            None,
            rendering,
        ).unwrap()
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
