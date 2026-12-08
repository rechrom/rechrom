//! Frame-owned ScrollManager assembly. Layout queries borrow the original
//! LocalFrameView/LayoutObject owners; input and animator state stays attached
//! to the corresponding document runtime (scroll_manager.cc:201-342).
use super::frame_api::FrameDocumentRef;
use super::local_frame::{LocalFrame, FrameTree};
use super::*;
use interaction::embedder::scroll::LocalFrameScrollOwners;
use interaction::embedder::scroll::{
    ScrollAutoscrollController, ScrollDirection, ScrollEffect, ScrollEffectEmitter,
    ScrollGranularity,
};
use interaction::embedder::scroll::ProgrammaticScrollAnimatorRegistry;

/// The scroll owners of one frame and the Document they were bound for, the
/// main frame's included (Blink: the frame's LocalFrameView
/// ScrollableAreas). The main frame's Document is the Page's local root, so
/// its Page-level owners (the retained-scroll queue, the Page's mouse
/// autoscroll, the cached blocking wheel targets) stay on the Page.
#[derive(Clone)]
pub(super) struct InteractionScrollOwner(FrameDocumentRef);
/// The root frame's blocking wheel targets for one bindings owner and one
/// Document identity. Blink's EventHandlerRegistry keeps its target set
/// between listener changes and recomputes nothing per frame
/// (event_handler_registry.cc:128-170, 207-244).
pub(super) struct BlockingWheelTargetsCache {
    bindings: usize,
    document: u64,
    targets: Arc<[u64]>,
}

impl InteractionScrollOwner {
    /// The owners of `frame` bound to `document`.
    pub(super) fn new(frame: &Rc<LocalFrame>, document: &Rc<FrameDocument>) -> Self {
        Self(FrameDocumentRef::new(frame, document))
    }
    /// The main frame's owners, bound to the Page's current main Document.
    pub(super) fn Main(page: &PageState) -> Self {
        Self(FrameDocumentRef::Main(page))
    }
    /// The main frame's owners of the Page behind `page` (inert once the
    /// Page is gone).
    pub(super) fn MainFromWeak(page: &Weak<PageState>) -> Self {
        Self(FrameDocumentRef::MainFromWeak(page))
    }
    pub(super) fn BlockingWheelTargets(&self) -> Arc<[u64]> {
        let Some((frame, runtime)) = self.CurrentOwners() else {
            return Arc::from([]);
        };
        if frame.IsMainFrame() {
            // The local root's targets come from the main Document's
            // bindings owner and are retained on that Document while the
            // bindings' registry invalidation reaches the Page.
            let bindings = runtime.bindings.borrow().upgrade();
            let bindings_key = bindings
                .as_ref()
                .map_or(0, |bindings| Rc::as_ptr(bindings) as *const () as usize);
            let document_id = runtime.document.borrow().GetDocument().RootHandle().Id();
            if let Some(cached) = runtime.blocking_wheel_targets.borrow().as_ref() {
                if cached.bindings == bindings_key && cached.document == document_id {
                    return cached.targets.clone();
                }
            }
            let mut targets = bindings.map_or_else(Vec::new, |bindings| {
                bindings.borrow().BlockingListenerTargets("wheel")
            });
            for target in &mut targets {
                if *target == document_id {
                    *target = 0;
                }
            }
            targets.sort_unstable();
            targets.dedup();
            let targets: Arc<[u64]> = targets.into();
            // Only bindings whose registry invalidation reaches this
            // Page may retain their targets across frames.
            if bindings_key != 0
                && runtime.blocking_wheel_invalidation_bindings.get() == bindings_key
            {
                *runtime.blocking_wheel_targets.borrow_mut() = Some(BlockingWheelTargetsCache {
                    bindings: bindings_key,
                    document: document_id,
                    targets: targets.clone(),
                });
            }
            return targets;
        }
        let window = runtime.Window();
        let mut targets = window.map_or_else(Vec::new, |window| {
            window
                .web_api
                .DOMBindings()
                .borrow()
                .BlockingListenerTargets("wheel")
        });
        let document_id = runtime.document.borrow().GetDocument().RootHandle().Id();
        for target in &mut targets {
            if *target == document_id {
                *target = 0;
            }
        }
        targets.sort_unstable();
        targets.dedup();
        targets.into()
    }
    pub(super) fn BindBlockingWheelInvalidation(&self, bindings: &DOMJavaScriptBindings) {
        let document_root = self
            .0
            .document
            .upgrade()
            .map(|runtime| runtime.document.borrow().GetDocument().RootHandle());
        let owner = self.clone();
        bindings.SetBlockingWheelInvalidation(Rc::new(move |node| {
            if owner.0.IsMainFrame() {
                // EventHandlerRegistry::UpdateEventHandlerInternal changed the
                // blocking wheel target set: the main Document's retained
                // targets are stale.
                let page = owner.0.MainDocumentPage();
                if let Some(page) = &page {
                    page.main.Current().blocking_wheel_targets.borrow_mut().take();
                }
                if page.is_none_or(|page| {
                    Some(page.main.Current().document.borrow().GetDocument().RootHandle()) != document_root
                }) {
                    return;
                }
            }
            let node = node.filter(|node| Some(*node) != document_root.map(|root| root.Id()));
            owner.WithLayoutAndDocument(|layout, document| {
                let target = layout.EventRegistry().EventRegistryLayout(node);
                if let Some(target) = target {
                    layout.Apply(document, layout::mutation::LayoutMutation::EventRegistry(
                        layout::queries::event_registry::EventRegistryMutation::Invalidate {
                            target: &target,
                            blocking_wheel: true,
                        },
                    ));
                }
            });
            // The frame's own Document repaints its registry and asks its
            // frame for an update (PageAnimator::ScheduleVisualUpdate).
            if let (Some(frame), Some(doc)) = (owner.Frame(), owner.Doc()) {
                doc.blocking_wheel_registry_dirty.set(true);
                doc.document.borrow_mut().InvalidatePaint();
                frame.ScheduleVisualUpdate();
            }
        }));
    }
    /// The LocalFrame these owners serve. The main frame (Page::MainFrame)
    /// is served only while its Document is the Page's main Document; a
    /// child frame while it lives.
    pub(super) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        let frame = self.0.Frame()?;
        if frame.IsMainFrame() {
            self.0.MainDocumentPage()?;
        }
        Some(frame)
    }
    /// The frame's LocalFrameView services for these owners: the main
    /// frame's client follows its current Document (FrameClient::For), a
    /// child frame's stays bound to these owners' Document.
    pub(super) fn FrameClient(&self) -> Rc<FrameClient> {
        match self.Frame() {
            Some(frame) if frame.IsMainFrame() => FrameClient::For(&frame),
            Some(_) => Rc::new(FrameClient {
                frame: self.0.frame.clone(),
                document: Some(self.0.document.clone()),
            }),
            None => Rc::new(FrameClient {
                frame: Weak::new(),
                document: None,
            }),
        }
    }
    /// The frame and these owners' Document while it is the frame's
    /// current Document.
    pub(super) fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        self.0.CurrentOwners()
    }
    /// The ScrollingUnit's key for this frame (the main frame's included).
    pub(super) fn FrameIdentity(&self) -> Option<interaction::mutation::InteractionFrameId> {
        Some(self.Frame()?.state.Identity())
    }
    /// The frame's Document and per-document engines, while current.
    pub(super) fn Doc(&self) -> Option<Rc<FrameDocument>> {
        Some(self.CurrentOwners()?.1)
    }
    /// Frame::GetPage, while this frame's Document is still current.
    pub(super) fn Page(&self) -> Option<Rc<PageState>> {
        self.Doc()?;
        self.Frame()?.Page()
    }
    pub(super) fn WithLayout<T>(
        &self,
        query: impl FnOnce(&mut layout::LayoutEngine) -> T,
    ) -> Option<T> {
        // ScrollableArea reads its LayoutBox's node on the document's
        // sequence (LayoutObject::GetNode); the Document is leased unless a
        // caller up the stack is changing it.
        let doc = self.Doc()?;
        let _document_lease = super::LeaseLayoutDocument(&doc.document);
        let result = query(&mut doc.layout.borrow_mut());
        Some(result)
    }
    /// WithLayout for a Layout door call (`Apply` / `Update`): the frame's
    /// Document is borrowed shared for the call-scoped lease Layout reads
    /// its nodes through (LayoutObject::GetNode).
    pub(super) fn WithLayoutAndDocument<T>(
        &self,
        query: impl FnOnce(&mut layout::LayoutEngine, &dom::Document) -> T,
    ) -> Option<T> {
        let doc = self.Doc()?;
        let owner = doc.document.borrow();
        let result = query(&mut doc.layout.borrow_mut(), owner.GetDocument());
        Some(result)
    }
    pub(super) fn FocusedNodeId(&self) -> Option<u64> {
        self.Doc()?
            .interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id)
    }
    /// The frame's ProgrammaticScrollAnimators, owned by the ScrollingUnit.
    pub(super) fn ProgrammaticAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        self.Page()?
            .interaction_engine.Current()
            .Scrolling()
            .FrameAnimators(self.FrameIdentity()?)
    }
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        // The frame's current Document (Doc() resolves only while it is).
        if let (Some(frame), Some(doc)) = (self.Frame(), self.Doc()) {
            frame.SetProgrammaticScrollOffsetInDocument(&doc, node, offset, behavior, source_type);
        }
    }
    /// ScrollableArea::SetScrollOffset on the frame's resident
    /// PaintLayerScrollableArea, then the frame's Document side
    /// (FrameDocument::SetScrollOffset: the scroll event is enqueued on this
    /// frame's own Document, as PaintLayerScrollableArea::UpdateScrollOffset
    /// calls Document::EnqueueScrollEventForNode on its LayoutBox's
    /// Document). Only the frame's invalidation differs.
    pub(super) fn ApplyScroll(&self, mutation: document::ScrollMutation) {
        let Some(doc) = self.Doc() else {
            return;
        };
        // A ProgrammaticScrollAnimator tick may outlive its node: the
        // source animator dies with its ScrollableArea, so an offset
        // for a removed node has no area to apply to.
        if doc
            .document
            .borrow()
            .GetDocument()
            .FindNodeById(mutation.target_node_id)
            .is_none()
        {
            return;
        }
        let Some((frame, _)) = self.CurrentOwners() else {
            return;
        };
        if frame.IsMainFrame() {
            // The local root's scroll runs through the Page, whose
            // lifecycle drains the retained-scroll update queue.
            if let Some(page) = frame.Page() {
                page.SetScrollOffset(mutation);
            }
            return;
        }
        let target = mutation.target_node_id;
        let invalidation = doc.SetScrollOffset(mutation);
        // The child frame repaints through its own document-wide
        // paint invalidation below; only the main frame's lifecycle
        // drains the retained-scroll update queue
        // (PageState::ApplyPendingScrollUpdates), so the child's
        // entry ends here.
        doc.document.DropPendingScrollUpdate(target);
        if invalidation != LifecycleInvalidation::NONE {
            doc.document.borrow_mut().InvalidatePaint();
            frame.ScheduleVisualUpdate();
        }
    }
    pub(super) fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        let (frame, _) = self.CurrentOwners()?;
        if frame.IsMainFrame() {
            // The Page's own mouse autoscroll owner.
            return frame
                .Page()?
                .mouse_autoscroll
                .borrow()
                .upgrade()
                .map(|owner| owner as Rc<dyn ScrollAutoscrollController>);
        }
        let domain = frame.domain.upgrade()?;
        // The Page's AutoscrollController (middle click included).
        let engine = domain.FocusInteraction(frame.state.Identity())?;
        let result = engine
            .PageInputControllers()
            .autoscroll_services
            .borrow()
            .as_ref()
            .cloned();
        result.map(|owner| owner as Rc<dyn ScrollAutoscrollController>)
    }
    pub(super) fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: ScrollDirection,
        granularity: ScrollGranularity,
    ) -> bool {
        let Some((frame, _)) = self.CurrentOwners() else {
            return false;
        };
        // Frame::Parent: the main frame has none to bubble into.
        let Some(parent_frame) = frame.Parent() else {
            return false;
        };
        let Some(domain) = frame.domain.upgrade() else {
            return false;
        };
        let Some(parent) = domain.FocusInteraction(parent_frame.state.Identity()) else {
            return false;
        };
        // EventHandler::BubblingScroll starts in the owner element in the
        // parent frame. The parent's retained manager owns further bubbling.
        parent.BubbleLogicalScroll(
            direction,
            granularity,
            frame.state.Owner().map(|owner| owner.Id()),
        )
    }
    /// EventHandler construction for the frame's current layout viewport:
    /// the ScrollingUnit assembles and keeps the frame's scroll owners; the
    /// Page applies each ScrollEffect they emit at the moment it is emitted.
    pub(super) fn Assemble(&self, engine: &interaction::Interaction<'_>) -> Rc<LocalFrameScrollOwners> {
        // The frame's LocalFrameView services lend the scroll owners its
        // LayoutEngine and frame facts.
        let host = self.FrameClient();
        let owners = self
            .Page()
            .expect("frame scroll owners assemble in a live Page")
            .interaction_engine.Current()
            .Scrolling()
            .AssembleFrameScroll(
                self.FrameIdentity().expect("live frame identity"),
                host,
                self.ScrollEffects(),
            );
        assert!(engine.Bind(interaction::mutation::InteractionBinding::NativeWheelEventHandler {
            scroll: owners.clone(),
            features: interaction::embedder::scroll::MouseWheelFeatures {
                fade_in_scrollbar_when_mouse_wheel_may_begin: cfg!(target_os = "macos"),
                defer_fade_out_scrollbar_until_mouse_wheel_ended: true,
            },
        }));
        owners
    }
    /// The frame's ScrollEffect sink: the frame's scroll owners and its
    /// ProgrammaticScrollAnimators emit each effect where Blink performs it,
    /// and the Page applies it at that moment.
    pub(super) fn ScrollEffects(&self) -> ScrollEffectEmitter {
        let owner = self.clone();
        Rc::new(move |effect| match effect {
            ScrollEffect::SetOffset(mutation) => owner.ApplyScroll(document::ScrollMutation {
                target_node_id: mutation.node_id,
                offset: Offset {
                    x: f64::from(mutation.offset.x()),
                    y: f64::from(mutation.offset.y()),
                },
                scroll_type: mutation.scroll_type,
            }),
            ScrollEffect::ScrollFinished { .. } | ScrollEffect::MarkHoverStateDirty => {
                if let Some(page) = owner.Page() {
                    page.scroll_finished_hover_dirty.set(true);
                }
            }
            ScrollEffect::ProgrammaticScroll {
                node_id,
                offset,
                smooth,
                source_type,
            } => owner.SetProgrammaticScrollOffset(
                node_id,
                Offset {
                    x: f64::from(offset.x()),
                    y: f64::from(offset.y()),
                },
                if smooth {
                    ViewportScrollBehavior::Smooth
                } else {
                    ViewportScrollBehavior::Instant
                },
                source_type,
            ),
            ScrollEffect::RequestAnimationFrame => {
                if let Some(page) = owner.Page() {
                    page.animation_begin_frame_requested.set(true);
                }
            }
            ScrollEffect::AnimationCompleted { .. } => {}
        })
    }
}

/// PaintLayerScrollableArea::ScheduleAnimation's GetChromeClient() check for
/// the frame's ProgrammaticScrollAnimators: the frame accepts while its Page
/// has a BeginFrame source and, for a child frame, only while the animators'
/// Document is still the frame's current one.
impl interaction::embedder::scroll::ProgrammaticScrollFrameHost for FrameClient {
    fn CanScheduleAnimation(&self) -> bool {
        ClientScrollOwner(self)
            .Page()
            .is_some_and(|page| page.has_begin_frame_source.get())
    }
}

/// What a frame's scroll owners borrow from the frame (LocalFrameView /
/// LocalFrame / Page): the frame's live LayoutEngine for one call, and the
/// frame facts and services Blink reads through LocalFrame / Page.
/// Unsupported source owners remain explicit `None`.
impl interaction::embedder::scroll::LocalFrameScrollHost for FrameClient {
    fn WithLayout(&self, query: &mut dyn FnMut(&mut layout::LayoutEngine)) -> bool {
        ClientScrollOwner(self).WithLayout(|layout| query(layout)).is_some()
    }

    fn ScrollAnimatorEnabled(&self) -> bool {
        ClientScrollOwner(self)
            .Page()
            .is_some_and(|state| state.has_begin_frame_source.get())
    }

    fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        let state = ClientScrollOwner(self).Page()?;
        Some(state.compositor_executor.TimeTicks(std::time::Instant::now()))
    }

    fn ProgrammaticScrollAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        ClientScrollOwner(self).ProgrammaticAnimators()
    }

    fn FocusedNodeId(&self) -> Option<u64> {
        ClientScrollOwner(self).FocusedNodeId()
    }

    fn MousePressed(&self) -> bool {
        // EventHandler::MousePressed: the frame's MouseEventManager.
        ClientInteraction(self)
            .is_some_and(|interaction| interaction.SourceInputOwners().mouse.MousePressed())
    }

    fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: ScrollDirection,
        granularity: ScrollGranularity,
    ) -> bool {
        ClientScrollOwner(self).BubbleLogicalScrollInParentFrame(direction, granularity)
    }

    fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        ClientScrollOwner(self).AutoscrollController()
    }

    fn KeyboardEventManager(
        &self,
    ) -> Option<Rc<dyn interaction::embedder::scroll::ScrollKeyboardEventManager>> {
        // EventHandler's KeyboardEventManager of the frame.
        let interaction = ClientInteraction(self)?;
        let keyboard = interaction.SourceInputOwners().keyboard.clone();
        Some(keyboard)
    }
}

/// The scroll owners `client` serves: the main frame's (while its Document
/// is the Page's main Document) or the child frame's bound Document's.
pub(super) fn ClientScrollOwner(client: &FrameClient) -> InteractionScrollOwner {
    match &client.document {
        // The main frame's client follows its current Document.
        None => InteractionScrollOwner::MainFromWeak(
            &client.Page().map_or_else(Weak::new, |page| Rc::downgrade(&page)),
        ),
        Some(runtime) => InteractionScrollOwner(FrameDocumentRef {
            frame: client.frame.clone(),
            document: runtime.clone(),
        }),
    }
}

/// The frame's Interaction (its EventHandler managers), the main frame's
/// included.
pub(super) fn ClientInteraction(client: &FrameClient) -> Option<interaction::Interaction<'static>> {
    let frame = client.Frame()?;
    frame.Tree()?.FocusInteraction(frame.state.Identity())
}

/// The child frame's handle on the scroll owners its ScrollingUnit entry
/// keeps, and the MouseEventManager state they were bound to.
pub(super) struct ChildInteractionScroll {
    owners: Rc<LocalFrameScrollOwners>,
    mouse: Weak<interaction::embedder::event_handler::MouseEventManagerState>,
}
impl FrameDocument {
    pub(super) fn ScrollableContainerForNode(
        &self,
        node_id: u64,
    ) -> Option<foundation::CompositorElementId> {
        self.interaction_scroll
            .borrow()
            .as_ref()?
            .owners
            .ScrollableContainerForNode(node_id)
    }
    pub(super) fn EnsureInteractionScrollOwners(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        engine: &interaction::Interaction<'_>,
    ) {
        if !frame.IsCurrentRuntime(self) {
            return;
        }
        if let Some(domain) = frame.domain.upgrade() {
            if let Some(parent) = domain.Frame(frame.parent) {
                let parent_runtime = parent.runtime.borrow().clone();
                let parent_input = domain.FocusInteraction(parent.state.Identity());
                if let (Some(runtime), Some(engine)) = (parent_runtime, parent_input) {
                    runtime.EnsureInteractionScrollOwners(&parent, &engine);
                }
            }
        }
        let identity = {
            let _document_lease = super::LeaseLayoutDocument(&self.document);
            let identity = self
                .layout
                .borrow()
                .Query().LayoutViewportLogicalScrollArea()
                .map(|area| area.Identity());
            identity
        };
        let Some(identity) = identity else {
            return;
        };
        if self
            .interaction_scroll
            .borrow()
            .as_ref()
            .is_some_and(|scroll| {
                scroll.owners.LayoutViewportIdentity() == identity
                    && scroll
                        .mouse
                        .upgrade()
                        .is_some_and(|mouse| Rc::ptr_eq(&mouse, &engine.SourceInputOwners().mouse))
            })
        {
            return;
        }
        let owner = InteractionScrollOwner::new(frame, self);
        if let Some(page) = owner.Page() {
            let input = engine.PageInputControllers();
            let autoscroll = input
                .autoscroll_services
                .borrow_mut()
                .get_or_insert_with(|| {
                    interaction::embedder::event_handler::PageMouseAutoscroll::new(
                        input.autoscroll_controller.clone(),
                        Rc::new(super::mouse_autoscroll::PageAutoscrollStop(Rc::downgrade(
                            &page,
                        ))),
                    )
                })
                .clone();
            // Page::GetAutoscrollController() for LayoutObject::
            // WillBeDestroyed (layout_object.cc:4086-4091) on this frame's
            // LayoutObjects.
            self.layout.borrow_mut().Apply(self.document.borrow().GetDocument(), layout::mutation::LayoutMutation::Scroll(
                layout::mutation::ScrollMutation::SetAutoscrollController(autoscroll),
            ));
        }
        let owners = owner.Assemble(engine);
        *self.interaction_scroll.borrow_mut() = Some(ChildInteractionScroll {
            owners,
            mouse: Rc::downgrade(&engine.SourceInputOwners().mouse),
        });
    }
}
impl FrameTree {
    pub(super) fn HasBlockingWheelListener(&self) -> bool {
        self.frames.borrow().values().any(|frame| {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                return false;
            };
            runtime
                .Window()
                .is_some_and(|window| {
                    window
                        .web_api
                        .DOMBindings()
                        .borrow()
                        .HasBlockingListener("wheel")
                })
        })
    }
    pub(super) fn BlockingWheelListenerTargets(&self) -> (Vec<(u64, Vec<u64>)>, bool) {
        let mut selected = Vec::new();
        let mut pending = false;
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let window = runtime.Window();
            let Some(window) = window else { continue };
            let targets = window
                .web_api
                .DOMBindings()
                .borrow()
                .BlockingListenerTargets("wheel");
            if targets.is_empty() {
                continue;
            }
            pending |= runtime.blocking_wheel_registry_dirty.get();
            selected.push((frame.state.Identity(), targets));
        }
        (selected, pending)
    }
    pub(super) fn ReflectCompositorScrollElement(
        &self,
        element: foundation::CompositorElementId,
        offset: Offset,
        source_type: interaction::embedder::scroll::ScrollSourceType,
    ) -> Option<u64> {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            // Child-frame property nodes enter the same cc tree in their
            // Layout coordinate space, so the impl offset already matches the
            // resolved child Layout owner and must not be scaled a second time.
            let update =
                runtime
                    .layout
                    .borrow_mut()
                    .ScrollMut()
                    .DidCompositorScroll(element, offset, source_type);
            if let Some(update) = update {
                // The child's resident area, the offset's only owner, moved;
                // ScrollableArea::DidCompositorScroll enqueues the scroll
                // event on the child's own Document
                // (core/scroll/scrollable_area.cc ->
                // Document::EnqueueScrollEventForNode).
                if update.before != update.offset {
                    runtime
                        
                        .document
                        .EnqueueScrollEventForScroller(update.target_node_id);
                    runtime.compositor_scroll_pending.set(true);
                }
                return Some(update.target_node_id);
            }
        }
        None
    }
    pub(super) fn CommitCompositorScrollOffsets(&self) {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            if runtime.compositor_scroll_pending.replace(false) {
                runtime.document.borrow_mut().InvalidatePaint();
                frame.ScheduleVisualUpdate();
            }
        }
    }
    pub(super) fn UpdateCompositorScrollbarsHiddenElement(
        &self,
        element: foundation::CompositorElementId,
        hidden: bool,
    ) -> bool {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let target = {
                let _document_lease = super::LeaseLayoutDocument(&runtime.document);
                let target = runtime
                    .layout
                    .borrow()
                    .Query().CompositorScrollArea(element)
                    .map(|area| area.target_node_id);
                target
            };
            let Some(target) = target else {
                continue;
            };
            let changed = !runtime
                .layout
                .borrow_mut()
                .Apply(runtime.document.borrow().GetDocument(), layout::mutation::LayoutMutation::Scroll(
                    layout::mutation::ScrollMutation::UpdateScrollbarsHiddenIfOverlay {
                        node_id: target,
                        hidden,
                    },
                ))
                .is_empty();
            if changed {
                runtime.document.borrow_mut().InvalidatePaint();
                frame.ScheduleVisualUpdate();
            }
            return changed;
        }
        false
    }
    pub(super) fn InvalidateCompositorScrollbarElement(
        &self,
        element: foundation::CompositorElementId,
    ) -> bool {
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let target = {
                let _document_lease = super::LeaseLayoutDocument(&runtime.document);
                let target = runtime.layout.borrow().Query().CompositorScrollbarOwner(element);
                target
            };
            let Some(target) = target else {
                continue;
            };
            if runtime.document.borrow_mut().InvalidatePaintForNode(target) {
                frame.ScheduleVisualUpdate();
            }
            return true;
        }
        false
    }
    pub(super) fn TickInteractionScroll(&self, frame_time: std::time::Instant) {
        // Snapshot Frame identities, never their Layout/DOM trees. Animator
        // callbacks may navigate or detach a frame during offset application.
        let frames = self.frames.borrow().values().cloned().collect::<Vec<_>>();
        for frame in frames {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            let owners = runtime
                .interaction_scroll
                .borrow()
                .as_ref()
                .map(|scroll| scroll.owners.clone());
            let Some(owners) = owners else {
                continue;
            };
            let Some(page) = frame.Page() else {
                continue;
            };
            let now = page.compositor_executor.TimeTicks(frame_time);
            if owners.TickAnimations(now) {
                page.animation_begin_frame_requested.set(true);
            }
        }
    }
}
