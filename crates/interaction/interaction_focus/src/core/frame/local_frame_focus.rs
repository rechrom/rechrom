// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! ◆ FocusUnit: what one LocalFrame lends its focus owners.
//!
//! Source: core/frame/local_frame.cc (View, GetPage, FocusController),
//! core/frame/local_frame_view.cc:4220-4254, core/dom/document.cc:5896-6157,
//! 6257-6351 (SetFocusedElement's lifecycle and LayoutObject leaves),
//! core/dom/element.cc:8696-8760 (UpdateSelectionOnFocus's scroll leaf) and
//! core/page/focus_controller.cc:1784-1914 (the Page's FrameTree).
//!
//! Blink's focus code reads the frame's LayoutObjects, runs the Document
//! lifecycle and reaches the Page's FrameTree and ChromeClient through
//! LocalFrame. The Layout reads, the snap-area / editing-fact updates, the
//! Document's own leaves (GetFrame, clear-focused-element timer, the
//! Navigation API notification) and the Page-paused fact are translated
//! here over the live Document and the frame's LayoutEngine; only the real
//! Page -> engine edges stay behind [`LocalFrameFocusHost`]: the borrow of
//! the frame's LayoutEngine, the lifecycle barrier, the FrameTree, the view
//! and Page focus facts, ChromeClient's focus traversal, the autoscroll
//! owner and the embedder's focus notifications. One host implementation
//! serves the root and every child LocalFrame.

use std::rc::Rc;

use layout::{LayoutEngine, result::LayoutFocusNavigationFacts};

use crate::core::dom::{
    document::DOMOwner, element::FocusWithinSnapUpdate, element_focusability::ElementFocusLayout,
};
use crate::core::page::{
    focus_controller::{FocusController, FocusDispatchScope, FocusFrameRef},
    focus_navigation_owner::{
        FocusNavigationFrameEffect, FocusNavigationFrameTree, FocusgroupGridQuery,
        FocusgroupGridResult, QueryGridFocusgroup,
    },
};
use crate::public::mojom::input::focus_type::FocusType;

/// The Page -> engine edges of one LocalFrame's focus owners. Each call is
/// answered at the time it is made; nothing is queued past a focus/blur
/// listener, and none has a successful missing-owner default.
// Kept: upward facet (LocalFrame focus owners -> the browser Page's Document
// lifecycle and LayoutView).
pub trait LocalFrameFocusHost {
    /// LocalFrameView's LayoutView, lent for one read. False when the frame
    /// no longer has a live Layout owner (the read did not run).
    fn WithLayout(&self, read: &mut dyn FnMut(&LayoutEngine)) -> bool;
    /// The same LayoutView, lent for one Layout mutation.
    fn WithLayoutMut(&self, write: &mut dyn FnMut(&mut LayoutEngine)) -> bool;
    /// Document::UpdateStyleAndLayoutTree.
    fn UpdateStyleAndLayoutTree(&self);
    /// Document::UpdateStyleAndLayout(DocumentUpdateReason::kFocus).
    fn UpdateStyleAndLayout(&self);
    /// Document::UpdateStyleAndLayoutForNode.
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64);
    /// LocalFrame::View() is live.
    fn HasView(&self) -> bool;
    /// FocusController::IsFocused of the frame's Page.
    fn IsPageFocused(&self) -> bool;
    /// The Page's FrameTree relations seen from this frame.
    fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>>;
    /// FocusController::FocusedOrMainFrame's controller, this frame and the
    /// element `node` of its Document, for Document::SetFocusedElement's
    /// FocusController notifications.
    fn PageFocusTarget(&self, node: u64)
        -> Option<(Rc<FocusController>, FocusFrameRef, dom::Element)>;
    /// ChromeClient::CanTakeFocus.
    fn CanTakeFocus(&self, direction: FocusType) -> bool;
    /// ChromeClient::TakeFocus.
    fn TakeFocus(&self, direction: FocusType);
    /// LocalFrame / FrameSelection / InputMethodController notifications of
    /// FocusController::FocusHasChanged and SetActive.
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect);
    /// AutoscrollController::StopAutoscroll, releasing the autoscroll node
    /// through the call's focus dispatcher.
    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>);
    /// InterestTargetController::HandleInterestForHoverOrFocus.
    fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool);
    /// The frame view's result of a native ScrollIntoView (offsets and
    /// programmatic scroll requests), applied by the frame's scroll owner.
    fn ApplyNativeScrollResult(&self, result: layout::values::NativeScrollResult);
    /// ChromeClient::FocusedElementChanged and the frame's focus-dependent
    /// owners (validation message, repaint) after Document::SetFocusedElement.
    fn FocusedElementChanged(
        &self,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: FocusType,
    );
}

/// One LocalFrame's focus leaves for its current Document: the Layout reads
/// and lifecycle steps the focus owners (Document focus transaction,
/// sequential navigation, focusgroups, Element::UpdateSelectionOnFocus)
/// take, over the live Document and the frame's [`LocalFrameFocusHost`].
pub struct LocalFrameFocus {
    document: DOMOwner,
    host: Rc<dyn LocalFrameFocusHost>,
}

impl LocalFrameFocus {
    pub fn new(document: DOMOwner, host: Rc<dyn LocalFrameFocusHost>) -> Rc<Self> {
        Rc::new(Self { document, host })
    }

    pub fn Host(&self) -> &Rc<dyn LocalFrameFocusHost> {
        &self.host
    }

    fn Read<T>(&self, read: impl FnOnce(&LayoutEngine) -> T) -> Option<T> {
        let mut read = Some(read);
        let mut result = None;
        self.host.WithLayout(&mut |engine: &LayoutEngine| {
            if let Some(read) = read.take() {
                result = Some(read(engine));
            }
        });
        result
    }

    fn Write<T>(&self, write: impl FnOnce(&mut LayoutEngine) -> T) -> Option<T> {
        let mut write = Some(write);
        let mut result = None;
        self.host.WithLayoutMut(&mut |engine: &mut LayoutEngine| {
            if let Some(write) = write.take() {
                result = Some(write(engine));
            }
        });
        result
    }

    // --- Layout reads at the synchronous focus lifecycle barrier. ---

    /// Document::UpdateStyleAndLayout(kFocus) before focus traversal.
    pub fn UpdateStyleAndLayoutForFocus(&self) {
        self.host.UpdateStyleAndLayout();
    }

    /// The node's LayoutObject facts focus navigation reads.
    pub fn Facts(&self, node_id: u64) -> Option<LayoutFocusNavigationFacts> {
        self.Read(|engine| {
            engine
                .Query().Output()?
                .Node(node_id)
                .map(|node| node.FocusNavigationFacts())
        })
        .flatten()
    }

    /// LayoutBox::ReadingFlowElements of a reading-flow container.
    pub fn ReadingFlowNodes(&self, node_id: u64) -> Vec<u64> {
        self.Read(|engine| {
            engine
                .Query().Output()
                .and_then(|output| output.Node(node_id))
                .map_or_else(Vec::new, |node| node.ReadingFlowNodes())
        })
        .unwrap_or_default()
    }

    /// AutomaticGridFocusgroupStructureInfo over the frame's LayoutTable.
    pub fn GridFocusgroup(
        &self,
        root: u64,
        query: FocusgroupGridQuery,
    ) -> Option<FocusgroupGridResult> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        self.Read(|engine| QueryGridFocusgroup(document, engine.Query().Output()?, root, query))
            .flatten()
    }

    // --- Document::SetFocusedElement's lifecycle and LayoutObject leaves. ---

    pub fn PageFocusTarget(
        &self,
        node: u64,
    ) -> Option<(Rc<FocusController>, FocusFrameRef, dom::Element)> {
        self.host.PageFocusTarget(node)
    }

    /// Document::clear_focused_element_timer_.Stop(). The translated
    /// Document never schedules the deferred clear (ClearFocusedElementSoon
    /// is not reached by this embedding), so there is no running timer.
    pub fn StopClearFocusedElementTimer(&self) {}

    /// Document::GetFrame() != nullptr: the Document is its frame's active
    /// Document.
    pub fn HasFrame(&self) -> bool {
        self.document.borrow().GetDocument().IsActive()
    }

    pub fn IsPageFocused(&self) -> bool {
        self.host.IsPageFocused()
    }

    /// Document::UpdateStyleAndLayoutTreeForElement: the style and layout
    /// tree phase for the element's ancestors.
    pub fn UpdateStyleAndLayoutTreeForElement(&self, _node_id: u64) {
        self.host.UpdateStyleAndLayoutTree();
    }

    pub fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        self.host.UpdateStyleAndLayoutForNode(node_id);
    }

    pub fn UpdateStyleAndLayoutTree(&self) {
        self.host.UpdateStyleAndLayoutTree();
    }

    /// IsA<LayoutEmbeddedContent>(GetLayoutObject()) after the layout update
    /// Element::UpdateSelectionOnFocus performs.
    pub fn IsLayoutEmbeddedContent(&self, node_id: u64) -> bool {
        self.host.UpdateStyleAndLayout();
        self.Facts(node_id)
            .is_some_and(|facts| facts.is_embedded_content)
    }

    /// Element::ScrollIntoViewNoVisualUpdate with partial horizontal
    /// scrolling disabled (element.cc:8750-8757): the frame view's
    /// NativeScrollSource::ScrollFocusIntoView(true), then the frame's
    /// scroll owner applies the result.
    pub fn ScrollBoundingBoxForFocusIntoView(&self, node_id: u64) {
        let result = self
            .Write(|engine| {
                engine
                    .ScrollMut()
                    .NativeScrollSource(node_id)
                    .map(|mut source| source.ScrollFocusIntoView(true))
            })
            .flatten();
        if let Some(result) = result {
            self.host.ApplyNativeScrollResult(result);
        }
    }

    /// Element::SetFocused's editing facts and the snap containers'
    /// UpdateFocusDataForSnapAreas (element.cc SetFocused,
    /// snap_coordinator.cc), on the frame's resident Layout.
    pub fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate) {
        // Layout reads the live Document through its call-scoped lease, so
        // the shared borrow spans the Apply calls below.
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let editing_facts = {
            update
                .editing_fact_nodes
                .into_iter()
                .filter_map(|node_id| {
                    document
                        .FindNodeById(node_id)
                        .map(|node| (node_id, document.EditingNodeFacts(node)))
                })
                .collect::<Vec<_>>()
        };
        let snap_container_candidates = update.snap_container_candidates;
        // Layout's Apply door leases the live Document for the call; the
        // host's layout borrow does not touch the DOM owner.
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        self.Write(|layout| {
            for (node_id, facts) in editing_facts {
                layout.Apply(
                    document,
                    layout::mutation::LayoutMutation::Selection(
                        layout::queries::selection::SelectionMutation::UpdateEditingNodeFactsForFocus {
                            node_id,
                            facts,
                        },
                    ),
                );
            }
            for node_id in snap_container_candidates {
                if let Some(mut source) = layout.ScrollMut().NativeScrollSource(node_id) {
                    source.UpdateFocusDataForSnapAreas();
                }
            }
        });
    }

    /// Document::NotifyFocusedElementChanged (document.cc:6120-6157): the
    /// Window's Navigation API, then the ChromeClient and the frame's
    /// focus-dependent owners.
    pub fn NotifyFocusedElementChanged(
        &self,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: FocusType,
    ) {
        let navigation = self.document.borrow().GetDocument().WindowNavigationApiOwner();
        if let Some(navigation) = navigation {
            navigation.FocusedElementChanged();
        }
        self.host
            .FocusedElementChanged(old_node_id, new_node_id, focus_type);
    }

    // --- LocalFrame / Page leaves of focus navigation. ---

    pub fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>> {
        self.host.FrameTree()
    }

    pub fn HasView(&self) -> bool {
        self.host.HasView()
    }

    /// Page::Paused. Rechrom has no Page pauser (no nested message loop or
    /// debugger pause), so a Page that runs a focus transaction is running.
    pub fn IsPagePaused(&self) -> bool {
        false
    }

    pub fn CanTakeFocus(&self, direction: FocusType) -> bool {
        self.host.CanTakeFocus(direction)
    }

    pub fn TakeFocus(&self, direction: FocusType) {
        self.host.TakeFocus(direction)
    }

    pub fn FrameEffect(&self, effect: FocusNavigationFrameEffect) {
        self.host.FrameEffect(effect)
    }

    pub fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.host.StopAutoscroll(scope)
    }

    pub fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool) {
        self.host.HandleInterestForHoverOrFocus(node_id, focused)
    }
}

/// Element::GetLayoutObject and its LayoutBox facts on the frame's resident
/// LayoutObject tree.
impl ElementFocusLayout for LocalFrameFocus {
    fn HasLayoutObject(&self, node_id: u64) -> bool {
        self.Read(|engine| {
            engine
                .EventRegistry()
                .EventRegistryLayout(Some(node_id))
                .is_some()
        })
        .unwrap_or(false)
    }
    fn IsUserScrollable(&self, node_id: u64) -> bool {
        self.Facts(node_id)
            .is_some_and(|facts| facts.is_user_scrollable)
    }
    fn IsCanvasLayoutObject(&self, node_id: u64) -> bool {
        self.Facts(node_id).is_some_and(|facts| facts.is_canvas)
    }
}
