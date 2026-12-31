//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members). Every
//! LocalFrame, the main frame included, holds its current FrameDocument; a
//! navigation replaces it (LocalFrameClientImpl::InstallNewDocument). The
//! frame's DocumentLoader state is its FrameLoader's, never the Document's.
use super::*;

/// Move the supplied engines into the first Document. Replacement Documents
/// inherit the implementation choices without sharing live document state.
pub struct DocumentEngines {
    pub document: Rc<dyn document::engine::IDocumentEngine>,
    pub style: Option<Rc<dyn PageStyle>>,
    pub layout: Option<Rc<dyn PageLayout>>,
}

impl DocumentEngines {
    pub fn new(
        document: Rc<dyn document::engine::IDocumentEngine>,
        style: Option<Rc<dyn PageStyle>>,
        layout: Option<Rc<dyn PageLayout>>,
    ) -> Self {
        Self { document, style, layout }
    }

    pub fn default_in(
        allocator: &crate::MemoryAllocator,
        components: crate::StyleComponents,
    ) -> Self {
        let document = Rc::new(DocumentEngine::FromDOM(
            DOM::new_in(allocator.child("DOM")).WithoutEditingMutationQueue(),
        ));
        let style = style::StyleEngine::new(&document.borrow(), components);
        let layout =
            layout::LayoutEngine::new_in(&crate::CreateLayoutRegistry(), allocator.child("Layout"));
        Self::new(
            document,
            Some(Rc::new(RefCell::new(style))),
            Some(Rc::new(RefCell::new(layout))),
        )
    }
}

impl FrameDocument {
    pub(super) fn EnginesForDocument(
        &self,
        document: Rc<dyn document::engine::IDocumentEngine>,
        allocator: crate::MemoryAllocator,
    ) -> DocumentEngines {
        let style = self.style.as_ref().map(|s| s.for_document(&document.borrow()));
        let layout = self.layout.as_ref().map(|l| l.for_document(allocator));
        DocumentEngines::new(document, style, layout)
    }
}

pub(crate) struct FrameDocument {
    /// The frame's Document (and its DOM arena).
    pub(crate) document: Rc<dyn document::engine::IDocumentEngine>,
    /// Document::GetStyleEngine.
    pub(super) style: Option<Rc<dyn PageStyle>>,
    /// LocalFrameView's LayoutView and the resident LayoutObject tree.
    pub(super) layout: Option<Rc<dyn PageLayout>>,
    /// FrameSelection / FrameCaret state Layout paints.
    pub(crate) editing: Rc<layout::values::LayoutEditingState>,
    /// Document hover, active and focus state.
    pub(crate) interaction_state: Rc<RefCell<UserInteractionState>>,
    /// The frame's LocalFrameView (size, throttling, first layout, rect in
    /// parent).
    pub(crate) view: Rc<super::local_frame::LocalFrameView>,
    /// The frame's ResourceFetcher (FrameFetchContext), set when the
    /// Document connects its resources.
    pub(crate) resources: RefCell<Option<Rc<DocumentResourceFetcher>>>,
    /// The LocalFrame this is the current Document of (bound at install).
    pub(crate) frame: RefCell<Weak<super::local_frame::LocalFrame>>,
    /// Window credentialless (the owner's credentialless attribute the
    /// Loader read at commit, NavigationDocument::credentialless).
    pub(crate) window_credentialless: bool,
    pub(crate) hit_test: interaction::embedder::hit_test::LayoutViewHitTestState,
    pub(crate) compositor_scroll_pending: Cell<bool>,
    /// The frame's EventHandler, FrameSelection, Editor and
    /// InputMethodController for this Document (Blink keeps them on
    /// LocalFrame and resets them per Document, LocalFrame::
    /// DidAttachDocument): one `Interaction` per frame, the main frame's as
    /// an iframe's, attached to the Page's InteractionEngine.
    pub(crate) interaction: RefCell<Option<interaction::Interaction<'static>>>,
    /// Created only for Documents with embedder-supplied Rust scripts.
    pub(super) native_scripts: std::cell::OnceCell<Rc<webapi::native::Scripts>>,
    /// Document::GetFormController: the Document's FormController, created
    /// with the frame's Interaction (LocalFrame::DidAttachDocument).
    pub(crate) form_controller:
        std::cell::OnceCell<Rc<interaction::embedder::forms::PageFormController>>,
    pub(crate) pending_text_overflow_layout_invalidations: RefCell<Vec<u64>>,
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
    /// LazyLoadImageObserver's retained HTML image candidates.
    /// DocumentResourceFetcher announces loader monitoring transitions;
    /// lifecycle visibility checks must not rediscover them with a
    /// document-wide geometry walk.
    pub(super) lazy_image_nodes: RefCell<std::collections::HashSet<u64>>,
    /// HTMLVideoElement's original decoded planes. Layout and software
    /// Paint consume the separate PaintImage fallback; Browser retains this
    /// producer value for VideoFrameSubmitter/compositor publication.
    pub(super) video_frame_resources: RefCell<foundation::IdMap<u64, image_resource::VideoFrameResource>>,
    /// The Document's connected link/style/script resource discovery
    /// (Node::InsertedInto → HTMLLinkElement / HTMLStyleElement /
    /// ScriptLoader).
    pub(super) connected_resources: Rc<document_resources::ConnectedResourceDiscovery>,
    /// The document-wide resource reference walks the Document's mutations
    /// require.
    pub(super) resource_references_dirty: Cell<super::ResourceReferenceDirty>,
    /// Document::StyleImageReferenceRevision last handed to image discovery.
    pub(super) discovered_style_image_revision: Cell<u64>,
    #[cfg(test)]
    pub(super) full_layout_lifecycles: Cell<usize>,
    /// DocumentAnimations / DocumentTimeline.
    pub(super) animation_engine: RefCell<animation::AnimationEngine>,
    /// The Document's animations running on the compositor
    /// (CompositorAnimations), keyed by animation and target property.
    pub(super) compositor_driven_animations: RefCell<
        BTreeMap<
            (animation::CSSAnimationKey, super::CompositedPropertyKey),
            super::CompositorAnimationInstallation,
        >,
    >,
    pub(super) pending_property_animation_replacements:
        RefCell<Vec<layerize::commit::animation::PropertyAnimationMutation>>,
    pub(super) pending_property_animation_removals: RefCell<std::collections::BTreeSet<u64>>,
    /// Installed after the frame has both the Window's interaction owners
    /// and a script agent. This does not create a Window or retain the Page.
    pub(super) window_bindings: std::cell::OnceCell<&'static super::local_frame_window::WindowBindings>,
    /// The Document's LocalDOMWindow (Blink LocalFrame::DomWindow() for the
    /// frame's current Document), for the main frame and every child frame.
    /// Set when the Window is installed for this Document; taken when the
    /// Document is replaced or its frame stops, since the Window's DOM host
    /// holds this FrameDocument.
    pub(super) window: RefCell<Option<Rc<LocalDOMWindow>>>,
    /// The Document's PaintTiming and paint timing detectors
    /// (`paint_timing`).
    pub(super) paint_timing: super::paint_timing::DocumentPaintTiming,
}

/// script_runner's LocalDOMWindow (core/frame/local_dom_window.h).
pub(crate) use script_runner::local_dom_window::LocalDOMWindow;

impl FrameDocument {
    pub(super) fn new(
        document: Rc<dyn document::engine::IDocumentEngine>,
        style: Option<Rc<dyn PageStyle>>,
        layout: Option<Rc<dyn PageLayout>>,
        view: Rc<super::local_frame::LocalFrameView>,
    ) -> Self {
        let connected_resources =
            Rc::new(document_resources::ConnectedResourceDiscovery::new(document.Handle()));
        Self {
            connected_resources,
            resource_references_dirty: Cell::new(super::ResourceReferenceDirty::ALL),
            discovered_style_image_revision: Cell::new(0),
            #[cfg(test)]
            full_layout_lifecycles: Cell::new(0),
            animation_engine: RefCell::new(animation::AnimationEngine::WithoutScript()),
            compositor_driven_animations: Default::default(),
            pending_property_animation_replacements: Default::default(),
            pending_property_animation_removals: Default::default(),
            document,
            style,
            layout,
            editing: Rc::new(Default::default()),
            interaction_state: Default::default(),
            view,
            resources: RefCell::new(None),
            frame: RefCell::new(Weak::new()),
            window_credentialless: false,
            hit_test: Default::default(),
            compositor_scroll_pending: Default::default(),
            interaction: Default::default(),
            native_scripts: Default::default(),
            form_controller: Default::default(),
            pending_text_overflow_layout_invalidations: Default::default(),
            events: Default::default(),
            bindings: RefCell::new(Weak::new()),
            pending_form_submissions: Default::default(),
            directory_drop_requests: Default::default(),
            lazy_image_nodes: Default::default(),
            video_frame_resources: Default::default(),
            window_bindings: Default::default(),
            window: Default::default(),
            paint_timing: Default::default(),
        }
    }
    /// For render phases and interaction, which require an installed renderer.
    pub(super) fn Layout(&self) -> &RefCell<dyn layout::lifecycle::ILayoutEngine> {
        self.layout.as_ref().expect("geometry requires a rendering lifecycle").layout()
    }

    /// The frame's Interaction for this Document, once attached.
    pub(super) fn Interaction(&self) -> Option<interaction::Interaction<'static>> {
        self.interaction.borrow().clone()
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
    /// on the FrameDocument's eventual Rc destruction would leave
    /// resolver-owned cycles of the old Document allocated.
    pub(super) fn Shutdown(&self) {
        if let Some(resources) = self.Resources() {
            // ResourceFetcher::ClearContext: the Document's fetch context
            // stops before its owners go.
            let _ = resources.DetachDocumentFetchContext();
        }
        self.CancelImageEvents();
        self.CancelStyleSheetEvents();
        // Document::Shutdown: frame_->GetEventHandlerRegistry()
        // .DocumentDetached(*this). The local root's registry drops this
        // Document's node targets; the Window's stay with the Window.
        if let Some(registry) = self.Frame().and_then(|frame| frame.GetEventHandlerRegistry()) {
            registry.DocumentDetached(self.document.borrow().GetDocument().RootHandle());
        }
        if self.style.as_ref().is_some_and(|s| s.style().borrow().Query().IsDetached()) {
            return;
        }
        // Each destroyed LayoutObject stops the Page's AutoscrollController
        // if it holds it (LayoutObject::WillBeDestroyed, layout_object.cc:
        // 4086-4091), through the controller installed on the engine.
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            if let Some(engine) = &self.layout {
                engine.Detach(&self.document.borrow());
            }
            // StyleEngine::DidDetach (core/css/style_engine.cc:1058-1081).
            // The Document is retired; no lifecycle follows.
            if let Some(style) = &self.style {
                style.Detach(&self.document);
            }
        }
        // Retiring a whole Document is the explicit cppgc scheduling point:
        // enqueue a low-priority owner turn after the non-nestable detach
        // scope exits.
        foundation::RequestLayoutHeapCollection();
    }
    /// The document-wide resource reference walks the Document's next
    /// resource pass runs (FrameDocument::LoadResources).
    pub(super) fn MarkResourceReferencesDirty(&self, resources: super::ResourceReferenceDirty) {
        let mut dirty = self.resource_references_dirty.get();
        dirty.Insert(resources);
        self.resource_references_dirty.set(dirty);
    }
    /// The frame's ResourceFetcher once connected.
    pub(crate) fn Resources(&self) -> Option<Rc<DocumentResourceFetcher>> {
        self.resources.borrow().clone()
    }
    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) on
    /// the frame's resident PaintLayerScrollableArea, the offset's only
    /// owner, then PaintLayerScrollableArea::UpdateScrollOffset's Document
    /// side (core/paint/paint_layer_scrollable_area.cc:427-509): the
    /// frame's own Document enqueues the scroll event
    /// (Document::EnqueueScrollEventForNode) and marks the scroller dirty.
    /// The caller applies the returned invalidation to its frame.
    pub(crate) fn SetScrollOffset(&self, m: document::ScrollMutation) -> LifecycleInvalidation {
        let before = self
            .Layout()
            .borrow_mut()
            .ScrollMut()
            .SetScrollOffset(m.target_node_id, m.offset, m.scroll_type)
            .unwrap_or_default();
        // PaintLayerScrollableArea::UpdateScrollOffset's
        // PaintTimingDetector::NotifyScroll (paint_layer_scrollable_area.cc):
        // only an offset that actually changed reaches UpdateScrollOffset
        // (ScrollableArea::SetScrollOffset returns early for an equal one).
        if before != m.offset {
            self.paint_timing.NotifyScroll(m.scroll_type);
        }
        // paint_layer_scrollable_area.cc:478-482: the moved area's offset
        // reaches the main cc ScrollTree within the same SetScrollOffset.
        self.UpdateCompositorScrollOffsets();
        self.document
            .SetScrollOffset(m.target_node_id, before, m.offset, m.scroll_type)
    }
    /// ScrollingCoordinator::UpdateCompositorScrollOffset
    /// (scrolling_coordinator.cc:103-112) for each area of this Document
    /// whose PaintLayerScrollableArea::UpdateScrollOffset ran since the last
    /// call (paint_layer_scrollable_area.cc:478-482): the local root's
    /// PaintArtifactCompositor sets the area's ScrollPosition on the main cc
    /// ScrollTree (`frame.LocalFrameRoot().View()->GetPaintArtifactCompositor()`;
    /// every frame of the Page shares the local root's cc tree). Called as
    /// soon as the Layout call that moved an area returns: a programmatic or
    /// user scroll, a compositor scroll reflection, and the clamping and
    /// anchoring adjustments of a layout.
    pub(crate) fn UpdateCompositorScrollOffsets(&self) {
        let updates = self.Layout().borrow().Scroll().TakeCompositorScrollOffsetUpdates();
        if updates.is_empty() {
            return;
        }
        let Some(page) = self.Frame().and_then(|frame| frame.Page()) else {
            return;
        };
        for (element, position) in updates {
            page.widget.SetScrollOffset(element, position);
        }
    }
}

impl FrameDocument {
    /// The LocalFrame this Document belongs to (Document::GetFrame).
    pub(crate) fn Frame(&self) -> Option<Rc<super::local_frame::LocalFrame>> {
        self.frame.borrow().upgrade()
    }
    /// LocalFrame::SetDocument: binds the frame this Document is installed in.
    pub(crate) fn BindFrame(&self, frame: &Rc<super::local_frame::LocalFrame>) {
        *self.frame.borrow_mut() = Rc::downgrade(frame);
    }
    /// Document::GetFrame while this Document is its frame's current one: a
    /// Document a navigation replaced (or whose frame detached) has none.
    /// An owner bound to one Document holds a `Weak<FrameDocument>` and
    /// resolves its frame here, the main frame's as an iframe's.
    pub(crate) fn CurrentFrame(self: &Rc<Self>) -> Option<Rc<super::local_frame::LocalFrame>> {
        let frame = self.Frame()?;
        frame.IsCurrentRuntime(self).then_some(frame)
    }
}
