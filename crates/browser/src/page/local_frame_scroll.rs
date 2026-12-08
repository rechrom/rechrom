//! A frame's Document-side scroll routing and the compositor → main scroll
//! reflection. The frame's ScrollManager, ScrollAnimators and
//! ProgrammaticScrollAnimators live in Interaction (its ScrollingUnit) and
//! reach the frame only through its doors (`FrameHost::SetScrollOffset`,
//! `FrameHost::DidScroll`, the FrameScheduler).
/// One frame and the Document a scroll owner was bound for (Blink: the
/// LocalFrame and Document a ScrollableArea belongs to); the main frame and
/// an iframe alike.
#[derive(Clone)]
pub(super) struct FrameDocumentRef {
    pub(crate) frame: Weak<LocalFrame>,
    pub(crate) document: Weak<FrameDocument>,
}

#[allow(non_snake_case)]
impl FrameDocumentRef {
    pub(crate) fn new(frame: &Rc<LocalFrame>, document: &Rc<FrameDocument>) -> Self {
        Self {
            frame: Rc::downgrade(frame),
            document: Rc::downgrade(document),
        }
    }
    /// The Page's main frame bound to its current Document.
    pub(crate) fn Main(page: &PageState) -> Self {
        Self {
            frame: Rc::downgrade(&page.FrameTree().main_frame),
            document: Rc::downgrade(&page.MainDocument()),
        }
    }
    pub(crate) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    /// The frame and its bound Document while that Document is current.
    pub(crate) fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        let document = self.document.upgrade()?;
        Some((document.CurrentFrame()?, document))
    }
}
use super::local_frame::{LocalFrame, FrameTree};
use super::*;
/// One frame's Document-side scroll routing, the main frame's included: its
/// Window bindings' blocking wheel targets (EventHandlerRegistry, still on
/// the Document until the registry moves to Interaction), its layout lends
/// and the routing of a frame's programmatic scroll and Layout scroll result
/// to the frame's owners. The scroll owners themselves (ScrollManager,
/// ScrollAnimators, ProgrammaticScrollAnimators) are Interaction's.
#[derive(Clone)]
pub(super) struct InteractionScrollOwner(FrameDocumentRef);
/// A frame Document's blocking wheel targets for one bindings owner and one
/// Document identity. Blink's EventHandlerRegistry keeps its target set
/// between listener changes and recomputes nothing per frame
/// (event_handler_registry.cc:128-170, 207-244).
pub(super) struct BlockingWheelTargetsCache {
    bindings: usize,
    document: u64,
    targets: Arc<[u64]>,
}

impl FrameDocument {
    /// The Document's Window bindings (its EventHandlerRegistry) connect to
    /// `frame`'s scroll owners: their blocking wheel registry changes
    /// invalidate this Document's retained targets and its LayoutView
    /// registry. The same step for the main frame and an iframe.
    pub(super) fn ConnectDOMBindings(
        self: &Rc<Self>,
        frame: &Rc<LocalFrame>,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    ) {
        *self.bindings.borrow_mut() = Rc::downgrade(bindings);
        self.blocking_wheel_targets.borrow_mut().take();
        InteractionScrollOwner::new(frame, self).BindBlockingWheelInvalidation(&bindings.borrow());
        self.blocking_wheel_invalidation_bindings
            .set(Rc::as_ptr(bindings) as *const () as usize);
    }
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
    /// EventHandlerRegistry's blocking wheel targets of the frame's Window
    /// bindings, retained on its Document while the bindings' registry
    /// invalidation reaches that Document (`ConnectDOMBindings`).
    pub(super) fn BlockingWheelTargets(&self) -> Arc<[u64]> {
        let Some((_, runtime)) = self.CurrentOwners() else {
            return Arc::from([]);
        };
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
        // Only bindings whose registry invalidation reaches this Document
        // may retain their targets across frames.
        if bindings_key != 0 && runtime.blocking_wheel_invalidation_bindings.get() == bindings_key {
            *runtime.blocking_wheel_targets.borrow_mut() = Some(BlockingWheelTargetsCache {
                bindings: bindings_key,
                document: document_id,
                targets: targets.clone(),
            });
        }
        targets
    }
    pub(super) fn BindBlockingWheelInvalidation(&self, bindings: &DOMJavaScriptBindings) {
        let document_root = self
            .0
            .document
            .upgrade()
            .map(|runtime| runtime.document.borrow().GetDocument().RootHandle());
        let owner = self.clone();
        bindings.SetBlockingWheelInvalidation(Rc::new(move |node| {
            // EventHandlerRegistry::UpdateEventHandlerInternal changed the
            // blocking wheel target set: the bound Document's retained
            // targets are stale, current or not.
            if let Some(runtime) = owner.0.document.upgrade() {
                runtime.blocking_wheel_targets.borrow_mut().take();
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
                doc.document.borrow_mut().InvalidatePaint();
                frame.ScheduleVisualUpdate();
            }
        }));
    }
    /// The LocalFrame these owners serve, while it lives.
    pub(super) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.0.Frame()
    }
    /// The frame and these owners' Document while it is the frame's
    /// current Document.
    pub(super) fn CurrentOwners(&self) -> Option<(Rc<LocalFrame>, Rc<FrameDocument>)> {
        self.0.CurrentOwners()
    }
    /// The frame's Document and per-document engines, while current.
    pub(super) fn Doc(&self) -> Option<Rc<FrameDocument>> {
        Some(self.CurrentOwners()?.1)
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
    /// Route Layout's ScrollRectToVisible result to the frame's owners
    /// (LocalFrame::ApplyNativeScrollResult, the same for every frame).
    pub(super) fn ApplyNativeScrollResult(&self, result: layout::values::NativeScrollResult) {
        let Some((frame, runtime)) = self.CurrentOwners() else {
            return;
        };
        frame.ApplyNativeScrollResult(&runtime, result);
    }
}

impl FrameTree {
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
}
