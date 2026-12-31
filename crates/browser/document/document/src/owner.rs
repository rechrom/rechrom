//! Frames share algorithms. Each committed arena owns its pending scroll work.
use crate::{
    DocumentAnimationEngine, DocumentEffects, DocumentMutationEngine, DocumentScrollEngine,
    IDocumentAnimationEngine, IDocumentEngine, IDocumentMutationEngine, IDocumentScrollEngine,
    PendingScrollUpdates,
};
use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use foundation::LifecycleInvalidation;
use layout::values::{Offset, Size};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use std::{
    cell::{Ref, RefCell, RefMut},
    rc::Rc,
};

/// Share the selected mutation and animation algorithms. Give each new
/// document its own scroll queues through the selected scroll engine.
pub struct DocumentComponents {
    pub mutations: Rc<dyn IDocumentMutationEngine>,
    pub animation: Rc<dyn IDocumentAnimationEngine>,
    pub scroll: Box<dyn IDocumentScrollEngine>,
}

impl Default for DocumentComponents {
    fn default() -> Self {
        Self {
            mutations: Rc::new(DocumentMutationEngine::default()),
            animation: Rc::new(DocumentAnimationEngine::default()),
            scroll: Box::new(DocumentScrollEngine::default()),
        }
    }
}

pub struct DocumentEngine {
    pub(crate) dom: Rc<RefCell<DOM>>,
    components: DocumentComponents,
}

impl Default for DocumentEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(RefCell::new(DOM::new())),
            DocumentComponents::default(),
        )
    }
}

impl DocumentEngine {
    /// Adopt the loader's exact arena (document_loader.cc:3177-3189).
    pub fn new(dom: Rc<RefCell<DOM>>, components: DocumentComponents) -> Self {
        Self { dom, components }
    }

    pub(crate) fn SelectScrollTarget(&self, tree: &Document, index: usize) -> Option<u64> {
        self.components
            .scroll
            .EventTarget(tree.Node(index), tree.Node(tree.Root()).Id())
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
}

impl IDocumentEngine for DocumentEngine {
    fn for_document(&self, dom: Rc<RefCell<DOM>>) -> Rc<dyn IDocumentEngine> {
        Rc::new(Self::new(
            dom,
            DocumentComponents {
                mutations: self.components.mutations.clone(),
                animation: self.components.animation.clone(),
                scroll: self.components.scroll.for_document(),
            },
        ))
    }

    fn arena(&self) -> &Rc<RefCell<DOM>> {
        &self.dom
    }

    /// The document-side half of the initial rendering barrier. Navigation
    /// and frame policy stay with Page/LoaderEngine; DOM tree inspection stays
    /// with the document owner.
    fn HasRenderableRoot(&self) -> bool {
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

    fn AppendStyleSheetTo(&self, document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects {
        self.components.mutations.AppendStyleSheet(document, sheet)
    }

    fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        // Focus listeners can reenter the document. No arena borrow spans this call.
        self.components.mutations.Apply(&self.dom, mutation, turn)
    }

    // SVGResourceDocumentContent::UpdateDocument (123-146) and
    // SVGUseElement::ResourceNotifyFinished (636-660). Parse into this
    // arena without holding a borrow across the selected mutation service.
    fn DidLoadSVGResourceDocument(
        &self,
        url: &str,
        markup: Option<String>,
    ) -> LifecycleInvalidation {
        use dom::persistent_document::{DOMDocumentType, DOMNodeType};
        let created = markup.and_then(|markup| {
            let mutation = DOMMutation::ParseFromString(
                self.dom.borrow().GetDocument(),
                "image/svg+xml",
                markup,
                None,
            );
            self.ApplyDOMMutation(&mutation).ok()?;
            Some(mutation.child_node_id)
        });
        let mut owner = self.dom.borrow_mut();
        let document = owner.GetDocumentMut();
        let parsed = created
            .and_then(|id| document.FindNodeById(id))
            .filter(|&index| {
                index != document.Root()
                    && document.Node(index).Type() == DOMNodeType::kDocument
                    && document.DocumentType(index) == DOMDocumentType::kSVG
            });
        document.DidLoadSVGResourceDocument(url, parsed);
        LifecycleInvalidation::STYLE
    }

    fn ApplyAnimationMutation(
        &self,
        mutation: animation_data::DocumentMutation,
    ) -> DocumentEffects {
        let mut dom = self.dom.borrow_mut();
        let invalidation = if self.components.animation.Apply(&mut dom, mutation) {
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

    fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation_data::CSSAnimationEvent>,
    ) -> LifecycleInvalidation {
        if self
            .components
            .animation
            .EnqueueEvents(self.dom.borrow().GetDocument(), events)
        {
            LifecycleInvalidation::ANIMATION_FRAME
        } else {
            LifecycleInvalidation::NONE
        }
    }

    /// LocalFrameView::Resize reaches LocalFrameView::SetLayoutSizeInternal
    /// (core/frame/local_frame_view.cc:4075-4085): the frame's layout size
    /// takes the new value (`layout_size`, the LocalFrameView's `layout_size_`,
    /// which the caller then sends to Layout as `LayoutMutation::SetLayoutSize`)
    /// and, when it changed, Document::LayoutViewportWasResized (core/dom/document.cc)
    /// marks the LayoutView for layout and re-evaluates size media queries.
    /// Rechrom keeps its former unconditional style and layout pass for an
    /// unchanged size; only the image-source discovery depends on the change.
    fn ResizeViewport(&self, layout_size: &mut Size, size: Size) -> LifecycleInvalidation {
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

    fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64> {
        let owner = self.dom.borrow();
        let tree = owner.GetDocument();
        let index = tree.FindNodeById(target_node_id)?;
        self.SelectScrollTarget(tree, index)
    }

    /// PaintLayerScrollableArea::EnqueueScrollEventIfNeeded
    /// (core/paint/paint_layer_scrollable_area.cc) for a scroller whose
    /// resident area Layout already moved: its scroll event, at the next
    /// animation frame.
    fn EnqueueScrollEventForScroller(&self, target_node_id: u64) {
        if let Some(event_target) = self.ScrollEventTarget(target_node_id) {
            self.EnqueueScrollEventForNode(event_target);
        }
    }

    /// LocalFrameView::EnqueueScrollEvents (local_frame_view.cc:3126-3135).
    /// Layout supplies the surviving areas whose offsets still differ.
    fn DidLayoutScroll(&self, scrollers: &[u64]) {
        for &id in scrollers {
            let target = {
                let owner = self.dom.borrow();
                let tree = owner.GetDocument();
                let Some(index) = tree.FindNodeById(id) else {
                    continue;
                };
                let node = tree.Node(index);
                if node.Type() != dom::persistent_document::DOMNodeType::kElement {
                    continue;
                }
                self.SelectScrollTarget(tree, index)
            };
            self.DropPendingScrollUpdate(id);
            if let Some(target) = target {
                self.EnqueueScrollEventForNode(target);
            }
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
    fn SetScrollOffset(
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
        self.components
            .scroll
            .QueueUpdate(target_node_id, before, false);
        // scrollable_area.cc:406: UpdateScrollMarkers after the offset moved.
        self.UpdateScrollMarkers(target_node_id);
        LifecycleInvalidation::SCROLL_OFFSET
    }

    /// ScrollableArea::DidCompositorScroll (core/scroll/scrollable_area.cc)
    /// for an area Layout already moved from `before` to `offset`: the impl
    /// thread applied `offset`. An unchanged offset fires no scroll event,
    /// but the compositor acknowledgement must still reach the retained
    /// fragment/property state, so the update is queued either way.
    fn DidCompositorScroll(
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
        self.components
            .scroll
            .QueueUpdate(target_node_id, before, true);
        LifecycleInvalidation::SCROLL_OFFSET
    }

    fn HasPendingScrollUpdates(&self) -> bool {
        self.PendingScrollUpdateCount() != 0
    }

    fn PendingScrollUpdateCount(&self) -> usize {
        self.components.scroll.PendingUpdateCount()
    }

    fn TakePendingScrollUpdates(&self) -> PendingScrollUpdates {
        self.components.scroll.TakeUpdates()
    }

    fn DropPendingScrollUpdate(&self, node_id: u64) {
        self.components.scroll.DropUpdate(node_id);
    }

    fn EnqueueScrollEventForNode(&self, node_id: u64) {
        self.components.scroll.EnqueueEvent(node_id);
    }

    /// A scroll event, or another Document::EnqueueAnimationFrameEvent event
    /// (the dialog close event), waits for the next animation frame's
    /// ScriptedAnimationController::DispatchEvents.
    fn HasPendingScrollEvents(&self) -> bool {
        self.components.scroll.HasEvents()
            || self
                .dom
                .try_borrow()
                .is_ok_and(|dom| dom.GetDocument().HasPendingAnimationFrameEvents())
    }

    fn TakePendingScrollEvents(&self) -> Vec<u64> {
        self.components.scroll.TakeEvents()
    }
}
