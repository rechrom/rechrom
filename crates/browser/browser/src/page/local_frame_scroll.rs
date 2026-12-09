//! A frame's Document-side scroll routing, its EventHandlerRegistry's
//! rendering notifications and the compositor → main scroll reflection. The
//! frame's ScrollManager, ScrollAnimators and ProgrammaticScrollAnimators
//! live in Interaction (its ScrollingUnit) and reach the frame only through
//! its doors (`FrameHost::SetScrollOffset`, `FrameHost::DidScroll`, the
//! FrameScheduler).
use super::local_frame::FrameTree;
use super::*;

impl FrameDocument {
    /// EventHandlerRegistry::NotifyHandlersChanged for this Document's
    /// frame (event_handler_registry.cc:223-310): a blocking wheel target
    /// set change marks the target's LayoutObject
    /// (LayoutObject::MarkBlockingWheelEventHandlerChanged; the LayoutView
    /// for the Window and the Document) and asks the frame for a visual
    /// update. The registry is the frame's (LocalFrame::
    /// GetEventHandlerRegistry); EventTarget::AddedEventListener /
    /// RemovedEventListener of the Window's bindings update it directly
    /// (core/dom/events/event_target.cc), nothing mirrors it.
    pub(super) fn BindEventHandlerRegistry(self: &Rc<Self>) {
        let document = Rc::downgrade(self);
        let document_root = self.document.borrow().GetDocument().RootHandle().Id();
        self.event_handler_registry
            .SetBlockingWheelInvalidation(Rc::new(move |node| {
                let Some(doc) = document.upgrade() else {
                    return;
                };
                let node = node.filter(|node| *node != document_root);
                {
                    let owner = doc.document.borrow();
                    let mut layout = doc.layout.borrow_mut();
                    let target = layout.EventRegistry().EventRegistryLayout(node);
                    if let Some(target) = target {
                        layout.Apply(
                            owner.GetDocument(),
                            layout::mutation::LayoutMutation::EventRegistry(
                                layout::queries::event_registry::EventRegistryMutation::Invalidate {
                                    target: &target,
                                    blocking_wheel: true,
                                },
                            ),
                        );
                    }
                }
                // The frame's own Document repaints its registry and asks
                // its frame for an update (PageAnimator::ScheduleVisualUpdate).
                if let Some(frame) = doc.CurrentFrame() {
                    doc.document.borrow_mut().InvalidatePaint();
                    frame.ScheduleVisualUpdate();
                }
            }));
    }
    /// EventHandlerTargets(kWheelEventBlocking) of the frame's registry as
    /// this Document's node identities: the set PrePaint reads for its
    /// hit-test data (pre_paint_tree_walk.cc:215-252), retained by the
    /// registry between listener changes.
    pub(super) fn BlockingWheelEventHandlerTargets(&self) -> Arc<[u64]> {
        let document_id = self.document.borrow().GetDocument().RootHandle().Id();
        self.event_handler_registry
            .BlockingWheelEventHandlerTargets(document_id)
    }
    /// A programmatic scroll of `node` in this Document, routed to its frame
    /// while it is the frame's current Document (ScrollableArea::
    /// SetScrollOffset through the area's ProgrammaticScrollAnimator).
    pub(super) fn SetProgrammaticScrollOffset(
        self: &Rc<Self>,
        node: u64,
        offset: Offset,
        behavior: ViewportScrollBehavior,
        source_type: compositor_values::scroll_source_type::ScrollSourceType,
    ) {
        if let Some(frame) = self.CurrentFrame() {
            frame.SetProgrammaticScrollOffsetInDocument(self, node, offset, behavior, source_type);
        }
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
