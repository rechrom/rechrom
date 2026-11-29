//! ◆ EditingUnit (`crates/interaction/README.md`, "Units"), step C5b: each
//! frame's editing owners. Blink keeps them on LocalFrame
//! (`local_frame.h`: `selection_`, `editor_`, `input_method_controller_`,
//! created in `LocalFrame::LocalFrame`, local_frame.cc); here the unit keeps
//! one [`FrameEditing`] per attached frame, and the frame's turn scope
//! (`FrameUnits::editing`) shares it. The translated classes live in
//! `interaction_editing`.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use interaction_editing::core::editing::ime::input_method_controller::InputMethodControllerState;
use layout::editing::SelectionState;

use editing_owners::PageEditingOwners;
use frame_selection::PageFrameSelection;

/// Editor's per-frame state (undo stack, typing style, IME typing) over the
/// frame's LayoutNG SelectionState (`interaction_editing`).
pub use interaction_editing::core::editing::editing_owners;
/// LocalFrame::Selection(): the frame's FrameSelection and its host
/// interface (`interaction_editing`).
pub use interaction_editing::core::editing::local_frame_selection as frame_selection;
use crate::InteractionFrameId;

/// InputMethodController, TypingCommand and the structural editing commands
/// (`interaction_editing`'s `ime::local_input_method_controller`, over the
/// frame's EventDispatcher as its `EditingEventDispatch`), with the facade's
/// EventHandler text-input transaction.
pub mod input_method_controller;
/// Editor::Command execution and its clipboard, query, target-range, link,
/// list and style families (`interaction_editing`'s
/// `commands::local_editor_commands`).
pub mod editor_commands;

/// FrameSelection keeps the frame's focus transaction owner weakly; the
/// owner (FocusController's SetFocusedNodeIfNeeded leaf) is the FocusUnit's.
impl frame_selection::FrameSelectionFocusActions for crate::focus_unit::SelectionFocusActions {
    fn SetFocusedNodeForSelection(&self) {
        crate::focus_unit::SelectionFocusActions::SetFocusedNodeForSelection(self);
    }
}

/// One LocalFrame's editing owners.
pub(crate) struct FrameEditing {
    /// Editor: undo stack, typing style, kill ring and the typing command.
    pub(crate) editor: Rc<PageEditingOwners>,
    /// The text-control selection endpoints LayoutNG paints from.
    pub(crate) selections: Rc<SelectionState>,
    /// InputMethodController: composition range and IME state of the
    /// current Document.
    pub(crate) input_method_state: RefCell<Rc<InputMethodControllerState>>,
    /// FrameSelection of the current Document; bound when the Document's
    /// focus navigation binds, dropped when a new Document replaces it.
    frame_selection: RefCell<Option<Rc<PageFrameSelection>>>,
}

impl FrameEditing {
    pub(crate) fn new(selections: Rc<SelectionState>) -> Self {
        Self {
            editor: Rc::new(PageEditingOwners::WithSelectionState(selections.clone())),
            selections,
            input_method_state: RefCell::new(Rc::new(Default::default())),
            frame_selection: RefCell::new(None),
        }
    }

    /// FrameSelection, InputMethodController and the typing state belong to
    /// the frame's current Document (`FrameSelection::DidAttachDocument`,
    /// `InputMethodController::DidAttachDocument`): a replacement Document
    /// gets fresh owners.
    pub(crate) fn DidBindDocument(&self) {
        *self.input_method_state.borrow_mut() = Rc::new(Default::default());
        self.editor.ime_typing.Reset();
        *self.frame_selection.borrow_mut() = None;
    }

    pub(crate) fn BindFrameSelection(&self, selection: Rc<PageFrameSelection>) {
        *self.frame_selection.borrow_mut() = Some(selection);
    }

    pub(crate) fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>> {
        self.frame_selection.borrow().clone()
    }
}

/// Element::IsFocusable (element.cc:8838-8903) lent to the editing reads
/// (SelectionHasFocus, FrameCaret::ShouldShowCaret): the Element focus
/// virtuals live with the FocusUnit (`interaction_focus` core/dom), outside
/// `interaction_editing`.
pub struct EditingElementFocusability;

struct EditingFocusLayout<'a>(layout::output::LayoutOutput<'a>);
impl interaction_focus::core::dom::element_focusability::ElementFocusLayout for EditingFocusLayout<'_> {
    fn HasLayoutObject(&self, id: u64) -> bool {
        self.0.Node(id).is_some()
    }
    fn IsUserScrollable(&self, id: u64) -> bool {
        self.0
            .Node(id)
            .is_some_and(|node| node.FocusNavigationFacts().is_user_scrollable)
    }
    fn IsCanvasLayoutObject(&self, id: u64) -> bool {
        self.0
            .Node(id)
            .is_some_and(|node| node.FocusNavigationFacts().is_canvas)
    }
}

impl interaction_editing::core::editing::editing_position_context::ElementFocusability
    for EditingElementFocusability
{
    fn IsFocusable(
        &self,
        document: &dom::Document,
        layout: layout::output::LayoutOutput<'_>,
        focused: Option<u64>,
        index: usize,
    ) -> bool {
        let layout = EditingFocusLayout(layout);
        interaction_focus::core::dom::element_focusability::ElementFocusability::new(
            document, &layout, focused,
        )
        .IsFocusable(index)
    }
}

#[derive(Default)]
pub struct EditingUnit {
    frames: RefCell<HashMap<InteractionFrameId, Rc<FrameEditing>>>,
}

impl EditingUnit {
    /// LocalFrame::Init: the frame's editing owners join the unit.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, editing: Rc<FrameEditing>) {
        self.frames.borrow_mut().insert(frame, editing);
    }

    /// LocalFrame::Detach drops the frame's editing owners.
    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        self.frames.borrow_mut().remove(&frame);
    }

    /// ◇ DidBindDocument (InteractionEngine fan-out): the frame's Editor,
    /// FrameSelection and InputMethodController start over for its new
    /// Document.
    pub(crate) fn DidBindDocument(&self, frame: InteractionFrameId) {
        let editing = self.frames.borrow().get(&frame).cloned();
        if let Some(editing) = editing {
            editing.DidBindDocument();
        }
    }

    /// LocalFrame::Selection() of an attached frame (hit testing asks
    /// whether a point is inside it).
    pub fn FrameSelection(&self, frame: InteractionFrameId) -> Option<Rc<PageFrameSelection>> {
        self.frames.borrow().get(&frame)?.FrameSelection()
    }
}
