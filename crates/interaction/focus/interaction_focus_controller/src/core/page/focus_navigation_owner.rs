// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! ◆ FocusUnit: one LocalFrame's retained sequential focus owner.
//!
//! Source: core/page/focus_controller.cc:2043-2062,2100-2274 and
//! core/dom/document.cc:6257-6351. Navigation runs in the translated
//! FocusController/ScopedFocusNavigation, over the original DOM and Layout.
//! No tree, ComputedStyle, or layout owner is copied here.
//!
//! The facade's FocusUnit retains one assembly per Document/LocalFrame
//! lifetime (`FrameFocus`); a new assembly on each key would lose
//! FocusController's focused-frame state. Its Rc views are stable during
//! listener reentry, while the caller supplies the current call-scoped
//! FocusDispatchScope at each entry. Missing element, focusgroup,
//! pseudo-element and embedder operations are required ports, rather than
//! feature guesses or successful no-op default handlers.
//!
//! The Page and Frame views are the concrete `FocusPage` / `FocusFrame` over
//! the embedder's frame tree (focus_page.rs), which DOM does not own; the
//! Document view's leaves
//! (`DocumentFocusHost`) and its traversal (`FocusNavigationTree`) are the
//! concrete `PageFocusNavigationOwner` and `FocusNavigationTree` below. The
//! LocalFrame's Layout reads and frame leaves are the frame's one
//! `LocalFrameFocus` (core/frame/local_frame_focus.rs).

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use dom::{persistent_document::DOMShadowRootMode, DOMNamespace, DOMNodeType, Document, UserInteractionState};
use interaction_event_dispatch::core::{
    dom::events::{event::EventTargetRef, node_event_targets::DomEventTargets},
    events::{keyboard_event::KeyboardEventRef, ui_event::InputDeviceCapabilitiesRef},
};
use layout_style::style::computed_style_constants::PseudoId;

use super::{
    focus_controller::{
        FocusController, FocusDispatchScope, FocusDocumentRef, FocusEventDispatch, FocusFrameRef,
    },
    focus_navigation::{FocusNavigationFacts, FocusNavigationNode as Node, FocusgroupSegment},
    focusgroup_controller_utils,
};
use crate::core::dom::{
    document::{self as focus_document, DOMOwner},
    document_focus::DocumentFocus,
    element::FocusWithinSnapUpdate,
    element_focusability::ElementFocusability,
    focus_params::FocusParams,
};
use crate::core::frame::local_frame_focus::LocalFrameFocus;
use crate::public::mojom::input::focus_type::FocusType;

mod focusgroup;
pub use focusgroup::{BorrowedGrid, KeyboardFocusgroup, NativeArrowKeyElement, QueryGridFocusgroup};
pub use super::grid_focusgroup_structure_info::{
    GridQuery as FocusgroupGridQuery, GridResult as FocusgroupGridResult,
};

#[derive(Clone, Copy, Debug)]
pub struct FocusNavigationPolicy {
    pub tabs_to_links: bool,
    pub spatial_navigation_enabled: bool,
}

/// Element virtual results which are not owned by the navigation algorithm.
/// Focusability is queried separately at its source call sites: structural
/// Facts must not perform an extra IsFocusable/IsKeyboardFocusable calculation.
#[derive(Clone, Copy, Debug)]
pub struct FocusNavigationElementFacts {
    pub has_custom_focus_logic: bool,
    pub is_plugin: bool,
    pub is_scroll_marker_scope: bool,
    /// Element::GetIntegralAttribute's HTML integer parsing, owned by Element.
    pub integral_tab_index: Option<i32>,
}

#[derive(Clone, Copy, Debug)]
pub struct FocusNavigationFrameState {
    pub has_view: bool,
    pub is_active: bool,
    pub unload_started: bool,
    pub is_page_paused: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum FocusNavigationFrameEffect {
    SelectionFrameIsFocused(bool),
    DidFocus,
    ShowVirtualKeyboardOnElementFocus,
    StopAutoscroll,
    SelectionPageActivationChanged,
}



/// Synchronous source focus actions of retained navigation: the frame and
/// Document transaction leaves. Scope carries the current listener binding,
/// so none of these retains a dispatcher borrowed from a previous event. The
/// Document focus transaction is the Document's one focus owner
/// (`DocumentFocus`); navigation never edits focused_element itself.
pub struct PageFocusNavigationActions {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    /// ◆ FocusUnit: the Document's one focus owner.
    focus: Rc<DocumentFocus>,
    /// The LocalFrame's Layout reads and frame leaves.
    frame: Rc<LocalFrameFocus>,
}

impl PageFocusNavigationActions {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        frame: Rc<LocalFrameFocus>,
        focus: Rc<DocumentFocus>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            focus,
            frame,
        })
    }

    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.document
    }
    pub fn DocumentFocus(&self) -> &Rc<DocumentFocus> {
        &self.focus
    }
    pub fn Layout(&self) -> &Rc<LocalFrameFocus> {
        &self.frame
    }

    /// Element::IsFocusable over the live DOM and the current focus identity.
    pub fn IsFocusable(&self, node_id: u64) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let focused = self.state.borrow().focused_element;
        document.FindNodeById(node_id).is_some_and(|index| {
            ElementFocusability::new(document, self.frame.as_ref(), focused).IsFocusable(index)
        })
    }

    fn FrameState(&self) -> FocusNavigationFrameState {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        FocusNavigationFrameState {
            has_view: self.frame.HasView(),
            is_active: document.IsActive(),
            unload_started: document.UnloadStarted(),
            is_page_paused: self.frame.IsPagePaused(),
        }
    }

    fn Focus(&self, node_id: u64, params: &FocusParams, scope: &FocusDispatchScope<'_>) {
        if self.IsFocusable(node_id) {
            self.focus.FocusWithParamsAndScope(node_id, params, scope);
        }
    }

    fn SetFocusedElement(
        &self,
        node_id: Option<u64>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        self.focus.SetFocusedElementWithScope(node_id, params, scope)
    }

    fn ClearFocusedElement(&self, scope: &FocusDispatchScope<'_>) {
        self.focus.ClearFocusedElementWithScope(scope)
    }

    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.frame.StopAutoscroll(scope);
    }
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect) {
        match effect {
            FocusNavigationFrameEffect::SelectionFrameIsFocused(focused) => {
                self.focus.Client().SetSelectionFrameIsFocused(focused);
            }
            FocusNavigationFrameEffect::SelectionPageActivationChanged => {
                self.focus.Client().SelectionPageActivationChanged();
            }
            _ => {}
        }
        self.frame.FrameEffect(effect)
    }

    fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool) {
        self.frame.HandleInterestForHoverOrFocus(node_id, focused)
    }

    fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate) {
        self.frame.UpdateFocusDataForSnapAreas(update)
    }

    fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        let document = self.document.borrow().GetDocument().RootHandle().Identity();
        scope
            .focus_events
            .expect("focus navigation requires a call-scoped canonical dispatcher")
            .DispatchWindowFocusEventInDocument(document, event_type)
    }
}

/// DOM-owned virtuals used by the retained traversal. Only scalar Layout facts
/// cross the package boundary; focusgroup and pseudo identity stay canonical.
pub struct PageFocusNavigationSpecialOwners {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    layout: Rc<LocalFrameFocus>,
    policy: FocusNavigationPolicy,
    /// The LocalFrame whose Document this is (HTMLFrameOwnerElement::
    /// ContentFrame resolves through its Page).
    frame: FocusFrameRef,
}

impl PageFocusNavigationSpecialOwners {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        layout: Rc<LocalFrameFocus>,
        policy: FocusNavigationPolicy,
        frame: FocusFrameRef,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            layout,
            policy,
            frame,
        })
    }

    fn NodeId(&self, target: &EventTargetRef) -> Option<u64> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target)
    }

    fn Read<T>(&self, node_id: u64, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(node_id)?))
    }

    /// The Element's focus virtuals over the live node. Keyed by node id: the
    /// traversal asks this for every candidate element, and resolving an
    /// EventTarget per element would create one wrapper per visited node.
    fn Focusability<T>(
        &self,
        id: u64,
        read: impl FnOnce(&ElementFocusability<'_>, usize) -> T,
    ) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(id)?;
        let focused = self.state.borrow().focused_element;
        let focusability = ElementFocusability::new(document, self.layout.as_ref(), focused);
        Some(read(&focusability, index))
    }

    fn Focusgroup<T>(&self, read: impl FnOnce(&focusgroup::PageFocusgroup<'_>) -> T) -> T {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        read(&focusgroup::PageFocusgroup::new(
            document,
            self.layout.as_ref(),
            self.state.borrow().focused_element,
            self.policy,
        ))
    }
}

// Element virtuals the DOM's structural navigation facts do not hold. Each
// is required: an embedding with a disabled feature supplies its actual
// disabled state (the keyboard policy), not a silent default. Focusability
// is queried at its source call sites; structural Facts never perform an
// extra IsFocusable/IsKeyboardFocusable calculation. An iframe element is
// not proof of an attached child frame (ContentFrame resolves the actual
// frame owner). The LayoutTreeBuilderTraversal relations use the DOM/pseudo
// owner (pseudo-element siblings, display:contents and column pseudo
// ancestors skipped for LayoutParent), not the LayoutObject tree.
impl PageFocusNavigationSpecialOwners {
    fn KeyboardPolicy(&self) -> FocusNavigationPolicy {
        self.policy
    }
    fn ElementFacts(&self, node_id: u64) -> FocusNavigationElementFacts {
        self.Read(node_id, |document, index| {
            let node = document.Node(index);
            FocusNavigationElementFacts {
                // HTMLInputElement::HasCustomFocusLogic -> InputTypeView: true
                // except MultipleFieldsTemporalInputTypeView, whose field
                // elements take part in sequential navigation
                // (multiple_fields_temporal_input_type_view.cc:229-231).
                has_custom_focus_logic: (document.InputType(index).is_some()
                    && document.DateTimePickerIndicator(index).is_none())
                    || node.IsHTMLElement("textarea"),
                is_plugin: document.ContextMenuIsPluginElement(index),
                is_scroll_marker_scope: document
                    .PseudoElementFacts(index)
                    .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker),
                integral_tab_index: document.IntegralAttribute(index, "tabindex"),
            }
        })
        .unwrap_or(FocusNavigationElementFacts {
            has_custom_focus_logic: false,
            is_plugin: false,
            is_scroll_marker_scope: false,
            integral_tab_index: None,
        })
    }

    fn IsFocusable(&self, node_id: u64) -> bool {
        self.Focusability(node_id, |focusability, index| {
            focusability.IsFocusable(index)
        })
        .unwrap_or(false)
    }

    fn IsKeyboardFocusable(&self, node_id: u64) -> bool {
        self.Focusability(node_id, |focusability, index| {
            focusability.IsKeyboardFocusable(
                index,
                self.policy.tabs_to_links,
                self.policy.spatial_navigation_enabled,
            )
        })
        .unwrap_or(false)
    }

    fn ScrollMarkerOrigin(&self, node_id: u64) -> Option<u64> {
        self.Read(node_id, |document, index| {
            document
                .PseudoElementFacts(index)
                .filter(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
                .map(|facts| document.Node(facts.originating_element).Id())
        })?
    }

    fn ScrollMarkerFor(&self, node_id: u64) -> Option<u64> {
        self.Read(node_id, |document, index| {
            document
                .GeneratedPseudoElement(index, PseudoId::kPseudoIdScrollMarker)
                .map(|marker| document.Node(marker).Id())
        })?
    }

    fn FocusgroupSegment(&self, node_id: u64) -> Option<FocusgroupSegment> {
        self.Focusgroup(|tree| focusgroup_controller_utils::Segment(tree, Node(node_id)))
    }

    fn FocusgroupSegmentEntry(&self, segment: FocusgroupSegment) -> Node {
        self.Focusgroup(|tree| {
            focusgroup_controller_utils::GetEntryElementForFocusgroupSegmentFromFirst(
                tree,
                segment.first,
                segment.owner,
            )
        })
    }

    fn FocusedDirectionalKeyHandlerRoot(&self) -> Option<u64> {
        self.Focusgroup(|tree| {
            focusgroup_controller_utils::GetDirectionalKeyHandlerRootForFocusedElement(tree)
                .map(|node| node.0)
        })
    }

    fn FocusgroupOwner(&self, node_id: u64) -> Option<u64> {
        self.Focusgroup(|tree| {
            focusgroup_controller_utils::GetFocusgroupOwnerOfItem(tree, Node(node_id))
                .map(|node| node.0)
        })
    }

    fn ContentFrame(&self, target: &EventTargetRef) -> Option<FocusFrameRef> {
        self.frame
            .Page()?
            .ContentFrame(self.frame.Id(), self.NodeId(target)?)
    }

    fn LayoutTreeBuilderLayoutParent(&self, node_id: u64) -> Option<u64> {
        self.Read(node_id, |document, index| {
            document
                .LayoutTreeBuilderParent(index)
                .map(|parent| document.Node(parent).Id())
        })?
    }

    fn LayoutTreeBuilderFirstChild(&self, node_id: u64) -> Option<u64> {
        self.Read(node_id, |document, index| {
            document
                .LayoutTreeBuilderFirstChild(index)
                .map(|child| document.Node(child).Id())
        })?
    }

    fn LayoutTreeBuilderNextSibling(&self, node_id: u64) -> Option<u64> {
        self.Read(node_id, |document, index| {
            document
                .LayoutTreeBuilderNextSibling(index)
                .map(|sibling| document.Node(sibling).Id())
        })?
    }
}

/// Retained assembly: construct once for this Document/LocalFrame lifetime.
/// Page/Frame/Document views share one Rc allocation, preserving the source
/// pointer comparisons in FocusController across repeated trait projections.
/// The embedding applies genuine activation/focus transitions to Controller;
/// construction never synthesizes a transition to initialize its state.
pub struct PageFocusNavigation {
    owner: Rc<PageFocusNavigationOwner>,
    controller: Rc<FocusController>,
}

impl PageFocusNavigation {
    /// FocusgroupController::HandleArrowKeyboardEvent for the turn's keyboard
    /// event (keyboard_event_manager.cc DefaultKeyboardEventHandler).
    pub fn HandleFocusgroupKeyboardEvent(
        &self,
        turn: &dyn FocusEventDispatch,
        event: &KeyboardEventRef,
    ) -> bool {
        focusgroup::HandleKeyboardEvent(self, turn, event)
    }
    /// The retained focus owners of `frame`'s current Document
    /// (LocalFrame::DidAttachDocument); the Document's focus owner registers
    /// with the frame's Page, whose FocusController it shares.
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        targets: Rc<DomEventTargets>,
        layout: Rc<LocalFrameFocus>,
        special: Rc<PageFocusNavigationSpecialOwners>,
        actions: Rc<PageFocusNavigationActions>,
        frame: FocusFrameRef,
    ) -> Self {
        assert!(
            Rc::ptr_eq(&document, &targets.DocumentOwner()),
            "focus navigation and dispatch must retain the same Document owner"
        );
        let page = frame
            .Page()
            .expect("a frame binds its Document within its Page");
        let owner = Rc::new_cyclic(|weak: &Weak<PageFocusNavigationOwner>| {
            let focus_document =
                focus_document::Document::new(document.clone(), state.clone(), weak.clone());
            let tree = Rc::new(FocusNavigationTree {
                document: document.clone(),
                targets: targets.clone(),
                layout: layout.clone(),
                special: special.clone(),
                frame: frame.clone(),
                focus_document: focus_document.clone(),
            });
            PageFocusNavigationOwner {
                focus_document,
                tree,
                document,
                state,
                targets,
                layout,
                special,
                actions,
                frame: frame.clone(),
            }
        });
        page.RegisterFrameOwner(frame.Id(), &owner);
        let controller = page.Controller();
        Self { owner, controller }
    }

    pub fn AdvanceFocus(
        &self,
        direction: FocusType,
        capabilities: InputDeviceCapabilitiesRef,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        self.controller
            .AdvanceFocusWithScope(direction, false, Some(capabilities), scope)
    }

    pub fn ControllerOwner(&self) -> Rc<FocusController> {
        self.controller.clone()
    }
    pub fn Element(&self, node: u64) -> Option<dom::Element> {
        self.owner.focus_document.ElementForNode(node)
    }
    pub fn Controller(&self) -> &FocusController {
        &self.controller
    }
    pub fn AdjustedTabIndex(&self, node: u64) -> i32 {
        super::focus_navigation::AdjustedTabIndex(self.owner.tree.as_ref(), Node(node))
    }
    /// The LocalFrame of this Document.
    pub fn Frame(&self) -> FocusFrameRef {
        self.owner.frame.clone()
    }
    pub fn Document(&self) -> FocusDocumentRef {
        self.owner.focus_document.clone()
    }
    pub fn ActiveElementNode(&self) -> Option<u64> {
        self.owner
            .focus_document
            .ActiveElement()
            .map(dom::Element::Id)
    }
    pub fn DocumentHasFocus(&self, page_active: bool, page_focused: bool) -> bool {
        let document = self.owner.focus_document.clone();
        self.owner.document.borrow().GetDocument().IsActive()
            && self
                .controller
                .IsDocumentFocusedWithPageState(&document, page_active, page_focused)
    }
}

/// The LocalFrame leaves of one Document's focus code and the Document's
/// focus host (`DocumentFocusHost`): its LocalFrame, lifecycle and
/// transaction leaves. The frame's `FocusFrame` runs FocusController's frame
/// leaves here while this is the frame's current Document.
pub struct PageFocusNavigationOwner {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    targets: Rc<DomEventTargets>,
    layout: Rc<LocalFrameFocus>,
    special: Rc<PageFocusNavigationSpecialOwners>,
    actions: Rc<PageFocusNavigationActions>,
    /// The LocalFrame whose Document this is.
    frame: FocusFrameRef,
    // The one focus Document view of this document for the owner's lifetime;
    // its Elements are (Document, node id) handles over the live DOM.
    focus_document: FocusDocumentRef,
    // The Document's traversal view (FocusNavigationTree).
    tree: Rc<FocusNavigationTree>,
}

// Source: focus_controller.cc:1808-1852,1862-1908,1957-1972,2397-2405,
// 2433-2443: the LocalFrame leaves FocusController calls on a frame
// (LocalFrame::View, GetDocument, Selection, DomWindow, GetEventHandler,
// GetInputMethodController, Client), for this Document.
impl PageFocusNavigationOwner {
    /// The Document's DOM owner.
    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.document
    }
    /// LocalFrame::GetDocument's focus view.
    pub fn FocusDocument(&self) -> FocusDocumentRef {
        self.focus_document.clone()
    }
    /// The Document is attached to its frame's Window.
    pub fn IsAttached(&self) -> bool {
        self.targets.WindowDocument().IsAttached()
    }
    /// LocalFrame::View() is live.
    pub fn HasView(&self) -> bool {
        self.actions.FrameState().has_view
    }
    pub fn SetSelectionFrameIsFocused(&self, focused: bool) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::SelectionFrameIsFocused(focused));
    }
    pub fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        self.actions.DispatchWindowEvent(event_type, scope)
    }
    pub fn DidFocus(&self) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::DidFocus)
    }
    pub fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.actions.StopAutoscroll(scope);
    }
    pub fn WillChangeInputMethodFocus(&self, scope: &FocusDispatchScope<'_>) {
        // Finishing composition can synchronously dispatch compositionend.
        // Borrow the current turn's listeners, as for the following blur.
        if let Some(events) = scope.focus_events {
            let document = self.document.borrow().GetDocument().RootHandle().Identity();
            events.WillChangeInputMethodFocus(document);
        }
    }
    pub fn SelectionPageActivationChanged(&self) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::SelectionPageActivationChanged)
    }
}

// `DocumentFocusHost`: the LocalFrame / lifecycle / transaction leaves of
// Document and Element focus code (core/dom/document.rs, element.rs). DOM
// reads and writes stay in those classes.
impl PageFocusNavigationOwner {
    // LocalFrame (document.h GetFrame, LocalFrame::View, Page::Paused).
    pub fn Frame(&self) -> Option<FocusFrameRef> {
        Some(self.frame.clone())
    }
    pub fn FocusController(&self) -> Option<Rc<FocusController>> {
        Some(self.frame.Page()?.Controller())
    }
    pub fn IsPagePaused(&self) -> bool {
        self.actions.FrameState().is_page_paused
    }
    // Document::SetFocusedElement / ClearFocusedElement (document.cc:5896-6157).
    pub fn SetFocusedElement(
        &self,
        element: Option<u64>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        self.actions.SetFocusedElement(element, params, scope)
    }
    pub fn ClearFocusedElement(&self, scope: &FocusDispatchScope<'_>) {
        self.actions.ClearFocusedElement(scope)
    }
    // Document::UpdateStyleAndLayoutForNode before sequential navigation.
    pub fn UpdateStyleAndLayoutForFocus(&self) {
        self.layout.UpdateStyleAndLayoutForFocus()
    }
    pub fn FocusNavigation(&self) -> Rc<FocusNavigationTree> {
        self.tree.clone()
    }
    // Element::Focus, HTMLFrameOwnerElement::ContentFrame,
    // Element::IsKeyboardFocusable (needs the LayoutObject).
    pub fn Focus(&self, element: u64, params: &FocusParams, scope: &FocusDispatchScope<'_>) {
        self.actions.Focus(element, params, scope)
    }
    pub fn ContentFrame(&self, element: u64) -> Option<FocusFrameRef> {
        self.special
            .ContentFrame(&self.targets.ResolveTarget(element)?)
    }
    pub fn IsKeyboardFocusable(&self, element: u64) -> bool {
        self.tree.IsKeyboardFocusable(Node(element))
    }
    // InterestTargetController and the snap containers' focus data.
    pub fn HandleInterestForHoverOrFocus(&self, element: u64, focused: bool) {
        self.actions.HandleInterestForHoverOrFocus(element, focused)
    }
    pub fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate) {
        self.actions.UpdateFocusDataForSnapAreas(update)
    }
}

/// The Document's traversal view for ScopedFocusNavigation
/// (focus_controller.cc:369-928): canonical DOM topology, Element virtuals and
/// the minimal Layout reading-order facts, read from their live owners at
/// each call. Every DOM/Layout borrow is released before returning.
pub struct FocusNavigationTree {
    document: DOMOwner,
    targets: Rc<DomEventTargets>,
    layout: Rc<LocalFrameFocus>,
    special: Rc<PageFocusNavigationSpecialOwners>,
    frame: FocusFrameRef,
    focus_document: FocusDocumentRef,
}

impl FocusNavigationTree {
    fn Read<T>(&self, node: Node, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(node.0)?))
    }

    fn Relation(
        &self,
        node: Node,
        read: impl FnOnce(&Document, usize) -> Option<usize>,
    ) -> Option<Node> {
        self.Read(node, |document, index| {
            read(document, index).map(|index| Node(document.Node(index).Id()))
        })?
    }

    fn ElementFacts(&self, node: Node) -> Option<FocusNavigationElementFacts> {
        self.IsElement(node)
            .then(|| self.special.ElementFacts(node.0))
    }

    /// Node::nextSibling / previousSibling: the node's own sibling links, as
    /// ElementTraversal::Next follows them (no scan of the parent's child
    /// list, which made a walk over a wide parent quadratic).
    fn Sibling(&self, node: Node, forward: bool) -> Option<Node> {
        self.Relation(node, |document, index| {
            let value = document.Node(index);
            if forward {
                value.NextSibling()
            } else {
                value.PreviousSibling()
            }
        })
    }

    /// IsA<Element>(node).
    pub fn IsElement(&self, node: Node) -> bool {
        self.Read(node, |document, index| {
            document.Node(index).Type() == DOMNodeType::kElement
        }) == Some(true)
    }
    pub fn IsPseudoElement(&self, node: Node) -> bool {
        self.Read(node, |document, index| document.PseudoElementFacts(index).is_some())
            == Some(true)
    }
    pub fn ReadingOrder(&self, items: &mut [interaction_hit_testing::frame::ReadingFlowItem]) {
        self.layout.ReadingOrder(items);
    }
    /// IsA<HTMLSlotElement>(node).
    pub fn IsHTMLSlotElement(&self, node: Node) -> bool {
        self.Read(node, |document, index| document.Node(index).IsHTMLElement("slot"))
            == Some(true)
    }
    /// IsA<HTMLIFrameElement>(node).
    pub fn IsHTMLIFrameElement(&self, node: Node) -> bool {
        self.Read(node, |document, index| document.Node(index).IsHTMLElement("iframe"))
            == Some(true)
    }
    /// Element::HasDisplayContentsStyle.
    pub fn HasDisplayContentsStyle(&self, node: Node) -> bool {
        self.Read(node, |document, index| {
            document
                .ResolvedStyleFor(index)
                .is_some_and(|style| style.own_display_contents)
        }) == Some(true)
    }
    /// Node::IsReadingFlowContainer: GetLayoutBox() &&
    /// LayoutBox::IsReadingFlowContainer (layout_box.cc), which first reads
    /// the box's ComputedStyle ReadingFlow(). An element's LayoutBox shares
    /// the element's ComputedStyle owner, so an element whose style has
    /// `reading-flow: normal` (or no style: no box) is not a container and its
    /// LayoutObject is not read. The scope-owner ancestor walk asks this for
    /// every ancestor of every visited element.
    pub fn IsReadingFlowContainer(&self, node: Node) -> bool {
        let may_be_container = self
            .Read(node, |document, index| {
                if document.Node(index).Type() != DOMNodeType::kElement {
                    // Document / ShadowRoot: their LayoutObject decides.
                    return true;
                }
                document
                    .ResolvedStyleFor(index)
                    .and_then(|style| style.ComputedStyle())
                    .is_some_and(|style| {
                        style.ReadingFlow() != style_values::EReadingFlow::kNormal
                    })
            })
            .unwrap_or(false);
        may_be_container
            && self
                .layout
                .Facts(node.0)
                .is_some_and(|facts| facts.is_reading_flow_container)
    }

    pub fn Root(&self) -> Node {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Node(document.Node(document.Root()).Id())
    }
    pub fn Facts(&self, node: Node) -> FocusNavigationFacts {
        // Host queries happen outside the DOM borrow, including virtual element
        // focusability which can cross the embedding's lifecycle barrier.
        let layout = self.layout.Facts(node.0);
        let element = self.ElementFacts(node);
        self.Read(node, |document, index| {
            let value = document.Node(index);
            let style = document.ResolvedStyleFor(index);
            FocusNavigationFacts {
                is_dialog: value.IsHTMLElement("dialog"),
                is_autofocusable: matches!(
                    value.Namespace(),
                    DOMNamespace::kHTML | DOMNamespace::kSVG
                ) && value.FindAttribute("autofocus").is_some(),
                is_slot: value.IsHTMLElement("slot"),
                has_custom_focus_logic: element.is_some_and(|facts| facts.has_custom_focus_logic),
                has_author_shadow_root: document.ShadowRoot(index).is_some_and(|root| {
                    document.ShadowRootMode(root) != Some(DOMShadowRootMode::kUserAgent)
                }),
                delegates_focus: document.ShadowRootDelegatesFocus(index),
                integral_tab_index: element.and_then(|facts| facts.integral_tab_index),
                has_display_contents_style: style.is_some_and(|style| style.own_display_contents),
                is_iframe: value.IsHTMLElement("iframe"),
                is_reading_flow_container: layout
                    .is_some_and(|facts| facts.is_reading_flow_container),
                is_scroll_marker_scope: element.is_some_and(|facts| facts.is_scroll_marker_scope),
                is_frame_owner: value.IsHTMLElement("iframe")
                    || value.IsHTMLElement("frame")
                    || value.IsHTMLElement("object")
                    || value.IsHTMLElement("embed")
                    || value.IsHTMLElement("fencedframe"),
                is_plugin: element.is_some_and(|facts| facts.is_plugin),
                has_layout_box: layout.is_some_and(|facts| facts.is_box),
            }
        })
        .expect("focus navigation node belongs to the live Document")
    }
    pub fn IsFocusable(&self, node: Node) -> bool {
        self.IsElement(node) && self.special.IsFocusable(node.0)
    }
    pub fn IsKeyboardFocusable(&self, node: Node) -> bool {
        self.IsElement(node) && self.special.IsKeyboardFocusable(node.0)
    }
    pub fn Parent(&self, node: Node) -> Option<Node> {
        self.Relation(node, |document, index| document.Node(index).Parent())
    }
    pub fn FlatTreeParent(&self, node: Node) -> Option<Node> {
        self.Relation(node, Document::FlatTreeParent)
    }
    pub fn LayoutParent(&self, node: Node) -> Option<Node> {
        self.special.LayoutTreeBuilderLayoutParent(node.0).map(Node)
    }
    pub fn LayoutTreeBuilderFirstChild(&self, node: Node) -> Option<Node> {
        self.special.LayoutTreeBuilderFirstChild(node.0).map(Node)
    }
    pub fn LayoutTreeBuilderNextSibling(&self, node: Node) -> Option<Node> {
        self.special.LayoutTreeBuilderNextSibling(node.0).map(Node)
    }
    pub fn FirstChild(&self, node: Node) -> Option<Node> {
        self.Relation(node, |document, index| {
            document.Node(index).Children().first().copied()
        })
    }
    pub fn LastChild(&self, node: Node) -> Option<Node> {
        self.Relation(node, |document, index| {
            document.Node(index).Children().last().copied()
        })
    }
    pub fn NextSibling(&self, node: Node) -> Option<Node> {
        self.Sibling(node, true)
    }
    pub fn PreviousSibling(&self, node: Node) -> Option<Node> {
        self.Sibling(node, false)
    }
    pub fn TreeScopeRoot(&self, node: Node) -> Node {
        self.Relation(node, |document, index| Some(document.TreeScopeRoot(index)))
            .expect("live TreeScope")
    }
    pub fn ShadowRoot(&self, host: Node) -> Option<Node> {
        self.Relation(host, Document::ShadowRoot)
    }
    pub fn ShadowHost(&self, root: Node) -> Option<Node> {
        self.Relation(root, Document::ShadowHost)
    }
    pub fn AssignedSlot(&self, node: Node) -> Option<Node> {
        self.Relation(node, Document::AssignedSlot)
    }
    pub fn HasAssignedNodes(&self, slot: Node) -> bool {
        self.Read(slot, Document::HasAssignedNodesNoRecalc)
            .unwrap_or(false)
    }
    pub fn OpenPopoverInvoker(&self, node: Node) -> Option<Node> {
        self.Relation(node, Document::OpenPopoverInvoker)
    }
    pub fn OpenPopoverTarget(&self, invoker: Node) -> Option<Node> {
        self.Relation(invoker, Document::OpenPopoverTarget)
    }
    pub fn LayoutReadingFlowNodes(&self, owner: Node) -> Vec<Node> {
        self.layout
            .ReadingFlowNodes(owner.0)
            .into_iter()
            .map(Node)
            .collect()
    }
    pub fn ScrollMarkerOrigin(&self, marker: Node) -> Option<Node> {
        self.special.ScrollMarkerOrigin(marker.0).map(Node)
    }
    pub fn ScrollMarkerFor(&self, node: Node) -> Option<Node> {
        self.special.ScrollMarkerFor(node.0).map(Node)
    }
    pub fn ContentFrame(&self, node: Node) -> Option<FocusFrameRef> {
        self.special
            .ContentFrame(&self.targets.ResolveTarget(node.0)?)
    }
    pub fn FrameOwner(&self) -> Option<Node> {
        None
    }
    /// The source owner lives in the parent frame's Document; its handle names
    /// that Document's arena, never a node of this tree.
    pub fn FrameOwnerElement(&self) -> Option<dom::Element> {
        self.frame.Owner()
    }
    /// FrameOwnerElement()->GetDocument(): the parent frame's Document.
    pub fn FrameOwnerDocument(&self) -> Option<FocusDocumentRef> {
        self.frame.Parent()?.Document()
    }
    pub fn Element(&self, node: Node) -> Option<dom::Element> {
        self.focus_document.ElementForNode(node.0)
    }
    /// The element's node in this tree. An Element of another Document is
    /// never interpreted by its numeric id here.
    pub fn NodeForElement(&self, element: dom::Element) -> Option<Node> {
        self.focus_document
            .Owns(element.AsNode())
            .then(|| Node(element.Id()))
    }
    /// Source focusgroup segment owner provides its retained entry state.
    /// The feature-disabled state is None, not an invented entry element.
    pub fn FocusgroupSegment(&self, node: Node) -> Option<FocusgroupSegment> {
        self.special.FocusgroupSegment(node.0)
    }
    pub fn FocusgroupSegmentEntry(&self, segment: FocusgroupSegment) -> Node {
        self.special.FocusgroupSegmentEntry(segment)
    }
    pub fn FocusedDirectionalKeyHandlerRoot(&self) -> Option<Node> {
        self.special.FocusedDirectionalKeyHandlerRoot().map(Node)
    }
    pub fn FocusgroupOwner(&self, node: Node) -> Option<Node> {
        self.special.FocusgroupOwner(node.0).map(Node)
    }
}
