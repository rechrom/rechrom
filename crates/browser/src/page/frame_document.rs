//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members). Every
//! LocalFrame, the main frame included, holds its current FrameDocument; a
//! navigation replaces it (LocalFrameClientImpl::InstallNewDocument). The
//! frame's DocumentLoader state is its FrameLoader's, never the Document's.
use super::*;

pub(crate) struct FrameDocument {
    /// The frame's Document (and its DOM arena).
    pub(crate) document: Rc<DocumentEngine>,
    /// Document::GetStyleEngine.
    pub(crate) style: RefCell<style::StyleEngine>,
    /// LocalFrameView's LayoutView and the resident LayoutObject tree.
    pub(crate) layout: RefCell<layout::LayoutEngine>,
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
    /// The frame's ConstraintSpace (the main frame shares the Page's).
    pub(crate) constraints: Rc<RefCell<ConstraintSpace>>,
    /// Window credentialless (the owner's credentialless attribute the
    /// Loader read at commit, NavigationDocument::credentialless).
    pub(crate) window_credentialless: bool,
    pub(crate) hit_test: interaction::embedder::hit_test::LayoutViewHitTestState,
    pub(crate) interaction_scroll:
        RefCell<Option<super::local_frame_scroll::ChildInteractionScroll>>,
    pub(crate) compositor_scroll_pending: Cell<bool>,
    /// The frame's EventHandler, FrameSelection, Editor and
    /// InputMethodController for this Document (Blink keeps them on
    /// LocalFrame and resets them per Document, LocalFrame::
    /// DidAttachDocument): one `Interaction` per frame, the main frame's as
    /// an iframe's, attached to the Page's InteractionEngine.
    pub(crate) interaction: RefCell<Option<interaction::Interaction<'static>>>,
    /// The Document's form owners (FormController and the prepared form
    /// submissions), created with the frame's Interaction
    /// (LocalFrame::DidAttachDocument).
    pub(crate) frame_interaction: std::cell::OnceCell<super::local_frame_focus::FrameInteraction>,
    pub(crate) pending_text_overflow_layout_invalidations: RefCell<Vec<u64>>,
    /// The element event tasks the Document posts to its Window (ImageLoader,
    /// HTMLLinkElement and selectionchange tasks; `frame_events`).
    pub(crate) events: super::frame_events::FrameEventTasks,
    /// The Window's DOM bindings (LocalDOMWindow's script wrappers), whose
    /// EventHandlerRegistry the blocking-wheel cache follows
    /// (FrameDocument::ConnectDOMBindings).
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
    pub(super) video_frame_resources: RefCell<HashMap<u64, image_resource::VideoFrameResource>>,
    /// The frame's blocking wheel target identities, as Blink's
    /// EventHandlerRegistry holds them between listener changes
    /// (event_handler_registry.cc:128-170 updates only on add/remove).
    /// Valid only for the bindings whose registry invalidation this
    /// Document bound; the invalidation callback clears it.
    pub(super) blocking_wheel_targets:
        RefCell<Option<super::local_frame_scroll::BlockingWheelTargetsCache>>,
    /// The bindings (by address) whose blocking-wheel invalidation callback
    /// reaches this Document; 0 when none was bound.
    pub(super) blocking_wheel_invalidation_bindings: Cell<usize>,
    /// The Document's CSSFontSelector metrics resolver (Document::
    /// GetStyleEngine().GetFontSelector()). None for a child frame, whose
    /// StyleEngine still binds the main Document's (`StyleFontMetrics`).
    pub(super) style_font_metrics:
        Option<Rc<crate::page::lifecycle::style_step::StyleFontMetricsResolver>>,
    /// The CSSFontSelector inputs the Page publishes into the surviving
    /// ConstraintSpace once this Document is the main frame's. None for a
    /// child frame.
    pub(super) document_font_inputs: Option<super::PageDocumentFontInputs>,
    /// The Document's connected link/style/script resource discovery
    /// (Node::InsertedInto → HTMLLinkElement / HTMLStyleElement /
    /// ScriptLoader).
    pub(super) connected_resources: Rc<document_resources::ConnectedResourceDiscovery>,
    /// Document::NeedsLayoutTreeUpdate's style half, as the lifecycle cache
    /// records it: the Document's styles are clean.
    pub(super) styles_resolved: Cell<bool>,
    /// The document-wide resource reference walks the Document's mutations
    /// require.
    pub(super) resource_references_dirty: Cell<super::ResourceReferenceDirty>,
    /// Document::StyleImageReferenceRevision last handed to image discovery.
    pub(super) discovered_style_image_revision: Cell<u64>,
    /// LocalFrameView's layout revision of the published layout output.
    pub(super) layout_revision: Cell<Option<u64>>,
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
    /// The Document's LocalDOMWindow (Blink LocalFrame::DomWindow() for the
    /// frame's current Document), for the main frame and every child frame.
    /// Set when the Window is installed for this Document; taken when the
    /// Document is replaced or its frame stops, since the Window's DOM host
    /// holds this FrameDocument.
    pub(super) window: RefCell<Option<Rc<LocalDOMWindow>>>,
}

/// script_runner's LocalDOMWindow (core/frame/local_dom_window.h).
pub(crate) use script_runner::local_dom_window::LocalDOMWindow;

impl FrameDocument {
    pub(crate) fn new(
        document: Rc<DocumentEngine>,
        style: style::StyleEngine,
        layout: layout::LayoutEngine,
        view: Rc<super::local_frame::LocalFrameView>,
        constraints: Rc<RefCell<ConstraintSpace>>,
    ) -> Self {
        let connected_resources =
            Rc::new(document_resources::ConnectedResourceDiscovery::new(document.Handle()));
        Self {
            style_font_metrics: None,
            document_font_inputs: None,
            connected_resources,
            styles_resolved: Cell::new(false),
            resource_references_dirty: Cell::new(super::ResourceReferenceDirty::ALL),
            discovered_style_image_revision: Cell::new(0),
            layout_revision: Cell::new(None),
            #[cfg(test)]
            full_layout_lifecycles: Cell::new(0),
            animation_engine: RefCell::new(animation::AnimationEngine::new()),
            compositor_driven_animations: Default::default(),
            pending_property_animation_replacements: Default::default(),
            pending_property_animation_removals: Default::default(),
            document,
            style: RefCell::new(style),
            layout: RefCell::new(layout),
            editing: Rc::new(Default::default()),
            interaction_state: Default::default(),
            view,
            resources: RefCell::new(None),
            frame: RefCell::new(Weak::new()),
            constraints,
            window_credentialless: false,
            hit_test: Default::default(),
            interaction_scroll: Default::default(),
            compositor_scroll_pending: Default::default(),
            interaction: Default::default(),
            frame_interaction: Default::default(),
            pending_text_overflow_layout_invalidations: Default::default(),
            events: Default::default(),
            bindings: RefCell::new(Weak::new()),
            pending_form_submissions: Default::default(),
            directory_drop_requests: Default::default(),
            lazy_image_nodes: Default::default(),
            video_frame_resources: Default::default(),
            blocking_wheel_targets: RefCell::new(None),
            blocking_wheel_invalidation_bindings: Cell::new(0),
            window: Default::default(),
        }
    }
    /// The Document's CSSFontSelector metrics resolver. Only a main-frame
    /// Document builds its own; child frames bind the main Document's.
    pub(super) fn StyleFontMetrics(
        &self,
    ) -> &Rc<crate::page::lifecycle::style_step::StyleFontMetricsResolver> {
        self.style_font_metrics
            .as_ref()
            .expect("a main-frame Document's CSSFontSelector")
    }
    /// The CSSFontSelector inputs of a main-frame Document.
    pub(super) fn DocumentFontInputs(&self) -> &super::PageDocumentFontInputs {
        self.document_font_inputs
            .as_ref()
            .expect("a main-frame Document's font inputs")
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
        if self.style.borrow().Query().IsDetached() {
            return;
        }
        // Each destroyed LayoutObject stops the Page's AutoscrollController
        // if it holds it (LayoutObject::WillBeDestroyed, layout_object.cc:
        // 4086-4091), through the controller installed on the engine.
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            {
                let document = self.document.borrow();
                let mut layout = self.layout.borrow_mut();
                crate::page::lifecycle::layout_step::DetachDocumentLayoutTreeWithEngine(
                    &mut layout,
                    &document,
                );
            }
            // StyleEngine::DidDetach (core/css/style_engine.cc:1058-1081).
            // The Document is retired; no lifecycle follows.
            let _ = self.style.borrow_mut().Apply(
                &mut self.document.borrow_mut(),
                style::mutation::StyleMutation::Detach,
            );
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
            .layout
            .borrow_mut()
            .ScrollMut()
            .SetScrollOffset(m.target_node_id, m.offset, m.scroll_type)
            .unwrap_or_default();
        self.document
            .SetScrollOffset(m.target_node_id, before, m.offset, m.scroll_type)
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
