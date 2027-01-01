//! A frame's Document-side scroll routing, its EventHandlerRegistry's
//! rendering notifications and the compositor → main scroll reflection. The
//! frame's ScrollManager, ScrollAnimators and ProgrammaticScrollAnimators
//! live in Interaction (its ScrollingUnit) and reach the frame only through
//! its doors (`FrameMutation::ScrollOffset`, `LocalFrame::ApplyNativeScrollResult`, the
//! FrameScheduler).
use super::local_frame::LocalFrame;
use super::*;

impl DocumentEngines {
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
        &self,
        registry: &interaction::events::EventHandlerRegistryTargets,
    ) {
        let document = self.downgrade();
        let document_handle = self.document.borrow().GetDocument().RootHandle();
        let document_root = document_handle.Id();
        registry
            .SetBlockingWheelInvalidation(document_handle, Rc::new(move |node| {
                let Some(doc) = document.upgrade() else {
                    return;
                };
                let node = node.filter(|node| *node != document_root);
                {
                    let owner = doc.document.borrow();
                    let mut layout = doc.Layout().borrow_mut();
                    let target = layout.Query().events.EventRegistryLayout(node);
                    if let Some(target) = target {
                        layout.UpdateFrame(layout::mutation::FrameUpdate::Input(
                            owner.GetDocument(),
                            layout::mutation::LayoutMutation::EventRegistry(
                                layout::queries::event_registry::EventRegistryMutation::Invalidate {
                                    target: &target,
                                    blocking_wheel: true,
                                },
                            ),
                        ));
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
        let document = self.document.borrow().GetDocument().RootHandle();
        registry.BlockingWheelEventHandlerTargets(document)
    }
    /// A programmatic scroll of `node` in this Document, routed to its frame
    /// while it is the frame's current Document (ScrollableArea::
    /// SetScrollOffset through the area's ProgrammaticScrollAnimator).
    pub(super) fn SetProgrammaticScrollOffset(
        &self,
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

impl LocalFrame {
    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) on
    /// the frame's resident PaintLayerScrollableArea, the offset's only
    /// owner, then PaintLayerScrollableArea::UpdateScrollOffset's Document
    /// side (core/paint/paint_layer_scrollable_area.cc:427-509): the
    /// frame's own Document enqueues the scroll event
    /// (Document::EnqueueScrollEventForNode) and marks the scroller dirty.
    /// The caller applies the returned invalidation to its frame.
    pub(super) fn ApplyScrollOffset(&self, doc: &DocumentEngines, m: document::ScrollMutation) -> LifecycleInvalidation {
        let kind = m.scroll_type;
        let changes = doc.UpdateScroll(document::ScrollInput::Offset(m), self.IsLocalRoot());
        // PaintLayerScrollableArea::UpdateScrollOffset's
        // PaintTimingDetector::NotifyScroll (paint_layer_scrollable_area.cc):
        // only an offset that actually changed reaches UpdateScrollOffset
        // (ScrollableArea::SetScrollOffset returns early for an equal one).
        if changes.scroll_changed {
            doc.paint_timing.NotifyScroll(kind);
        }
        // paint_layer_scrollable_area.cc:478-482: the moved area's offset
        // reaches the main cc ScrollTree within the same SetScrollOffset.
        self.UpdateCompositorScrollOffsets(doc);
        changes.invalidation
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
    pub(super) fn UpdateCompositorScrollOffsets(&self, doc: &DocumentEngines) {
        use layout::mutation::ScrollUpdate;
        let mut updates = Vec::new();
        doc.Layout().borrow_mut().UpdateScroll(ScrollUpdate::TakeCompositorOffsets(&mut updates));
        if updates.is_empty() {
            return;
        }
        let Some(page) = self.Page() else {
            return;
        };
        for (element, position) in updates {
            page.widget.SetScrollOffset(element, position);
        }
    }
}

impl LocalFrame {
    pub(super) fn ReflectCompositorScrollElement(
        &self,
        element: foundation::CompositorElementId,
        offset: Offset,
        source_type: interaction::embedder::scroll::ScrollSourceType,
    ) -> Option<u64> {
        for frame in self.Descendants() {
            let Some(runtime) = frame.CurrentDocument() else {
                continue;
            };
            // Child-frame property nodes enter the same cc tree in their
            // Layout coordinate space, so the impl offset already matches the
            // resolved child Layout owner and must not be scaled a second time.
            let changes = runtime.UpdateScroll(
                document::ScrollInput::Compositor(element, offset, source_type), false,
            );
            // paint_layer_scrollable_area.cc:478-482 (see
            // LocalFrame::UpdateCompositorScrollOffsets).
            frame.UpdateCompositorScrollOffsets(&runtime);
            if let Some(target) = changes.scroll_target {
                if changes.scroll_changed {
                    runtime.compositor_scroll_pending.set(true);
                }
                return Some(target);
            }
        }
        None
    }
    pub(super) fn CommitCompositorScrollOffsets(&self) {
        for frame in self.Descendants() {
            let Some(runtime) = frame.CurrentDocument() else {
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
        for frame in self.Descendants() {
            let Some(runtime) = frame.CurrentDocument() else {
                continue;
            };
            let target = {
                let _document_lease = super::LeaseLayoutDocument(&runtime.document);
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
            let mut changed = false;
            runtime.Layout().borrow_mut().UpdateScroll(layout::mutation::ScrollUpdate::OverlayVisibility(
                target, hidden, &mut changed,
            ));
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
        for frame in self.Descendants() {
            let Some(runtime) = frame.CurrentDocument() else {
                continue;
            };
            let target = {
                let _document_lease = super::LeaseLayoutDocument(&runtime.document);
                let target = runtime.Layout().borrow().Query().CompositorScrollbarOwner(element);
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
