//! ◆ EditingUnit (`crates/interaction/README.md`, "Units"), step C5b: each
//! frame's editing owners. Blink keeps them on LocalFrame
//! (`local_frame.h`: `selection_`, `editor_`, `input_method_controller_`,
//! created in `LocalFrame::LocalFrame`, local_frame.cc); here the unit keeps
//! one [`FrameEditing`] per attached frame, and the frame's turn scope
//! (`FrameUnits::editing`) shares it. The translated classes live in
//! `interaction_editing`.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use interaction_editing::core::editing::ime::input_method_controller::InputMethodControllerState;
use layout::values::SelectionState;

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
/// The frame view's resident hit test FrameSelection and SelectionController
/// read, over the frame's FrameHost.
pub(crate) mod frame_selection_view;
/// The frame editing owner hit nodes reach (Node::GetDocument().GetFrame():
/// PositionForPoint, caret positions, FrameSelection::Contains, the cursor
/// queries), answered by [`FrameEditing`] over the frame's FrameHost.
pub(crate) mod frame_editing_positions;
/// FrameSelection::FocusedOrActiveStateChanged's leaves above core/editing.
pub(crate) mod frame_selection_focus;
/// FrameCaret::UpdateAppearance, DragCaret and LayoutSelection::Commit's
/// paint invalidation for the frame.
pub(crate) mod frame_caret;

pub use frame_editing_positions::DetachedEditingPositions;

/// One LocalFrame's editing owners.
pub(crate) struct FrameEditing {
    /// Editor: undo stack, typing style, kill ring and the typing command.
    pub(crate) editor: Rc<PageEditingOwners>,
    /// The text-control selection endpoints LayoutNG paints from.
    pub(crate) selections: Rc<SelectionState>,
    /// InputMethodController: composition range and IME state of the
    /// current Document.
    pub(crate) input_method_state: RefCell<Rc<InputMethodControllerState>>,
    /// Last native edit handled by this document, even when script rejected it.
    pub(crate) ime_sequence: std::cell::Cell<u64>,
    /// FrameSelection of the current Document; bound when the Document's
    /// focus navigation binds, dropped when a new Document replaces it.
    frame_selection: RefCell<Option<Rc<PageFrameSelection>>>,
    /// The frame's identity and FrameHost (LocalFrame::View()), once bound.
    pub(crate) frame_host: RefCell<Option<crate::frame_host::FrameHostBinding>>,
    /// The frame's ChromeClient (Page::GetSettings's editing behavior and
    /// UI locale), once bound.
    pub(crate) chrome: RefCell<Option<Rc<dyn crate::frame_host::ChromeClient>>>,
    /// LocalFrame's FrameCaret, DragCaret and SelectionState paint owner
    /// (Paint reads it), bound when the frame attaches its Document.
    editing_state: RefCell<Option<Rc<layout::values::LayoutEditingState>>>,
    /// LocalFrame::GetFrameScheduler: FrameCaret's visual updates.
    scheduler: RefCell<Option<Rc<dyn interaction_hit_testing::frame::FrameScheduler>>>,
    /// What the last FrameCaret::UpdateAppearance saw.
    appearance: std::cell::Cell<frame_caret::FrameCaretAppearance>,
}

impl FrameEditing {
    pub(crate) fn new(selections: Rc<SelectionState>) -> Self {
        Self {
            editor: Rc::new(PageEditingOwners::WithSelectionState(selections.clone())),
            selections,
            input_method_state: RefCell::new(Rc::new(Default::default())),
            ime_sequence: Default::default(),
            frame_selection: RefCell::new(None),
            frame_host: RefCell::new(None),
            chrome: RefCell::new(None),
            editing_state: RefCell::new(None),
            scheduler: RefCell::new(None),
            appearance: Default::default(),
        }
    }

    /// `InteractionBinding::FrameHost`: the frame's LocalFrameView.
    pub(crate) fn BindFrameHost(&self, host: crate::frame_host::FrameHostBinding) {
        *self.frame_host.borrow_mut() = Some(host);
    }

    /// `InteractionBinding::FrameClients`: the frame's ChromeClient.
    pub(crate) fn BindChromeClient(&self, chrome: Rc<dyn crate::frame_host::ChromeClient>) {
        *self.chrome.borrow_mut() = Some(chrome);
    }

    /// FrameSelection, InputMethodController and the typing state belong to
    /// the frame's current Document (`FrameSelection::DidAttachDocument`,
    /// `InputMethodController::DidAttachDocument`): a replacement Document
    /// gets fresh owners.
    pub(crate) fn DidBindDocument(&self) {
        *self.input_method_state.borrow_mut() = Rc::new(Default::default());
        self.ime_sequence.set(0);
        self.editor.ime_typing.Reset();
        *self.frame_selection.borrow_mut() = None;
    }

    /// LocalFrame's LocalFrameView, FrameCaret paint owner and
    /// FrameScheduler, bound when the frame attaches its Document.
    pub(crate) fn BindFrameOwners(
        &self,
        host: crate::frame_host::FrameHostBinding,
        state: Rc<layout::values::LayoutEditingState>,
        scheduler: Rc<dyn interaction_hit_testing::frame::FrameScheduler>,
    ) {
        *self.frame_host.borrow_mut() = Some(host);
        *self.editing_state.borrow_mut() = Some(state);
        *self.scheduler.borrow_mut() = Some(scheduler);
    }

    /// The frame's FrameCaret / DragCaret / SelectionState paint owner.
    pub(crate) fn EditingState(&self) -> Option<Rc<layout::values::LayoutEditingState>> {
        self.editing_state.borrow().clone()
    }

    /// LocalFrame::GetFrameScheduler, once bound.
    pub(crate) fn Scheduler(&self) -> Option<Rc<dyn interaction_hit_testing::frame::FrameScheduler>> {
        self.scheduler.borrow().clone()
    }

    /// What the last FrameCaret::UpdateAppearance saw.
    pub(crate) fn Appearance(&self) -> frame_caret::FrameCaretAppearance {
        self.appearance.get()
    }

    pub(crate) fn SetAppearance(&self, appearance: frame_caret::FrameCaretAppearance) {
        self.appearance.set(appearance);
    }

    pub(crate) fn BindFrameSelection(&self, selection: Rc<PageFrameSelection>) {
        *self.frame_selection.borrow_mut() = Some(selection);
    }

    pub(crate) fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>> {
        self.frame_selection.borrow().clone()
    }
}

#[derive(Default)]
pub struct EditingUnit {
    frames: RefCell<HashMap<InteractionFrameId, Rc<FrameEditing>>>,
    /// The Page's StyledMarkupSerializer and markup-sanitization staging
    /// owner, installed by the embedder with the Page.
    markup_serializer: RefCell<Option<Rc<dyn frame_selection::EditingMarkupSerializer>>>,
}

impl EditingUnit {
    /// The embedder's StyledMarkupSerializer over its frames' Style and
    /// Layout owners (see `EditingMarkupSerializer`), installed once with
    /// the Page, before its first frame attaches.
    pub fn SetMarkupSerializer(&self, serializer: Rc<dyn frame_selection::EditingMarkupSerializer>) {
        *self.markup_serializer.borrow_mut() = Some(serializer);
    }

    /// The Page's markup serializer, once installed.
    pub(crate) fn MarkupSerializer(&self) -> Option<Rc<dyn frame_selection::EditingMarkupSerializer>> {
        self.markup_serializer.borrow().clone()
    }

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

impl<'a> crate::frame::Interaction<'a> {
    /// Node::GetDocument().GetFrame()'s editing owners as a hit node reaches
    /// them (`FrameView::editing_positions`): this frame's EditingUnit
    /// owners, over its FrameHost.
    pub fn EditingPositions(
        &self,
    ) -> Rc<dyn interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries>
    {
        self.units.editing.clone()
    }
}
