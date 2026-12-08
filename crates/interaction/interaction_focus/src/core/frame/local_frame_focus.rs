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
//! here over the live Document, the frame's FrameView (reads) and its
//! FrameHost (Layout writes, scroll results); only the real Page -> engine
//! edges stay behind [`LocalFrameFocusHost`]: the FrameTree's focus
//! identities, ChromeClient's focus traversal, the autoscroll owner and the
//! embedder's focus notifications. One host implementation serves the root
//! and every child LocalFrame.

use std::rc::Rc;

use interaction_hit_testing::frame::{FrameHost, FrameView, InteractionFrameId};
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
/// listener, and none has a successful missing-owner default. The Layout
/// reads and writes (snap areas, scroll into view) go through the frame's
/// FrameHost / FrameView, and the FocusController target is resolved here.
// Kept: upward facet. The FrameTree's FocusFrame identities (shared with
// EventHandler's frame domain in the embedder), ChromeClient's focus
// traversal (CanTakeFocus / TakeFocus) and FocusedElementChanged, the
// Page's AutoscrollController and InterestTargetController, and the
// LocalFrame notifications of FocusController (FrameEffect).
pub trait LocalFrameFocusHost {
    /// The Page's FrameTree relations seen from this frame.
    fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>>;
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
    /// The frame and its frame tree's FrameHost: the Layout reads and the
    /// view / Page facts come from the frame's borrowed FrameView.
    frame: Option<(InteractionFrameId, Rc<dyn FrameHost>)>,
}

impl LocalFrameFocus {
    pub fn new(
        document: DOMOwner,
        host: Rc<dyn LocalFrameFocusHost>,
        frame: Option<(InteractionFrameId, Rc<dyn FrameHost>)>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            host,
            frame,
        })
    }

    pub fn Host(&self) -> &Rc<dyn LocalFrameFocusHost> {
        &self.host
    }

    /// The Document's lifecycle, whose frame view runs
    /// Document::UpdateStyleAndLayout* (core/dom/document.cc).
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.document.borrow().GetDocument().Lifecycle().clone()
    }

    /// One read of the frame's view while it holds this Document
    /// (LocalFrame::GetDocument); None once the Document was replaced, the
    /// frame detached or an owner is borrowed up the stack.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        let (frame, host) = self.frame.as_ref()?;
        (**host)
            .ReadFrameView(*frame, |view| {
                Rc::ptr_eq(view.document, &self.document).then(|| read(view))
            })
            .ok()
            .flatten()
    }

    /// LocalFrameView's LayoutView, for one read.
    fn Read<T>(&self, read: impl FnOnce(&LayoutEngine) -> T) -> Option<T> {
        self.ReadView(|view| read(view.layout))
    }

    /// LocalFrameView's LayoutView lent mutably for one change, through the
    /// frame's FrameHost Layout door.
    fn Write<T>(&self, write: impl FnOnce(&mut LayoutEngine) -> T) -> Option<T> {
        let (frame, host) = self.frame.as_ref()?;
        (**host).MutateLayout(*frame, write)
    }

    // --- Layout reads at the synchronous focus lifecycle barrier. ---

    /// Document::UpdateStyleAndLayout(kFocus) before focus traversal.
    pub fn UpdateStyleAndLayoutForFocus(&self) {
        self.DocumentLifecycle().UpdateStyleAndLayout();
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

    /// FocusController::FocusedOrMainFrame's controller, this frame and the
    /// element `node` of its Document, for Document::SetFocusedElement's
    /// FocusController notifications (document.cc:6120-6157): the Page's
    /// FocusController, this frame in the Page's FrameTree and the element
    /// while the Document is its frame's active Document.
    pub fn PageFocusTarget(
        &self,
        node: u64,
    ) -> Option<(Rc<FocusController>, FocusFrameRef, dom::Element)> {
        if !self.HasFrame() {
            return None;
        }
        let tree = self.host.FrameTree()?;
        let controller = tree.Controller()?;
        let frame = tree.Frame()?;
        let element = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.ElementHandle(document.FindNodeById(node)?)
        }?;
        Some((controller, frame, element))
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

    /// FocusController::IsFocused of the frame's Page.
    pub fn IsPageFocused(&self) -> bool {
        self.ReadView(|view| view.page.page_focused).unwrap_or(false)
    }

    /// Document::UpdateStyleAndLayoutTreeForElement: the style and layout
    /// tree phase for the element's ancestors.
    pub fn UpdateStyleAndLayoutTreeForElement(&self, _node_id: u64) {
        self.DocumentLifecycle().UpdateStyleAndLayoutTree();
    }

    pub fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        self.DocumentLifecycle().UpdateStyleAndLayoutForNode(node_id);
    }

    pub fn UpdateStyleAndLayoutTree(&self) {
        self.DocumentLifecycle().UpdateStyleAndLayoutTree();
    }

    /// IsA<LayoutEmbeddedContent>(GetLayoutObject()) after the layout update
    /// Element::UpdateSelectionOnFocus performs.
    pub fn IsLayoutEmbeddedContent(&self, node_id: u64) -> bool {
        self.DocumentLifecycle().UpdateStyleAndLayout();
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
        if let (Some(result), Some((frame, host))) = (result, self.frame.as_ref()) {
            interaction_hit_testing::frame::AssertNoFrameViewOpen("FrameHost::DidScroll");
            host.DidScroll(*frame, result);
        }
    }

    /// Element::SetFocused's editing facts and the snap containers'
    /// UpdateFocusDataForSnapAreas (element.cc SetFocused,
    /// snap_coordinator.cc), on the frame's resident Layout.
    pub fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate) {
        // Layout reads the focused element's editing facts on the live node
        // (Node::IsEditable / CanStartSelection), so only the snap containers
        // are updated here.
        let snap_container_candidates = update.snap_container_candidates;
        self.Write(|layout| {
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

    /// LocalFrame::View() is live: the frame's view serves focus navigation
    /// once its Document is active and laid out.
    pub fn HasView(&self) -> bool {
        self.ReadView(|view| view.view.has_view && view.LayoutOutput().is_some())
            .unwrap_or(false)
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
