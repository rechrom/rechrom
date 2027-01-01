//! A LocalFrame as its LocalDOMWindow reaches it (LocalDOMWindow::GetFrame,
//! `script_runner::local_dom_window::DOMWindowFrame`), the frame's Window
//! created through the Agent (DocumentLoader::InitializeWindow →
//! `WindowAgent::InitializeWindow`, LocalWindowProxy::Initialize for a
//! frame whose Window a WindowProxy access needs first), the frame reader of
//! HTMLFrameOwnerElement's contentWindow / contentDocument over the frame's
//! WindowProxyManager, and Element::innerText's layout door. The main frame
//! and every iframe take the same paths.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/frame/local_dom_window.cc (GetFrame), core/loader/document_loader.cc
//! (InitializeWindow), bindings/core/v8/window_proxy_manager.cc,
//! core/html/html_frame_owner_element.cc (contentWindow, contentDocument),
//! core/editing/element_inner_text.cc.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use navigation_history::FrameLoadType;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
};
use script_runner::local_dom_window::{DOMWindowFrame, LocalDOMWindow, WindowEnvironment};
use script_runner::window_agent::{WindowAgent, WindowInit};
use webapi::dom_bindings::{
    FrameProperty, FramePropertyGetter, PostMessageSource, ReadPostMessageSource,
};

#[cfg(test)]
mod image_drag_tests;

/// The script entries of an attached Document. The loader and
/// WindowProxy may ask for a Window before or after a navigation commit.
/// Neither the scriptless loader nor a passive frame constructs DOM bindings.
pub(crate) struct WindowBindings {
    pub(super) attach_events: fn(
        &Rc<LocalFrame>,
        &Rc<FrameDocument>,
        &crate::DocumentEventEngine,
        Rc<dyn interaction::events::EventClock>,
    ),
    pub(super) default_events: fn() -> crate::DocumentEventEngine,
    initialize: fn(
        &Rc<LocalFrame>,
        &Rc<WindowAgent>,
        &Rc<FrameDocument>,
        Option<Rc<LocalDOMWindow>>,
        loader::document_loader::StaticDocumentWindowDisposition,
    ) -> io::Result<Rc<LocalDOMWindow>>,
    ensure_in_host: fn(
        &Rc<LocalFrame>,
        &Rc<WindowAgent>,
        &Rc<FrameDocument>,
        &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<LocalDOMWindow>, JavaScriptException>,
    pub(super) initialize_navigation: fn(
        &LocalDOMWindow, Rc<loader::document_loader::DocumentLoaderNavigationState>,
    ),
    pub(super) parser_client: fn(&LocalDOMWindow) -> script_runner::ParserClient,
}

impl WindowBindings {
    pub(crate) const SCRIPTED: Self = Self {
        attach_events: LocalFrame::AttachDocumentEvents,
        default_events: || crate::DocumentEventEngine::new(Box::new(crate::EventDispatchEngine)),
        initialize: |frame, agent, doc, previous, disposition| {
            agent.InitializeWindow(
                Rc::downgrade(frame) as Weak<dyn DOMWindowFrame>,
                frame.Loader().clone(),
                &doc.engines.document,
                frame.WindowDOMHost(agent, doc),
                previous,
                disposition,
                frame.WindowInit(doc),
            )
        },
        ensure_in_host: |frame, agent, doc, host| {
            agent.EnsureWindowInHost(
                Rc::downgrade(frame) as Weak<dyn DOMWindowFrame>,
                frame.Loader().clone(),
                &doc.engines.document,
                frame.WindowDOMHost(agent, doc),
                frame.WindowInit(doc),
                host,
            )
        },
        initialize_navigation: LocalDOMWindow::InitializeNavigation,
        parser_client: LocalDOMWindow::LoaderServices,
    };
}

impl LocalFrame {
    /// LocalFrame::DidAttachDocument (local_frame.cc:1021-1030). The
    /// preview installs only the Window's DOM event lifecycle. Do not bind a
    /// widget queue, register an EventHandler or allocate a form controller.
    fn AttachDocumentEvents(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
        engine: &crate::DocumentEventEngine,
        clock: Rc<dyn interaction::events::EventClock>,
    ) {
        let owner = Rc::downgrade(doc);
        let events = doc.RegisterEvents(engine, None).Attach(
            self.state.Identity(),
            &doc.engines.document.Handle(),
            Rc::new(move |output| {
                let Some(doc) = owner.upgrade() else { return };
                let Some(frame) = doc.Frame() else { return };
                if frame.CurrentDocument().is_some_and(|live| Rc::ptr_eq(&live, &doc)) {
                    frame.ApplyInteractionOutput(output);
                }
            }),
            doc.editing.selections.clone(),
            clock,
        );
        events.Frame().Bind(interaction::mutation::InteractionBinding::WindowPerformance(
            self.window_performance_timing.borrow().EventTimingSource(),
        ));
        doc.document_events.replace(Some(events));
    }

    /// DocumentLoader::InitializeWindow (document_loader.cc:2784-2868) for
    /// the frame's committed Document `doc`: the Agent creates the Window, or
    /// reuses `previous` (the initial empty Document's Window) when the
    /// Loader chose to, and publishes it before the parser runs. None on a
    /// Page without script.
    pub(super) fn InitializeWindow(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
        previous: Option<Rc<LocalDOMWindow>>,
        disposition: loader::document_loader::StaticDocumentWindowDisposition,
    ) -> io::Result<Option<Rc<LocalDOMWindow>>> {
        let page = self
            .Page()
            .ok_or_else(|| io::Error::other("InitializeWindow: the frame left its Page"))?;
        let Some(agent) = page.WindowAgent() else {
            return Ok(None);
        };
        let bindings = doc.window_bindings.get()
            .ok_or_else(|| io::Error::other("InitializeWindow requires an attached Document"))?;
        (bindings.initialize)(self, agent, doc, previous, disposition).map(Some)
    }

    /// FrameLoader::DispatchDidClearDocumentOfWindowObject (frame_loader.cc)
    /// for the committed Document's new `window`, before the parser runs:
    /// probe::DidClearDocumentOfWindowObject reaches the DevTools agent
    /// (InspectorPageAgent::DidClearDocumentOfWindowObject,
    /// inspector_page_agent.cc), which evaluates every
    /// Page.addScriptToEvaluateOnNewDocument script in identifier order
    /// (EvaluateScriptOnNewDocument) ahead of any page script, in the main
    /// frame and every child frame alike. The initial empty Document never
    /// reaches here (CreatingInitialEmptyDocument returns early in Blink).
    /// Deviations: Rechrom has no isolated worlds, so a script with a
    /// worldName runs in the main world; LocalDOMWindow::CanExecuteScripts
    /// (sandboxed Documents without allow-scripts) is not consulted.
    pub(super) fn DidClearDocumentOfWindowObject(self: &Rc<Self>, window: &Rc<LocalDOMWindow>) {
        let Some(page) = self.Page() else {
            return;
        };
        let scripts = page
            .chrome_client
            .ScriptsToEvaluateOnNewDocument(self.state.Identity());
        for script in scripts {
            let source_name = format!(
                "devtools:Page.addScriptToEvaluateOnNewDocument#{}",
                script.identifier
            );
            // EvaluateScriptOnNewDocument: an exception is the page's
            // console error, never thrown into the page's own scripts.
            if let Err(error) = window.EvaluateScriptOnNewDocument(&script.source, &source_name) {
                eprintln!(
                    "devtools: script {} to evaluate on new document did not run: {error}",
                    script.identifier
                );
            }
        }
    }

    /// WindowProxy::InitializeIfNeeded (window_proxy.cc:151-156) from a host
    /// task, outside any running script: the Window of the frame's Document
    /// `doc`, created the first time script needs it. Blink creates a
    /// Window's V8 context lazily (LocalWindowProxy::UpdateDocument returns
    /// early while the context is uninitialized, local_window_proxy.cc:
    /// 537-541), so an initial empty Document that never runs script never
    /// pays for one. None on a Page without script.
    pub(super) fn EnsureDomWindow(
        self: &Rc<Self>,
        doc: &Rc<FrameDocument>,
    ) -> io::Result<Option<Rc<LocalDOMWindow>>> {
        if let Some(window) = doc.Window() {
            return Ok(Some(window));
        }
        let window = self.InitializeWindow(
            doc,
            None,
            loader::document_loader::StaticDocumentWindowDisposition::NewWindow,
        )?;
        if let Some(window) = &window {
            doc.SetWindow(window.clone());
        }
        Ok(window)
    }

    /// LocalWindowProxy::Initialize for a frame whose Window a WindowProxy
    /// or contentDocument access needs before its commit created one: the
    /// Agent creates and bootstraps it in the host runtime the caller holds.
    fn EnsureWindowInHost(
        self: &Rc<Self>,
        host: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<LocalDOMWindow>, JavaScriptException> {
        let failure = |message: &str| JavaScriptException {
            message: message.into(),
            ..Default::default()
        };
        if let Some(window) = self.DomWindow() {
            return Ok(window);
        }
        let page = self.Page().ok_or_else(|| failure("detached LocalFrame"))?;
        let agent = page
            .WindowAgent()
            .ok_or_else(|| failure("LocalFrame ScriptController unavailable"))?;
        let doc = self
            .CurrentDocument()
            .ok_or_else(|| failure("LocalFrame Document unavailable"))?;
        let bindings = doc.window_bindings.get()
            .ok_or_else(|| failure("LocalFrame Document is not attached"))?;
        let window = (bindings.ensure_in_host)(self, agent, &doc, host)?;
        doc.SetWindow(window.clone());
        Ok(window)
    }

    /// The DOM bindings host of the Window of `doc` (frame_dom_host).
    fn WindowDOMHost(
        self: &Rc<Self>,
        agent: &Rc<WindowAgent>,
        doc: &Rc<FrameDocument>,
    ) -> DOMBindingsHost {
        let invalidation_frame = Rc::downgrade(self);
        let page = self.Page().expect("live Window Page");
        super::frame_dom_host::FrameWindowDOMHost(
            doc.clone(),
            agent,
            self.domain.clone(),
            self.state.Identity(),
            page.InteractionEventClock(),
            page.widget.RasterEngine().ok().map(|engine| engine.Query().ImageDrag()),
            &page.media,
            // The frame's DocumentResourceHost::InvalidateLifecycle.
            Rc::new(move |invalidation: LifecycleInvalidation| {
                if let Some(frame) = invalidation_frame.upgrade() {
                    frame.ApplyInvalidation(invalidation);
                }
            }),
            // LocalFrame::GetEventHandlerRegistry: the local root's.
            self.GetEventHandlerRegistry(),
        )
    }

    /// What the frame hands DocumentLoader::InitializeWindow for `doc`'s
    /// Window: its viewport and media preferences, the Page's BeginFrame
    /// source and event clock, the Document's interaction owners, resource
    /// discovery and fetcher, the owner's credentialless policy, the frame's
    /// WindowProxyManager and script client, the Page-side Interaction
    /// services and the Window's publication on the Document.
    fn WindowInit(self: &Rc<Self>, doc: &Rc<FrameDocument>) -> WindowInit {
        let page = self.Page().expect("live Window Page");
        let environment = {
            let size = doc.view.layout_size.get();
            WindowEnvironment {
                width: size.width,
                height: size.height,
                scale: page.FrameEnvironment().device_pixel_ratio,
                screen_info: page.FrameEnvironment().screen_info,
                preferred_color_scheme: Some(page.settings.preferred_color_scheme.get()),
                forced_colors: Some(page.settings.forced_colors.get()),
                // MediaValues::CalculatePrefersReducedMotion reads the
                // Page's Settings; matchMedia must see the same preference
                // as the frame's stylesheets.
                prefers_reduced_motion: Some(page.FrameEnvironment().prefers_reduced_motion),
                pointer_device: Some(page.settings.pointer_device.get()),
            }
        };
        let kill_ring = page.chrome_client.kill_ring.borrow().clone();
        let file_reader = page.chrome_client.native_file_reader.borrow().clone();
        let event_doc = Rc::downgrade(doc);
        let canvas_frame = Rc::downgrade(self);
        let begin_frame_source = page.begin_frame_source.borrow().clone();
        WindowInit {
            environment,
            begin_frame_source,
            // The frame's WindowPerformance: the time origin and Event
            // Timing source LocalFrame::InstallPreparedDocument bound for
            // this Document (BindWindowEventTiming). The Window's
            // Performance timeline converts the Page's reported TimeTicks
            // through it, as Blink has one WindowPerformance per Window.
            performance_timing: Some(self.window_performance_timing.borrow().clone()),
            clock: page.InteractionEventClock(),
            interaction_state: doc.interaction_state.clone(),
            engine: doc
                .EventFrame()
                .expect("LocalFrame::DidAttachDocument precedes the Window"),
            form_controller: doc.form_controller.get().cloned(),
            connected: doc.connected_resources.clone(),
            resources: doc.Resources(),
            credentialless: FrameCredentialless(self),
            proxy: self.WindowProxy().clone(),
            script_client: self.ScriptLoadClient(),
            // The platform kill ring and file reader of the Page.
            bind_interaction: Some(Box::new(move |interaction| {
                if let Some(ring) = kill_ring {
                    interaction
                        .Engine()
                        .Bind(interaction::mutation::InteractionBinding::KillRing(ring));
                }
                if let (Some(reader), Some(controller)) = (file_reader, interaction.FormController()) {
                    controller.SetNativeFileReader(reader);
                }
            })),
            // LocalDOMWindow::InstallNewDocument: the Document's element
            // event tasks post to this Window; a canvas draw needs the
            // frame's paint-resource update.
            did_create_window: Some(Box::new(move |window| {
                if let Some(doc) = event_doc.upgrade() {
                    doc.BindEventWindow(window);
                }
                window
                    .web_api
                    .DOMBindings()
                    .borrow_mut()
                    .SetCanvasDirtyHandler(Rc::new(move |_| {
                        if let Some(frame) = canvas_frame.upgrade() {
                            frame.ApplyInvalidation(LifecycleInvalidation::PAINT_RESOURCES);
                        }
                    }));
            })),
        }
    }
}

/// LocalDOMWindow::GetFrame(): the Window's frame, the same for the main
/// frame and an iframe.
// Kept: implements script_runner's LocalDOMWindow::GetFrame() facet; the
// LocalFrame lives in this assembly.
impl DOMWindowFrame for LocalFrame {
    fn IsMainFrame(&self) -> bool {
        LocalFrame::IsMainFrame(self)
    }
    /// LocalFrame::StartNavigation: Location, window.open on self, the
    /// Navigation API and anchors of this frame, with the FrameLoadRequest's
    /// host facts when there is one.
    fn StartNavigation(
        &self,
        from: Option<&Rc<interaction::embedder::navigation::FrameLoadRequest>>,
        request: URLRequest,
        load: FrameLoadType,
    ) {
        LocalFrame::StartNavigation(
            self,
            NavigationRequest {
                request,
                target: "_self".into(),
                replace_history: load != FrameLoadType::Standard,
                host: from.map(|request| super::anchor_navigation::HostMetadata(request, None)),
            },
            load,
        );
    }
    fn ScheduleVisualUpdate(&self) {
        LocalFrame::ScheduleVisualUpdate(self);
    }
    /// A DOM mutation of the frame's Document through its resource clients
    /// (Node::InsertedInto's ImageLoader update and connected-subtree
    /// discovery, render-blocking processing), lending `turn` to a removal's
    /// focus step (container_node.cc:982, document.cc:5788-5822).
    fn ApplyDOMMutation(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<(), dom::error::DOMException> {
        let Some(doc) = self.CurrentDocument() else {
            return Ok(());
        };
        // A Document without Window bindings runs its popover / dialog
        // attribute steps here, outside script.
        if self.ApplyPopupMutationWithoutScript(mutation)? {
            self.DrainPopupLifecycleWithoutScript();
            return Ok(());
        }
        let mut trace = browser_tracing::span("dom", "Page.ApplyDOMMutation");
        trace.set("mutation_type", mutation.mutation_type as u8 as f64);
        trace.set("node_id", mutation.target_node_id as f64);
        let result = doc.engines.document.ApplyDOMMutationInTurn(mutation, turn);
        doc.connected_resources.ProcessRenderBlockingMutations();
        // Canonical CharacterData/Element removal supplements run even when
        // a throwing compound mutation already changed part of the DOM.
        let effect = result?;
        #[cfg(feature = "inspector")]
        {
            // Only the embedding client installs a DOM inspector probe.
            let client = self.WebClient();
            if let Ok(client) = client.try_borrow() {
                if let Some(observer) = client.DocumentObserver() {
                    let owner = doc.engines.document.borrow();
                    observer.mutation(super::inspector::InspectorTree(owner.GetDocument()), mutation);
                }
            };
        }
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.engines.document.Handle());
        self.ApplyInvalidation(effect.invalidation);
        self.DrainPopupLifecycleWithoutScript();
        let resources = doc.Resources();
        // A changed image request cancels its queued event, even if src
        // later changes back to the same URL before the event task runs.
        for request in &effect.resource {
            let Some(resources) = resources.as_ref() else {
                continue;
            };
            if let ResourceRequest::LoadDeferredImage { node_id } = request {
                resources.LoadDeferredHTMLImage(*node_id);
                continue;
            }
            let node_id = match request {
                ResourceRequest::ResetImage { node_id }
                | ResourceRequest::ImageReferrerPolicyChanged { node_id, .. } => *node_id,
                _ => continue,
            };
            let Some(index) = ({ doc.engines.document.borrow().GetDocument().FindNodeById(node_id) })
            else {
                continue;
            };
            if let ResourceRequest::ImageReferrerPolicyChanged { previous, .. } = request {
                if !resources.ImageReferrerPolicyChangeRequiresUpdate(index, previous.as_deref()) {
                    continue;
                }
            }
            doc.CancelImageEvent(node_id);
            resources
                .UpdateHTMLImageLoader(
                    index,
                    dom::persistent_document::ImageLoaderUpdate::IgnorePreviousError,
                    false,
                )
                .expect("image attribute update");
        }
        let Some(connected) = effect
            .resource
            .into_iter()
            .find_map(|request| match request {
                ResourceRequest::DiscoverConnectedSubtree(request) => Some(request),
                ResourceRequest::ResetImage { .. }
                | ResourceRequest::ImageReferrerPolicyChanged { .. }
                | ResourceRequest::LoadDeferredImage { .. } => None,
            })
        else {
            return Ok(());
        };
        let node = doc.engines
            .document
            .borrow()
            .GetDocument()
            .FindNodeById(connected.root_node_id);
        if let Some(index) = node {
            // Attribute parsing belongs to this element: HTMLImageElement::
            // ParseAttribute only updates the image request for source /
            // request attributes; insertion and content replacement prepare
            // the connected subtree.
            let result = if mutation.mutation_type == DOMMutationType::kSetAttribute {
                doc.connected_resources.PrepareNode(
                    index,
                    connected.prepare_scripts,
                    connected.image_request,
                )
            } else {
                doc.connected_resources.PrepareSubtree(index, connected.prepare_scripts)
            };
            let resource_effects = result.unwrap_or_else(|error| std::panic::panic_any(error));
            if resource_effects.style_sheet_changed {
                self.ApplyInvalidation(LifecycleInvalidation::STYLE_AND_RESOURCES);
            }
        }
        Ok(())
    }
    /// ScriptedAnimationController's animation tick of the frame's Document
    /// (DocumentAnimations::UpdateAnimationTimingForAnimationFrame).
    fn TickAnimations(&self, monotonic_time_ms: f64) {
        let _trace = browser_tracing::span("animation", "Page.AnimationFrameTick");
        let (Some(_page), Some(doc)) = (self.Page(), self.CurrentDocument()) else {
            return;
        };
        if !self.IsLocalRoot() {
            // An iframe's AnimationEngine ticks in its frame's lifecycle.
            LocalFrame::ScheduleVisualUpdate(self);
            return;
        }
        if !animation::DOCUMENT_ANIMATIONS_ENABLED {
            return;
        }
        let last_time = doc.engines.animation.borrow().LastTime();
        self.ApplyAnimationMutation(animation::AnimationMutation::Tick(animation::AnimationTick {
            monotonic_time: (monotonic_time_ms / 1000.0).max(last_time),
            ..Default::default()
        }));
    }
    /// ScrollableArea::SetScrollOffset(kAbsoluteScroll) of the frame's
    /// document element (scroll restoration), on the frame's own Document.
    fn ScrollDocumentElementTo(&self, root: u64, offset: [f32; 2]) {
        let offset = Offset {
            x: offset[0] as f64,
            y: offset[1] as f64,
        };
        let source = compositor_values::scroll_source_type::ScrollSourceType::kAbsoluteScroll;
        if let Some(document) = self.CurrentDocument() {
            self.SetProgrammaticScrollOffsetInDocument(
                &document,
                root,
                offset,
                ViewportScrollBehavior::Instant,
                source,
            );
        }
    }
    /// FragmentAnchor::Invoke -> Element::ScrollIntoViewNoVisualUpdate,
    /// after Document::UpdateStyleAndLayoutForNode, in the frame's own
    /// Document.
    fn ScrollFragmentAnchorIntoView(&self, target: u64) -> bool {
        let Some(document) = self.CurrentDocument() else {
            return false;
        };
        let Some(frame) = self.Tree().and_then(|tree| tree.FrameOrMain(self.state.Identity()))
        else {
            return false;
        };
        // The update borrows the Document mutably: no Document borrow is held.
        let lifecycle = document.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.UpdateStyleAndLayoutForNode(target);
        let result = document
            .Layout()
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(target)
            .map(|mut source| source.ScrollFragmentAnchorIntoView());
        let Some(result) = result else {
            return false;
        };
        frame.ApplyNativeScrollResult(&document, result);
        true
    }
    /// DocumentLoader::CommitSameDocumentNavigationInternal
    /// (document_loader.cc:1902-1911): a hashchange stops the Page's
    /// AutoscrollController (EventHandler::StopAutoscroll).
    fn StopAutoscroll(&self) {
        let Some(page) = self.Page() else {
            return;
        };
        page.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::StopAutoscroll);
    }
    /// Document::SetURL: the Document's fetch context follows its URL and
    /// the frame schedules its rendering update (:target, fragment anchor).
    fn DidUpdateDocumentURL(&self, url: String) {
        if let Some(resources) = self.CurrentDocument().and_then(|document| document.Resources()) {
            resources.SetDocumentURL(url);
        }
        LocalFrame::ScheduleVisualUpdate(self);
    }
    /// LocalFrameClient::DidFinishSameDocumentNavigation: the Page renders
    /// its next frame.
    fn DidFinishNavigation(&self) {
        if let Some(page) = self.Page() {
            page.ScheduleFrame();
        }
    }
    /// RenderFrameImpl::DidCommitNavigation's notice of a same-document
    /// commit, through the frame's web client.
    fn DidCommitSameDocumentURL(&self, url: &str) {
        let client = self.WebClient();
        client.borrow_mut().DidCommitSameDocument(url);
        #[cfg(feature = "inspector")]
        if let Some(observer) = client.borrow().DocumentObserver() {
            observer.within_document(url);
        };
    }
    /// LocalFrameClient's console report of an uncaught exception.
    fn ReportScriptError(&self, error: &JavaScriptException) {
        self.WebClient().borrow_mut().DidReportScriptError(error);
    }
}

/// WindowProxy's target: the frame's current Window and the frame-tree
/// facts of its [CrossOrigin] members.
impl script_runner::window_proxy::WindowProxyTarget for LocalFrame {
    fn CurrentWindow(&self) -> Result<(Rc<dyn document::engine::IDocumentEngine>, JavaScriptRealm), &'static str> {
        let window = self.DomWindow().ok_or("WindowProxy has no current Window")?;
        let realm = window.Realm().ok_or("WindowProxy's Window realm is gone")?;
        Ok((window.document.clone(), realm))
    }
    /// DOMWindow::parent / top / opener / AnonymousIndexedGetter
    /// (dom_window.cc:347-362, 408-427, 462-472) as `observer` sees them.
    fn RelatedWindow(
        &self,
        host: &mut dyn JavaScriptHostRuntime,
        observer: &Rc<dyn document::engine::IDocumentEngine>,
        relation: script_runner::window_proxy::RelatedWindow,
    ) -> HostResult {
        use script_runner::window_proxy::RelatedWindow;
        let null = || HostResult {
            value: HostValue::Null(Default::default()),
            ..Default::default()
        };
        let Some(tree) = self.Tree() else {
            return null();
        };
        let Some(frame) = tree.FrameOrMain(self.state.Identity()) else {
            return null();
        };
        match relation {
            RelatedWindow::SelfWindow => WindowValueFor(&frame, observer, host),
            // Frame::Tree().Parent()'s Window, or this Window for a frame
            // without a parent.
            RelatedWindow::Parent => {
                let parent = frame.Parent().unwrap_or_else(|| frame.clone());
                WindowValueFor(&parent, observer, host)
            }
            // Frame::Tree().Top()'s Window.
            RelatedWindow::Top => {
                let mut top = frame;
                while let Some(parent) = top.Parent() {
                    top = parent;
                }
                WindowValueFor(&top, observer, host)
            }
            // Frame::Opener(): the native FrameTree has no opener Frame
            // owner (auxiliary contexts stay with the embedding,
            // anchor_navigation.rs NativeNavigationContext::Opener).
            RelatedWindow::Opener => null(),
            // FrameTree::ScopedChild(index)'s Window; no own property past
            // the last child.
            RelatedWindow::Child(index) => {
                match tree.Children(frame.state.Identity()).get(index as usize) {
                    Some(child) => WindowValueFor(child, observer, host),
                    None => HostResult::default(),
                }
            }
        }
    }
    /// FrameTree::ScopedChildCount.
    fn ChildCount(&self) -> u32 {
        self.Tree()
            .map_or(0, |tree| tree.Children(self.state.Identity()).len() as u32)
    }
    /// LocalFrame::CanNavigate (location.cc:293-302) of the frame whose
    /// current Document is `observer`, toward this frame.
    fn CanBeNavigatedBy(&self, observer: &Rc<dyn document::engine::IDocumentEngine>, url: &str) -> bool {
        let Some(tree) = self.Tree() else {
            return false;
        };
        let source = tree.FramesInTreeOrder().into_iter().find_map(|frame| {
            let document = frame.CurrentDocument()?;
            Rc::ptr_eq(&document.engines.document, observer).then_some((frame, document))
        });
        let Some((frame, document)) = source else {
            return false;
        };
        super::anchor_navigation::FrameNavigationClient::new(&frame, &document)
            .CanNavigateTo(self.state.Identity(), url)
    }
}

/// WindowProxyManager::GetWindowProxy (window_proxy_manager.cc:28-40)
/// and LocalWindowProxy::Initialize (local_window_proxy.cc:224-266).
/// Only the observing Window itself uses its realm global. Another frame
/// can replace its global on any navigation, including from an initially
/// same-origin about:blank. Recheck access on each proxy operation.
fn WindowValueFor(
    frame: &Rc<LocalFrame>,
    observer: &Rc<dyn document::engine::IDocumentEngine>,
    host: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let window = match frame.EnsureWindowInHost(host) {
        Ok(window) => window,
        Err(error) => {
            return HostResult {
                exception: Some(error),
                ..Default::default()
            };
        }
    };
    if Rc::ptr_eq(observer, &window.document) {
        return HostResult {
            value: host.GlobalObject(),
            ..Default::default()
        };
    }
    // The proxy has stable Frame identity across Document commits.
    frame.WindowProxy().GetWindowProxy(
        host,
        frame.clone() as Rc<dyn script_runner::window_proxy::WindowProxyTarget>,
        Rc::downgrade(observer),
    )
}

/// MessageEvent::source uses the same proxy as contentWindow. Do not
/// initialize a new Window when the source frame has been detached.
fn PostMessageSourceValue(
    frame: &Rc<LocalFrame>,
    observer: &Rc<dyn document::engine::IDocumentEngine>,
    host: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    if frame.DomWindow().is_none() {
        return HostResult {
            value: HostValue::Null(Default::default()),
            ..Default::default()
        };
    }
    WindowValueFor(frame, observer, host)
}

fn IncumbentFrame(
    domain: &FrameTree,
    host: &mut dyn JavaScriptHostRuntime,
) -> Option<Rc<LocalFrame>> {
    let incumbent = host.IncumbentRealmIdentity();
    domain.FramesInTreeOrder().into_iter().find(|frame| {
        let Some(realm) = frame.DomWindow().and_then(|window| window.Realm()) else {
            return false;
        };
        let mut identity = None;
        host.WithRealm(&realm, &mut |inner| identity = Some(inner.RealmIdentity())).is_ok()
            && identity == Some(incumbent)
    })
}

/// DOMWindow::postMessage's IncumbentDOMWindow (dom_window.cc:441-459) for
/// a call on the Window of `document`: the frame of `domain` whose current
/// Window's realm is the call's incumbent realm
/// (`JavaScriptHostRuntime::IncumbentRealmIdentity`), with that Window's
/// SecurityOrigin (posted_message->source_origin) and its value as
/// `document`'s Window sees it (posted_message->source, read when the
/// target dispatches). None when the incumbent realm is no frame's current
/// Window.
pub(super) fn PostMessageSourceReader(
    domain: Weak<FrameTree>,
    document: Rc<dyn document::engine::IDocumentEngine>,
) -> ReadPostMessageSource {
    let observer = Rc::downgrade(&document);
    Rc::new(move |host: &mut dyn JavaScriptHostRuntime| {
        let domain = domain.upgrade()?;
        let frame = IncumbentFrame(&domain, host)?;
        let window = frame.DomWindow()?;
        let origin = window
            .document
            .borrow()
            .GetDocument()
            .SecurityContext()
            .Origin()
            .clone();
        let source = Rc::downgrade(&frame);
        let observer = observer.clone();
        Some(PostMessageSource {
            origin,
            window: Rc::new(move |host: &mut dyn JavaScriptHostRuntime| {
                let (Some(frame), Some(observer)) = (source.upgrade(), observer.upgrade()) else {
                    return HostResult {
                        value: HostValue::Null(Default::default()),
                        ..Default::default()
                    };
                };
                PostMessageSourceValue(&frame, &observer, host)
            }),
        })
    })
}

/// HTMLFrameOwnerElement::contentWindow / contentDocument for the owners of
/// `document`, and DOMWindow::parent / top and LocalDOMWindow::frameElement
/// for the Window of `document` in frame `frame`: the frames resolved
/// through the FrameTree registry, their Window values (`WindowValueFor`)
/// and the owner element's wrapper in its own Document's realm. No second
/// DOM tree or numeric document projection crosses into script.
pub(super) fn FrameReader(
    domain: Weak<FrameTree>,
    frame: u64,
    document: Rc<dyn document::engine::IDocumentEngine>,
) -> FramePropertyGetter {
    Rc::new(move |id, property, host| {
        let null = || HostResult {
            value: HostValue::Null(Default::default()),
            ..Default::default()
        };
        let own = || HostResult {
            value: HostValue::Object(HostObjectRef { id: 0 }),
            ..Default::default()
        };
        let Some(domain) = domain.upgrade() else {
            return match property {
                FrameProperty::Parent | FrameProperty::Top => own(),
                FrameProperty::Name => HostResult {
                    value: HostValue::String(String::new()),
                    ..Default::default()
                },
                // DOMWindow::closed without a frame, length 0 and no
                // indexed child (dom_window.cc:305-315, 462-472).
                FrameProperty::Closed => HostResult {
                    value: HostValue::Boolean(true),
                    ..Default::default()
                },
                FrameProperty::Length => HostResult {
                    value: HostValue::Number(0.0),
                    ..Default::default()
                },
                FrameProperty::Child(_) => HostResult {
                    handled: false,
                    ..Default::default()
                },
                _ => null(),
            };
        };
        match property {
            // DOMWindow::Wrap (dom_window.cc:248-260). A same-origin
            // caller holding the child Document sees its existing proxy.
            FrameProperty::DefaultView => {
                let Some(target) = domain.FrameOrMain(frame) else { return null() };
                let current = target.DomWindow().is_some_and(|w| Rc::ptr_eq(&w.document, &document));
                let active = {
                    let owner = document.borrow();
                    let doc = owner.GetDocument();
                    doc.HasDOMWindow() && doc.Node(doc.Root()).Id() == id
                };
                if !current || !active {
                    return null();
                }
                if host.IncumbentRealmIdentity() == host.RealmIdentity() {
                    return own();
                }
                let Some(observer) = IncumbentFrame(&domain, host).and_then(|frame| frame.DomWindow()) else {
                    return null();
                };
                return WindowValueFor(&target, &observer.document, host);
            }
            // LocalDOMWindow::name (local_dom_window.cc:1886-1892).
            FrameProperty::Name => {
                let name = domain.FrameOrMain(frame)
                    .filter(|current| current.DomWindow().is_some_and(|w| Rc::ptr_eq(&w.document, &document)))
                    .map(|current| current.name.borrow().clone())
                    .unwrap_or_default();
                return HostResult {
                    value: HostValue::String16(name),
                    ..Default::default()
                };
            }
            // DOMWindow::closed (dom_window.cc:305-309): window_is_closing_
            // || !GetFrame() || !GetFrame()->GetPage(). The frame tree
            // holds the frame while its Page lives, so a Window whose frame
            // left the tree is closed. Rechrom keeps no window_is_closing_
            // state (window.close() on a script-opened context is the
            // embedding's).
            FrameProperty::Closed => {
                return HostResult {
                    value: HostValue::Boolean(domain.FrameOrMain(frame).is_none()),
                    ..Default::default()
                };
            }
            // DOMWindow::length (dom_window.cc:311-315):
            // Tree().ScopedChildCount().
            FrameProperty::Length => {
                return HostResult {
                    value: HostValue::Number(domain.Children(frame).len() as f64),
                    ..Default::default()
                };
            }
            // DOMWindow::openerForBindings / opener (dom_window.cc:347-362):
            // Frame::Opener()'s Window. The native FrameTree has no opener
            // Frame owner (auxiliary contexts stay with the embedding, as
            // for the cross-origin WindowProxy's opener), so it is null.
            FrameProperty::Opener => return null(),
            // DOMWindow::AnonymousIndexedGetter (dom_window.cc:462-472):
            // Tree().ScopedChild(index)'s Window as this Window sees it
            // (`WindowValueFor`: its own global for this Window, else its
            // WindowProxy); past the last child the global has no such
            // property.
            FrameProperty::Child(index) => {
                return match domain.Children(frame).get(index as usize) {
                    Some(child) => WindowValueFor(child, &document, host),
                    None => HostResult {
                        handled: false,
                        ..Default::default()
                    },
                };
            }
            // DOMWindow::parent (dom_window.cc:408-417): the parent frame's
            // Window, or this Window for a frame without a parent.
            FrameProperty::Parent => {
                let parent = domain.FrameOrMain(frame).and_then(|frame| frame.Parent());
                return match parent {
                    Some(parent) => WindowValueFor(&parent, &document, host),
                    None => own(),
                };
            }
            // DOMWindow::top (dom_window.cc:419-427): Tree().Top()'s Window.
            FrameProperty::Top => {
                let Some(mut top) = domain.FrameOrMain(frame) else {
                    return own();
                };
                let mut ancestor = false;
                while let Some(parent) = top.Parent() {
                    top = parent;
                    ancestor = true;
                }
                return if ancestor {
                    WindowValueFor(&top, &document, host)
                } else {
                    own()
                };
            }
            // LocalDOMWindow::frameElement (local_dom_window.cc:1482-1488):
            // the frame's owner element, null for the main frame or when
            // the caller may not access the owner's Document
            // ([CheckSecurity=ReturnValue], BindingSecurity::
            // ShouldAllowAccessTo). The wrapper is the owner Document's own
            // (its realm's DOMDataStore entry).
            FrameProperty::FrameElement => {
                let Some(current) = domain.FrameOrMain(frame) else {
                    return null();
                };
                let (Some(owner), Some(parent)) = (current.state.Owner(), current.Parent()) else {
                    return null();
                };
                let Some(parent_window) = parent.DomWindow() else {
                    return null();
                };
                if !script_runner::window_proxy::CanAccess(&document, &parent_window.document) {
                    return null();
                }
                let namespace = parent_window.web_api.DOMBindings().borrow().HostObjectNamespace();
                return namespace.map_or_else(null, |namespace| HostResult {
                    value: namespace.Wrap(HostValue::Object(HostObjectRef { id: owner.Id() })),
                    ..Default::default()
                });
            }
            FrameProperty::ContentWindow | FrameProperty::ContentDocument => {}
        }
        let source = {
            let owner = document.borrow();
            let doc = owner.GetDocument();
            doc.FindNodeById(id).and_then(|node| doc.ContentFrame(node))
        };
        let Some(source) = source else {
            return null();
        };
        if source.IsRemoteFrame() {
            return HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "remote WindowProxy requires its remote Frame owner",
            );
        }
        let Some(frame) = domain.Frame(source.State().Identity()) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "detached LocalFrame");
        };
        if property == FrameProperty::ContentWindow {
            return WindowValueFor(&frame, &document, host);
        }
        let window = match frame.EnsureWindowInHost(host) {
            Ok(window) => window,
            Err(error) => {
                return HostResult {
                    exception: Some(error),
                    ..Default::default()
                };
            }
        };
        let Some(realm) = window.Realm() else {
            return null();
        };
        script_runner::window_proxy::ContentDocument(host, &document, &window.document, &realm)
    })
}

/// FrameTree::ScopedChild(name) (frame_tree.cc) of frame `frame`, for
/// WindowProperties::AnonymousNamedGetter (window_properties.cc) on the
/// Window of `document`: the first child frame, in tree order, whose name is
/// `name` (Frame::Tree().GetName(), kept from the owner's name attribute),
/// as its WindowProxy in that Window's realm (`WindowValueFor`). Chromium
/// returns the child's Window even when its origin differs from this
/// Window's (crbug.com/701489), so no origin filter applies.
pub(super) fn NamedChildFrameReader(
    domain: Weak<FrameTree>,
    frame: u64,
    document: Rc<dyn document::engine::IDocumentEngine>,
) -> webapi::dom_bindings::NamedChildFrameGetter {
    Rc::new(move |name, host| {
        if name.is_empty() {
            return None;
        }
        let domain = domain.upgrade()?;
        let name = name.encode_utf16().collect::<Vec<_>>();
        let child = domain
            .Children(frame)
            .into_iter()
            .find(|child| child.name.borrow().as_ref() == name.as_slice())?;
        // WindowProperties::AnonymousNamedGetter (window_properties.cc:37-61).
        // A cross-origin child cannot expose a new name to its parent.
        if !child.DomWindow().is_some_and(|window| {
            script_runner::window_proxy::CanAccess(&document, &window.document)
        }) {
            let owner = child.state.Owner()?;
            let dom = document.borrow();
            let doc = dom.GetDocument();
            let element = doc.Node(doc.FindNodeById(owner.Id())?);
            if !element.FindAttribute("name")?.value.encode_utf16().eq(name) {
                return None;
            }
        }
        Some(WindowValueFor(&child, &document, host))
    })
}

/// FrameOwnerPolicy's credentialless attribute of the frame's owner element
/// (html_iframe_element.cc), read from the parent Document.
pub(super) fn FrameCredentialless(frame: &LocalFrame) -> bool {
    let Some(owner) = frame.state.Owner() else {
        return false;
    };
    let Some(document) = frame.owner_document.upgrade() else {
        return false;
    };
    let document = document.borrow();
    let doc = document.GetDocument();
    doc.FindNodeById(owner.Id())
        .is_some_and(|node| doc.Node(node).FindAttribute("credentialless").is_some())
}

impl Page {
    /// Navigation.traverseTo(key) from the host: the main frame's Window's
    /// Navigation API.
    pub fn TraverseToHistoryEntry(&self, key: &str) -> bool {
        self.MainFrame()
            .DomWindow()
            .is_some_and(|window| window.navigation.TraverseToHistoryEntry(key))
    }
}

/// Element::GetInnerTextWithoutUpdate (element_inner_text.cc:511-513):
/// Interaction's ElementInnerTextCollector over `output`'s resident
/// LayoutObjects (`LayoutNode::InnerTextLayoutFacts` / `ForEachInnerTextRun`)
/// for `element`; the door of HTMLElement.innerText's getter.
pub(crate) fn ElementInnerTextFromLayout(
    output: Option<&layout::result::LayoutOutput<'_>>,
    document: &dom::Document,
    element: dom::Element,
) -> Option<Vec<u16>> {
    use interaction::embedder::editing::{ElementInnerText, InnerTextFacts, InnerTextLayoutFns};
    let facts = |node: u64| {
        let node = output?.Node(node)?;
        let facts = node.InnerTextLayoutFacts();
        Some(InnerTextFacts {
            visible: facts.visible,
            block_level: facts.block_level,
            table_cell: facts.table_cell,
            table_row: facts.table_row,
            cell_has_next: facts.cell_has_next,
            row_needs_newline: facts.row_needs_newline,
        })
    };
    let runs = |node: u64, emit: &mut dyn FnMut(&[u16])| {
        if let Some(node) = output.and_then(|output| output.Node(node)) {
            node.ForEachInnerTextRun(&mut |text, start, end| {
                if let Some(run) = text.Span16().and_then(|units| units.get(start as usize..end as usize)) {
                    emit(run);
                }
            });
        }
    };
    let index = element.Index(document)?;
    Some(ElementInnerText(
        document,
        index,
        false,
        &InnerTextLayoutFns {
            facts: &facts,
            runs: &runs,
        },
    ))
}
