//! FrameSelection::FocusedOrActiveStateChanged's reach above core/editing
//! (frame_selection.cc:1206-1248,1444-1470) for one Document: the Page's
//! FocusController and this frame's place in it, the Document's focus-state
//! style and ::selection invalidations, the frame's StyleEngine and
//! LayoutSelection (through its FrameHost) and the focused password
//! control's caps-lock indicator. Only the FrameCaret and the visual update,
//! whose owners Interaction does not hold, leave as `FrameSelectionEffect`s.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/editing/frame_selection.cc, core/frame/local_frame.cc
//! IsFocusedOrMainFrame, core/page/focus_controller.cc FocusedOrMainFrame.
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use interaction_editing::core::editing::{
    editing_position_context::{
        SelectionAtFirstPositionInOrBeforeNodeForFocus, VisibleDOMSelectionCoversDocumentForFocus,
    },
    frame_selection::{FrameOwnerSelectionSource, SelectionFocusEffects},
    frame_selection_view::FrameHostRef,
    local_frame_selection::{
        CurrentDOMSelectionForFocus, FrameSelectionEffect, FrameSelectionValue,
        PageFrameSelectionHost,
    },
};
use interaction_focus::core::frame::local_frame_focus::LocalFrameFocus;
use interaction_focus::core::page::focus_controller::FocusDispatchScope;
use interaction_hit_testing::frame::{FrameHost, FrameTreeView, LifecycleTarget};

use crate::frame::FrameUnits;
use crate::ownership::InteractionDocument;
use crate::InteractionState;

/// One Document's FrameSelection focus owner. A frame without a
/// LocalFrameView (`frame` None) has no style, layout or caret to update.
pub(crate) struct FrameSelectionFocus {
    document: InteractionDocument,
    state: Rc<RefCell<InteractionState>>,
    host: Rc<dyn PageFrameSelectionHost>,
    frame: Option<FrameHostRef>,
    /// LocalFrame's focus leaves: the Page's FrameTree and FocusController.
    local_frame: Rc<LocalFrameFocus>,
    /// The frame's units: its EditingUnit selection endpoints and the Page's
    /// frames (another frame's Document and FrameSelection).
    units: Weak<FrameUnits>,
}

impl FrameSelectionFocus {
    pub(crate) fn new(
        document: InteractionDocument,
        state: Rc<RefCell<InteractionState>>,
        host: Rc<dyn PageFrameSelectionHost>,
        frame: Option<FrameHostRef>,
        local_frame: Rc<LocalFrameFocus>,
        units: Weak<FrameUnits>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            host,
            frame,
            local_frame,
            units,
        })
    }

    /// The focused element of the frame's Document (Document::FocusedElement).
    fn FocusedElement(&self) -> Option<u64> {
        if let Ok(state) = self.state.try_borrow() {
            return state.focused_element.map(dom::Element::Id);
        }
        let owner = self.document.borrow();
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
                .FrameTree()
                .and_then(|tree| tree.Controller())
                .is_some_and(|controller| controller.IsActive())
    }
    /// LocalFrame::IsFocusedOrMainFrame: FocusController::FocusedOrMainFrame
    /// is this frame. A frame outside any frame tree is its Page's only,
    /// main, frame.
    fn IsFocusedOrMainFrame(&self) -> bool {
        let Some(tree) = self.local_frame.FrameTree() else {
            return true;
        };
        if !self.local_frame.HasFrame() {
            return false;
        }
        let (Some(controller), Some(own)) = (tree.Controller(), tree.Frame()) else {
            return false;
        };
        controller
            .FocusedOrMainFrame()
            .is_some_and(|focused| Rc::ptr_eq(&focused, &own))
    }
    /// FrameSelection::SelectFrameElementInParentIfFullySelected
    /// (frame_selection.cc) while this Document is its frame's; a frame
    /// without a parent returns at once.
    fn SelectFrameElementInParentIfFullySelected(&self) {
        let Some(frame) = &self.frame else {
            return;
        };
        if !self.local_frame.HasFrame() {
            return;
        }
        interaction_editing::core::editing::frame_selection::SelectFrameElementInParentIfFullySelected(
            &ParentFrameOwnerSelection { focus: self, frame },
        );
    }
    fn PublishFocusState(&self, focused_and_active: bool, page_active: bool) {
        if let Some(frame) = &self.frame {
            frame.PageFocusChanged(focused_and_active, page_active);
        }
    }
    /// The focused element's focus-state style (Element::FocusStateChanged
    /// over the UserActionElementSet, frame_selection.cc:1213-1216), with
    /// each element's LayoutObject presence from the frame's view.
    fn FocusedElementFocusStateChanged(&self) {
        let Some(frame) = &self.frame else {
            return;
        };
        let focused: Vec<_> = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FocusedUserActionElements()
                .map(|node| (node, document.Node(node).Id()))
                .collect()
        };
        let ids: Vec<u64> = focused.iter().map(|(_, id)| *id).collect();
        let has_layout = frame.HasLayoutObjects(&ids);
        {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            for ((node, _), has_layout) in focused.into_iter().zip(has_layout) {
                document.InvalidateFocusStateStyle(node, has_layout);
            }
        }
        self.host.ApplyEffect(FrameSelectionEffect::ScheduleVisualUpdate);
    }
    fn HasLayoutView(&self) -> bool {
        self.frame
            .as_ref()
            .and_then(|frame| frame.Read(|view| view.LayoutOutput().is_some()).ok())
            .unwrap_or(false)
    }
    /// LayoutSelection::InvalidateStyleAndPaintForSelection, then the
    /// ::selection pseudo-state of each returned node.
    fn InvalidateStyleAndPaintForSelection(&self) {
        let Some(frame) = &self.frame else {
            return;
        };
        let nodes = frame.InvalidateStyleAndPaintForSelection();
        {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            for node in nodes {
                if let Some(node) = document.FindNodeById(node) {
                    document.InvalidateSelectionPseudo(node);
                }
            }
        }
        self.host.ApplyEffect(FrameSelectionEffect::ScheduleVisualUpdate);
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        if self.frame.is_none() {
            // A frame without a view runs no lifecycle.
            return Rc::new(dom::document_lifecycle::DocumentLifecycle::Inactive());
        }
        self.document.borrow().GetDocument().Lifecycle().clone()
    }
    fn DocumentIsEditable(&self) -> bool {
        if self.frame.is_none() {
            return false;
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.IsEditableForEditing(document.Root())
    }
    /// The caret at the start of <body> (frame_selection.cc:1238-1247
    /// SetSelectionFromNone).
    fn SelectionAtBodyStart(&self) -> Option<FrameSelectionValue> {
        self.frame.as_ref()?;
        let owner = self.document.borrow();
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
        self.host
            .ApplyEffect(FrameSelectionEffect::SetCaretEnabled(enabled));
    }
    fn CapsLockStateMayHaveChanged(&self, frame_focused_and_active: bool) {
        let Some(frame) = &self.frame else {
            return;
        };
        let focused = self.FocusedElement();
        crate::event_handling_unit::keyboard_event_manager::UpdatePasswordCapsLockIndicator(
            &self.document,
            focused,
            frame_focused_and_active,
            self.host.as_ref(),
            Some(frame),
        )
        .unwrap_or_else(|port| panic!("required keyboard port: {port}"));
    }
}

impl FrameSelectionFocus {
    /// The attached Interaction of `frame` (the Interaction of its current
    /// Document), from the Page's frames.
    fn FrameInteraction(
        &self,
        frame: crate::InteractionFrameId,
    ) -> Option<crate::page_interaction::Interaction<'static>> {
        let units = self.units.upgrade()?;
        let frames = units.focus.PageFrames().upgrade()?;
        let interaction = frames
            .borrow()
            .iter()
            .find(|(id, _)| *id == frame)
            .map(|(_, interaction)| interaction.clone());
        interaction
    }
    /// LocalFrame::GetDocument of `frame`.
    fn FrameDocument(&self, frame: crate::InteractionFrameId) -> Option<InteractionDocument> {
        let target = self.FrameInteraction(frame)?.FocusDocumentEventTarget()?;
        Some(target.document.clone())
    }
}

/// The parent frame's owner element of this frame, as
/// SelectFrameElementInParentIfFullySelected records it: the parent's
/// Document, the owner and its parent node, by identity.
pub(crate) struct ParentSelectionOwner {
    frame: crate::InteractionFrameId,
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
    frame: &'a FrameHostRef,
}

impl FrameOwnerSelectionSource for ParentFrameOwnerSelection<'_> {
    type Frame = crate::InteractionFrameId;
    type Owner = ParentSelectionOwner;
    /// Frame::Tree().Parent(); the main frame has none.
    fn Parent(&self) -> Option<crate::InteractionFrameId> {
        self.frame.host.Parent(self.frame.frame)
    }
    /// LocalFrame::GetPage(): the frame is in its Page's FrameTree.
    fn HasPage(&self) -> bool {
        self.frame.host.Generation(self.frame.frame).is_some()
    }
    fn SelectionIsRange(&self) -> bool {
        let Some(units) = self.focus.units.upgrade() else {
            return false;
        };
        let owner = self.focus.document.borrow();
        CurrentDOMSelectionForFocus(owner.GetDocument(), &units.editing.selections)
            .is_some_and(|selection| selection.anchor != selection.focus)
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.focus.document.borrow().GetDocument().Lifecycle().clone()
    }
    /// The visible selection covers the frame's Document (over its view,
    /// while the view still holds this Document).
    fn VisibleSelectionCoversDocument(&self) -> bool {
        let Some(units) = self.focus.units.upgrade() else {
            return false;
        };
        let selection = {
            let owner = self.focus.document.borrow();
            CurrentDOMSelectionForFocus(owner.GetDocument(), &units.editing.selections)
        };
        self.frame
            .Read(|view| {
                if !Rc::ptr_eq(view.document, &self.focus.document) {
                    return false;
                }
                let Some(output) = view.LayoutOutput() else {
                    return false;
                };
                VisibleDOMSelectionCoversDocumentForFocus(view.dom.GetDocument(), output, selection)
            })
            .unwrap_or(false)
    }
    fn LocalParentOwner(&self, parent: &crate::InteractionFrameId) -> Option<ParentSelectionOwner> {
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
        document.FindNodeById(owner.parent.Id()).is_some_and(|parent| {
            document.NodeHandle(parent) == owner.parent && document.IsEditableForEditing(parent)
        })
    }
    /// FocusController::SetFocusedFrame(parent), dispatching through this
    /// frame's Document.
    fn FocusParent(&self, _: &crate::InteractionFrameId) -> bool {
        let Some(tree) = self.focus.local_frame.FrameTree() else {
            return false;
        };
        let (Some(controller), Some(parent)) = (tree.Controller(), tree.Parent()) else {
            return false;
        };
        let Some(events) = self
            .focus
            .units
            .upgrade()
            .and_then(|units| crate::frame::Interaction::ForFrameUnits(units).FocusDocumentEventTarget())
            .map(|owner| owner.FocusEvents())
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
        parent: &crate::InteractionFrameId,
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
    fn SelectOwnerInParent(&self, owner: &ParentSelectionOwner, parent: &crate::InteractionFrameId) {
        if let Some(selection) = self
            .focus
            .FrameInteraction(*parent)
            .and_then(|engine| engine.FrameSelectionOwner())
        {
            selection.SelectFrameOwnerElement(owner.element);
        }
    }
}
