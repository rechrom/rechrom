//! FrameSelection::FocusedOrActiveStateChanged's reach above core/editing
//! (frame_selection.cc:1206-1248,1444-1470) for one Document: the Page's
//! FocusController and this frame's place in it, the Document's focus-state
//! style and ::selection invalidations, the frame's StyleEngine and
//! LayoutSelection (through its FrameHost) and the focused password
//! control's caps-lock indicator. The FrameCaret and the visual
//! update go through the frame's `FrameSelectionHost`.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/editing/frame_selection.cc, core/frame/local_frame.cc
//! IsFocusedOrMainFrame, core/page/focus_controller.cc FocusedOrMainFrame.
use std::{cell::RefCell, rc::Rc};

use interaction_editing_core::core::editing::{
    editing_position_context::{
        SelectionAtFirstPositionInOrBeforeNodeForFocus, VisibleDOMSelectionCoversDocumentForFocus,
    },
    frame_selection::{FrameOwnerSelectionSource, SelectionFocusEffects},
    local_frame_selection::{FrameSelectionHost, FrameSelectionValue},
};
use interaction_focus::core::frame::local_frame_focus::LocalFrameFocus;
use interaction_focus::core::page::focus_controller::FocusDispatchScope;
use interaction_hit_testing::frame::{FrameHostBinding, LifecycleTarget};

use dom::UserInteractionState as InteractionState;
use interaction_editing_core::core::editing::editing_owners::InteractionDocument;
use interaction_hit_testing::frame::InteractionFrameId;

/// One Document's FrameSelection focus owner. Resolve the live view
/// through the same binding as the caret and selection effects.
pub(crate) struct FrameSelectionFocus {
    state: Rc<RefCell<InteractionState>>,
    host: Rc<FrameSelectionHost>,
    /// LocalFrame's focus leaves: the Page's FrameTree and FocusController.
    local_frame: Rc<LocalFrameFocus>,
}

impl FrameSelectionFocus {
    pub(crate) fn new(
        state: Rc<RefCell<InteractionState>>,
        host: Rc<FrameSelectionHost>,
        local_frame: Rc<LocalFrameFocus>,
    ) -> Rc<Self> {
        Rc::new(Self {
            state,
            host,
            local_frame,
        })
    }

    /// The focused element of the frame's Document (Document::FocusedElement).
    fn FocusedElement(&self) -> Option<u64> {
        if let Ok(state) = self.state.try_borrow() {
            return state.focused_element.map(dom::Element::Id);
        }
        let owner = self.host.DocumentOwner().borrow();
        let document = owner.GetDocument();
        let focused = document
            .FocusedUserActionElements()
            .next()
            .map(|node| document.Node(node).Id());
        focused
    }
}

impl SelectionFocusEffects<FrameSelectionValue> for FrameSelectionFocus {
    /// FocusController::IsActive of the frame's Page.
    fn PageIsActive(&self) -> bool {
        self.local_frame.HasFrame()
            && self
                .local_frame
                .Frame()
                .Page()
                .is_some_and(|page| page.Controller().IsActive())
    }
    /// LocalFrame::IsFocusedOrMainFrame: FocusController::FocusedOrMainFrame
    /// is this frame.
    fn IsFocusedOrMainFrame(&self) -> bool {
        let own = self.local_frame.Frame();
        let Some(page) = own.Page() else {
            return false;
        };
        if !self.local_frame.HasFrame() {
            return false;
        }
        page.Controller()
            .FocusedOrMainFrame()
            .is_some_and(|focused| Rc::ptr_eq(&focused, own))
    }
    /// FrameSelection::SelectFrameElementInParentIfFullySelected
    /// (frame_selection.cc) while this Document is its frame's; a frame
    /// without a parent returns at once.
    fn SelectFrameElementInParentIfFullySelected(&self) {
        if !self.local_frame.HasFrame() {
            return;
        }
        interaction_editing_core::core::editing::frame_selection::SelectFrameElementInParentIfFullySelected(
            &ParentFrameOwnerSelection { focus: self, frame: self.host.Binding() },
        );
    }
    fn PublishFocusState(&self, focused_and_active: bool, page_active: bool) {
        self.host
            .Binding()
            .ApplyStyle(style::mutation::StyleMutation::PageFocusChanged {
                focused_and_active,
                page_active,
            });
    }
    /// The focused element's focus-state style (Element::FocusStateChanged
    /// over the UserActionElementSet, frame_selection.cc:1213-1216), with
    /// each element's LayoutObject presence from the frame's view.
    fn FocusedElementFocusStateChanged(&self) {
        // Keep the Document borrowed until all layout reads finish. Only
        // the indices and their presence bits cross the write boundary.
        let focused = {
            let owner = self.host.DocumentOwner().borrow();
            let document = owner.GetDocument();
            let mut focused: Vec<_> = document
                .FocusedUserActionElements()
                .map(|node| (node, false))
                .collect();
            if !focused.is_empty() {
                let _ = self.host.Binding().ReadView(|view| {
                    if !Rc::ptr_eq(view.document, self.host.DocumentOwner()) {
                        return;
                    }
                    let registry = view.layout.EventRegistry();
                    for (node, has_layout) in &mut focused {
                        *has_layout = registry
                            .EventRegistryLayout(Some(document.Node(*node).Id()))
                            .is_some();
                    }
                });
            }
            focused
        };
        if !focused.is_empty() {
            let mut owner = self.host.DocumentOwner().borrow_mut();
            let document = owner.GetDocumentMut();
            for (node, has_layout) in focused {
                document.InvalidateFocusStateStyle(node, has_layout);
            }
        }
        self.host.ScheduleVisualUpdate();
    }
    fn HasLayoutView(&self) -> bool {
        self.host
            .Binding()
            .ReadView(|view| view.LayoutOutput().is_some())
            .unwrap_or(false)
    }
    /// LayoutSelection::InvalidateStyleAndPaintForSelection, then the
    /// ::selection pseudo-state of each returned node.
    fn InvalidateStyleAndPaintForSelection(&self) {
        let nodes = self
            .host
            .Binding()
            .MutateLayout(|layout| {
                layout
                    .SelectionMut()
                    .InvalidateStyleAndPaintForSelection()
                    .selection_pseudo_elements
            })
            .unwrap_or_default();
        {
            let mut owner = self.host.DocumentOwner().borrow_mut();
            let document = owner.GetDocumentMut();
            for node in nodes {
                if let Some(node) = document.FindNodeById(node) {
                    document.InvalidateSelectionPseudo(node);
                }
            }
        }
        self.host.ScheduleVisualUpdate();
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.host
            .DocumentOwner()
            .borrow()
            .GetDocument()
            .Lifecycle()
            .clone()
    }
    fn DocumentIsEditable(&self) -> bool {
        let owner = self.host.DocumentOwner().borrow();
        let document = owner.GetDocument();
        document.IsEditableForEditing(document.Root())
    }
    /// The caret at the start of <body> (frame_selection.cc:1238-1247
    /// SetSelectionFromNone).
    fn SelectionAtBodyStart(&self) -> Option<FrameSelectionValue> {
        let owner = self.host.DocumentOwner().borrow();
        let document = owner.GetDocument();
        let body = document.BodyElement()?;
        if !document.Node(body).IsHTMLElement("body") {
            return None;
        }
        SelectionAtFirstPositionInOrBeforeNodeForFocus(document, document.Node(body).Id())
            .map(|selection| FrameSelectionValue(Some(selection)))
    }
    /// FrameCaret::SetCaretEnabled on the frame's caret.
    fn SetCaretEnabled(&self, enabled: bool) {
        self.host.SetCaretEnabled(enabled);
    }
    fn CapsLockStateMayHaveChanged(&self, frame_focused_and_active: bool) {
        let focused = self.FocusedElement();
        if let Some(client) = self.host.Client() {
            client.UpdatePasswordCapsLockIndicator(focused, frame_focused_and_active, &self.host);
        }
    }
}

impl FrameSelectionFocus {
    fn FrameDocument(&self, frame: InteractionFrameId) -> Option<InteractionDocument> {
        self.host.Client()?.FrameDocument(frame)
    }
}

/// The parent frame's owner element of this frame, as
/// SelectFrameElementInParentIfFullySelected records it: the parent's
/// Document, the owner and its parent node, by identity.
pub(crate) struct ParentSelectionOwner {
    frame: InteractionFrameId,
    document: InteractionDocument,
    document_identity: dom::Node,
    element: dom::Node,
    parent: dom::Node,
}

/// FrameSelection::SelectFrameElementInParentIfFullySelected's frame-tree
/// leaves (frame_selection.cc): the parent frame through the Page's
/// FrameTree, its Document, lifecycle, FocusController and FrameSelection.
struct ParentFrameOwnerSelection<'a> {
    focus: &'a FrameSelectionFocus,
    frame: &'a FrameHostBinding,
}

impl FrameOwnerSelectionSource for ParentFrameOwnerSelection<'_> {
    type Frame = InteractionFrameId;
    type Owner = ParentSelectionOwner;
    /// Frame::Tree().Parent(); the main frame has none.
    fn Parent(&self) -> Option<InteractionFrameId> {
        self.frame.host.Parent(self.frame.frame)
    }
    /// LocalFrame::GetPage(): the frame is in its Page's FrameTree.
    fn HasPage(&self) -> bool {
        self.frame.host.Generation(self.frame.frame).is_some()
    }
    fn SelectionIsRange(&self) -> bool {
        let Some(_client) = self.focus.host.Client() else {
            return false;
        };
        self.focus
            .host
            .CurrentDOMSelection()
            .is_some_and(|selection| selection.anchor != selection.focus)
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.focus
            .host
            .DocumentOwner()
            .borrow()
            .GetDocument()
            .Lifecycle()
            .clone()
    }
    /// The visible selection covers the frame's Document (over its view,
    /// while the view still holds this Document).
    fn VisibleSelectionCoversDocument(&self) -> bool {
        let Some(_client) = self.focus.host.Client() else {
            return false;
        };
        let selection = self.focus.host.CurrentDOMSelection();
        self.frame
            .ReadView(|view| {
                if !Rc::ptr_eq(view.document, self.focus.host.DocumentOwner()) {
                    return false;
                }
                let Some(output) = view.LayoutOutput() else {
                    return false;
                };
                VisibleDOMSelectionCoversDocumentForFocus(view.dom.GetDocument(), output, selection)
            })
            .unwrap_or(false)
    }
    fn LocalParentOwner(&self, parent: &InteractionFrameId) -> Option<ParentSelectionOwner> {
        let document = self.focus.FrameDocument(*parent)?;
        let element = self.frame.host.OwnerElement(self.frame.frame)?;
        let (document_identity, parent_node) = {
            let owner = document.borrow();
            let document = owner.GetDocument();
            let element_index = document.FindNodeById(element.Id())?;
            if document.NodeHandle(element_index) != element {
                return None;
            }
            (
                document.RootHandle(),
                document.NodeHandle(document.Node(element_index).Parent()?),
            )
        };
        Some(ParentSelectionOwner {
            frame: *parent,
            document,
            document_identity,
            element,
            parent: parent_node,
        })
    }
    /// Document::UpdateStyleAndLayout of the parent's Document.
    fn UpdateOwnerDocumentStyleAndLayout(&self, owner: &ParentSelectionOwner) -> bool {
        self.frame
            .host
            .UpdateLifecycle(owner.frame, LifecycleTarget::StyleAndLayout)
            .is_ok()
    }
    fn OwnerParentIsEditable(&self, owner: &ParentSelectionOwner) -> bool {
        let document = owner.document.borrow();
        let document = document.GetDocument();
        document
            .FindNodeById(owner.parent.Id())
            .is_some_and(|parent| {
                document.NodeHandle(parent) == owner.parent && document.IsEditableForEditing(parent)
            })
    }
    /// FocusController::SetFocusedFrame(parent), dispatching through this
    /// frame's Document.
    fn FocusParent(&self, _: &InteractionFrameId) -> bool {
        let frame = self.focus.local_frame.Frame();
        let (Some(page), Some(parent)) = (frame.Page(), frame.Parent()) else {
            return false;
        };
        let controller = page.Controller();
        let Some(events) = self
            .focus
            .host
            .Client()
            .and_then(|client| client.CurrentEvents())
        else {
            return false;
        };
        controller.SetFocusedFrameWithScope(
            Some(parent),
            true,
            &FocusDispatchScope {
                focus_events: Some(events.as_ref()),
                ..Default::default()
            },
        );
        true
    }
    fn OwnerIsConnectedToParentDocument(
        &self,
        owner: &ParentSelectionOwner,
        parent: &InteractionFrameId,
    ) -> bool {
        let Some(current) = self.focus.FrameDocument(*parent) else {
            return false;
        };
        if !Rc::ptr_eq(&current, &owner.document) {
            return false;
        }
        let current = current.borrow();
        let document = current.GetDocument();
        document.RootHandle() == owner.document_identity
            && document
                .FindNodeById(owner.element.Id())
                .is_some_and(|element| {
                    document.NodeHandle(element) == owner.element
                        && document.IsConnectedToDocument(element)
                        && document.NodeDocumentHandle(element) == document.RootHandle()
                })
    }
    fn SelectOwnerInParent(&self, owner: &ParentSelectionOwner, parent: &InteractionFrameId) {
        if let Some(client) = self.focus.host.Client() {
            client.SelectFrameOwner(*parent, owner.element);
        }
    }
}
