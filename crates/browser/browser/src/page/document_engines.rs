//! Initial document inputs and short-lived snapshots used across callbacks.
//! LocalFrame owns the installed engines directly. Only event and resource
//! bindings keep a shared identity for the lifetime of a document.
use super::*;
use ::layout::mutation::LayoutMutation;
use ::style::embedder::{StyleComponents, StyleEnvironment};
use crate::MemoryAllocator;

/// Constructor inputs. Reading a live frame takes handles to the same
/// engines so a reentrant commit cannot redirect work to another document.
#[derive(Clone)]
pub struct DocumentEngines {
    pub document: Rc<dyn document::engine::IDocumentEngine>,
    pub style: Option<Rc<RefCell<dyn IStyleEngine>>>,
    pub layout: Option<Rc<RefCell<dyn ILayoutEngine>>>,
    pub animation: Rc<RefCell<Box<dyn animation::IAnimationEngine>>>,
    pub(super) clients: Rc<DocumentBindings>,
}

/// Window, event and resource clients have document lifetime. This type
/// owns no engines and cannot start a layout or switch documents.
pub struct DocumentBindings {
    /// Shared assembly code for new documents. This never borrows a live tree.
    new_style: Option<crate::CreateStyle>,
    style_inputs: Option<Rc<StyleEnvironment>>,
    font_cache: RefCell<Option<Rc<std::cell::OnceCell<font_engine::FontEngineHandle>>>>,
    new_layout: Option<Rc<dyn Fn(MemoryAllocator) -> Rc<RefCell<dyn ILayoutEngine>>>>,
    /// FrameSelection / FrameCaret state Layout paints.
    pub(crate) editing: Rc<layout::values::LayoutEditingState>,
    /// Document hover, active and focus state.
    pub(crate) interaction_state: Rc<RefCell<UserInteractionState>>,
    /// The frame's ResourceFetcher (FrameFetchContext), set when the
    /// Document connects its resources.
    pub(crate) resources: RefCell<Option<Rc<DocumentResourceFetcher>>>,
    /// The LocalFrame this is the current Document of (bound at install).
    pub(super) frame: RefCell<Weak<super::local_frame::LocalFrame>>,
    pub(crate) window_credentialless: Cell<bool>,
    pub(crate) hit_test: interaction::embedder::hit_test::LayoutViewHitTestState,
    pub(crate) compositor_scroll_pending: Cell<bool>,
    /// The frame's EventHandler, FrameSelection, Editor and
    /// InputMethodController for this Document (Blink keeps them on
    /// LocalFrame and resets them per Document, LocalFrame::
    /// DidAttachDocument): one `Interaction` per frame, the main frame's as
    /// an iframe's, attached to the Page's InteractionEngine.
    pub(crate) interaction: RefCell<Option<interaction::Interaction<'static>>>,
    /// A scripted preview has event targets without widget input. Keep its
    /// attachment separate so input, focus and editing queries stay absent.
    pub(super) document_events: RefCell<Option<interaction::embedder::DocumentEvents>>,
    /// Created only for Documents with embedder-supplied Rust scripts.
    pub(super) native_scripts: RefCell<Option<Rc<webapi::native::Scripts>>>,
    /// Document::GetFormController: the Document's FormController, created
    /// with the frame's Interaction (LocalFrame::DidAttachDocument).
    pub(crate) form_controller:
        std::cell::OnceCell<Rc<dyn interaction::embedder::forms::IFormHistoryController>>,
    /// The element event tasks the Document posts to its Window (ImageLoader,
    /// HTMLLinkElement and selectionchange tasks; `frame_events`).
    pub(crate) events: super::frame_events::FrameEventTasks,
    /// The Window's DOM bindings (LocalDOMWindow's script wrappers).
    pub(super) bindings: RefCell<Weak<RefCell<DOMJavaScriptBindings>>>,
    /// FrameLoader's form submissions prepared by this Document. They carry
    /// form identity/attributes only, never Interaction or borrowed
    /// fragments; the current Page transaction drains them.
    pub(super) pending_form_submissions:
        RefCell<std::collections::VecDeque<interaction::output::PreparedFormSubmission>>,
    /// FileChooser directory requests of this Document's file inputs.
    pub(super) directory_drop_requests: RefCell<HashMap<u64, u64>>,
    /// HTMLVideoElement's original decoded planes. Layout and software
    /// Paint consume the separate PaintImage fallback; Browser retains this
    /// producer value for VideoFrameSubmitter/compositor publication.
    pub(super) video_frame_resources: RefCell<foundation::IdMap<u64, image_resource::VideoFrameResource>>,
    /// The Document's connected link/style/script resource discovery
    /// (Node::InsertedInto → HTMLLinkElement / HTMLStyleElement /
    /// ScriptLoader).
    connected_resources: std::cell::OnceCell<Rc<document_resources::ConnectedResourceDiscovery>>,
    /// The document-wide resource reference walks the Document's mutations
    /// require.
    pub(super) resource_references_dirty: Cell<super::ResourceReferenceDirty>,
    /// Document::StyleImageReferenceRevision last handed to image discovery.
    pub(super) discovered_style_image_revision: Cell<u64>,
    #[cfg(test)]
    pub(super) full_layout_lifecycles: Cell<usize>,
    /// Link highlights and cancelled animations from a retired document
    /// still have to reach the next main frame commit.
    pub(super) pending_property_animation_removals: RefCell<std::collections::BTreeSet<u64>>,
    /// Installed after the frame has both the Window's interaction owners
    /// and a script agent. This does not create a Window or retain the Page.
    pub(super) window_bindings: std::cell::OnceCell<&'static super::local_frame_window::WindowBindings>,
    /// The Document's LocalDOMWindow (Blink LocalFrame::DomWindow() for the
    /// frame's current Document), for the main frame and every child frame.
    /// Set when the Window is installed for this Document; taken when the
    /// Document is replaced or its frame stops, since the Window's DOM host
    /// retains these engines.
    pub(super) window: RefCell<Option<Rc<LocalDOMWindow>>>,
    /// The Document's PaintTiming and paint timing detectors
    /// (`paint_timing`).
    pub(super) paint_timing: super::paint_timing::DocumentPaintTiming,
}

/// script_runner's LocalDOMWindow (core/frame/local_dom_window.h).
pub(crate) use script_runner::local_dom_window::LocalDOMWindow;

impl std::ops::Deref for DocumentEngines {
    type Target = DocumentBindings;
    fn deref(&self) -> &Self::Target { &self.clients }
}

/// A callback is valid only for the exact binding still installed in its
/// frame, even if a synchronous reader retains the old document.
#[derive(Clone)]
pub(super) struct WeakDocument(Weak<DocumentBindings>);

impl WeakDocument {
    pub(super) fn Matches(&self, doc: &DocumentEngines) -> bool {
        std::ptr::eq(self.0.as_ptr(), Rc::as_ptr(&doc.clients))
    }

    pub(super) fn upgrade(&self) -> Option<DocumentEngines> {
        let clients = self.0.upgrade()?;
        let frame = clients.frame.borrow().upgrade()?;
        if !frame.HasBindings(&clients) {
            return None;
        }
        frame.CurrentDocument()
    }
}

impl DocumentEngines {
    pub(super) fn downgrade(&self) -> WeakDocument {
        WeakDocument(Rc::downgrade(&self.clients))
    }

    pub(super) fn RegisterEvents(
        &self,
        engine: &crate::DocumentEventEngine,
        interaction: Option<&dyn interaction::embedder::IInteractionEngine>,
    ) -> interaction::embedder::DocumentEventRegistration {
        engine.RegisterDefaultActions(|registry| {
            self.document.RegisterDefaultActions(registry);
            if let Some(interaction) = interaction {
                interaction.RegisterDefaultActions(registry);
            }
        })
    }

    pub(super) fn AttachFonts(&self, create: impl FnOnce() -> font_engine::FontEngineHandle) {
        let slot = self.font_cache.borrow();
        let slot = slot.as_ref().expect("attach fonts to live document");
        if slot.get().is_none() {
            slot.get_or_init(create);
            self.StyleInputs().FontsChanged();
        }
    }

    pub(crate) fn FontEngine(&self) -> Option<font_engine::FontEngineHandle> {
        self.font_cache.borrow().as_ref()?.get().cloned()
    }

    pub(super) fn StyleInputs(&self) -> &StyleEnvironment {
        self.style_inputs.as_deref().expect("this lifecycle requires style")
    }

    pub fn new(
        document: Rc<dyn document::engine::IDocumentEngine>,
        style: Option<StyleInstances>,
        layout: Option<LayoutInstances>,
        animation: Box<dyn animation::IAnimationEngine>,
    ) -> Self {
        let (style, new_style, style_inputs, font_cache) = match style {
            Some((engine, create, bindings)) => (
                Some(engine), Some(create), Some(bindings.environment), Some(bindings.fonts),
            ),
            None => (None, None, None, None),
        };
        let (layout, new_layout) = layout.unzip();
        Self {
            document,
            style,
            layout,
            animation: Rc::new(RefCell::new(animation)),
            clients: Rc::new(DocumentBindings {
                new_style,
                style_inputs,
                font_cache: RefCell::new(font_cache),
                new_layout,
                connected_resources: Default::default(),
                resource_references_dirty: Cell::new(super::ResourceReferenceDirty::ALL),
                discovered_style_image_revision: Cell::new(0),
                #[cfg(test)]
                full_layout_lifecycles: Cell::new(0),
                pending_property_animation_removals: Default::default(),
                editing: Rc::new(Default::default()),
                interaction_state: Default::default(),
                resources: RefCell::new(None),
                frame: RefCell::new(Weak::new()),
                window_credentialless: Cell::new(false),
                hit_test: Default::default(),
                compositor_scroll_pending: Default::default(),
                interaction: Default::default(),
                document_events: Default::default(),
                native_scripts: Default::default(),
                form_controller: Default::default(),
                events: Default::default(),
                bindings: RefCell::new(Weak::new()),
                pending_form_submissions: Default::default(),
                directory_drop_requests: Default::default(),
                video_frame_resources: Default::default(),
                window_bindings: Default::default(),
                window: Default::default(),
                paint_timing: Default::default(),
            }),
        }
    }

    // Embedders may replace the document before handing the engines to a frame.
    pub(super) fn ConnectedResources(&self) -> &Rc<document_resources::ConnectedResourceDiscovery> {
        self.connected_resources.get_or_init(|| {
            Rc::new(document_resources::ConnectedResourceDiscovery::new(self.document.Handle()))
        })
    }

    #[cfg(test)]
    pub(super) fn SetTestStyle(&mut self, style: StyleInstances) {
        let (engine, create, bindings) = style;
        let clients = Rc::get_mut(&mut self.clients).unwrap();
        clients.style_inputs = Some(bindings.environment);
        *clients.font_cache.get_mut() = Some(bindings.fonts);
        clients.new_style = Some(create);
        self.style = Some(engine);
    }

    #[cfg(test)]
    pub(super) fn SetTestLayout(&mut self, layout: LayoutInstances) {
        let (engine, create) = layout;
        Rc::get_mut(&mut self.clients).unwrap().new_layout = Some(create);
        self.layout = Some(engine);
    }

    pub fn default_in(allocator: &MemoryAllocator, components: StyleComponents) -> Self {
        ::document_engines::assemble(allocator, components, Self::new)
    }

    /// Check the document-local dependencies before attaching any host services.
    pub fn validate(&self) -> io::Result<()> {
        // A retained snapshot can outlive the frame. Never redirect its
        // clients to a new frame, even after its original frame was dropped.
        if !Weak::ptr_eq(&self.frame.borrow(), &Weak::new()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document already installed in a frame",
            ));
        }
        if let Some(style) = &self.style {
            if !style
                .borrow()
                .Query()
                .BelongsTo(self.document.borrow().GetDocument())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "StyleEngine must belong to its Document",
                ));
            }
        } else if self.layout.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "layout requires style",
            ));
        }
        Ok(())
    }

    /// LocalFrame::Init (local_frame.cc:425) and DocumentLoader::CommitNavigation
    /// (document_loader.cc:3180). Use the incoming arena while this document is
    /// still current. A failed replacement must leave the current engines intact.
    pub fn for_document(
        &self,
        arena: Rc<RefCell<DOM>>,
        allocator: MemoryAllocator,
    ) -> io::Result<Self> {
        let document = self.document.for_document(arena.clone());
        if !Rc::ptr_eq(&arena, document.arena()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "document must adopt the loader arena",
            ));
        }
        let style = if self.style.is_some() {
            let create = self.new_style.as_ref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing style assembly")
            })?;
            Some(crate::assemble_style(&arena, create.clone()))
        } else {
            None
        };
        let layout = if let Some(previous) = &self.layout {
            let create = self.new_layout.as_ref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing layout assembly")
            })?;
            let layout = create(allocator);
            if Rc::ptr_eq(previous, &layout) || Rc::strong_count(&layout) != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a replacement Document requires its own LayoutEngine",
                ));
            }
            Some((layout, create.clone()))
        } else {
            None
        };
        let animation = self.animation.borrow().for_document();
        let next = Self::new(document, style, layout, animation);
        next.validate()?;
        Ok(next)
    }

    /// Document::Shutdown (core/dom/document.cc:3428-3432) detaches layout
    /// before style. The outer frame has already disconnected resource clients.
    pub fn detach(&self) {
        if self
            .style
            .as_ref()
            .is_some_and(|s| s.borrow().Query().IsDetached())
        {
            return;
        }
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            if let Some(layout) = &self.layout {
                dom::DOMLayoutMutations::DetachLayoutTreeFromEngine(
                    &*self.document.borrow(), &mut *layout.borrow_mut(),
                );
            }
            if let Some(style) = &self.style {
                style.borrow_mut().DidDetach();
                self.font_cache.borrow_mut().take();
            }
        }
        // Post the owner's low-priority collection after leaving the detach scope.
        foundation::RequestLayoutHeapCollection();
    }
}

/// Document::UpdateStyleAndLayoutTree (document.cc:2625-2672). The assembly
/// borrows the selected engines for the duration of one update. Document
/// never stores a layout handle, and callbacks run after releasing Layout.
impl DocumentEngines {
    pub fn UpdateFrame(&self, input: LayoutMutation<'_>) -> foundation::LifecycleInvalidation {
        let Some(output) = &self.layout else { return foundation::LifecycleInvalidation::NONE };
        output.borrow_mut().UpdateFrame(::layout::mutation::FrameUpdate::Input(
            self.document.borrow().GetDocument(), input,
        ))
    }

    /// ScrollableArea::SetScrollOffset (scrollable_area.cc). A document
    /// without layout can still produce updates for a different consumer.
    pub fn UpdateScroll(
        &self,
        input: document::ScrollInput,
        is_local_root: bool,
    ) -> document::LayoutChanges {
        if self.layout.is_none() {
            return document::LayoutChanges::default();
        }
        self.document.UpdateScroll(input);
        let update = self.document.GetUpdate();
        match update.scroll_changed {
            Some(scroll) => self.ApplyScrollUpdate(scroll, is_local_root),
            None => document::LayoutChanges::default(),
        }
    }

    pub fn ApplyScrollUpdate(
        &self,
        input: document::ScrollInput,
        is_local_root: bool,
    ) -> document::LayoutChanges {
        use ::layout::mutation::ScrollUpdate;
        use document::{engine::ScrollType, LayoutChanges, ScrollInput};
        let Some(layout) = &self.layout else { return LayoutChanges::default() };
        let (scroll, kind) = match input {
            ScrollInput::Offset(m) => (
                ScrollUpdate::Offset(m.target_node_id, m.offset, m.scroll_type),
                m.scroll_type,
            ),
            ScrollInput::Compositor(element, position, source) => (
                ScrollUpdate::Compositor(element, position, source),
                ScrollType::kCompositor,
            ),
        };
        let compositor = kind == ScrollType::kCompositor;
        let result = layout.borrow_mut().UpdateScroll(scroll);
        // IsExplicitScrollType (scroll_types.h:51-57). Both the widget root
        // and child views reflect compositor deltas through this step.
        if result.scroll_changed
            && matches!(kind, ScrollType::kUser | ScrollType::kProgrammatic | ScrollType::kCompositor)
        {
            if let Some(frame) = self.CurrentFrame() {
                frame.DidScrollFragmentAnchor();
            }
        }
        let mut changes = LayoutChanges { scroll_changed: result.scroll_changed, ..Default::default() };
        if let Some(change) = result.offset {
            changes.scroll_target = Some(change.target_node_id);
            changes.invalidation = self.document.DidScrollOffset(change, compositor, is_local_root);
        }
        changes
    }
}

impl DocumentEngines {
    /// For render phases and interaction, which require an installed renderer.
    pub(super) fn Layout(&self) -> &RefCell<dyn layout::lifecycle::ILayoutEngine> {
        self.layout.as_ref().expect("geometry requires a rendering lifecycle").as_ref()
    }

    /// The frame's Interaction for this Document, once attached.
    pub(super) fn Interaction(&self) -> Option<interaction::Interaction<'static>> {
        self.interaction.borrow().clone()
    }
    /// Both native and JS listeners for this Document use the same targets.
    pub(super) fn EventFrame(&self) -> Option<interaction::Interaction<'static>> {
        self.Interaction().or_else(|| {
            self.document_events.borrow().as_ref().map(|events| events.Frame().clone())
        })
    }
    /// The Document's Window, once installed.
    pub(crate) fn Window(&self) -> Option<Rc<LocalDOMWindow>> {
        self.window.borrow().clone()
    }
    /// LocalDOMWindow::InstallNewDocument: `window` becomes this Document's
    /// Window.
    pub(super) fn SetWindow(&self, window: Rc<LocalDOMWindow>) {
        *self.window.borrow_mut() = Some(window);
    }
    /// The Document leaves its Window (navigation commit, frame stop or
    /// teardown).
    pub(super) fn TakeWindow(&self) -> Option<Rc<LocalDOMWindow>> {
        self.window.borrow_mut().take()
    }
    /// Document::Shutdown (core/dom/document.cc:3315-3478): the resident
    /// Layout/Style graph is released before the Document lifecycle and its
    /// Window execution context are retired, the same for the main frame's
    /// Document and an iframe's. The frame survives a navigation, so relying
    /// on the last Rc dropping would leave
    /// resolver-owned cycles of the old Document allocated.
    pub(super) fn Shutdown(&self) {
        if let Some(resources) = self.Resources() {
            // ResourceFetcher::ClearContext: the Document's fetch context
            // stops before its owners go.
            let _ = resources.DetachDocumentFetchContext();
        }
        self.CancelImageEvents();
        self.CancelStyleSheetEvents();
        // Pending host functions and native listeners belong to the outgoing
        // Document, even when its Window is reused or a layout lease survives.
        self.native_scripts.take();
        // Remove membership before an injected dispatcher's Detach can reenter.
        drop(self.document_events.take());
        // Document::Shutdown: frame_->GetEventHandlerRegistry()
        // .DocumentDetached(*this). The local root's registry drops this
        // Document's node targets; the Window's stay with the Window.
        if let Some(registry) = self.Frame().and_then(|frame| frame.GetEventHandlerRegistry()) {
            registry.DocumentDetached(self.document.borrow().GetDocument().RootHandle());
        }
        self.detach();
    }
    /// The document-wide resource reference walks the Document's next
    /// resource pass runs (DocumentEngines::LoadResources).
    pub(super) fn MarkResourceReferencesDirty(&self, resources: super::ResourceReferenceDirty) {
        let mut dirty = self.resource_references_dirty.get();
        dirty.Insert(resources);
        self.resource_references_dirty.set(dirty);
    }
    /// The frame's ResourceFetcher once connected.
    pub(crate) fn Resources(&self) -> Option<Rc<DocumentResourceFetcher>> {
        self.resources.borrow().clone()
    }
}

impl DocumentEngines {
    /// The LocalFrame this Document belongs to (Document::GetFrame).
    pub(super) fn Frame(&self) -> Option<Rc<super::local_frame::LocalFrame>> {
        self.frame.borrow().upgrade()
    }
    /// LocalFrame::SetDocument: binds the frame this Document is installed in.
    pub(super) fn BindFrame(&self, frame: &Rc<super::local_frame::LocalFrame>) {
        *self.frame.borrow_mut() = Rc::downgrade(frame);
    }
    /// Document::GetFrame while this Document is its frame's current one: a
    /// Document a navigation replaced (or whose frame detached) has none.
    /// An owner bound to one Document holds a `WeakDocument` and
    /// resolves its frame here, the main frame's as an iframe's.
    pub(super) fn CurrentFrame(&self) -> Option<Rc<super::local_frame::LocalFrame>> {
        let frame = self.Frame()?;
        frame.IsCurrentRuntime(self).then_some(frame)
    }
}
