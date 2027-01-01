//! A frame's Document-side scroll routing, its EventHandlerRegistry's
//! rendering notifications and the compositor → main scroll reflection. The
//! frame's ScrollManager, ScrollAnimators and ProgrammaticScrollAnimators
//! live in Interaction (its ScrollingUnit) and reach the frame only through
//! its doors (`FrameMutation::ScrollOffset`, `LocalFrame::ApplyNativeScrollResult`, the
//! FrameScheduler).
use super::local_frame::FrameTree;
use super::*;

impl FrameDocument {
    /// EventHandlerRegistry::NotifyHandlersChanged for targets of this
    /// Document (event_handler_registry.cc:223-310, GetLocalFrameForTarget:
    /// the target's own frame): a blocking wheel target set change marks
    /// the target's LayoutObject
    /// (LayoutObject::MarkBlockingWheelEventHandlerChanged; the LayoutView
    /// for the Window and the Document) and asks the frame for a visual
    /// update. `registry` is the local root's (LocalFrame::
    /// GetEventHandlerRegistry), shared by every frame of the Page;
    /// EventTarget::AddedEventListener / RemovedEventListener of the
    /// Window's bindings update it directly (core/dom/events/
    /// event_target.cc), nothing mirrors it.
    pub(super) fn BindEventHandlerRegistry(
        self: &Rc<Self>,
        registry: &interaction::events::EventHandlerRegistryTargets,
    ) {
        let document = Rc::downgrade(self);
        let document_handle = self.engines.document.borrow().GetDocument().RootHandle();
        let document_root = document_handle.Id();
        registry
            .SetBlockingWheelInvalidation(document_handle, Rc::new(move |node| {
                let Some(doc) = document.upgrade() else {
                    return;
                };
                let node = node.filter(|node| *node != document_root);
                {
                    let owner = doc.engines.document.borrow();
                    let mut layout = doc.Layout().borrow_mut();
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
                    doc.engines.document.borrow_mut().InvalidatePaint();
                    frame.ScheduleVisualUpdate();
                }
            }));
    }
    /// EventHandlerTargets(kWheelEventBlocking) of the local root's registry
    /// (LocalFrame::GetEventHandlerRegistry) as this Document's node
    /// identities: the set PrePaint reads for this frame's hit-test data
    /// (pre_paint_tree_walk.cc:215-252 checks the frame's own nodes and
    /// DomWindow against the shared set), retained by the registry between
    /// listener changes. Other frames' targets are theirs.
    pub(super) fn BlockingWheelEventHandlerTargets(&self) -> Arc<[u64]> {
        let Some(registry) = self.Frame().and_then(|frame| frame.GetEventHandlerRegistry()) else {
            return Vec::new().into();
        };
        let document = self.engines.document.borrow().GetDocument().RootHandle();
        registry.BlockingWheelEventHandlerTargets(document)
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
                    .Layout()
                    .borrow_mut()
                    .ScrollMut()
                    .DidCompositorScroll(element, offset, source_type);
            // paint_layer_scrollable_area.cc:478-482 (see
            // FrameDocument::UpdateCompositorScrollOffsets).
            runtime.UpdateCompositorScrollOffsets();
            if let Some(update) = update {
                // The child's resident area, the offset's only owner, moved;
                // ScrollableArea::DidCompositorScroll enqueues the scroll
                // event on the child's own Document
                // (core/scroll/scrollable_area.cc ->
                // Document::EnqueueScrollEventForNode).
                if update.before != update.offset {
                    runtime.engines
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
                runtime.engines.document.borrow_mut().InvalidatePaint();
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
                let _document_lease = super::LeaseLayoutDocument(&runtime.engines.document);
                let target = runtime
                    .Layout()
                    .borrow()
                    .Query().CompositorScrollArea(element)
                    .map(|area| area.target_node_id);
                target
            };
            let Some(target) = target else {
                continue;
            };
            let changed = !runtime
                .Layout()
                .borrow_mut()
                .Apply(runtime.engines.document.borrow().GetDocument(), layout::mutation::LayoutMutation::Scroll(
                    layout::mutation::ScrollMutation::UpdateScrollbarsHiddenIfOverlay {
                        node_id: target,
                        hidden,
                    },
                ))
                .is_empty();
            if changed {
                runtime.engines.document.borrow_mut().InvalidatePaint();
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
                let _document_lease = super::LeaseLayoutDocument(&runtime.engines.document);
                let target = runtime.Layout().borrow().Query().CompositorScrollbarOwner(element);
                target
            };
            let Some(target) = target else {
                continue;
            };
            if runtime.engines.document.borrow_mut().InvalidatePaintForNode(target) {
                frame.ScheduleVisualUpdate();
            }
            return true;
        }
        false
    }
}
