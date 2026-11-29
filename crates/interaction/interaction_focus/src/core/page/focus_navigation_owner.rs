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
//! The Page / Frame views stay interfaces (`FocusPage`, `FocusFrame`) over the
//! Page's FrameTree, which DOM does not own; the Document view's leaves
//! (`DocumentFocusHost`) and its traversal (`FocusNavigationTree`) are the
//! concrete `PageFocusNavigationOwner` and `FocusNavigationTree` below.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use dom::{persistent_document::DOMShadowRootMode, DOMNamespace, DOMNodeType, Document, UserInteractionState};
use interaction_event_dispatch::core::{
    dom::events::{event::EventTargetRef, node_event_targets::DomEventTargets},
    events::{keyboard_event::KeyboardEventRef, ui_event::InputDeviceCapabilitiesRef},
};
use layout::output::LayoutFocusNavigationFacts;
use layout_style::style::computed_style_constants::PseudoId;

use super::{
    focus_controller::{
        FocusController, FocusDispatchScope, FocusDocumentRef, FocusEffectEmitter,
        FocusElementRef, FocusFrame, FocusFrameRef, FocusPage, FocusPageRef,
    },
    focus_navigation::{FocusNavigationFacts, FocusNavigationNode as Node, FocusgroupSegment},
    focusgroup_controller_utils,
};
use crate::core::dom::{
    document::{self as focus_document, DOMOwner},
    document_focus::DocumentFocus,
    element::FocusWithinSnapUpdate,
    element_focusability::{ElementFocusLayout, ElementFocusability},
    focus_params::FocusParams,
};
use crate::public::mojom::input::focus_type::FocusType;

mod focusgroup;
pub use focusgroup::QueryGridFocusgroup;
pub use super::grid_focusgroup_structure_info::{
    GridQuery as FocusgroupGridQuery, GridResult as FocusgroupGridResult,
};

/// Borrowed resident Layout queries at the synchronous focus lifecycle barrier.
/// The embedding retains its Layout owner; no engine or object crosses this port.
pub trait FocusNavigationLayout: ElementFocusLayout {
    fn UpdateStyleAndLayoutForFocus(&self);
    fn Facts(&self, node_id: u64) -> Option<LayoutFocusNavigationFacts>;
    fn ReadingFlowNodes(&self, node_id: u64) -> Vec<u64>;
    fn GridFocusgroup(&self, root: u64, query: FocusgroupGridQuery)
        -> Option<FocusgroupGridResult>;
}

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
    StopAutoscroll,
    WillChangeInputMethodFocus,
    SelectionPageActivationChanged,
}

/// Native FrameTree relations and the Page-owned focus controller. Only retained
/// Interaction identities cross this port; DOM nodes remain in their Document.
pub trait FocusNavigationFrameTree {
    fn PageIdentity(&self) -> Rc<()>;
    fn Frame(&self) -> Option<FocusFrameRef>;
    fn Root(&self) -> Option<FocusFrameRef>;
    fn Parent(&self) -> Option<FocusFrameRef>;
    fn Owner(&self) -> Option<FocusElementRef>;
    fn TraverseNext(&self) -> Option<FocusFrameRef>;
    fn ContentFrame(&self, owner_node: u64) -> Option<FocusFrameRef>;
    fn Controller(&self) -> Option<Rc<FocusController>>;
}

/// Frame/embedder effects which are outside DOM's focus transaction. Browser
/// projects only these typed host facts; focus traversal and DOM state remain
/// in Interaction.
pub trait FocusNavigationFramePort {
    fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>> {
        None
    }

    fn HasView(&self) -> bool;
    fn IsPagePaused(&self) -> bool;
    fn CanTakeFocus(&self, direction: FocusType) -> bool;
    fn TakeFocus(&self, direction: FocusType);
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect);
    fn StopAutoscroll(&self, _scope: &FocusDispatchScope<'_>) {
        self.FrameEffect(FocusNavigationFrameEffect::StopAutoscroll);
    }
    fn HandleInterestForHoverOrFocus(&self, node_id: u64, focused: bool);
    fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate);
}

/// The keyboard event's LocalFrame leaves FocusgroupController reads
/// (focusgroup_controller.cc HandleArrowKeyboardEvent): caret browsing, the
/// active EditContext, and the keyboard focus transaction of the turn's
/// dispatcher. Implemented by the facade's event dispatcher for one turn.
pub trait FocusgroupKeyboardTurn {
    fn CaretBrowsingEnabled(&self) -> bool;
    fn HasActiveEditContext(&self) -> bool;
    fn FocusKeyboardTarget(&self, target: &EventTargetRef, params: &FocusParams);
}

/// Synchronous source focus actions of retained navigation: the frame and
/// Document transaction leaves. Scope carries the current listener binding,
/// so none of these retains a dispatcher borrowed from a previous event. The
/// Document focus transaction is the Document's one focus owner
/// (`DocumentFocus`); navigation never edits focused_node_id itself.
pub struct PageFocusNavigationActions {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    /// ◆ FocusUnit: the Document's one focus owner.
    focus: Rc<DocumentFocus>,
    layout: Rc<dyn FocusNavigationLayout>,
    frame: Rc<dyn FocusNavigationFramePort>,
}

impl PageFocusNavigationActions {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        layout: Rc<dyn FocusNavigationLayout>,
        frame: Rc<dyn FocusNavigationFramePort>,
        focus: Rc<DocumentFocus>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            focus,
            layout,
            frame,
        })
    }

    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.document
    }
    pub fn DocumentFocus(&self) -> &Rc<DocumentFocus> {
        &self.focus
    }
    pub fn Layout(&self) -> &Rc<dyn FocusNavigationLayout> {
        &self.layout
    }

    /// Element::IsFocusable over the live DOM and the current focus identity.
    pub fn IsFocusable(&self, node_id: u64) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let focused = self.state.borrow().focused_node_id;
        document.FindNodeById(node_id).is_some_and(|index| {
            ElementFocusability::new(document, self.layout.as_ref(), focused).IsFocusable(index)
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

    fn CanTakeFocus(&self, direction: FocusType) -> bool {
        self.frame.CanTakeFocus(direction)
    }

    fn TakeFocus(&self, direction: FocusType) {
        self.frame.TakeFocus(direction)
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
    targets: Rc<DomEventTargets>,
    layout: Rc<dyn FocusNavigationLayout>,
    policy: FocusNavigationPolicy,
    frame_tree: Option<Rc<dyn FocusNavigationFrameTree>>,
}

impl PageFocusNavigationSpecialOwners {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        targets: Rc<DomEventTargets>,
        layout: Rc<dyn FocusNavigationLayout>,
        policy: FocusNavigationPolicy,
        frame_tree: Option<Rc<dyn FocusNavigationFrameTree>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            targets,
            layout,
            policy,
            frame_tree,
        })
    }

    fn NodeId(&self, target: &EventTargetRef) -> Option<u64> {
        self.targets.TargetNodeId(target)
    }

    fn Read<T>(&self, node_id: u64, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(node_id)?))
    }

    fn Focusability<T>(
        &self,
        target: &EventTargetRef,
        read: impl FnOnce(&ElementFocusability<'_>, usize) -> T,
    ) -> Option<T> {
        let id = self.NodeId(target)?;
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(id)?;
        let focused = self.state.borrow().focused_node_id;
        let focusability = ElementFocusability::new(document, self.layout.as_ref(), focused);
        Some(read(&focusability, index))
    }

    fn Focusgroup<T>(&self, read: impl FnOnce(&focusgroup::PageFocusgroup<'_>) -> T) -> T {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        read(&focusgroup::PageFocusgroup::new(
            document,
            self.layout.as_ref(),
            self.state.borrow().focused_node_id,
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
    fn ElementFacts(&self, target: &EventTargetRef) -> FocusNavigationElementFacts {
        self.NodeId(target)
            .and_then(|id| {
                self.Read(id, |document, index| {
                    let node = document.Node(index);
                    FocusNavigationElementFacts {
                        has_custom_focus_logic: document.InputType(index).is_some()
                            || node.IsHTMLElement("textarea"),
                        is_plugin: document.ContextMenuIsPluginElement(index),
                        is_scroll_marker_scope: document.PseudoElementFacts(index).is_some_and(
                            |facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker,
                        ),
                        integral_tab_index: document.IntegralAttribute(index, "tabindex"),
                    }
                })
            })
            .unwrap_or(FocusNavigationElementFacts {
                has_custom_focus_logic: false,
                is_plugin: false,
                is_scroll_marker_scope: false,
                integral_tab_index: None,
            })
    }

    fn IsFocusable(&self, target: &EventTargetRef) -> bool {
        self.Focusability(target, |focusability, index| {
            focusability.IsFocusable(index)
        })
        .unwrap_or(false)
    }

    fn IsKeyboardFocusable(&self, target: &EventTargetRef) -> bool {
        self.Focusability(target, |focusability, index| {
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
        self.frame_tree.as_ref()?.ContentFrame(self.NodeId(target)?)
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
        turn: &dyn FocusgroupKeyboardTurn,
        event: &KeyboardEventRef,
    ) -> bool {
        focusgroup::HandleKeyboardEvent(self, turn, event)
    }
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        targets: Rc<DomEventTargets>,
        layout: Rc<dyn FocusNavigationLayout>,
        special: Rc<PageFocusNavigationSpecialOwners>,
        actions: Rc<PageFocusNavigationActions>,
        effects: FocusEffectEmitter,
        frame_tree: Option<Rc<dyn FocusNavigationFrameTree>>,
    ) -> Self {
        assert!(
            Rc::ptr_eq(&document, &targets.DocumentOwner()),
            "focus navigation and dispatch must retain the same Document owner"
        );
        let owner = Rc::new_cyclic(|weak: &Weak<PageFocusNavigationOwner>| {
            let focus_document =
                focus_document::Document::new(document.clone(), state.clone(), weak.clone());
            let tree = Rc::new(FocusNavigationTree {
                document: document.clone(),
                targets: targets.clone(),
                layout: layout.clone(),
                special: special.clone(),
                frame_tree: frame_tree.clone(),
                focus_document: focus_document.clone(),
            });
            PageFocusNavigationOwner {
                self_: weak.clone(),
                identity: Rc::new(()),
                focus_document,
                tree,
                document,
                state,
                targets,
                layout,
                special,
                actions,
                frame_tree: frame_tree.clone(),
            }
        });
        let controller = frame_tree
            .as_ref()
            .and_then(|tree| tree.Controller())
            .unwrap_or_else(|| {
                let page: FocusPageRef = owner.clone();
                Rc::new(FocusController::new(page, effects))
            });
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
    pub fn Element(&self, node: u64) -> Option<FocusElementRef> {
        self.owner.focus_document.ElementForNode(node)
    }
    pub fn Controller(&self) -> &FocusController {
        &self.controller
    }
    pub fn AdjustedTabIndex(&self, node: u64) -> i32 {
        super::focus_navigation::AdjustedTabIndex(self.owner.tree.as_ref(), Node(node))
    }
    pub fn Page(&self) -> FocusPageRef {
        self.owner.clone()
    }
    pub fn Frame(&self) -> FocusFrameRef {
        self.owner
            .frame_tree
            .as_ref()
            .and_then(|tree| tree.Frame())
            .unwrap_or_else(|| self.owner.clone())
    }
    pub fn LocalFrameEvents(&self) -> FocusFrameRef {
        self.owner.clone()
    }
    pub fn Document(&self) -> FocusDocumentRef {
        self.owner.focus_document.clone()
    }
    pub fn ActiveElementNode(&self) -> Option<u64> {
        self.owner
            .focus_document
            .ActiveElement()
            .map(|element| element.NodeId())
    }
    pub fn DocumentHasFocus(&self, page_active: bool, page_focused: bool) -> bool {
        let document = self.owner.focus_document.clone();
        self.owner.document.borrow().GetDocument().IsActive()
            && self
                .controller
                .IsDocumentFocusedWithPageState(&document, page_active, page_focused)
    }
}

/// The frame's Page / LocalFrame view and the Document's focus host
/// (`DocumentFocusHost`): its LocalFrame, lifecycle and transaction leaves.
pub struct PageFocusNavigationOwner {
    self_: Weak<Self>,
    identity: Rc<()>,
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    targets: Rc<DomEventTargets>,
    layout: Rc<dyn FocusNavigationLayout>,
    special: Rc<PageFocusNavigationSpecialOwners>,
    actions: Rc<PageFocusNavigationActions>,
    frame_tree: Option<Rc<dyn FocusNavigationFrameTree>>,
    // The one focus Document view of this document for the owner's lifetime;
    // its Elements are (Document, node id) handles over the live DOM.
    focus_document: FocusDocumentRef,
    // The Document's traversal view (FocusNavigationTree).
    tree: Rc<FocusNavigationTree>,
}

impl PageFocusNavigationOwner {
    fn Owner(&self) -> Rc<Self> {
        self.self_.upgrade().expect("live focus owner")
    }
}

impl FocusPage for PageFocusNavigationOwner {
    fn Identity(&self) -> Rc<()> {
        self.frame_tree
            .as_ref()
            .map_or_else(|| self.identity.clone(), |tree| tree.PageIdentity())
    }
    fn MainFrame(&self) -> Option<FocusFrameRef> {
        self.frame_tree
            .as_ref()
            .and_then(|tree| tree.Root())
            .or_else(|| Some(self.Owner()))
    }
    // This assembly is the outermost local Page domain, never a fenced frame.
    fn IsMainFrameFencedFrameRoot(&self) -> bool {
        false
    }
    fn CanTakeFocus(&self, direction: FocusType) -> bool {
        self.actions.CanTakeFocus(direction)
    }
    fn TakeFocus(&self, direction: FocusType) {
        self.actions.TakeFocus(direction)
    }
}

impl FocusFrame for PageFocusNavigationOwner {
    fn PageIdentity(&self) -> Option<Rc<()>> {
        Some(FocusPage::Identity(self))
    }
    fn IsLocalFrame(&self) -> bool {
        true
    }
    fn IsAttached(&self) -> bool {
        self.targets.WindowDocument().IsAttached()
    }
    fn IsOutermostMainFrame(&self) -> bool {
        self.frame_tree
            .as_ref()
            .is_none_or(|tree| tree.Parent().is_none())
    }
    fn HasView(&self) -> bool {
        self.actions.FrameState().has_view
    }
    fn Owner(&self) -> Option<FocusElementRef> {
        self.frame_tree.as_ref()?.Owner()
    }
    fn Document(&self) -> Option<FocusDocumentRef> {
        Some(self.focus_document.clone())
    }
    fn LocalFrameRootDocument(&self) -> FocusDocumentRef {
        self.Top().Document().expect("attached local root Document")
    }
    fn Parent(&self) -> Option<FocusFrameRef> {
        self.frame_tree.as_ref()?.Parent()
    }
    fn Top(&self) -> FocusFrameRef {
        self.frame_tree
            .as_ref()
            .and_then(|tree| tree.Root())
            .unwrap_or_else(|| self.Owner())
    }
    fn LocalFrameRoot(&self) -> FocusFrameRef {
        self.Top()
    }
    fn AdvanceFocusFromRemote(&self, _: FocusType, _: &FocusFrameRef) {
        unreachable!("a single local Page frame cannot receive a remote-frame focus handoff")
    }
    fn TraverseNext(&self) -> Option<FocusFrameRef> {
        self.frame_tree.as_ref()?.TraverseNext()
    }
    fn IsDescendantOf(&self, frame: Option<&FocusFrameRef>) -> bool {
        let Some(frame) = frame else {
            return false;
        };
        let mut current: Option<FocusFrameRef> = Some(self.Owner());
        while let Some(candidate) = current {
            if Rc::ptr_eq(frame, &candidate) {
                return true;
            }
            current = candidate.Parent();
        }
        false
    }
    fn SetSelectionFrameIsFocused(&self, focused: bool) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::SelectionFrameIsFocused(focused));
    }
    fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        self.actions.DispatchWindowEvent(event_type, scope)
    }
    fn DidFocus(&self) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::DidFocus)
    }
    fn StopAutoscroll(&self) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::StopAutoscroll)
    }
    fn StopAutoscrollWithScope(&self, scope: &FocusDispatchScope<'_>) {
        self.actions.StopAutoscroll(scope);
    }
    fn WillChangeInputMethodFocus(&self) {
        self.actions
            .FrameEffect(FocusNavigationFrameEffect::WillChangeInputMethodFocus)
    }
    fn SelectionPageActivationChanged(&self) {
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
        self.frame_tree
            .as_ref()
            .and_then(|tree| tree.Frame())
            .or_else(|| Some(self.Owner()))
    }
    pub fn FocusController(&self) -> Option<Rc<FocusController>> {
        self.frame_tree.as_ref()?.Controller()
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
    layout: Rc<dyn FocusNavigationLayout>,
    special: Rc<PageFocusNavigationSpecialOwners>,
    frame_tree: Option<Rc<dyn FocusNavigationFrameTree>>,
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
        Some(self.special.ElementFacts(&self.ElementTarget(node)?))
    }

    fn ElementTarget(&self, node: Node) -> Option<EventTargetRef> {
        if self.Read(node, |document, index| {
            document.Node(index).Type() == DOMNodeType::kElement
        }) != Some(true)
        {
            return None;
        }
        self.targets.ResolveTarget(node.0)
    }

    fn Sibling(&self, node: Node, forward: bool) -> Option<Node> {
        self.Relation(node, |document, index| {
            let parent = document.Node(index).Parent()?;
            let children = document.Node(parent).Children();
            let offset = children.iter().position(|&child| child == index)?;
            children
                .get(if forward {
                    offset.checked_add(1)?
                } else {
                    offset.checked_sub(1)?
                })
                .copied()
        })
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
                is_element: value.Type() == DOMNodeType::kElement,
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
                reading_order: style
                    .and_then(|style| style.ComputedStyle())
                    .map_or(0, |style| style.ReadingOrder()),
                is_reading_flow_container: layout
                    .is_some_and(|facts| facts.is_reading_flow_container),
                is_scroll_marker_scope: element.is_some_and(|facts| facts.is_scroll_marker_scope),
                is_frame_owner: value.IsHTMLElement("iframe")
                    || value.IsHTMLElement("frame")
                    || value.IsHTMLElement("object")
                    || value.IsHTMLElement("embed")
                    || value.IsHTMLElement("fencedframe"),
                is_plugin: element.is_some_and(|facts| facts.is_plugin),
                is_pseudo: document.PseudoElementFacts(index).is_some(),
                has_layout_box: layout.is_some_and(|facts| facts.is_box),
            }
        })
        .expect("focus navigation node belongs to the live Document")
    }
    pub fn IsFocusable(&self, node: Node) -> bool {
        self.ElementTarget(node)
            .is_some_and(|target| self.special.IsFocusable(&target))
    }
    pub fn IsKeyboardFocusable(&self, node: Node) -> bool {
        self.ElementTarget(node)
            .is_some_and(|target| self.special.IsKeyboardFocusable(&target))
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
    /// The source owner may live in another Document. Keep its retained
    /// identity instead of interpreting its numeric node id in this tree.
    pub fn FrameOwnerElement(&self) -> Option<FocusElementRef> {
        self.frame_tree.as_ref()?.Owner()
    }
    pub fn Element(&self, node: Node) -> Option<FocusElementRef> {
        self.focus_document.ElementForNode(node.0)
    }
    /// The element's node in this tree. An Element of another Document is
    /// never interpreted by its numeric id here.
    pub fn NodeForElement(&self, element: &FocusElementRef) -> Option<Node> {
        Rc::ptr_eq(element.GetDocument(), &self.focus_document).then(|| Node(element.NodeId()))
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
