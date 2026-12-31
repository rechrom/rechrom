//! LocalFrame owns one Editor, InputMethodController and FrameSelection
//! (local_frame.h, local_frame.cc LocalFrame::DidAttachDocument). All
//! three share the selection endpoints Layout reads. Focus and the caller
//! hold the two ends of the same Document binding.

#![allow(non_snake_case)]

mod document;
mod frame_caret;
mod keyboard;

pub use crate::core::editing::local_frame_selection::SelectionChange;
pub use document::{
    DocumentEditorCommandOperation, DocumentEditorCommandResult, DocumentEditorCommandValue,
};
pub use frame_caret::ICaretFrame;
pub use interaction_editing_core::{core, platform};
pub use interaction_selection::{
    ControlSelectionSource, DOMSelectionSnapshot, DomSelection, ISelectionFrameClient,
    ISelectionGeometry, SelectionBinding, SelectionEngine, SelectionHit, TextControlElement,
    TextControlSelectionSnapshot,
};

use crate::core::editing::{
    editing_owners::PageEditingOwners, ime::input_method_controller::InputMethodControllerState,
    local_frame_selection::PageFrameSelection,
};
use interaction_focus::ISelectionFocus;
use interaction_input::host::input_preferences::InputPreferences;
use layout::values::SelectionState;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

pub use editor_commands::{
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, DeleteCommandContext,
    DeleteCommandEngine, EditingCommandType, EditingTriState, EditorCommandContext,
    EditorCommandEngine, EditorCommandError, EditorCommandSource, FormatCommandContext,
    FormatCommandEngine, FragmentCommandContext, FragmentCommandEngine, IClipboardCommandEngine,
    IDeleteCommandEngine, IEditorCommandEngine, IFormatCommandEngine, IFragmentCommandEngine,
    IListCommandEngine, IMoveCommandEngine, ISelectionCommandEngine, IStyleCommandEngine,
    ListCommandContext, ListCommandEngine, MoveCommandContext, MoveCommandEngine,
    SelectionCommandContext, SelectionCommandEngine, StyleCommandContext, StyleCommandEngine,
};
pub use input_method::{
    IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEngine, InputMethodEvent,
};

pub use text_input::{ITextInputEngine, TextInputContext, TextInputEngine, TextInputError};

pub struct EditingEngine {
    input_method: Box<dyn IInputMethodEngine>,
    text_input: Box<dyn ITextInputEngine>,
    commands: Box<dyn IEditorCommandEngine>,
}

impl Default for EditingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(InputMethodEngine),
            Box::new(TextInputEngine),
            Box::new(EditorCommandEngine::default()),
        )
    }
}

impl EditingEngine {
    pub fn new(
        input_method: Box<dyn IInputMethodEngine>,
        text_input: Box<dyn ITextInputEngine>,
        commands: Box<dyn IEditorCommandEngine>,
    ) -> Self {
        Self {
            input_method,
            text_input,
            commands,
        }
    }

    pub fn DispatchTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        // editor.cc:145-154. DragController and TypingCommand finish their
        // own insertions. Neither asks the editor to prepare layout.
        {
            let event = ctx.event.borrow();
            let text = event.AsTextEvent().ok_or(TextInputError::NotTextEvent)?;
            if text.IsDrop() || text.IsIncrementalInsertion() {
                return Ok(false);
            }
        }
        self.text_input.HandleTextEvent(ctx)
    }

    pub fn DispatchInputMethod(
        &self,
        frame: &LocalFrameEditing,
        dispatch: &dyn core::editing::editing_event_dispatch::EditingEventDispatch,
        prepare: &dyn Fn(u32),
        event: InputMethodEvent<'_>,
    ) -> ImeInputResult {
        let selection = dispatch.FrameSelection();
        let ctx = InputMethodContext::new(dispatch, prepare);
        let result = self.input_method.Dispatch(&ctx, event);
        // A synchronous listener may have installed a different Document.
        // Acknowledgement belongs to the frame that consumed the packet.
        if frame.IsCurrentSelection(selection) {
            frame.RecordImeSequence(event.Sequence());
        }
        result
    }

    pub fn WillChangeFocus(&self, ctx: &InputMethodContext<'_>) {
        self.input_method.WillChangeFocus(ctx);
    }
}

pub struct LocalFrameEditing {
    editor: OnceCell<Rc<PageEditingOwners>>,
    pending_kill_ring_sequence: Cell<bool>,
    selections: Rc<SelectionState>,
    input_method: RefCell<Option<Rc<InputMethodControllerState>>>,
    ime_sequence: Cell<u64>,
    selection: RefCell<Option<Rc<PageFrameSelection>>>,
    appearance: Cell<frame_caret::FrameCaretAppearance>,
}

impl LocalFrameEditing {
    pub fn new(selections: Rc<SelectionState>) -> Self {
        Self {
            editor: OnceCell::new(),
            pending_kill_ring_sequence: Cell::new(false),
            selections,
            input_method: RefCell::new(None),
            ime_sequence: Cell::new(0),
            selection: RefCell::new(None),
            appearance: Default::default(),
        }
    }

    pub fn Selections(&self) -> &Rc<SelectionState> {
        &self.selections
    }

    /// Creating a frame for hit testing alone must not allocate an Editor.
    pub fn Editor(&self, preferences: impl FnOnce() -> InputPreferences) -> &Rc<PageEditingOwners> {
        self.editor.get_or_init(|| {
            let preferences = preferences();
            let editor = PageEditingOwners::WithSelectionState(self.selections.clone());
            editor.keyboard_preferences.set(preferences.keyboard);
            if self.pending_kill_ring_sequence.take() {
                editor.ime_typing.editor.SetStartNewKillRingSequence(true);
            }
            Rc::new(editor)
        })
    }

    pub fn ExistingEditor(&self) -> Option<&PageEditingOwners> {
        self.editor.get().map(Rc::as_ref)
    }

    pub fn HasActiveEditContext(&self) -> bool {
        self.input_method
            .borrow()
            .as_ref()
            .is_some_and(|state| state.GetActiveEditContext().is_some())
    }

    pub fn InputMethodState(&self) -> Rc<InputMethodControllerState> {
        self.input_method
            .borrow_mut()
            .get_or_insert_with(Default::default)
            .clone()
    }

    /// Both committed input and composition consume the sequence, even
    /// when script subsequently rejects the edit.
    fn RecordImeSequence(&self, sequence: u64) {
        if sequence != 0 {
            self.ime_sequence.set(sequence);
        }
    }

    pub fn ImeSequence(&self) -> u64 {
        self.ime_sequence.get()
    }

    pub fn DidBindEditorDocument(&self) {
        self.input_method.take();
        self.ime_sequence.set(0);
        if let Some(editor) = self.editor.get() {
            editor.ime_typing.Reset();
        }
        self.appearance.set(Default::default());
    }

    pub fn DidBindSelectionDocument(&self) {
        self.selection.take();
    }

    pub fn BindSelection(
        &self,
        engine: &SelectionEngine,
        binding: SelectionBinding<'_>,
    ) -> Rc<dyn ISelectionFocus> {
        debug_assert!(Rc::ptr_eq(&binding.editing.selections, &self.selections));
        let (selection, focus) = engine.BindDocument(binding);
        self.selection.replace(Some(selection));
        focus
    }

    pub fn IsCurrentSelection(&self, source: &PageFrameSelection) -> bool {
        self.selection
            .borrow()
            .as_deref()
            .is_some_and(|current| std::ptr::eq(current, source))
    }

    pub fn SelectionChanged(&self, change: SelectionChange) {
        let Some(editor) = self.editor.get() else {
            // No typing command or style exists yet. The first subsequent
            // kill must still start a new sequence (editor.cc:705-713).
            if change == SelectionChange::DidSet {
                self.pending_kill_ring_sequence.set(true);
            }
            return;
        };
        match change {
            SelectionChange::WillSet {
                close_typing,
                clear_typing_style,
            } => {
                if close_typing {
                    editor.ime_typing.typing.CloseTyping();
                }
                if clear_typing_style {
                    editor.ime_typing.editor.ClearTypingStyle();
                }
            }
            SelectionChange::DidSet => editor.ime_typing.editor.SetStartNewKillRingSequence(true),
        }
    }

    pub fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>> {
        self.selection.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_defers_editor_creation_and_preserves_the_first_kill_boundary() {
        let frame = LocalFrameEditing::new(Default::default());
        frame.SelectionChanged(SelectionChange::WillSet {
            close_typing: true,
            clear_typing_style: true,
        });
        assert!(!frame.pending_kill_ring_sequence.get());
        frame.SelectionChanged(SelectionChange::DidSet);
        assert!(frame.editor.get().is_none());
        assert!(frame.pending_kill_ring_sequence.get());
        frame.Editor(InputPreferences::default);
        assert!(!frame.pending_kill_ring_sequence.get());
        frame.SelectionChanged(SelectionChange::DidSet);
        assert!(!frame.pending_kill_ring_sequence.get());
    }
}
