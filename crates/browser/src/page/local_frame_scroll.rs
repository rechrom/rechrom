//! Frame-owned ScrollManager assembly. Layout queries borrow the original
//! LocalFrameView/LayoutObject owners; input and animator state stays attached
//! to the corresponding document runtime (scroll_manager.cc:201-342).
use super::local_frame::{LocalFrame, LocalFrameDomain, LocalFrameRuntime};
use super::*;
use interaction::embedder::scroll::LocalFrameScrollOwners;
use interaction::embedder::scroll::{
    ScrollAutoscrollController, ScrollDirection, ScrollEffect, ScrollEffectEmitter,
    ScrollGranularity,
};
use interaction::embedder::scroll::ProgrammaticScrollAnimatorRegistry;

#[derive(Clone)]
pub(super) enum InteractionScrollOwner {
    Root(Weak<PageState>),
    Child {
        frame: Weak<LocalFrame>,
        runtime: Weak<LocalFrameRuntime>,
    },
}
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
    pub(super) fn BlockingWheelTargets(&self) -> Arc<[u64]> {
        let (mut targets, document) = match self {
            Self::Root(page) => {
                let Some(page) = page.upgrade() else {
                    return Arc::from([]);
                };
                let bindings = page.bindings.borrow().upgrade();
                let bindings_key = bindings
                    .as_ref()
                    .map_or(0, |bindings| Rc::as_ptr(bindings) as *const () as usize);
                let document_id = page.document.borrow().GetDocument().RootHandle().Id();
                if let Some(cached) = page.blocking_wheel_targets.borrow().as_ref() {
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
                    && page.blocking_wheel_invalidation_bindings.get() == bindings_key
                {
                    *page.blocking_wheel_targets.borrow_mut() = Some(BlockingWheelTargetsCache {
                        bindings: bindings_key,
                        document: document_id,
                        targets: targets.clone(),
                    });
                }
                return targets;
            }
            Self::Child { .. } => {
                let Some((frame, runtime)) = self.ChildOwners() else {
                    return Arc::from([]);
                };
                let window = frame
                    .navigation
                    .borrow()
                    .window
                    .clone()
                    .filter(|window| Rc::ptr_eq(&window.document, &runtime.document));
                let targets = window.map_or_else(Vec::new, |window| {
                    window
                        .web_api
                        .DOMBindings()
                        .borrow()
                        .BlockingListenerTargets("wheel")
                });
                (targets, runtime.document.clone())
            }
        };
        let document_id = document.borrow().GetDocument().RootHandle().Id();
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
        let document_root = match self {
            Self::Root(page) => page
                .upgrade()
                .map(|page| page.document.borrow().GetDocument().RootHandle()),
            Self::Child { runtime, .. } => runtime
                .upgrade()
                .map(|runtime| runtime.document.borrow().GetDocument().RootHandle()),
        };
        let owner = self.clone();
        bindings.SetBlockingWheelInvalidation(Rc::new(move |node| {
            if let Self::Root(page) = &owner {
                // EventHandlerRegistry::UpdateEventHandlerInternal changed the
                // blocking wheel target set: the retained targets are stale.
                if let Some(page) = page.upgrade() {
                    page.blocking_wheel_targets.borrow_mut().take();
                }
                if page.upgrade().is_none_or(|page| {
                    Some(page.document.borrow().GetDocument().RootHandle()) != document_root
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
            match &owner {
                Self::Root(page) => {
                    if let Some(page) = page.upgrade() {
                        page.blocking_wheel_registry_dirty.set(true);
                        page.document.borrow_mut().InvalidatePaint();
                        page.dirty.set(true);
                        page.scroll_only.set(false);
                    }
                }
                Self::Child { .. } => {
                    if let Some((frame, runtime)) = owner.ChildOwners() {
                        runtime.blocking_wheel_registry_dirty.set(true);
                        runtime.document.borrow_mut().InvalidatePaint();
                        frame.MarkNavigationDirty();
                    }
                }
            }
        }));
    }
    pub(super) fn ChildOwners(&self) -> Option<(Rc<LocalFrame>, Rc<LocalFrameRuntime>)> {
        let Self::Child { frame, runtime } = self else {
            return None;
        };
        let (frame, runtime) = (frame.upgrade()?, runtime.upgrade()?);
        frame.IsCurrentRuntime(&runtime).then_some((frame, runtime))
    }
    /// The ScrollingUnit's key for this frame: None for the root frame.
    pub(super) fn FrameIdentity(&self) -> Option<interaction::mutation::InteractionFrameId> {
        match self {
            Self::Root(_) => None,
            Self::Child { frame, .. } => frame.upgrade().map(|frame| frame.state.Identity()),
        }
    }
    pub(super) fn Page(&self) -> Option<Rc<PageState>> {
        match self {
            Self::Root(page) => page.upgrade(),
            Self::Child { .. } => self.ChildOwners()?.0.domain.upgrade()?.page.upgrade(),
        }
    }
    pub(super) fn WithLayout<T>(
        &self,
        query: impl FnOnce(&mut layout::LayoutEngine) -> T,
    ) -> Option<T> {
        // ScrollableArea reads its LayoutBox's node on the document's
        // sequence (LayoutObject::GetNode); the Document is leased unless a
        // caller up the stack is changing it.
        match self {
            Self::Root(page) => {
                let page = page.upgrade()?;
                let _document_lease = super::LeaseLayoutDocument(&page.document);
                let result = query(&mut page.layout_engine.borrow_mut());
                Some(result)
            }
            Self::Child { .. } => {
                let (_, runtime) = self.ChildOwners()?;
                let _document_lease = super::LeaseLayoutDocument(&runtime.document);
                let result = query(&mut runtime.layout.borrow_mut());
                Some(result)
            }
        }
    }
    /// WithLayout for a Layout door call (`Apply` / `Update`): the frame's
    /// Document is borrowed shared for the call-scoped lease Layout reads
    /// its nodes through (LayoutObject::GetNode).
    pub(super) fn WithLayoutAndDocument<T>(
        &self,
        query: impl FnOnce(&mut layout::LayoutEngine, &dom::Document) -> T,
    ) -> Option<T> {
        match self {
            Self::Root(page) => {
                let page = page.upgrade()?;
                let owner = page.document.borrow();
                let result = query(&mut page.layout_engine.borrow_mut(), owner.GetDocument());
                Some(result)
            }
            Self::Child { .. } => {
                let (_, runtime) = self.ChildOwners()?;
                let owner = runtime.document.borrow();
                let result = query(&mut runtime.layout.borrow_mut(), owner.GetDocument());
                Some(result)
            }
        }
    }
    pub(super) fn FocusedNodeId(&self) -> Option<u64> {
        match self {
            Self::Root(page) => page.upgrade()?.interaction.borrow().focused_element.map(dom::Element::Id),
            Self::Child { .. } => {
                self.ChildOwners()?
                    .1
                    .interaction_state
                    .borrow()
                    .focused_element
                    .map(dom::Element::Id)
            }
        }
    }
    pub(super) fn WithProgrammaticAnimations<T>(
        &self,
        query: impl FnOnce(&ProgrammaticScrollAnimatorRegistry) -> T,
    ) -> Option<T> {
        match self {
            Self::Root(page) => Some(query(&page.upgrade()?.ProgrammaticAnimations())),
            Self::Child { .. } => {
                let animators = self.ChildOwners()?.0.ProgrammaticAnimations()?;
                Some(query(&animators))
            }
        }
    }
    /// The frame's ProgrammaticScrollAnimators, owned by the ScrollingUnit.
    pub(super) fn ProgrammaticAnimators(&self) -> Option<Rc<ProgrammaticScrollAnimatorRegistry>> {
        match self {
            Self::Root(page) => Some(page.upgrade()?.ProgrammaticAnimations()),
            Self::Child { .. } => self.ChildOwners()?.0.ProgrammaticAnimations(),
        }
    }
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        match self {
            Self::Root(page) => {
                if let Some(page) = page.upgrade() {
                    page.SetProgrammaticScrollOffset(node, offset, behavior, source_type);
                }
            }
            Self::Child { .. } => {
                if let Some((frame, runtime)) = self.ChildOwners() {
                    frame.SetProgrammaticScrollOffset(
                        &runtime,
                        node,
                        offset,
                        behavior,
                        source_type,
                    );
                }
            }
        }
    }
    pub(super) fn ApplyScroll(&self, mutation: document::ScrollMutation) {
        match self {
            Self::Root(page) => {
                let Some(page) = page.upgrade() else {
                    return;
                };
                // A ProgrammaticScrollAnimator tick may outlive its node: the
                // source animator dies with its ScrollableArea, so an offset
                // for a removed node has no area to apply to.
                if page
                    .document
                    .borrow()
                    .GetDocument()
                    .FindNodeById(mutation.target_node_id)
                    .is_none()
                {
                    return;
                }
                page.SetScrollOffset(mutation);
            }
            Self::Child { .. } => {
                let Some((frame, runtime)) = self.ChildOwners() else {
                    return;
                };
                // ScrollableArea::SetScrollOffset on the child document's
                // resident PaintLayerScrollableArea, the offset's only owner.
                let before = runtime.layout.borrow_mut().ScrollMut().SetScrollOffset(
                    mutation.target_node_id,
                    mutation.offset,
                    mutation.scroll_type,
                );
                if before.is_some_and(|before| before != mutation.offset) {
                    runtime.document.borrow_mut().InvalidatePaint();
                    frame.MarkNavigationDirty();
                }
            }
        }
    }
    pub(super) fn AutoscrollController(&self) -> Option<Rc<dyn ScrollAutoscrollController>> {
        match self {
            Self::Root(page) => page
                .upgrade()?
                .mouse_autoscroll
                .borrow()
                .upgrade()
                .map(|owner| owner as Rc<dyn ScrollAutoscrollController>),
            Self::Child { .. } => {
                let (frame, _) = self.ChildOwners()?;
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
        }
    }
    pub(super) fn BubbleLogicalScrollInParentFrame(
        &self,
        direction: ScrollDirection,
        granularity: ScrollGranularity,
    ) -> bool {
        let Some((frame, _)) = self.ChildOwners() else {
            return false;
        };
        let Some(domain) = frame.domain.upgrade() else {
            return false;
        };
        let Some(parent) = domain.FocusInteraction(frame.parent) else {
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
        let host = Rc::new(PageInteractionScrollHost {
            owner: self.clone(),
            mouse: engine.SourceInputOwners().mouse.clone(),
            keyboard: engine.SourceInputOwners().keyboard.clone(),
        });
        let owners = self
            .Page()
            .expect("frame scroll owners assemble in a live Page")
            .interaction_engine
            .Scrolling()
            .AssembleFrameScroll(self.FrameIdentity(), host, self.ScrollEffects());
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
/// the frame's ProgrammaticScrollAnimators: the root frame accepts while its
/// Page has a BeginFrame source; a child frame additionally only while the
/// animators' document is still the frame's current runtime.
impl interaction::embedder::scroll::ProgrammaticScrollFrameHost
    for InteractionScrollOwner
{
    fn CanScheduleAnimation(&self) -> bool {
        self.Page()
            .is_some_and(|page| page.has_begin_frame_source.get())
    }
}

/// The child frame's handle on the scroll owners its ScrollingUnit entry
/// keeps, and the MouseEventManager state they were bound to.
pub(super) struct ChildInteractionScroll {
    owners: Rc<LocalFrameScrollOwners>,
    mouse: Weak<interaction::embedder::event_handler::MouseEventManagerState>,
}
impl LocalFrameRuntime {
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
    pub(super) fn UserScrollAnimationTarget(
        &self,
        area_identity: usize,
    ) -> Option<foundation::gfx::Vector2dF> {
        self.interaction_scroll
            .borrow()
            .as_ref()?
            .owners
            .Animators()
            .Get(area_identity)?
            .Snapshot()
            .desired_target_offset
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
        let owner = InteractionScrollOwner::Child {
            frame: Rc::downgrade(frame),
            runtime: Rc::downgrade(self),
        };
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
impl LocalFrameDomain {
    pub(super) fn HasBlockingWheelListener(&self) -> bool {
        self.frames.borrow().values().any(|frame| {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                return false;
            };
            frame
                .navigation
                .borrow()
                .window
                .as_ref()
                .filter(|window| Rc::ptr_eq(&window.document, &runtime.document))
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
            let window = frame
                .navigation
                .borrow()
                .window
                .clone()
                .filter(|window| Rc::ptr_eq(&window.document, &runtime.document));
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
                // The child's resident area, the offset's only owner, moved.
                if update.before != update.offset {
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
                frame.MarkNavigationDirty();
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
                frame.MarkNavigationDirty();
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
                frame.MarkNavigationDirty();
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
            let Some(page) = self.page.upgrade() else {
                continue;
            };
            let now = page.compositor_executor.TimeTicks(frame_time);
            if owners.TickAnimations(now) {
                page.animation_begin_frame_requested.set(true);
            }
        }
    }
}
