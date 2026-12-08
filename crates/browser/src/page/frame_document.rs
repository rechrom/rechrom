//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members). The Page
//! holds the main frame's current FrameDocument (`PageState::main`), a child
//! LocalFrame its own; a navigation replaces the frame's FrameDocument.
//! Code that works on "a frame's document" takes `&FrameDocument` and so
//! serves both.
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
    /// The frame's blocking wheel-handler registry needs a rebuild.
    pub(crate) blocking_wheel_registry_dirty: Cell<bool>,
    /// The frame's LocalFrameView (size, throttling, first layout, rect in
    /// parent).
    pub(crate) view: Rc<super::local_frame::LocalFrameView>,
    /// The frame's ResourceFetcher (FrameFetchContext), set when the
    /// Document connects its resources.
    pub(crate) resources: RefCell<Option<Rc<DocumentResourceFetcher>>>,
    /// The LocalFrame this is the current Document of (bound at install).
    pub(crate) frame: RefCell<Weak<super::local_frame::LocalFrame>>,
    /// ScrollableArea::fade_overlay_scrollbars_timer_ of this Document's
    /// scrollable areas, keyed by area identity.
    pub(crate) overlay_scrollbar_timers:
        RefCell<HashMap<usize, super::pointer_scroll_controls::OverlayTimer>>,
    pub(crate) overlay_scrollbar_generation: Cell<u64>,
    /// The frame's ConstraintSpace (the main frame shares the Page's).
    pub(crate) constraints: Rc<RefCell<ConstraintSpace>>,
    /// Window credentialless (iframe credentialless attribute).
    pub(crate) window_credentialless: bool,
    /// A child frame's DocumentLoader (the main frame's is the Page's LoaderEngine).
    pub(crate) loader: Option<RefCell<loader::document_loader::DocumentLoader>>,
    pub(crate) navigation_state:
        std::cell::OnceCell<Rc<loader::document_loader::DocumentLoaderNavigationState>>,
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
    /// The Window-less form owners of an iframe Document.
    pub(crate) frame_interaction: std::cell::OnceCell<super::local_frame_focus::FrameInteraction>,
    pub(crate) pending_text_overflow_layout_invalidations: RefCell<Vec<u64>>,
    pub(crate) positions: std::cell::OnceCell<Rc<super::local_frame::ChildResidentEditingPositions>>,
    /// The element event tasks the Document posts to its Window (ImageLoader,
    /// HTMLLinkElement and selectionchange tasks; `frame_events`).
    pub(crate) events: super::frame_events::FrameEventTasks,
    /// DocumentLoader's lifecycle, navigation and initial-scroll owners as
    /// the Page's LoaderEngine published them for the main frame's
    /// Document (a child frame's DocumentLoader is `loader`).
    pub(super) document_loader_owners: RefCell<Option<loader::LoaderDocumentOwners>>,
    /// The Window's DOM bindings (LocalDOMWindow's script wrappers).
    pub(super) bindings: RefCell<Weak<RefCell<DOMJavaScriptBindings>>>,
    /// The Window's interaction owner (popup and form-control services).
    pub(super) popup_interaction: RefCell<Weak<crate::interaction_services::PageInteraction>>,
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
    pub(super) window: RefCell<Option<Rc<super::local_frame_window::FrameWindow>>>,
}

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
            blocking_wheel_registry_dirty: Cell::new(false),
            view,
            resources: RefCell::new(None),
            frame: RefCell::new(Weak::new()),
            overlay_scrollbar_timers: RefCell::new(HashMap::new()),
            overlay_scrollbar_generation: Cell::new(0),
            constraints,
            window_credentialless: false,
            loader: None,
            navigation_state: Default::default(),
            hit_test: Default::default(),
            interaction_scroll: Default::default(),
            compositor_scroll_pending: Default::default(),
            interaction: Default::default(),
            frame_interaction: Default::default(),
            pending_text_overflow_layout_invalidations: Default::default(),
            positions: Default::default(),
            events: Default::default(),
            document_loader_owners: Default::default(),
            bindings: RefCell::new(Weak::new()),
            popup_interaction: RefCell::new(Weak::new()),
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
    /// LocalFrame::DidAttachDocument for `frame` (local_frame.cc:1021-1030):
    /// the frame's Interaction serves this Document, and the Page's
    /// InteractionEngine fans the Document out to every unit before anything
    /// binds over it. The same step for the main frame and an iframe.
    pub(super) fn AttachInteraction(
        &self,
        frame: &super::local_frame::LocalFrame,
        interaction: interaction::Interaction<'static>,
    ) {
        let Some(page) = frame.Page() else {
            return;
        };
        let token = frame.state.Identity();
        *self.interaction.borrow_mut() = Some(interaction.clone());
        let engine = page.interaction_engine.Current();
        engine.AttachFrame(token, interaction);
        engine.DidBindDocument(token, frame.IsMainFrame(), &self.document.Handle());
    }
    /// The Document's Window, once installed.
    pub(super) fn Window(&self) -> Option<Rc<super::local_frame_window::FrameWindow>> {
        self.window.borrow().clone()
    }
    /// LocalDOMWindow::InstallNewDocument: `window` becomes this Document's
    /// Window.
    pub(super) fn SetWindow(&self, window: Rc<super::local_frame_window::FrameWindow>) {
        *self.window.borrow_mut() = Some(window);
    }
    /// The Document leaves its Window (navigation commit, frame stop or
    /// teardown).
    pub(super) fn TakeWindow(&self) -> Option<Rc<super::local_frame_window::FrameWindow>> {
        self.window.borrow_mut().take()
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

/// An owner the main frame replaces when it commits a new Document (its
/// FrameDocument, the Interaction engine serving that Document), held by the
/// PageState, which lives across those commits.
///
/// Readers take the current owner as a strong reference (`Current`), so a
/// reader up the stack keeps the owner it read alive while a commit inside
/// its call replaces it (the loader commits from within the Page's own
/// task); the replaced owner is dropped once its last such reader and the
/// Page's committed reference (`Page::DidInstallNewDocument`) let go.
pub(super) struct CommittedDocumentOwner<T> {
    current: RefCell<Rc<T>>,
}

impl<T> CommittedDocumentOwner<T> {
    pub(super) fn new(owner: Rc<T>) -> Self {
        Self {
            current: RefCell::new(owner),
        }
    }
    /// The current owner, shared.
    pub(super) fn Current(&self) -> Rc<T> {
        self.current.borrow().clone()
    }
    /// The current owner, as a weak reference.
    pub(super) fn Downgrade(&self) -> Weak<T> {
        Rc::downgrade(&self.current.borrow())
    }
    /// Whether `owner` is the current owner.
    pub(super) fn Is(&self, owner: &T) -> bool {
        std::ptr::eq(Rc::as_ptr(&self.current.borrow()), owner)
    }
    /// Install `next`; the previous owner is returned.
    pub(super) fn Replace(&self, next: Rc<T>) -> Rc<T> {
        std::mem::replace(&mut *self.current.borrow_mut(), next)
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
}
