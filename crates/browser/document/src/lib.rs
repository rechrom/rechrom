#![allow(non_snake_case)]

//! Resident DOM/CSSOM ownership and typed document mutations.
//!
//! `DocumentEngine` owns the mutable document arena. It does not resolve
//! style, run layout, fetch resources, execute scripts or schedule frames.

use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use html_parser::markup_fragment::ParseInnerHTMLFragment;
use layout::values::{Offset, Size};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    rc::Rc,
};

// The typed DOM-mutation entry and its effect values live in DOM
// (`dom::document_mutation`) so script bindings reach them without this
// assembly-tier owner; re-exported for the Page callers that name them here.
pub use dom::document_mutation::{ConnectedSubtreeRequest, DocumentEffects, ResourceRequest};
use foundation::LifecycleInvalidation;

/// An external scroll offset for one scroller: the compositor's reflected
/// offset, a ProgrammaticScrollAnimator tick or an Element.scrollTop write.
/// The Page applies it to Layout's resident PaintLayerScrollableArea, the
/// offset's only owner, and records it with `DocumentEngine::SetScrollOffset`.
#[derive(Clone, Default)]
pub struct ScrollMutation {
    pub target_node_id: u64,
    pub offset: Offset,
    /// Source: mojom::blink::ScrollType. This survives coalescing so the
    /// resident ScrollableArea can distinguish explicit scrolls from layout
    /// side effects and notify the macOS painted-scrollbar animator.
    pub scroll_type: ScrollType,
}

/// The host's new frame size (WebFrameWidgetImpl::SetVisualProperties ->
/// WebViewImpl::Resize -> LocalFrameView::Resize). It reaches the frame only
/// through `DocumentEngine::ResizeViewport`.
#[derive(Clone, Default)]
pub struct ViewportMutation {
    pub size: Size,
}

/// One scroller whose resident PaintLayerScrollableArea took a new offset
/// since the last lifecycle. The offset itself lives only on that area
/// (paint_layer_scrollable_area.h `scroll_offset_`), which already holds it;
/// this entry is the lifecycle's "scroller is dirty" fact
/// (SetNeedsPaintPropertyUpdate) and is never replayed into the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingScrollUpdate {
    pub node_id: u64,
    /// The area's offset before the first change in this batch, the origin
    /// LocalFrameView keeps for its scroll events
    /// (LocalFrameView::SetNeedsEnqueueScrollEvent,
    /// core/frame/local_frame_view.cc).
    pub before: Offset,
}

/// The scrollers this document's ScrollableAreas moved since the last
/// lifecycle refreshed their paint properties.
#[derive(Default)]
pub struct PendingScrollUpdates {
    pub updates: Vec<PendingScrollUpdate>,
    /// The offsets were reflected from the compositor
    /// (ScrollableArea::DidCompositorScroll): the impl tree already shows
    /// them, so the lifecycle need not re-record Paint to restate them.
    pub compositor_owned: bool,
}

/// Owns one resident DOM/CSSOM arena. Clone only the explicit `Handle` when an
/// existing parser or Web API requires a shared arena reference.
pub struct DocumentEngine {
    dom: Rc<RefCell<DOM>>,
    /// Scrollers whose resident area took an offset through SetScrollOffset /
    /// DidCompositorScroll and whose paint properties the next lifecycle
    /// still has to refresh (the paint-property half of
    /// PaintLayerScrollableArea::UpdateScrollOffset).
    pending_scroll_updates: RefCell<Vec<PendingScrollUpdate>>,
    // Ownership travels with the queued offsets and is cleared only when the
    // queue is consumed. An empty event flush therefore cannot turn a later
    // compositor batch into a main-thread Paint update.
    compositor_scroll_updates: Cell<bool>,
    /// Document::EnqueueScrollEventForNode's per-frame scroll event targets,
    /// dispatched before requestAnimationFrame callbacks.
    scroll_event_targets: RefCell<Vec<u64>>,
}

impl Default for DocumentEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentEngine {
    pub fn new() -> Self {
        Self::FromDOM(DOM::new())
    }
    /// Adopt an initially parsed native arena without cloning its nodes.
    pub fn FromDOM(document: DOM) -> Self {
        Self::FromHandle(Rc::new(RefCell::new(document)))
    }
    /// Own the arena the Loader created at commit (document_loader.cc
    /// InstallNewDocument): the same shared owner, never a copy.
    pub fn FromHandle(dom: Rc<RefCell<DOM>>) -> Self {
        Self {
            dom,
            pending_scroll_updates: RefCell::new(Vec::new()),
            compositor_scroll_updates: Cell::new(false),
            scroll_event_targets: RefCell::new(Vec::new()),
        }
    }

    pub fn Handle(&self) -> Rc<RefCell<DOM>> {
        self.dom.clone()
    }

    pub fn borrow(&self) -> Ref<'_, DOM> {
        self.dom.borrow()
    }

    pub fn borrow_mut(&self) -> RefMut<'_, DOM> {
        self.dom.borrow_mut()
    }

    /// The `RefCell<DOM>` owner itself, for a reader that leases the
    /// Document for Layout (`layout::lifecycle::HeldDocumentLease::TryNew`).
    pub fn Cell(&self) -> &RefCell<DOM> {
        &self.dom
    }

    /// The document-side half of the initial rendering barrier. Navigation
    /// and frame policy stay with Page/LoaderEngine; DOM tree inspection stays
    /// with the document owner.
    pub fn HasRenderableRoot(&self) -> bool {
        fn Contains(document: &Document, index: usize) -> bool {
            document.Node(index).IsHTMLElement("body")
                || document.Node(index).IsHTMLElement("frameset")
                || document
                    .Node(index)
                    .Children()
                    .iter()
                    .any(|&child| Contains(document, child))
        }
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        Contains(document, document.Root())
    }

    pub fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects {
        Self::AppendStyleSheetTo(self.dom.borrow_mut().GetDocumentMut(), sheet)
    }

    pub fn ApplyAnimationMutation(&self, mutation: animation::DocumentMutation) -> DocumentEffects {
        match mutation {
            animation::DocumentMutation::ApplyStyleBatch(samples) => {
                let mut dom = self.dom.borrow_mut();
                for sample in samples {
                    if dom.GetDocument().FindNodeById(sample.node_id).is_none() {
                        // A CSSTransition whose element left the Document
                        // before Style cancelled it (CSSAnimations::Cancel
                        // runs at the next style update): its sample has no
                        // element to apply to.
                        if sample.cascade_origin == animation::AnimationCascadeOrigin::Transition {
                            dom.SetTransitionStyle(sample.node_id, sample.effect_id, Vec::new());
                            continue;
                        }
                        dom::error::invalid_argument("Animation target missing");
                    }
                    match sample.cascade_origin {
                        animation::AnimationCascadeOrigin::Animation => dom.SetAnimationStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                        animation::AnimationCascadeOrigin::Transition => dom.SetTransitionStyle(
                            sample.node_id,
                            sample.effect_id,
                            sample.declarations,
                        ),
                    }
                }
                // Element::SetNeedsAnimationStyleRecalc: an element style
                // change that connects no style sheet owner and changes no
                // image request.
                let invalidation = LifecycleInvalidation::STYLE;
                dom::document_mutation::ScheduleDocumentLifecycle(dom.GetDocument(), invalidation);
                DocumentEffects {
                    invalidation,
                    resource: Vec::new(),
                }
            }
            animation::DocumentMutation::SetPropertyFlags(flags) => {
                let mut dom = self.dom.borrow_mut();
                let changed = dom.GetDocumentMut().SetAnimationPropertyFlags(
                    flags
                        .into_iter()
                        .map(|flags| (flags.node_id, flags.transform, flags.opacity)),
                );
                let invalidation = if changed {
                    LifecycleInvalidation::STYLE
                } else {
                    LifecycleInvalidation::NONE
                };
                dom::document_mutation::ScheduleDocumentLifecycle(dom.GetDocument(), invalidation);
                DocumentEffects {
                    invalidation,
                    ..Default::default()
                }
            }
        }
    }

    /// CSSAnimations' event delegates (css_animations.cc:3493-3517,
    /// 3688-3702): each TransitionEvent / AnimationEvent goes to
    /// Document::EnqueueAnimationFrameEvent, whose
    /// ScriptedAnimationController::EnqueueEvent schedules an animation
    /// frame. Events of a node no longer in the Document are dropped (its
    /// event target is gone).
    pub fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation::CSSAnimationEvent>,
    ) -> LifecycleInvalidation {
        use dom::persistent_document::{AnimationFrameEvent, AnimationFrameEventDetail};
        let dom = self.dom.borrow();
        let document = dom.GetDocument();
        let mut queued = false;
        for event in events {
            if document.FindNodeById(event.node_id).is_none() {
                continue;
            }
            let detail = match event.detail {
                animation::CSSAnimationEventDetail::Transition {
                    property_name,
                    elapsed_time,
                } => AnimationFrameEventDetail::Transition {
                    property_name,
                    elapsed_time,
                    pseudo_element: String::new(),
                },
                animation::CSSAnimationEventDetail::Animation {
                    animation_name,
                    elapsed_time,
                } => AnimationFrameEventDetail::Animation {
                    animation_name,
                    elapsed_time,
                    pseudo_element: String::new(),
                },
            };
            document.EnqueueAnimationFrameEventRecord(AnimationFrameEvent {
                node_id: event.node_id,
                event_type: event.event_type,
                detail,
            });
            queued = true;
        }
        if queued {
            LifecycleInvalidation::ANIMATION_FRAME
        } else {
            LifecycleInvalidation::NONE
        }
    }

    /// The node `target_node_id`'s scroll events fire at (the Document for
    /// the viewport scroller); None for a node outside the document.
    pub fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64> {
        dom::document_mutation::ScrollEventTarget(&self.dom, target_node_id)
    }

    /// PaintLayerScrollableArea::EnqueueScrollEventIfNeeded
    /// (core/paint/paint_layer_scrollable_area.cc) for a scroller whose
    /// resident area Layout already moved: its scroll event, at the next
    /// animation frame.
    pub fn EnqueueScrollEventForScroller(&self, target_node_id: u64) {
        if let Some(event_target) = self.ScrollEventTarget(target_node_id) {
            self.EnqueueScrollEventForNode(event_target);
        }
    }

    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) ->
    /// PaintLayerScrollableArea::UpdateScrollOffset
    /// (core/paint/paint_layer_scrollable_area.cc:427-509), after the Page
    /// moved the resident area from `before` to `offset`: the scroll event
    /// is enqueued (EnqueueScrollEventIfNeeded ->
    /// Document::EnqueueScrollEventForNode) and the paint-property update
    /// waits for the next lifecycle. An unchanged offset changes nothing.
    /// The area already took the offset and its scroll type; the queue keeps
    /// only that the scroller is dirty.
    pub fn SetScrollOffset(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
        _scroll_type: ScrollType,
    ) -> LifecycleInvalidation {
        // ScrollableArea::SetScrollOffsetInternal (scrollable_area.cc:
        // 318-326): a scroll that is not a scroll marker's targeted scroll
        // stops the group pinning its activated marker.
        self.UnPinScrollMarkerGroup(target_node_id);
        if !self.DidScroll(target_node_id, before, offset) {
            return LifecycleInvalidation::NONE;
        }
        self.compositor_scroll_updates.set(false);
        self.QueueScrollUpdate(target_node_id, before);
        // scrollable_area.cc:406: UpdateScrollMarkers after the offset moved.
        self.UpdateScrollMarkers(target_node_id);
        LifecycleInvalidation::SCROLL_OFFSET
    }

    /// ScrollMarkerGroupPseudoElement::UnPinSelectedMarker of the scroller's
    /// group (scroll_marker_group_pseudo_element.cc:161-163).
    fn UnPinScrollMarkerGroup(&self, target_node_id: u64) {
        let mut dom = self.dom.borrow_mut();
        let document = dom.GetDocumentMut();
        if document.HasScrollMarkerGroupData() {
            document.UnPinScrollMarkerGroupForScroller(target_node_id);
        }
    }

    /// ScrollableArea::UpdateScrollMarkers (scrollable_area.cc:264,406,573 ->
    /// PaintLayerScrollableArea::UpdateScrollMarkers, paint_layer_scrollable_
    /// area.cc:3662-3670) for a scroller whose resident area moved: its
    /// group chooses its selected marker again at the next post-layout
    /// snapshot. The area moved, so its box exists and scrolls.
    fn UpdateScrollMarkers(&self, target_node_id: u64) {
        let mut dom = self.dom.borrow_mut();
        let document = dom.GetDocumentMut();
        if document.HasScrollMarkerGroupData() {
            document.UpdateScrollMarkersForScroller(target_node_id, true, true);
        }
    }

    /// ScrollableArea::DidCompositorScroll (core/scroll/scrollable_area.cc)
    /// for an area Layout already moved from `before` to `offset`: the impl
    /// thread applied `offset`. An unchanged offset fires no scroll event,
    /// but the compositor acknowledgement must still reach the retained
    /// fragment/property state, so the update is queued either way.
    pub fn DidCompositorScroll(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
    ) -> LifecycleInvalidation {
        // ScrollableArea::DidCompositorScroll (scrollable_area.cc:1100-1116)
        // sets the offset as a targeted scroll while the group's marker is
        // pinned, so it never unpins; a moved offset updates the markers
        // (SetScrollOffsetInternal, scrollable_area.cc:406).
        if self.DidScroll(target_node_id, before, offset) {
            self.UpdateScrollMarkers(target_node_id);
        }
        self.QueueScrollUpdate(target_node_id, before);
        self.compositor_scroll_updates.set(true);
        LifecycleInvalidation::SCROLL_OFFSET
    }

    /// Whether the scroller moved; when it did, trace it and enqueue its
    /// scroll event.
    fn DidScroll(&self, target_node_id: u64, before: Offset, offset: Offset) -> bool {
        if !offset.x.is_finite() || !offset.y.is_finite() {
            dom::error::invalid_argument("invalid scroll mutation");
        }
        let Some(event_target) = self.ScrollEventTarget(target_node_id) else {
            dom::error::invalid_argument("invalid scroll mutation");
        };
        if before == offset {
            return false;
        }
        browser_tracing::instant(
            "input",
            "ScrollApplied",
            &[
                ("scroll_node", target_node_id as f64),
                ("before_x", before.x),
                ("before_y", before.y),
                ("offset_x", offset.x),
                ("offset_y", offset.y),
                ("delta_x", offset.x - before.x),
                ("delta_y", offset.y - before.y),
            ],
        );
        self.EnqueueScrollEventForNode(event_target);
        true
    }

    /// Mark the scroller dirty for the next lifecycle; a scroller already
    /// marked keeps the origin of its first change.
    fn QueueScrollUpdate(&self, target_node_id: u64, before: Offset) {
        let mut updates = self.pending_scroll_updates.borrow_mut();
        if !updates.iter().any(|update| update.node_id == target_node_id) {
            updates.push(PendingScrollUpdate {
                node_id: target_node_id,
                before,
            });
        }
    }

    pub fn HasPendingScrollUpdates(&self) -> bool {
        !self.pending_scroll_updates.borrow().is_empty()
    }

    pub fn PendingScrollUpdateCount(&self) -> usize {
        self.pending_scroll_updates.borrow().len()
    }

    /// The lifecycle refreshes the dirty scrollers' paint properties on
    /// Layout's resident result; the queue and its compositor ownership end
    /// here.
    pub fn TakePendingScrollUpdates(&self) -> PendingScrollUpdates {
        PendingScrollUpdates {
            updates: std::mem::take(&mut *self.pending_scroll_updates.borrow_mut()),
            compositor_owned: self.compositor_scroll_updates.replace(false),
        }
    }

    /// A layout already published `node_id`'s current offset (clamping or
    /// anchoring moved its area): its paint properties are current.
    pub fn DropPendingScrollUpdate(&self, node_id: u64) {
        self.pending_scroll_updates
            .borrow_mut()
            .retain(|update| update.node_id != node_id);
    }

    /// Document::EnqueueScrollEventForNode (core/dom/document.cc): one
    /// pending scroll event per target until the next animation frame runs
    /// them (ScriptedAnimationController).
    pub fn EnqueueScrollEventForNode(&self, node_id: u64) {
        let mut targets = self.scroll_event_targets.borrow_mut();
        if !targets.contains(&node_id) {
            targets.push(node_id);
        }
    }

    /// A scroll event, or another Document::EnqueueAnimationFrameEvent event
    /// (the dialog close event), waits for the next animation frame's
    /// ScriptedAnimationController::DispatchEvents.
    pub fn HasPendingScrollEvents(&self) -> bool {
        !self.scroll_event_targets.borrow().is_empty()
            || self
                .dom
                .try_borrow()
                .is_ok_and(|dom| dom.GetDocument().HasPendingAnimationFrameEvents())
    }

    pub fn TakePendingScrollEvents(&self) -> Vec<u64> {
        std::mem::take(&mut *self.scroll_event_targets.borrow_mut())
    }

    /// LocalFrameView::Resize reaches LocalFrameView::SetLayoutSizeInternal
    /// (core/frame/local_frame_view.cc:4075-4085): the frame's layout size
    /// takes the new value (`layout_size`, the LocalFrameView's `layout_size_`,
    /// which the caller then sends to Layout as `LayoutMutation::SetLayoutSize`)
    /// and, when it changed, Document::LayoutViewportWasResized (core/dom/document.cc)
    /// marks the LayoutView for layout and re-evaluates size media queries.
    /// Rechrom keeps its former unconditional style and layout pass for an
    /// unchanged size; only the image-source discovery depends on the change.
    pub fn ResizeViewport(
        &self,
        layout_size: &mut Size,
        size: Size,
    ) -> LifecycleInvalidation {
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width <= 0.0
            || size.height <= 0.0
        {
            dom::error::invalid_argument("viewport size must be positive");
        }
        // local_frame_view.cc:4078: `if (layout_size_ == size) return;`
        let viewport_changed = *layout_size != size;
        *layout_size = size;
        // A changed initial containing block requires layout even when no
        // viewport-dependent computed style changes.
        if viewport_changed {
            self.dom.borrow_mut().InvalidateLayoutGeometry();
        }
        LifecycleInvalidation {
            style: true,
            layout: true,
            image_sources: viewport_changed,
            ..LifecycleInvalidation::NONE
        }
    }

    /// The streaming parser temporarily owns the same arena while the DOM
    /// facade holds an empty swap slot. Route that borrowed-arena case through
    /// the same document boundary without re-borrowing the facade.
    pub fn AppendStyleSheetTo(document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects {
        dom::document_mutation::AppendStyleSheetTo(document, sheet)
    }

    pub fn ApplyDOMMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<DocumentEffects, DOMMutationError> {
        self.ApplyDOMMutationInTurn(mutation, None)
    }

    /// `ApplyDOMMutation` for a caller that lends its script turn to the
    /// mutation: a removal's synchronous focus step (blur, focusout) runs
    /// with that turn's listeners (`dom::node_removal_observer::MutationFocusTurn`).
    pub fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        dom::document_mutation::ApplyDOMMutationInTurn(
            &self.dom,
            mutation,
            ParseInnerHTMLFragment,
            turn,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::{
        dom_mutation::DOMMutationType,
        persistent_document::{DOMAttribute, DOMNamespace},
    };

    fn connected_image(engine: &DocumentEngine) -> u64 {
        let mut owner = engine.borrow_mut();
        let tree = owner.GetDocumentMut();
        let image = tree.CreateElementDefault(DOMNamespace::kHTML, "img".into());
        tree.SetAttribute(
            image,
            DOMAttribute {
                local_name: "src".into(),
                value: "before.png".into(),
                ..Default::default()
            },
        );
        tree.AppendChild(tree.Root(), image);
        tree.Node(image).Id()
    }

    #[test]
    fn attribute_mutation_schedules_style_and_resource_without_eager_layout() {
        let engine = DocumentEngine::new();
        let image_id = connected_image(&engine);
        let effects = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: image_id,
                name: "src".into(),
                value: "after.png".into(),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(effects.invalidation.style, true);
        assert!(!effects.invalidation.layout);
        assert_eq!(
            effects.resource,
            vec![
                ResourceRequest::ResetImage { node_id: image_id },
                ResourceRequest::DiscoverConnectedSubtree(ConnectedSubtreeRequest {
                    root_node_id: image_id,
                    prepare_scripts: true,
                    image_request: true,
                }),
            ]
        );
    }

    #[test]
    fn tree_mutation_invalidates_geometry_and_routes_subtree_discovery() {
        let engine = DocumentEngine::new();
        let (root_id, child_id) = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let child = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            (tree.Node(tree.Root()).Id(), tree.Node(child).Id())
        };
        let effects = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: root_id,
                child_node_id: child_id,
                ..Default::default()
            })
            .unwrap();

        assert_eq!(effects.invalidation.style, true);
        assert_eq!(effects.invalidation.layout, true);
        assert_eq!(
            effects.resource,
            vec![ResourceRequest::DiscoverConnectedSubtree(
                ConnectedSubtreeRequest {
                    root_node_id: child_id,
                    prepare_scripts: true,
                    image_request: true,
                }
            )]
        );
        let detached_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let detached = tree.CreateElementDefault(DOMNamespace::kHTML, "section".into());
            tree.Node(detached).Id()
        };
        let moved = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: detached_id,
                child_node_id: child_id,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(moved.invalidation.layout, true);
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        let detached = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: child_id,
                value: "detached text".into(),
                ..Default::default()
            })
            .unwrap();
        assert!(!detached.invalidation.style);
        assert!(!detached.invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        let attached = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kAppendChild,
                target_node_id: root_id,
                child_node_id: detached_id,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(attached.invalidation.style, true);
        assert_eq!(attached.invalidation.layout, true);
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
        // A style element has no layout subtree. Its CSS invalidation still
        // reaches StyleEngine; Document must preserve query geometry meanwhile.
        let (sheet_id, option_id) = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let sheet = tree.CreateElementDefault(DOMNamespace::kHTML, "style".into());
            let select = tree.CreateElementDefault(DOMNamespace::kHTML, "select".into());
            let option = tree.CreateElementDefault(DOMNamespace::kHTML, "option".into());
            let root = tree.Root();
            tree.AppendChild(root, sheet);
            tree.AppendChild(root, select);
            tree.AppendChild(select, option);
            tree.SetResolvedStyle(
                select,
                dom::persistent_document::ResolvedNodeStyle::default(),
            );
            tree.StyleStateMut().all_dirty = false;
            (tree.Node(sheet).Id(), tree.Node(option).Id())
        };
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        let stylesheet = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: sheet_id,
                value: "div{color:red}".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(stylesheet.invalidation.style, true);
        assert!(!stylesheet.invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        // Option text also feeds a rendered select even without option style.
        let option = engine
            .ApplyDOMMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: option_id,
                value: "new menu label".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(option.invalidation.layout, true);
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
        let textarea_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let textarea = tree.CreateElementDefault(DOMNamespace::kHTML, "textarea".into());
            let root = tree.Root();
            tree.AppendChild(root, textarea);
            tree.StyleStateMut().all_dirty = true;
            tree.Node(textarea).Id()
        };
        let value = DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: textarea_id,
            value: "same value".into(),
            ..Default::default()
        };
        assert_eq!(
            engine.ApplyDOMMutation(&value).unwrap().invalidation.layout,
            true
        );
        let geometry = engine.borrow().GetMeasurementGeometryRevision();
        assert!(!engine.ApplyDOMMutation(&value).unwrap().invalidation.layout);
        assert_eq!(engine.borrow().GetMeasurementGeometryRevision(), geometry);
        let changed = DOMMutation {
            value: "different value".into(),
            ..value
        };
        assert_eq!(
            engine.ApplyDOMMutation(&changed).unwrap().invalidation.layout,
            true
        );
        assert!(engine.borrow().GetMeasurementGeometryRevision() > geometry);
    }

    #[test]
    fn scroll_mutation_enqueues_event_and_suppresses_noop() {
        let engine = DocumentEngine::new();
        let node_id = {
            let mut owner = engine.borrow_mut();
            let tree = owner.GetDocumentMut();
            let node = tree.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            tree.AppendChild(tree.Root(), node);
            tree.Node(node).Id()
        };
        let offset = Offset { x: 3.0, y: 14.0 };
        assert_eq!(engine.ScrollEventTarget(node_id), Some(node_id));
        assert_eq!(
            engine.SetScrollOffset(node_id, Offset::default(), offset, ScrollType::kProgrammatic),
            LifecycleInvalidation::SCROLL_OFFSET
        );
        assert_eq!(engine.TakePendingScrollEvents(), vec![node_id]);
        assert_eq!(
            engine.SetScrollOffset(node_id, offset, offset, ScrollType::kProgrammatic),
            LifecycleInvalidation::NONE
        );
        assert!(!engine.HasPendingScrollEvents());
    }
}
