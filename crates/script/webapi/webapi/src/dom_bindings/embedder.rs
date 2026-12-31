//! The Page- and WebApiEngine-facing API of the DOM bindings: construction
//! (the Window wrapper store, the host graph, the observers), door binding,
//! the Window store hand-offs and the listener-registration queries.
use super::*;

impl DOMJavaScriptBindings {
    pub fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.event_handler_registry
            .HasPointerRawUpdateEventHandlers()
    }
    pub fn SetCanvasDirtyHandler(&mut self, handler: CanvasDirtyHandler) {
        self.canvas_dirty = Some(handler);
    }

    /// Publish immutable front-buffer snapshots at the Page lifecycle boundary.
    /// Cross-origin texture/image uploads will flip `origin_clean` when those
    /// WebGL entry points are added; the current vertical slice accepts only
    /// same-document shader/buffer input and is therefore origin-clean.
    pub fn SnapshotCanvasPaintResources(&self) -> Vec<canvas::CanvasPaintResource> {
        self.document
            .borrow()
            .GetDocument()
            .SnapshotCanvasPaintResources()
    }

    pub fn MemoryDiagnostics(&self) -> DOMHostMemoryDiagnostics {
        let records = self.records.borrow();
        let listeners = self.listeners.borrow();
        let (events, event_identities) = self.services.MemoryCounts();
        DOMHostMemoryDiagnostics {
            collections: self.collections.borrow().len(),
            result_records: records.len(),
            record_fields: records.values().map(HashMap::len).sum(),
            listener_targets: listeners
                .values()
                .filter(|target| target.HasEventListeners())
                .count(),
            listener_entries: listeners
                .values()
                .map(|target| {
                    target
                        .EventTypes()
                        .iter()
                        .map(|kind| target.NumberOfEventListeners(kind))
                        .sum::<usize>()
                })
                .sum(),
            events,
            event_identities,
        }
    }
    /// EventListenerProperties::blocking_event_listeners analogue used when
    /// deciding whether wheel input may run on the compositor thread.
    pub fn HasBlockingListener(&self, kind: &str) -> bool {
        if kind == "wheel" {
            return self.event_handler_registry.HasBlockingWheelEventHandlers();
        }
        self.listeners
            .borrow()
            .values()
            .any(|target| event_listeners::HasBlockingListener(target, kind))
    }

    /// Targets whose active listeners can cancel this event. Geometry belongs
    /// to Page/PrePaint; bindings expose identities only.
    pub fn BlockingListenerTargets(&self, kind: &str) -> Vec<HostObjectId> {
        self.listeners
            .borrow()
            .iter()
            .filter_map(|(id, target)| {
                (if kind == "wheel" {
                    self.event_handler_registry
                        .HasBlockingWheelHandler(&target.AsEventTargetRef())
                } else {
                    event_listeners::HasBlockingListener(target, kind)
                })
                .then_some(*id)
            })
            .collect()
    }

    pub(crate) fn features(&self) -> &crate::WebApiFeatures {
        &self.services.host.web_api
    }

    // cpp: webapi/dom_bindings.cc:236-240
    pub fn new(document: Rc<RefCell<DOM>>, emit_mutation: DOMMutationEmitter) -> Self {
        Self::WithHost(document, emit_mutation, DOMBindingsHost::default())
    }
    pub fn WithHost(
        document: Rc<RefCell<DOM>>,
        emit_mutation: DOMMutationEmitter,
        host: DOMBindingsHost,
    ) -> Self {
        Self::ForDocument(document, emit_mutation, host, None)
    }

    pub(crate) fn ForDocument(
        document: Rc<RefCell<DOM>>,
        mut emit_mutation: DOMMutationEmitter,
        mut host: DOMBindingsHost,
        previous: Option<&Self>,
    ) -> Self {
        // This is the script binding mutation entry. Frame-owner hooks retain
        // its explicit InContext fact through released-borrow notification
        // drains; parser/host mutations enter DOM without this scope.
        let mutation_document = Rc::downgrade(&document);
        let emit_mutation: DOMMutationEmitter = Box::new(move |mutation| {
            let _context = mutation_document.upgrade().map(|document| {
                document
                    .borrow()
                    .GetDocument()
                    .EnterFrameOwnerCreationContext(
                        dom::frame_owner_loading::FrameOwnerCreationContext::Script,
                    )
            });
            emit_mutation(mutation);
        });
        // A lazy Window can bind after FrameLoader::Init has already
        // finished its initial empty Document (document.cc:4028–4053).
        // Binding is not a new navigation or Document::open.
        {
            let owner = document.borrow();
            let document = owner.GetDocument();
            if !document.IsInitialEmptyDocument() {
                document.SetReadyState(dom::document_parser_lifecycle::DocumentReadyState::Loading);
            }
        }
        let frame_validation = host.form_validation.take();
        let svg_dom = crate::modules::SVGDOM::installed(&host.web_api);
        let html_media = crate::modules::HTMLMedia::installed(&host.web_api);
        document.borrow().GetDocument().AttributeLifecycle().SetMediaLifecycleEnabled(html_media);
        let collections = Rc::new(RefCell::new(foundation::IdMap::new()));
        let binding_allocator = document.borrow().GetDocument().BindingsAllocator();
        let live_collection_ids = Rc::new(RefCell::new(HashMap::new_in(binding_allocator.clone())));
        let records = Rc::new(RefCell::new(foundation::IdMap::new()));
        let listeners = Rc::new(RefCell::new(HashMap::new()));
        if host.event_clock.is_none() {
            host.event_clock = Some(Rc::new(doors::StandaloneEventClock::new()));
        }
        let event_clock = host.event_clock.clone();
        let observer_targets = host.observer_targets.clone();
        // The frame's EventHandlerRegistry (LocalFrame::GetEventHandlerRegistry,
        // the local root's); bindings without a frame own their own. This
        // Document's listener targets are registered as its own.
        let event_handler_registry = host.event_handler_registry.take().unwrap_or_default();
        let event_handler_document = document.borrow().GetDocument().RootHandle();
        let services = doors::DOMServices::new(host);
        let native_record_classes = Rc::new(RefCell::new(HashMap::new()));
        let host_graph = Rc::new(DOMHostGraph::new(
            &binding_allocator,
            document.clone(),
            collections.clone(),
            live_collection_ids.clone(),
            records.clone(),
            native_record_classes.clone(),
            listeners.clone(),
            services.events.clone(),
        ));
        let native_mutation_observers =
            DOMNativeMutationObservers::new(&document, host_graph.clone());
        let next_collection_id = Rc::new(Cell::new(1 << 62));
        let current_event = Rc::new(RefCell::new(None));
        let exception_ids = next_collection_id.clone();
        let exception_classes = native_record_classes.clone();
        let exception_records = records.clone();
        let exception_graph = Rc::downgrade(&host_graph);
        let native_store = window_store::WindowWrapperStore::new(
            services.host.web_api.clone(),
            &document,
            &host_graph,
            next_collection_id.clone(),
            native_record_classes.clone(),
            listeners.clone(),
            services.events.clone(),
            current_event.clone(),
            services.event_state.clone(),
            event_clock,
            Rc::new(move |name, message| {
                Self::CreateDOMExceptionRecord(
                    &exception_ids,
                    &exception_classes,
                    &exception_records,
                    &exception_graph
                        .upgrade()
                        .expect("live DOMException binding graph"),
                    HostValue::String(name.into()),
                    HostValue::String(message.into()),
                )
            }),
        );
        let modules = services.host.web_api.modules();
        let supplements = match previous {
            Some(window) => window.supplements.clone(),
            None => modules.supplements.iter().map(|create| create(native_store.clone())).collect(),
        };
        let canvas_contexts = modules.canvas.iter().map(|create| create()).collect();
        assert!(host_graph.window_store.set(native_store.clone()).is_ok());
        webapi_dom::observers::ObserverHost::ObserverState(&*native_store)
            .BindTargets(observer_targets);
        let mutation_observer_host: Rc<dyn webapi_dom::mutation_observers::ScriptMutationObserverHost> =
            Rc::new(dom_objects::MutationObserverScriptHost {
                store: native_store.clone(),
            });
        native_mutation_observers.BindScriptObserverHost(&mutation_observer_host);
        let form_validation_state = frame_validation.unwrap_or_else(|| {
            interaction::forms::FormValidation::Standalone(
                &document,
                crate::form_validation::CreateValidationPatternEngine(),
            )
        });
        let callback_context = Rc::new(RefCell::new(None));
        let next_listener_slot = Rc::new(Cell::new(1 << 61));
        let event_handler_attributes = event_handler_attributes::EventHandlerAttributes::new(
            &document,
            listeners.clone(),
            event_handler_document,
            &host_graph,
            event_handler_registry.clone(),
            native_store.NativeContext(),
            callback_context.clone(),
            {
                let any: Rc<dyn std::any::Any> = native_store.clone();
                Rc::downgrade(&any)
            },
            next_listener_slot.clone(),
        );
        let emit_mutation = Rc::new(RefCell::new(emit_mutation));
        let cross_document = Rc::new(cross_document::CrossDocumentPort::new(
            document.clone(),
            emit_mutation.clone(),
            listeners.clone(),
            host_graph.clone(),
            next_listener_slot.clone(),
            callback_context.clone(),
            native_store.clone(),
            event_handler_registry.clone(),
            event_handler_document,
            event_handler_attributes.clone(),
        ));
        let captured_mutation = Rc::new(RefCell::new(Vec::new()));
        let capture = captured_mutation.clone();
        let capturing_emit_mutation: DOMMutationEmitter = Box::new(move |m: &DOMMutation| {
            capture.borrow_mut().push(m.clone());
        });
        Self {
            operations: &BindingOperations::SCRIPTED,
            captured_mutation,
            capturing_emit_mutation: Rc::new(RefCell::new(capturing_emit_mutation)),
            cssom_world_value: None,
            form_validation_state,
            native_mutation_observers,
            native_document_owner: None,
            object_namespace: Default::default(),
            canvas_modules: modules.canvas_modules,
            services,
            document,
            emit_mutation,
            scoped_emit_mutation: None,
            prototypes: HashMap::new_in(binding_allocator.clone()),
            method_wrappers: HashMap::new_in(binding_allocator.clone()),
            binding_allocator,
            runtime_realm: WeakJavaScriptRealm::default(),
            current_event,
            callback_context,
            cssom_world: Default::default(),
            css_wrappers: Default::default(),
            current_script: 0,
            focused_node: None,
            document_parser: Rc::new(RefCell::new(None)),
            capture_document_parser_request: Cell::new(false),
            document_parser_request: RefCell::new(None),
            collections,
            live_collection_ids,
            records,
            native_record_classes,
            token_lists: Default::default(),
            svg_properties: svg_dom.then(Default::default),
            validity_states: Default::default(),
            datasets: Default::default(),
            dataset_wrappers: Default::default(),
            element_internals: Default::default(),
            dom_implementations: Default::default(),
            attr_nodes: Default::default(),
            text_tracks: html_media.then(Default::default),
            selection_object: Rc::new(dom_objects::SelectionOwner),
            _mutation_observer_host: mutation_observer_host,
            task_attribution_tracker: Default::default(),
            host_graph,
            next_collection_id,
            window_store: native_store.clone(),
            native_store,
            listeners,
            event_handler_registry,
            event_handler_document,
            next_listener_slot,
            event_handler_attributes,
            custom_element_backup_queued: Default::default(),
            selector_service: Rc::new(RefCell::new(Default::default())),
            supplements,
            canvas_contexts,
            canvas_dirty: None,
            cross_document,
        }
    }

    pub(super) fn NewListenerSlot(&self) -> u64 {
        let slot = self.next_listener_slot.get();
        assert!(slot < 1 << 62, "listener reference slots exhausted");
        self.next_listener_slot.set(slot + 1);
        slot
    }
    pub(super) fn StoreListenerCallback(
        &self,
        target: HostObjectId,
        slot: u64,
        callback: &JavaScriptFunction,
    ) -> ListenerCallback {
        self.host_graph
            .ListenerReference(target, slot, Some(callback.clone()));
        ListenerCallback::Traced(callback.Downgrade())
    }
    pub(super) fn RemoveListenerReference(&self, listener: &Listener) {
        if listener.callback.IsTraced() {
            self.host_graph
                .ListenerReference(listener.target, listener.reference_slot, None);
        }
    }

    /// LocalDOMWindow::GetFrame()'s Interaction for this Window's Document,
    /// bound once when WindowAgent::InitializeWindow creates the Window. The
    /// areas call it directly (Element::focus / blur and click, form
    /// validation, submission and FormData, DOMSelection and text-control
    /// selection, execCommand, pointer capture, the CloseWatcher stack,
    /// script-dispatched events), each call lending its own runtime as the
    /// turn's script; ListedElement's constraint validation reads its
    /// frame's live form validation service.
    pub fn BindInteraction(&mut self, engine: interaction::Interaction<'static>) {
        self.form_validation_state = engine.Query().FormValidation();
        self.native_store.BindFrameInteraction(window_store::FrameInteraction {
            engine,
            document: self.document.clone(),
        });
    }

    /// The DOM area's DOMSelection door over the frame's FrameSelection.
    pub(super) fn DOMSelectionHost(&self) -> Option<doors::DOMSelectionHost> {
        let frame = self.native_store.FrameInteraction()?;
        let (read, range, write, text) = (frame.clone(), frame.clone(), frame.clone(), frame);
        Some(doors::DOMSelectionHost {
            read: Rc::new(move || read.engine.Query().DOMSelectionSnapshot(&read.document)),
            range: Rc::new(move || {
                range.engine.Query().DOMSelectionRangeSnapshot(&range.document)
            }),
            write: Rc::new(move |range| write.engine.SetDOMSelectionFromRange(range)),
            text: Rc::new(move || text.engine.Query().DOMSelectionText()),
        })
    }

    /// TextControlElement's selection over Interaction's retained
    /// SelectionState.
    pub(super) fn TextControlSelectionHost(&self) -> Option<doors::TextControlSelectionHost> {
        let frame = self.native_store.FrameInteraction()?;
        let (read, write) = (frame.clone(), frame);
        Some(doors::TextControlSelectionHost {
            read: Rc::new(move |id| {
                read.engine
                    .Query()
                    .TextControlSelectionSnapshot(&read.document, id)
            }),
            write: Rc::new(move |id, start, end, backward| {
                write
                    .engine
                    .SetTextControlSelectionRange(&write.document, id, start, end, backward)
            }),
        })
    }

    /// The frame's DOM event target of a wrapper id of this Document
    /// (Interaction's EventTarget owners; WebAPI never constructs one).
    pub(super) fn ResolveDOMEventTarget(
        &self,
        id: HostObjectId,
    ) -> Option<interaction::events::EventTargetRef> {
        let frame = self.native_store.FrameInteraction()?;
        frame.engine.Query().ResolveDOMEventTarget(&frame.document, id)
    }
    /// `ResolveDOMEventTarget` as the events area's resolver door.
    pub(super) fn DOMEventTargetResolver(&self) -> Option<doors::DOMEventTargetResolver> {
        let frame = self.native_store.FrameInteraction()?;
        Some(Rc::new(move |id| {
            frame.engine.Query().ResolveDOMEventTarget(&frame.document, id)
        }))
    }

    /// Document.queryCommand* / execCommand over the frame's Editor, run in
    /// the calling ScriptState.
    pub(super) fn DocumentEditorCommandDoors(
        &self,
    ) -> Option<(doors::DocumentEditorCommandHandler, doors::DocumentEditorCommandExecutor)> {
        self.native_store.FrameInteraction()?;
        let (query, execute) = (self.native_store.clone(), self.native_store.clone());
        let handler: doors::DocumentEditorCommandHandler =
            Rc::new(move |operation, name, value, runtime| {
                query
                    .WithFrameInteraction(runtime, None, |engine, document| {
                        engine.DocumentEditorCommand(document, operation, name, value)
                    })
                    .unwrap_or(Err(interaction::editor::EditorCommandError::RequiredPort("the Window's frame Interaction")))
            });
        let executor: doors::DocumentEditorCommandExecutor =
            Rc::new(move |name, check_value, runtime| {
                execute.ExecuteEditorCommand(name, check_value, runtime)
            });
        Some((handler, executor))
    }
    pub fn SetScopedMutationEmitter(&mut self, emitter: ScopedDOMMutationEmitter) {
        let document = Rc::downgrade(&self.document);
        self.scoped_emit_mutation = Some(Rc::new(move |mutation, runtime| {
            let _context = document.upgrade().map(|document| {
                document
                    .borrow()
                    .GetDocument()
                    .EnterFrameOwnerCreationContext(
                        dom::frame_owner_loading::FrameOwnerCreationContext::Script,
                    )
            });
            emitter(mutation, runtime)
        }));
        // Another Document's bindings move nodes out of or into this
        // Document through the same mutation path (`cross_document`).
        self.cross_document
            .SetScopedMutationEmitter(self.scoped_emit_mutation.clone());
    }

    pub fn BindNativeDocumentOwner(&mut self, owner: Rc<dyn NativeDOMDocumentOwner>) {
        assert!(
            self.native_document_owner.is_none(),
            "one native owner for this Window binding"
        );
        assert_eq!(
            owner.DocumentIdentity(),
            self.document.borrow().GetDocument().RootHandle()
        );
        self.native_document_owner = Some(owner);
    }

    pub fn DisassociateWindowDocument(&mut self) {
        let id = self
            .document
            .borrow()
            .GetDocument()
            .Node(self.document.borrow().GetDocument().Root())
            .Id();
        self.host_graph.SetRoot(id, 0, false);
    }
    /// Lend the Window's request loader to its wrapper store: native
    /// XMLHttpRequests start their loads there (ThreadableLoader).
    pub fn BindXMLHttpRequestLoader(
        &self,
        loader: Rc<RefCell<webapi_fetch::xml_http_request::XMLHttpRequestLoader>>,
    ) {
        self.window_store.BindXMLHttpRequestLoader(loader);
    }
    /// The Window networking task's hand-off of a native XMLHttpRequest
    /// completion to its request, in the Window's wrapper store.
    pub fn XMLHttpRequestCompletion(&self) -> window_store::XMLHttpRequestCompletion {
        self.window_store.XMLHttpRequestCompletion()
    }
    pub(crate) fn DocumentURLForWindow(&self) -> String {
        self.document
            .borrow()
            .GetDocument()
            .DocumentURL()
            .to_owned()
    }
    pub fn BindHostObjectNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace) {
        assert!(
            self.object_namespace.Upgrade().is_none(),
            "one namespace for these original bindings"
        );
        self.object_namespace = namespace.Downgrade();
        self.native_store.BindNamespace(namespace);
        self.native_mutation_observers
            .BindHostObjectNamespace(namespace);
    }
    pub fn HostObjectNamespace(&self) -> Option<JavaScriptHostObjectNamespace> {
        self.object_namespace.Upgrade()
    }
    /// The generated Window's `fetch` host member
    /// (window_or_worker_global_scope_fetch.idl): GlobalFetch::fetch in the
    /// Window's wrapper store, once the bindings borrow is released.
    pub(crate) fn PrepareWindowFetch(&self, arguments: &[HostValue]) -> HostContinuation {
        let owner = self.window_store.clone();
        let arguments = arguments.to_vec();
        Box::new(move |runtime| owner.Fetch(&arguments, runtime))
    }
    /// The Page doors the canvas area's members reach: the OffscreenCanvas
    /// 2D factory and HTMLCanvasElement::DidDraw (the canvas dirty handler).
    pub(crate) fn CanvasServices(&self) -> webapi_canvas::CanvasServices {
        webapi_canvas::CanvasServices {
            modules: self.canvas_modules,
            images: self.features().images.clone(),
            create_offscreen_canvas_2d: self.services.host.create_offscreen_canvas_2d.clone()
                .filter(|_| self.canvas_modules.drawing && self.canvas_modules.offscreen),
            did_draw: self
                .canvas_dirty
                .clone()
                .map(|handler| -> std::rc::Rc<dyn Fn(u64)> { handler }),
        }
    }
    /// The generated Window's `createImageBitmap` host member
    /// (image_bitmap_factories.idl): ImageBitmapFactories::CreateImageBitmap
    /// in the Document's wrapper store, once the bindings borrow is released.
    /// Object arguments are resolved to the store's namespace here.
    pub(crate) fn PrepareCreateImageBitmap(&self, arguments: &[HostValue]) -> HostContinuation {
        let owner = self.native_store.clone();
        let document = self.document.clone();
        let arguments: Vec<HostValue> = arguments
            .iter()
            .map(|value| match self.LocalHostObject(value) {
                Some(id) => HostValue::Object(javascript::javascript_runtime::HostObjectRef { id }),
                None => value.clone(),
            })
            .collect();
        let images = self.features().images.clone();
        Box::new(move |runtime| {
            webapi_canvas::image_bitmap::CreateImageBitmap(&*owner, &document, images.as_deref(), &arguments, runtime)
        })
    }
    /// Navigator.sendBeacon (navigator_beacon.idl, a host member of the
    /// generated Navigator): NavigatorBeacon::SendBeaconImpl over the
    /// Window's loader in its wrapper store (`webapi_fetch::beacon`), once
    /// the bindings borrow is released.
    pub(crate) fn PrepareSendBeacon(&self, arguments: &[HostValue]) -> HostContinuation {
        let owner = self.window_store.clone();
        let arguments = arguments.to_vec();
        Box::new(move |_| owner.SendBeacon(&arguments))
    }
    /// A geometry getter can synchronously resize a child during layout
    /// with its DOM bindings borrowed. Notify the Window's matcher directly
    /// and leave change event dispatch to the next animation frame.
    pub(crate) fn MediaFeaturesChangeNotifier(
        &self,
    ) -> Rc<dyn Fn(webapi_window::viewport::WindowViewport)> {
        let owner = self.window_store.clone();
        Rc::new(move |viewport| owner.MediaFeaturesChanged(viewport))
    }
    pub fn HasPendingMediaQueryChanges(&self) -> bool {
        self.window_store.HasPendingMediaQueryChanges()
    }
    /// The queued MediaQueryList change events' dispatch, run before the
    /// next animation frame's callbacks without this bindings borrow.
    pub fn MediaQueryChangeDispatch(&self) -> Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)> {
        let owner = self.window_store.clone();
        Box::new(move |runtime| owner.DispatchMediaQueryChanges(runtime))
    }
    pub fn VisualViewportDispatch(
        &self, resize: bool, scroll: bool,
    ) -> Box<dyn Fn(&mut dyn JavaScriptHostRuntime)> {
        let owner = self.window_store.clone();
        Box::new(move |runtime| {
            webapi_window::window_supplements::DispatchVisualViewportEvents(&*owner, runtime, resize, scroll)
        })
    }
    /// Whether wrapper `receiver` is an IdleDeadline of the Window's store.
    pub(super) fn IdleDeadlineImplements(&self, receiver: HostObjectId) -> bool {
        window_members::IdleDeadlineImplements(&*self.window_store, receiver)
    }
    /// An IdleDeadline wrapper of the Window's store, for a
    /// requestIdleCallback invocation.
    pub fn WrapIdleDeadline(
        &self,
        deadline: webapi_window::scripted_idle_task_controller::IdleDeadline,
    ) -> HostValue {
        self.window_store.WrapNative(Rc::new(deadline))
    }
    pub fn ObserveMetrics(&self, observer: Option<webapi_window::performance::MetricObserver>) -> bool {
        webapi_window::window_members::WindowMembers::ObserveMetrics(&*self.window_store, observer)
    }
    /// The Window's clock and time origin for its Performance
    /// (`webapi_window::performance`, in the Window's wrapper store).
    pub(crate) fn BindPerformance(&self, timing: Rc<webapi_window::performance::WindowPerformanceTiming>) {
        self.window_store.BindPerformance(timing);
    }
    /// A timing fact the Page reports for the Window's Performance (paint
    /// timing, largest contentful paint, layout shift, long task, element
    /// timing, visibility state), in the Window store's timeline.
    pub(crate) fn ReportPerformanceTimelineEntry(
        &self,
        report: webapi_window::performance::PerformanceTimelineReport,
    ) {
        webapi_window::window_members::WindowMembers::ReportPerformanceTimelineEntry(
            &*self.window_store,
            report,
        );
    }
    /// Performance::AddResourceTiming (performance.cc:641-669) for a
    /// document subresource load (its FrameFetchContext's report), in the
    /// Window store's Performance; `start` / `end` are DOMHighResTimeStamps.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        start: f64,
        end: f64,
        response_status: u16,
        content_type: &str,
        body_size: u64,
    ) {
        webapi_window::window_members::WindowMembers::AddResourceTiming(
            &*self.window_store,
            name,
            initiator_type,
            start,
            end,
            response_status,
            content_type,
            body_size,
        );
    }
    /// The task runner of the Performance observer delivery task
    /// (TaskType::kPerformanceTimeline: the Window's task source).
    pub(crate) fn BindPerformanceTimelineTaskRunner(
        &self,
        runner: window_store::PerformanceTimelineTaskRunner,
    ) {
        self.window_store.BindPerformanceTimelineTaskRunner(runner);
    }
    /// `window.performance` (DOMWindowPerformance::performance): the
    /// Window store's Performance wrapper, read by the realm global host.
    /// The realm's interface prototype objects by interface name (the
    /// generated bootstrap's `install` registry), read by the realm global
    /// host for the Window-owned platform objects.
    pub(crate) fn InterfacePrototypeSource(
        this: &Rc<RefCell<Self>>,
    ) -> Rc<dyn Fn(&str) -> Option<HostValue>> {
        let owner = Rc::downgrade(this);
        Rc::new(move |name| {
            let owner = owner.upgrade()?;
            let owner = owner.try_borrow().ok()?;
            owner.prototypes.get(name).cloned().map(HostValue::JavaScriptValue)
        })
    }
    pub(crate) fn ScreenWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move || webapi_window::window_supplements::ScreenWrapper(&*owner.upgrade()?))
    }
    pub(crate) fn PerformanceWrapperSource(&self) -> Rc<dyn Fn() -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move || owner.upgrade()?.PerformanceWrapper())
    }
    /// WindowPerformance's ready Event Timing entries, reported to the
    /// Window store's timeline.
    pub(crate) fn EventTimingReporter(&self) -> Rc<dyn Fn(HostValue)> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move |record| {
            if let Some(owner) = owner.upgrade() {
                owner.ReportEventTiming(&record);
            }
        })
    }
    /// PerformanceMonitor's long tasks of the Window, reported to the Window
    /// store's timeline (WindowPerformance::ReportLongTask).
    pub(crate) fn LongTaskReporter(&self) -> Rc<dyn Fn(f64, f64)> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move |start, end| {
            if let Some(owner) = owner.upgrade() {
                owner.ReportLongTask(start, end);
            }
        })
    }
    /// The fetch area's supplements of the Window store by interface
    /// (`webapi_fetch::window_supplements`: DOMScheduler, LockManager,
    /// Permissions, StorageManager), read by the realm global host.
    pub(crate) fn ScriptSupplementWrapperSource(&self) -> Rc<dyn Fn(&'static str) -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move |interface| {
            webapi_fetch::window_supplements::Wrapper(&*owner.upgrade()?, interface)
        })
    }
    /// The Window store's supplements (`webapi_window::window_supplements`:
    /// VisualViewport, ScreenOrientation, NetworkInformation,
    /// UserActivation), read by the realm global host.
    pub(crate) fn SupplementWrapperSource(
        &self,
    ) -> Rc<dyn Fn(webapi_window::window_supplements::WindowSupplement) -> Option<HostValue>> {
        let owner = Rc::downgrade(&self.window_store);
        Rc::new(move |kind| {
            webapi_window::window_supplements::Wrapper(&*owner.upgrade()?, kind)
        })
    }
    /// The Page facts a generated member of supplement `kind` reads, taken
    /// when the call is prepared: DOMVisualViewport's layout viewport
    /// (pageLeft / pageTop: LocalDOMWindow's web-exposed scroll offset;
    /// width / height: VisualViewport::Width / Height, the visible size
    /// without scrollbars, which the document element's clientWidth /
    /// clientHeight answer through the Page's used-metric door) and
    /// UserActivation's frame state (LocalFrame::HasTransientUserActivation
    /// / HasStickyUserActivation).
    pub(super) fn SupplementFacts(
        &mut self,
        kind: webapi_window::window_supplements::WindowSupplement,
    ) -> webapi_window::window_supplements::SupplementFacts {
        use webapi_window::window_supplements::{SupplementFacts, UserActivationFacts, WindowSupplement};
        let mut facts = SupplementFacts::default();
        match kind {
            WindowSupplement::VisualViewport => {
                facts.visual_viewport.page_left = self.ViewportScrollOffset(true);
                facts.visual_viewport.page_top = self.ViewportScrollOffset(false);
                let root = {
                    let owner = self.document.borrow();
                    let document = owner.GetDocument();
                    document.DocumentElement().map(|index| document.Node(index).Id())
                };
                let element = root.and_then(|id| webapi_dom::geometry::ElementFor(&self.document, id));
                if let (Some(element), Some(read)) = (element, self.services.host.read_metric.as_mut()) {
                    facts.visual_viewport.width = read(element, "clientWidth");
                    facts.visual_viewport.height = read(element, "clientHeight");
                }
                if let Some(read) = &self.services.host.read_visual_viewport {
                    facts.visual_viewport.geometry = read();
                }
            }
            WindowSupplement::UserActivation => {
                if let Some(frame) = self.native_store.FrameInteraction() {
                    let query = frame.engine.Query();
                    facts.user_activation = UserActivationFacts {
                        is_active: query.HasTransientUserActivation(),
                        has_been_active: query.HasStickyUserActivation(),
                    };
                }
            }
            WindowSupplement::ScreenOrientation | WindowSupplement::NetworkInformation => {}
        }
        facts
    }
    /// Whether wrapper `receiver` is one of the Window store's supplements
    /// implementing `interface` (`None`: not a supplement interface).
    pub(super) fn SupplementImplements(&self, receiver: HostObjectId, interface: &str) -> Option<bool> {
        webapi_window::window_supplements::Implements(&*self.window_store, receiver, interface)
    }
    /// Whether wrapper `receiver` of the Window's store implements the
    /// Performance-family `interface`.
    pub(super) fn PerformanceObjectImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        window_members::PerformanceObjectImplements(&*self.window_store, receiver, interface)
    }
    /// Whether wrapper `receiver` is one of the Window's Storage areas.
    pub(super) fn StorageImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.StorageOf(receiver).is_some()
    }
    /// Whether wrapper `receiver` is one of the Window's MediaQueryLists.
    pub(super) fn MediaQueryListImplements(&self, receiver: HostObjectId) -> bool {
        self.window_store.MediaQueryListOf(receiver).is_some()
    }
    /// Reusing an existing Context keeps its installed, original IDL objects;
    /// it does not evaluate bootstrap or consult replaceable author globals.
    pub fn CopyWindowIDLBindingsForReuse(&mut self, previous: &Self) {
        self.window_store = previous.window_store.clone();
        let window_target = previous.ListenerTarget(0);
        // The reused Window keeps its EventHandlerRegistry targets (the
        // local root's registry outlives the Document); they now count for
        // this Document's LayoutView.
        self.event_handler_registry
            .DidMoveWindowToNewDocument(&window_target.AsEventTargetRef(), self.event_handler_document);
        self.listeners.borrow_mut().insert(0, window_target);
        self.current_event = previous.current_event.clone();
        self.native_store
            .BindCurrentEvent(self.current_event.clone());
        if let Some(callback) = previous.method_wrappers.get("__callEventHandler") {
            self.native_store.BindHandlerWrapper(callback);
        }
        if let Some(compiler) = previous.method_wrappers.get("__compileEventHandler") {
            self.event_handler_attributes.BindCompiler(compiler);
        }
        self.event_handler_attributes
            .InheritMainWorld(&previous.event_handler_attributes);
        for name in ["__jsonParse", "__jsonStringify", "__streamsArrayBuffer"]
            .into_iter()
            .chain(crate::modules::URLPattern::AVAILABLE.then_some("__urlPatternRegExp"))
        {
            if let Some(callback) = previous.method_wrappers.get(name) {
                self.native_store.BindScriptJSON(name, callback);
            }
        }
        assert!(self.prototypes.is_empty() && self.method_wrappers.is_empty());
        self.prototypes
            .extend(previous.prototypes.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.method_wrappers
            .extend(previous.method_wrappers.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let Some(delivery) = self.method_wrappers.get("__deliverMutationObserver") {
            // The retained IDL wrapper table owns this callback. The observer
            // keeps only its weak identity, as in the initial installation.
            self.native_mutation_observers.BindScriptDelivery(delivery);
        }
        *self.services.event_state.borrow_mut() = previous.services.event_state.borrow().clone();
    }

    // cpp: webapi/dom_bindings.h:50
    // The caller supplies a full or current-context runtime during delivery.
    // Retain only the source binding's validity, avoiding a host/realm cycle.
    pub fn BindRuntime(&mut self, realm: &JavaScriptRealm) {
        self.runtime_realm = realm.Downgrade();
        self.native_store.BindRuntime(realm);
        self.native_mutation_observers.BindRuntime(realm);
    }

    /// The Window store as the DOM area's observers borrow it.
    pub(crate) fn ObserverHost(&self) -> Rc<dyn webapi_dom::observers::ObserverHost> {
        self.native_store.clone()
    }
    pub fn NativeMutationObservers(&self) -> Rc<DOMNativeMutationObservers> {
        self.native_mutation_observers.clone()
    }

    pub fn SetReadyState(&mut self, state: String) {
        use dom::document_parser_lifecycle::DocumentReadyState as S;
        let state = match state.as_str() {
            "loading" => S::Loading,
            "interactive" => S::Interactive,
            "complete" => S::Complete,
            _ => panic!("source Document ready state"),
        };
        self.document.borrow().GetDocument().SetReadyState(state);
    }

    /// Document::currentScript's element id (0 for none), to restore after a
    /// nested script execution (Document::PopCurrentScript).
    pub fn CurrentScriptId(&self) -> HostObjectId {
        self.current_script
    }
    pub fn SetCurrentScript(&mut self, id: HostObjectId) {
        if self.current_script != id {
            self.host_graph.SetRoot(self.current_script, 5, false);
            self.host_graph.SetRoot(id, 5, true);
        }
        self.current_script = id;
    }

    // cpp: webapi/dom_bindings.h:58
    pub fn SetFocusedNode(&mut self, id: Option<u64>) {
        if self.focused_node != id {
            if let Some(old) = self.focused_node {
                self.host_graph.SetRoot(old, 3, false);
            }
            if let Some(id) = id {
                self.host_graph.SetRoot(id, 3, true);
            }
        }
        self.focused_node = id;
    }

    /// The Document's parser_ door (Document::open / write / close reach
    /// the script runner's parsers through it).
    pub fn SetDocumentParser(&mut self, parser: Box<dyn DocumentParserDoor>) {
        *self.document_parser.borrow_mut() = Some(parser);
    }
}
