//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members). Every
//! LocalFrame, the main frame included, holds its current FrameDocument; a
//! navigation replaces it (LocalFrameClientImpl::InstallNewDocument). The
//! frame's DocumentLoader state is its FrameLoader's, never the Document's.
use super::*;

pub(crate) struct FrameDocument {
    /// One installed group. A commit replaces the document-local engines together.
    pub(crate) engines: DocumentEngines,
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
    pub(super) connected_resources: Rc<document_resources::ConnectedResourceDiscovery>,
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
    /// holds this FrameDocument.
    pub(super) window: RefCell<Option<Rc<LocalDOMWindow>>>,
    /// The Document's PaintTiming and paint timing detectors
    /// (`paint_timing`).
    pub(super) paint_timing: super::paint_timing::DocumentPaintTiming,
}

/// script_runner's LocalDOMWindow (core/frame/local_dom_window.h).
pub(crate) use script_runner::local_dom_window::LocalDOMWindow;

impl FrameDocument {
    pub(super) fn RegisterEvents(
        &self,
        engine: &crate::DocumentEventEngine,
        interaction: Option<&dyn interaction::embedder::IInteractionEngine>,
    ) -> interaction::embedder::DocumentEventRegistration {
        engine.RegisterDefaultActions(|registry| {
            self.engines.document.RegisterDefaultActions(registry);
            if let Some(interaction) = interaction {
                interaction.RegisterDefaultActions(registry);
            }
        })
    }

    pub(super) fn new(
        engines: DocumentEngines,
        view: Rc<super::local_frame::LocalFrameView>,
    ) -> Self {
        let connected_resources =
            Rc::new(document_resources::ConnectedResourceDiscovery::new(engines.document.Handle()));
        Self {
            connected_resources,
            resource_references_dirty: Cell::new(super::ResourceReferenceDirty::ALL),
            discovered_style_image_revision: Cell::new(0),
            #[cfg(test)]
            full_layout_lifecycles: Cell::new(0),
            pending_property_animation_removals: Default::default(),
            engines,
            editing: Rc::new(Default::default()),
            interaction_state: Default::default(),
            view,
            resources: RefCell::new(None),
            frame: RefCell::new(Weak::new()),
            window_credentialless: false,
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
        }
    }
    /// For render phases and interaction, which require an installed renderer.
    pub(super) fn Layout(&self) -> &RefCell<dyn layout::lifecycle::ILayoutEngine> {
        self.engines.layout.as_ref().expect("geometry requires a rendering lifecycle").layout()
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
        // Pending host functions and native listeners belong to the outgoing
        // Document, even when its Window is reused or a layout lease survives.
        self.native_scripts.take();
        // Remove membership before an injected dispatcher's Detach can reenter.
        drop(self.document_events.take());
        // Document::Shutdown: frame_->GetEventHandlerRegistry()
        // .DocumentDetached(*this). The local root's registry drops this
        // Document's node targets; the Window's stay with the Window.
        if let Some(registry) = self.Frame().and_then(|frame| frame.GetEventHandlerRegistry()) {
            registry.DocumentDetached(self.engines.document.borrow().GetDocument().RootHandle());
        }
        self.engines.detach();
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
        self.engines.document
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
