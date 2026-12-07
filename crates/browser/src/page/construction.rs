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
            Rc::new(RefCell::new(ScriptClient(client, Rc::downgrade(&state))));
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
            .Apply(loader::LoaderMutation::BindDocument(state.main.document.Handle()))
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

/// PageState construction.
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
            Some(compositor_executors),
            constraints,
            client,
            None,
            Rc::new(webapi::realm_global::WindowPerformanceTiming::new()),
        )
    }

    pub(super) fn ForNewDocument(
        previous: &Rc<Self>,
        document: Rc<DocumentEngine>,
        timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) -> Rc<Self> {
        let mut constraints = previous.constraints.borrow().clone();
        constraints.fonts = previous.platform_fonts.clone();
        constraints.font_queries = Some(font_engine::system::FontQueryCollector::default());
        Self::WithDocumentEngines(
            document,
            layout::LayoutEngine::new(&crate::CreateLayoutRegistry()),
            paint::PaintEngine::new(),
            None,
            constraints,
            previous.client.clone(),
            Some(previous),
            timing,
        )
    }

    pub(super) fn WithDocumentEngines(
        document: Rc<DocumentEngine>,
        layout_engine: layout::LayoutEngine,
        paint_engine: paint::PaintEngine,
        compositor_executors: Option<(Arc<dyn executor::Executor>, Arc<dyn executor::Executor>)>,
        mut constraints: ConstraintSpace,
        client: Rc<RefCell<dyn PageClient>>,
        previous: Option<&Rc<Self>>,
        window_performance_timing: Rc<webapi::realm_global::WindowPerformanceTiming>,
    ) -> Rc<Self> {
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
        let platform_fonts = constraints.fonts.clone();
        let mut font_engine = font_engine::FontEngine::new(
            previous.map_or_else(font_engine::mutation::FontContextVersion::default, |previous| {
                previous.system_fonts.borrow().ContextVersion()
            }),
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
            &constraints,
        ));
        let connected_resources = document_resources::ConnectedResourceDiscovery::new(document.Handle());
        let preferred_color_scheme = if constraints.preferred_color_scheme == 1 {
            PreferredColorScheme::kDark
        } else {
            PreferredColorScheme::kLight
        };
        let document_font_inputs = PageDocumentFontInputs::Initial(&constraints);
        let replacing = previous.is_some();
        document_font_inputs.pending.set(replacing);
        // A navigation replaces the document-owned AnimationEngine while the
        // Page-domain compositor intentionally survives. Carry the old
        // KeyframeModel identities into the replacement document's first
        // transaction so animations cannot keep ticking against retired
        // property-tree element ids.
        let mut pending_property_animation_removals = previous
            .map(|previous| {
                previous
                    .pending_property_animation_removals
                    .borrow()
                    .clone()
            })
            .unwrap_or_default();
        if let Some(previous) = previous {
            pending_property_animation_removals.extend(
                previous
                    .compositor_driven_animations
                    .borrow()
                    .values()
                    .map(|installed| installed.identity),
            );
        }
        let system_fonts = previous.map_or_else(
            || {
                crate::page::lifecycle::font_step::SystemFontSession::with_engine(
                    font_engine.clone(),
                    Box::new(platform::system_font_provider::BrowserSystemFontProvider::default()),
                )
            },
            |previous| {
                previous
                    .system_fonts
                    .borrow()
                    .ForDocument(font_engine.clone())
            },
        );
        let domain = previous
            .map(|previous| previous.domain.clone())
            .unwrap_or_else(|| {
                Rc::new(PageDomainServices {
                    web_view_zoom: Default::default(),
                    native_event_handler_host: Default::default(),
                    native_file_reader: RefCell::new(None),
                    kill_ring: RefCell::new(None),
                    context_menu_widget_geometry: Cell::new(None),
                    frame_owner_loading_client: Default::default(),
                    local_frames: Default::default(),
                    main_frame_view: Rc::new(local_frame::LocalFrameView::new()),
                    visual_viewport_identity: foundation::NewUniqueObjectId(),
                    compositor_executor: Arc::new(PageCompositorExecutor::new(
                        compositor_executors
                            .as_ref()
                            .expect("initial Page compositor executors")
                            .0
                            .clone(),
                    )),
                    compositor_raster_executor: Arc::new(PageCompositorExecutor::new(
                        compositor_executors
                            .as_ref()
                            .expect("initial Page compositor executors")
                            .1
                            .clone(),
                    )),
                    raster_engine: compositor_input::NewPageRasterEngine(),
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
                    constraints: Rc::new(RefCell::new(constraints)),
                    platform_fonts,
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
                })
            });
        // The first Document's EventHandlingUnit constructs the widget's
        // MainThreadEventQueue over the embedding's input clock
        // (WidgetBase::InitializeCompositing, widget_base.cc:264-269); a
        // committed replacement Document keeps that widget's queue.
        let interaction_engine = match previous {
            Some(previous) => {
                interaction::InteractionEngine::ForNextDocument(&previous.interaction_engine)
            }
            None => interaction::InteractionEngine::ForWidget(domain.compositor_executor.clone()),
        };
        let main_frame_view = domain.main_frame_view.clone();
        let state = Rc::new(Self {
            domain,
            validation_message: Default::default(),
            validation_message_visibility: Default::default(),
            directory_drop_requests: RefCell::new(HashMap::new()),
            popup_tasks: Default::default(),
            pending_form_submissions: Default::default(),
            popup_interaction: Default::default(),
            interaction_engine,
            main: Rc::new(FrameDocument::new(
                document,
                style_engine,
                layout_engine,
                main_frame_view,
            )),
            style_font_metrics,
            paint_engine: RefCell::new(paint_engine),
            document_font_inputs,
            system_fonts: RefCell::new(system_fonts),
            // Editing behavior and the UI locale are Page/embedder settings,
            // not Document state. Preserve the live values when navigation
            // installs a replacement PageState.
            interaction_text_settings: RefCell::new(
                previous.and_then(|previous| previous.interaction_text_settings.borrow().clone()),
            ),
            blocking_wheel_targets: RefCell::new(None),
            blocking_wheel_invalidation_bindings: Cell::new(0),
            mouse_autoscroll: RefCell::new(Weak::new()),
            autoscroll_cursor_overridden: Cell::new(false),
            document_loader_owners: Default::default(),
            bindings: RefCell::new(Weak::new()),
            connected_resources,
            lazy_image_nodes: RefCell::new(HashSet::new()),
            image_events: RefCell::new(Vec::new()),
            pending_image_events: RefCell::new(HashMap::new()),
            style_sheet_events: RefCell::new(Vec::new()),
            pending_style_sheet_events: RefCell::new(HashMap::new()),
            selectionchange_event_targets: RefCell::new(Vec::new()),
            pending_text_overflow_layout_invalidations: RefCell::new(Vec::new()),
            scroll_finished_hover_dirty: Cell::new(false),
            dirty: Cell::new(true),
            scroll_only: Cell::new(false),
            styles_resolved: Cell::new(false),
            resource_references_dirty: Cell::new(ResourceReferenceDirty::ALL),
            discovered_style_image_revision: Cell::new(0),
            paint_resources_dirty: Cell::new(false),
            video_frame_resources: RefCell::new(HashMap::new()),
            layout_revision: Cell::new(None),
            #[cfg(test)]
            full_layout_lifecycles: Cell::new(0),
            animation_engine: RefCell::new(animation::AnimationEngine::new()),
            compositor_driven_animations: RefCell::new(BTreeMap::new()),
            pending_property_animation_replacements: RefCell::new(Vec::new()),
            pending_property_animation_removals: RefCell::new(pending_property_animation_removals),
            animation_begin_frame_requested: Cell::new(false),
            window_performance_timing,
        });
        // StyleEngine::StyleEngine: the new Document's StyleEngine binds its
        // CSSFontSelector and reads the frame's MediaValues and LayoutTheme.
        // The ConstraintSpace is the Page domain's live owner, which survives
        // navigation.
        state.AttachStyleEnvironment();
        // WebFrameWidgetImpl::SetCursor: cursor changes reach the embedder.
        let cursor_state = Rc::downgrade(&state);
        state
            .interaction_engine
            .HitTesting()
            .SetCursorSink(Rc::new(move |cursor| {
                if let Some(state) = cursor_state.upgrade() {
                    state.client.borrow_mut().DidChangeCursor(cursor);
                }
            }));
        // ChromeClientImpl: the engine's ChromeClient effects reach the
        // embedder's PageClient as they are emitted.
        let chrome_state = Rc::downgrade(&state);
        state
            .interaction_engine
            .Output()
            .SetChromeEffectSink(Rc::new(move |effect| {
                if let Some(state) = chrome_state.upgrade() {
                    state.ApplyChromeOutput(effect);
                }
            }));
        if !replacing {
            let domain = local_frame::LocalFrameDomain::new(Rc::downgrade(&state), state.main_frame_view.clone());
            let frame_client: Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient> =
                Rc::new(frame_owner_loading::PageFrameOwnerLoadingClient {
                    domain: Rc::downgrade(&domain),
                    parent: domain.root,
                });
            assert!(state.local_frames.set(domain).is_ok());
            assert!(state.frame_owner_loading_client.set(frame_client).is_ok());
        }
        // After the frame tree exists: the animators are keyed by the main
        // frame's identity.
        state.InstallProgrammaticScroll();
        state.BindWindowEventTiming(
            state.local_frames.get().unwrap().root,
            &state.main.document,
            &state.window_performance_timing,
        );
        dom::frame_owner_loading::BindFrameOwnerLoadingClient(
            &state.main.document.Handle(),
            state.frame_owner_loading_client.get().unwrap(),
        );
        state.InstallPopupTaskServices();
        state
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
