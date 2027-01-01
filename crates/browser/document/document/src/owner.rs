//! Frames share algorithms. Each committed arena owns its pending scroll work.
use crate::{
    DocumentAnimationEngine, DocumentEffects, DocumentMutationEngine, DocumentScrollEngine,
    IDocumentAnimationEngine, IDocumentEngine, IDocumentMutationEngine, IDocumentScrollEngine,
    DocumentInput, DocumentUpdate, PendingScrollUpdates,
};
use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use foundation::LifecycleInvalidation;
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
    pub(crate) components: DocumentComponents,
    pending_layout: std::cell::Cell<bool>,
    last_fullscreen_block: std::cell::Cell<Option<bool>>,
    scroll_inputs: RefCell<std::collections::VecDeque<crate::ScrollInput>>,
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
        Self {
            dom, components,
            pending_layout: Default::default(),
            last_fullscreen_block: Default::default(),
            scroll_inputs: Default::default(),
        }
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

    fn UpdateScroll(&self, input: crate::ScrollInput) {
        self.scroll_inputs.borrow_mut().push_back(input);
    }

    fn GetUpdate(&self) -> crate::DocumentLayoutUpdate {
        if let Some(scroll) = self.scroll_inputs.borrow_mut().pop_front() {
            return crate::DocumentLayoutUpdate {
                scroll_changed: Some(scroll),
                ..Default::default()
            };
        }
        let owner = self.borrow();
        let tree = owner.GetDocument();
        // Document::UpdateStyleAndLayoutTree (document.cc:2625-2672).
        // Element and resource inputs can arrive without a style recalc.
        let style = tree.StyleState();
        let tree_changed = self.pending_layout.take()
            || style.layout_inputs_require_tree
            || !style.layout_tree_roots.is_empty()
            || !style.layout_reattach_nodes.is_empty()
            || !style.layout_style_nodes.is_empty()
            || !style.geometry_input_nodes.is_empty()
            || !style.editing_input_nodes.is_empty()
            || tree.HasLayoutTreeDetachments()
            || tree.HasPendingSVGResourceInvalidations();
        let blocks = tree.FullscreenElement()
            .is_some_and(|element| Some(element) != tree.DocumentElement());
        let fullscreen_scroll_block_changed =
            (self.last_fullscreen_block.replace(Some(blocks)) != Some(blocks)).then_some(blocks);
        crate::DocumentLayoutUpdate {
            tree_changed,
            fullscreen_scroll_block_changed,
            scroll_changed: None,
        }
    }

    fn DidScrollOffset(
        &self,
        change: layout::queries::scroll::ScrollOffsetUpdate,
        compositor: bool,
        is_local_root: bool,
    ) -> LifecycleInvalidation {
        if compositor {
            self.DidCompositorScroll(change.target_node_id, change.before, change.offset, is_local_root)
        } else {
            self.DidSetScrollOffset(change.target_node_id, change.before, change.offset)
        }
    }

    fn arena(&self) -> &Rc<RefCell<DOM>> {
        &self.dom
    }

    fn Apply(&self, input: DocumentInput<'_>) {
        use DocumentInput::*;
        let mut owner = self.borrow_mut();
        let tree = owner.GetDocumentMut();
        match input {
            InitialMain => {
                tree.SetIsInitialEmptyDocument(true);
                tree.SetDocumentURL("about:blank".into());
                let origin = tree.SecurityContext().Origin().clone();
                tree.InitializeSecurityContextForNavigation(origin, false);
            }
            InitialChild { parent, policy } => {
                tree.InitializeInitialLocalFrameDocument(parent, policy);
            }
            ActivateWindow => {
                tree.BindDOMWindow();
                tree.SetLifecycleActive(true);
            }
            AttachView => {
                self.pending_layout.set(true);
                self.last_fullscreen_block.set(None);
                tree.SetDisplayLockDocumentHasView(true);
            }
            RetireView { reuse_window } => {
                self.scroll_inputs.borrow_mut().clear();
                tree.SetDisplayLockDocumentHasView(false);
                // A reused Window outlives its former Document. Do not hold
                // the exclusive borrow while shutting it down.
                drop(owner);
                let owner = self.borrow();
                if reuse_window {
                    owner.GetDocument().ShutdownForWindowReuse();
                } else {
                    owner.GetDocument().SetLifecycleActive(false);
                }
            }
            DisconnectFrame(source) => {
                let _ = tree.DisconnectFrameOwner(source);
            }
            CommitUrl(url) => tree.SetDocumentURL(url.to_owned()),
            EnsureNavigationOrigin(url) => {
                if !tree.HasNavigationSecurityContext() {
                    let origin = dom::persistent_document::SecurityOrigin::CreateForNavigation(
                        url,
                        None,
                        Rc::new(dom::persistent_document::SecurityOriginSchemeRegistry::default()),
                    );
                    tree.InitializeSecurityContextForNavigation(origin, false);
                }
            }
            WillStartLifecycle => {
                if tree.IsActive() {
                    tree.WillStartDisplayLockLifecycleUpdate();
                }
            }
            EndForcedUpdate(scope) => tree.EndDisplayLockForcedUpdate(scope),
            PrepareStyle => {
                self.pending_layout.set(true);
                tree.UpdateSVGUseInstances();
            }
            FocusedArea(id) => {
                if tree.ImageMapAreaHasPotentialPath(id) {
                    tree.InvalidateImageMapPaintOwnerForAreaId(id);
                }
            }
            AfterLayout => {
                if tree.HasScrollMarkerGroupData() {
                    tree.UpdateScrollMarkersAfterLayout();
                }
            }
            InvalidateSelectionPseudo(ids) => {
                for id in ids {
                    if let Some(node) = tree.FindNodeById(id) {
                        tree.InvalidateSelectionPseudo(node);
                    }
                }
            }
            PageImageSources(sources) => tree.SetPageImageSources(sources),
            PaintedImages(images) => {
                for id in images {
                    if tree.ImageResourceMaybeAnimated(id)
                        && tree.ImageResourceUsedByMultipleReplacedImages(id)
                    {
                        tree.CountUse(dom::WebFeature::kAnimatedImageUsedMoreThanOnce);
                    }
                }
            }
        }
    }

    fn Update(&self, update: DocumentUpdate<'_>) -> bool {
        use DocumentUpdate::*;
        let mut owner = self.borrow_mut();
        let tree = owner.GetDocumentMut();
        match update {
            FinishTopLayer => tree.RemoveFinishedTopLayerElements(
                foundation::RuntimeEnabledFeatures::OverlayPropertyEnabled(),
            ),
            ScrollMarkers(choices) => tree.ApplyScrollMarkerSnapshots(choices),
            ResponsiveImages(widths) => {
                let mut changed = false;
                for &(node, width) in widths {
                    changed |= tree.SetResponsiveImageAutoSize(node, width);
                }
                changed
            }
            DisplayLockIntersection { node, intersecting } => {
                // A queued observation can outlive the element or its lock.
                tree.IsActive() && tree.FindNodeById(node).is_some_and(|index| {
                    tree.DisplayLockRequestedState(index).is_some()
                        && tree.NotifyDisplayLockViewportIntersection(index, intersecting)
                })
            }
            DraggedSubtree { node, dragged, has_layout } => {
                let Some(root) = tree.FindNodeById(node) else {
                    return false;
                };
                // NodeTraversal::InclusiveDescendantsOf (data_transfer.cc:94-104).
                let mut current = Some(root);
                while let Some(index) = current {
                    tree.SetNodeDragged(index, dragged, has_layout(tree.Node(index).Id()));
                    current = tree.NextNodeWithin(index, Some(root), false);
                }
                true
            }
        }
    }

    fn AttachFrame(
        &self,
        frame: Rc<dyn dom::content_frames::ContentFrameSource>,
    ) -> Result<(), dom::content_frames::FrameOwnerError> {
        self.borrow_mut().GetDocumentMut().InitializeFrame(frame).map(|_| ())
    }

    fn BeginForcedUpdate(
        &self,
        node: u64,
        phase: dom::persistent_document::DisplayLockForcedPhase,
        include_self: bool,
    ) -> Option<dom::persistent_document::DisplayLockForcedScopeHandle> {
        let mut owner = self.borrow_mut();
        let tree = owner.GetDocumentMut();
        let index = tree.FindNodeById(node)?;
        // The initial target must be connected. Parent scopes start at the
        // already resolved frame owner and include that element itself.
        if !include_self && !(tree.IsActive() && tree.IsConnectedToDocument(index)) {
            return None;
        }
        Some(tree.BeginNodeDisplayLockForcedScope(
            Some(index), phase, include_self, false, true, false,
        ))
    }

    fn TakeDisplayLockObservations(&self) -> Vec<(u64, bool)> {
        self.borrow_mut().GetDocumentMut().TakeDisplayLockActivationObservationChanges()
    }

    fn TakeScrollMarkerUpdates(&self) -> Vec<(u64, u64, bool)> {
        self.borrow_mut().GetDocumentMut().TakePendingScrollMarkerSelectionUpdates()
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
