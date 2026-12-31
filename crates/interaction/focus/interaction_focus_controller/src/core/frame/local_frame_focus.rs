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
//! here over the live Document, the frame's FrameView (reads) and the Page's
//! FrameHost (Layout writes, scroll results); the frame and its Page are the
//! concrete `FocusFrame` / `FocusPage` (ChromeClient's focus traversal
//! included). Only the notifications to owners above this package stay
//! behind [`LocalFrameFocusClient`]. The same type serves the main frame and
//! every child LocalFrame.

use std::rc::Rc;

use interaction_hit_testing::frame::{FrameHost, FrameView};
use layout::result::LayoutFocusNavigationFacts;

use crate::core::dom::{
    document::DOMOwner, element::FocusWithinSnapUpdate, element_focusability::ElementFocusLayout,
};
use crate::core::page::{
    focus_controller::{FocusController, FocusDispatchScope, FocusFrameRef},
    focus_navigation::FocusNavigationCounts,
    focus_navigation_owner::{
        FocusNavigationFrameEffect, FocusgroupGridQuery, FocusgroupGridResult,
        QueryGridFocusgroup,
    },
};
use crate::public::mojom::input::focus_type::FocusType;

/// The LocalFrame owners above this package that a Document's focus code
/// notifies. Each call is answered at the time it is made; nothing is
/// queued past a focus/blur listener.
// The frame's EventHandler and the Page's AutoscrollController
// (EventHandler::StopAutoscroll), the Page's ValidationMessageClient and
// ChromeClient::FocusedElementChanged (Document::NotifyFocusedElementChanged)
// and the frame's FrameSelection / InputMethodController notifications of
// FocusController live in the facade, above interaction_focus.
// Kept: Blink LocalFrame/Page focus clients (EventHandler, AutoscrollController, ChromeClient), impl in interaction (focus_unit::FrameFocusLeaves).
pub trait LocalFrameFocusClient {
    /// LocalFrame / FrameSelection / InputMethodController notifications of
    /// FocusController::FocusHasChanged and SetActive.
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect);
    /// AutoscrollController::StopAutoscroll, releasing the autoscroll node
    /// through the call's focus dispatcher.
    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>);
    /// InterestTargetController::HandleInterestForHoverOrFocus.
    fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool);
    /// Document::clear_focused_element_timer_.Stop() (document.cc:5900):
    /// the timer's task is posted on the frame's task runner, which the
    /// facade owns.
    fn StopClearFocusedElementTimer(&self);
    /// ChromeClient::FocusedElementChanged and the Page's focus-dependent
    /// owners (ValidationMessageClient::DidChangeFocusTo, the frame's
    /// repaint) after Document::SetFocusedElement.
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
/// take, over the live Document, the frame and its Page.
pub struct LocalFrameFocus {
    document: DOMOwner,
    /// The LocalFrame of this Document; its Page lends the FrameHost the
    /// Layout reads (FrameView) and writes go through.
    frame: FocusFrameRef,
    client: Rc<dyn LocalFrameFocusClient>,
}

impl LocalFrameFocus {
    pub fn new(
        document: DOMOwner,
        frame: FocusFrameRef,
        client: Rc<dyn LocalFrameFocusClient>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            frame,
            client,
        })
    }

    /// The LocalFrame of this Document.
    pub fn Frame(&self) -> &FocusFrameRef {
        &self.frame
    }

    /// The Page's FrameHost, while the Page lives.
    fn Host(&self) -> Option<Rc<dyn FrameHost>> {
        Some(self.frame.Page()?.Host().clone())
    }

    /// The Document's lifecycle, whose frame view runs
    /// Document::UpdateStyleAndLayout* (core/dom/document.cc).
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        // Every caller runs one Document::UpdateStyleAndLayout* step.
        FocusNavigationCounts::NoteLifecycleUpdate();
        self.document.borrow().GetDocument().Lifecycle().clone()
    }

    /// One read of the frame's view while it holds this Document
    /// (LocalFrame::GetDocument); None once the Document was replaced, the
    /// frame detached or an owner is borrowed up the stack.
    fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        let host = self.Host()?;
        (*host)
            .ReadFrameView(self.frame.Id(), |view| {
                Rc::ptr_eq(view.document, &self.document).then(|| read(view))
            })
            .ok()
            .flatten()
    }

    /// LocalFrameView's LayoutView, for one read (Element::GetLayoutObject):
    /// the frame host's lean Layout door, not a whole FrameView. Sequential
    /// focus navigation reads it per candidate element.
    fn Read<T>(&self, read: impl FnOnce(&dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        FocusNavigationCounts::NoteLayoutRead();
        let host = self.Host()?;
        (*host)
            .ReadLayout(self.frame.Id(), |document, layout| {
                Rc::ptr_eq(document, &self.document).then(|| read(layout))
            })
            .ok()
            .flatten()
    }

    /// LocalFrameView's LayoutView lent mutably for one change, through the
    /// frame's FrameHost Layout door.
    fn Write<T>(&self, write: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        let host = self.Host()?;
        (*host).MutateLayout(self.frame.Id(), write)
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
        let controller = self.frame.Page()?.Controller();
        let frame = self.frame.clone();
        let element = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.ElementHandle(document.FindNodeById(node)?)
        }?;
        Some((controller, frame, element))
    }

    /// Document::clear_focused_element_timer_.Stop() (document.cc:5900):
    /// the one-shot Document::ClearFocusedElementIfNeeded posted on the
    /// frame's kInternalUserInteraction task runner.
    pub fn StopClearFocusedElementTimer(&self) {
        self.client.StopClearFocusedElementTimer()
    }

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
        if let (Some(result), Some(host)) = (result, self.Host()) {
            interaction_hit_testing::frame::AssertNoFrameViewOpen("FrameHost::DidScroll");
            host.DidScroll(self.frame.Id(), result);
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
        self.client
            .FocusedElementChanged(old_node_id, new_node_id, focus_type);
    }

    // --- LocalFrame / Page leaves of focus navigation. ---

    /// LocalFrame::View() is live. Blink creates the LocalFrameView when the
    /// Document commits (LocalFrame::CreateView from
    /// LocalFrameClientImpl::TransitionToCommittedForNewPage), before its
    /// first layout, so FocusController::FocusHasChanged
    /// (focus_controller.cc:1953-1976) and SetFocusedFrame
    /// (focus_controller.cc:1784-1855) reach the frame's FrameSelection as
    /// soon as the Document is active. Waiting for a layout result here
    /// dropped Selection().SetFrameIsFocused(true) when the page was focused
    /// before its first lifecycle, so :focus and :focus-visible
    /// (SelectorChecker IsFrameFocused) never matched afterwards.
    pub fn HasView(&self) -> bool {
        self.ReadView(|view| view.view.has_view).unwrap_or(false)
    }

    /// Page::Paused. Rechrom has no Page pauser (no nested message loop or
    /// debugger pause), so a Page that runs a focus transaction is running.
    pub fn IsPagePaused(&self) -> bool {
        false
    }

    pub fn FrameEffect(&self, effect: FocusNavigationFrameEffect) {
        self.client.FrameEffect(effect)
    }

    pub fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.client.StopAutoscroll(scope)
    }

    pub fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool) {
        self.client.HandleInterestForHoverOrFocus(node_id, focused)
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
