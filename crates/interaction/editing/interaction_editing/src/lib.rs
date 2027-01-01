//! LocalFrame owns one Editor, InputMethodController and FrameSelection
//! (local_frame.h, local_frame.cc LocalFrame::DidAttachDocument). All
//! three share the selection endpoints Layout reads. Focus and the caller
//! hold the two ends of the same Document binding.

#![allow(non_snake_case)]

mod document;
mod drag;
mod keyboard;

pub use crate::core::editing::local_frame_selection::SelectionChange;
pub use document::{
    DocumentEditorCommandOperation, DocumentEditorCommandResult, DocumentEditorCommandValue,
};
pub use editor_keyboard::{
    CharacterInputContext, CharacterInputEngine, ICharacterInputEngine,
    EditorKeyboardContext, EditorKeyboardEngine, IEditorKeyboardEngine,
    IKeyBindingEngine, KeyBindingEngine,
};
pub use interaction_caret::{
    CaretAppearance, CaretContext, CaretEngine, DragCaretEngine, FrameCaretChange,
    FrameCaretEngine, FrameCaretInput, ICaretEngine, ICaretFrame, IDragCaretEngine,
    IFrameCaretEngine, ISelectionPaintEngine, SelectionPaintChange, SelectionPaintEngine,
    DragCaretForSelection, FrameCaretForSelection, SelectionPaintInvalidationNodes,
};
pub use interaction_editing_core::{core, platform};
pub use interaction_selection::{
    DOMSelectionEngine, DOMSelectionQuery, IDOMSelectionEngine, ITextControlSelectionEngine,
    TextControlSelectionContext, TextControlSelectionEngine,
    FrameSelectionValue, ISelectionFocusEngine, SelectionFocusEffects, SelectionFocusEngine,
    SelectionFocusFrame, SelectionFocusKind, SelectionFocusTarget,
    ISelectionHandleEngine, SelectionEdit, SelectionHandleEngine, SelectionHandleUpdate,
    ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity,
    IWordNavigationEngine, WordNavigation, WordNavigationEngine,
    ISentenceNavigationEngine, SentenceNavigation, SentenceNavigationEngine,
    EditingPositionContext, ISelectionModifierEngine, SelectionModifierEngine,
    SelectionMove, SelectionMovement, SelectionModifyAlteration, SelectionModifyDirection,
    SelectionModifyVerticalDirection, TextGranularity,
    ISelectionMutationEngine, SelectionEndpoints, SelectionMutation, SelectionMutationEngine,
    MouseSelectionError, MouseSelectionSettings, SelectionControllerServices,
    FrameMouseSelection, IPointerSelectionEngine, MouseEventWithSelectionHit, PointerHitResult,
    PointerSelectionEngine, SelectionContextMenuEvent, SelectionControllerState, WebInputEventResult,
    CanStartSelectionForTarget, FrameFlatSelection, IPointerSelectionCommitEngine, PointerSelectionCommit,
    PointerSelectionCommitEngine, SetSelectionOptions,
    EventTargetRef, FrameSelectionPosition, IPointerSelectionRangeEngine,
    PointerSelectionExpansion, PointerSelectionExtension, PointerSelectionRangeEngine,
    ContainsPoint, ISelectionGeometryEngine, PageFrameSelection, SelectionContainment, SelectionContainmentResult,
    CaretBoundsQuery, NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags,
    SelectionGeometryEngine, SelectionPositionContext,
    ControlSelectionSource, DOMSelectionSnapshot, ISelectionFrameClient,
    ISelectionGeometry, SelectionBinding, SelectionEngine, SelectionHit,
    TextControlSelectionSnapshot,
};

use crate::core::editing::{
    editing_owners::PageEditingOwners, ime::active_edit_context::ActiveEditContext,
};
use interaction_focus::ISelectionFocus;
use interaction_input::host::input_preferences::InputPreferences;
use layout::values::SelectionState;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

pub use interaction_typing::{
    DeleteDirection, ITextInsertionEngine, ITypingDeletionEngine, ITypingEngine, ImeTypingSelection,
    InsertedText, TextInsertionContext, TextInsertionEngine, TextInsertionResult, TypingBreak,
    TypingContext, TypingDeletionContext, TypingDeletionEngine, TypingDeletionResult, TypingEngine,
    TypingText,
};
pub use paragraph_break::{
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakEngine, ParagraphBreakPosition,
    ParagraphBreakResult, ParagraphExit,
};
pub use whitespace_rebalance::{
    IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceEngine, WhitespaceRebalanceMode,
    WhitespaceRebalanceResult,
};
pub use markup_import::{
    IMarkupImportEngine, MarkupImportContext, MarkupImportEngine, MarkupImportResult, MarkupSource,
};
pub use markup_export::{
    IMarkupExportEngine, MarkupExportEngine, MarkupNodeContext, MarkupRangeContext,
    MarkupRangeResult, MarkupRangeSource,
    SerializeToXMLString,
};

// Async Clipboard has no frame editor. Assemble its native parser and writer
// here, independently of a page's command and selection policies.
pub fn CreateClipboardWriterMarkup(markup: &str, url: &str, svg: bool) -> Option<String> {
    markup_import::CreateClipboardWriterMarkup(&MarkupExportEngine, markup, url, svg)
}
pub fn CreateStrictlyProcessedMarkupWithContext(
    host: &dyn core::editing::serializers::markup_sanitization::MarkupSanitizationHost,
    markup: &[u16],
    start: usize,
    end: usize,
    base_url: &str,
    resolve: core::editing::serializers::markup_export::ResolveUrls,
) -> Result<Option<Vec<u16>>, core::editing::serializers::selection_markup::FragmentError> {
    markup_import::CreateStrictlyProcessedMarkupWithContext(
        &MarkupExportEngine, host, markup, start, end, base_url, resolve,
    )
}
pub use paragraph_move::{
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveEngine, ParagraphMoveResult, ParagraphTransferContext,
};
pub use apply_style::{
    ApplyStyleContext, ApplyStyleEngine, CaretStyleContext, CaretStyleResult, IApplyStyleEngine,
    StyleApplication, StyleApplicationResult,
};
pub use selection_deletion::{
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionEngine,
    SelectionDeletionOptions, SelectionDeletionResult,
};
pub use selection_replacement::{
    FragmentInsertionContext, FragmentInsertionEngine, FragmentPreparationContext,
    INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine, SmartReplaceEngine,
    ReplacementRange, StructuralCommand,
    FragmentPreparationEngine, IFragmentInsertionEngine, IFragmentPreparationEngine,
    ISelectionReplacementEngine, ReplacementFragment, ReplacementText, SelectionReplacementEngine,
    ReplacementResult, ReplacementAborted,
};
pub use control_insertion::{
    ControlInsertionContext, ControlInsertionEngine, ControlKind, IControlInsertionEngine,
};
pub use drag::DragEditor;
pub use drag_editing::{DragEditContext, DragEditEngine, DragFragment, DropContent, DropInsertion, IDragEditEngine};
pub use editor_commands::{
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, DeleteCommandContext,
    DeleteCommandEngine, EditingCommandType, EditingTriState, EditorCommandContext,
    EditorCommandEngine, EditorCommandError, EditorCommandSource, FormatCommandContext,
    FormatCommandEngine, FragmentCommandContext, FragmentCommandEngine, HistoryCommandContext,
    BlockElementFormatter, BlockFormattingContext, BlockFormattingEngine, BlockFormattingResult,
    IBlockFormattingEngine,
    HistoryDirection, HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
    HistoryCommandEngine, IClipboardCommandEngine, IDeleteCommandEngine, IEditorCommandEngine,
    IFormatCommandEngine, IFragmentCommandEngine, IHistoryCommandEngine, IListCommandEngine,
    IMoveCommandEngine, ISelectionCommandEngine, IStyleCommandEngine, ITypingCommandEngine,
    ListCommandContext, ListCommandEngine, MoveCommandContext, MoveCommandEngine,
    SelectionCommandContext, SelectionCommandEngine, StyleCommandContext, StyleCommandEngine,
    TypingCommandContext, TypingCommandEngine,
};
use input_method::InputMethodSession;
pub use input_method::{
    CompositionMarkerContext, CompositionMarkerEffect, CompositionMarkerEngine,
    CompositionMarkerUpdate, ICompositionMarkerEngine,
    IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEngine, InputMethodEvent,
};

pub use text_input::{
    ITextInputEngine, TextInputContext, TextInputEngine, TextInputError,
    ITextEntryEngine, TextEntryContext, TextEntryEngine,
    ITextNewlineEngine, TextNewlineContext, TextNewlineEngine,
    ITextPasteEngine, TextPasteContext, TextPasteData, TextPasteEngine,
};

pub use text_input_info::{
    ITextInputInfoEngine, TextInputInfoContext, TextInputInfoEngine, TextInputAction,
    TextInputMode, TextInputState, TextInputTarget, TextInputTraits, TextInputType,
};

pub struct EditingEngine {
    keyboard: Box<dyn IEditorKeyboardEngine>,
    input_method: Box<dyn IInputMethodEngine>,
    text_input: Box<dyn ITextInputEngine>,
    commands: Box<dyn IEditorCommandEngine>,
    drag: Box<dyn IDragEditEngine>,
    insertion: Box<dyn IControlInsertionEngine>,
    replacement: Box<dyn ISelectionReplacementEngine>,
    deletion: Box<dyn ISelectionDeletionEngine>,
    apply_style: Box<dyn IApplyStyleEngine>,
    markup_export: Box<dyn IMarkupExportEngine>,
    markup_import: Box<dyn IMarkupImportEngine>,
    paragraph_move: Box<dyn IParagraphMoveEngine>,
    whitespace: Box<dyn IWhitespaceRebalanceEngine>,
    paragraph_break: Box<dyn IParagraphBreakEngine>,
    typing: Box<dyn ITypingEngine>,
    caret: Box<dyn ICaretEngine>,
    info: Box<dyn ITextInputInfoEngine>,
}

impl Default for EditingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(EditorKeyboardEngine::default()),
            Box::new(InputMethodEngine::default()),
            Box::new(TextInputEngine::default()),
            Box::new(EditorCommandEngine::default()),
            Box::new(DragEditEngine),
            Box::new(ControlInsertionEngine),
            Box::new(SelectionReplacementEngine::default()),
            Box::new(SelectionDeletionEngine),
            Box::new(ApplyStyleEngine),
            Box::new(MarkupExportEngine),
            Box::new(MarkupImportEngine),
            Box::new(ParagraphMoveEngine),
            Box::new(WhitespaceRebalanceEngine),
            Box::new(ParagraphBreakEngine),
            Box::new(TypingEngine::default()),
            Box::new(CaretEngine::default()),
            Box::new(TextInputInfoEngine),
        )
    }
}

impl EditingEngine {
    pub fn new(
        keyboard: Box<dyn IEditorKeyboardEngine>,
        input_method: Box<dyn IInputMethodEngine>,
        text_input: Box<dyn ITextInputEngine>,
        commands: Box<dyn IEditorCommandEngine>,
        drag: Box<dyn IDragEditEngine>,
        insertion: Box<dyn IControlInsertionEngine>,
        replacement: Box<dyn ISelectionReplacementEngine>,
        deletion: Box<dyn ISelectionDeletionEngine>,
        apply_style: Box<dyn IApplyStyleEngine>,
        markup_export: Box<dyn IMarkupExportEngine>,
        markup_import: Box<dyn IMarkupImportEngine>,
        paragraph_move: Box<dyn IParagraphMoveEngine>,
        whitespace: Box<dyn IWhitespaceRebalanceEngine>,
        paragraph_break: Box<dyn IParagraphBreakEngine>,
        typing: Box<dyn ITypingEngine>,
        caret: Box<dyn ICaretEngine>,
        info: Box<dyn ITextInputInfoEngine>,
    ) -> Self {
        Self {
            keyboard,
            input_method,
            text_input,
            commands,
            drag,
            insertion,
            replacement,
            deletion,
            apply_style,
            markup_export,
            markup_import,
            paragraph_move,
            whitespace,
            paragraph_break,
            typing,
            caret,
            info,
        }
    }

    pub fn TextInputInfo(&self) -> &dyn ITextInputInfoEngine {
        self.info.as_ref()
    }

    pub fn NextCaretBlinkDeadline(&self, editing: &LocalFrameEditing) -> Option<std::time::Instant> {
        let selection = editing.FrameSelection()?;
        self.caret.NextBlinkDeadline(&selection)
    }

    pub fn NeedsCaretUpdate(&self, editing: &LocalFrameEditing, frame: &dyn ICaretFrame) -> bool {
        editing.WithCaret(frame, |ctx| self.caret.NeedsUpdate(ctx))
    }

    pub fn UpdateCaret(&self, editing: &LocalFrameEditing, frame: &dyn ICaretFrame, restart: bool) -> bool {
        editing.WithCaret(frame, |ctx| self.caret.Update(ctx, restart))
    }

    pub fn Typing(&self) -> &dyn ITypingEngine {
        self.typing.as_ref()
    }

    pub fn ParagraphBreak(&self) -> &dyn IParagraphBreakEngine {
        self.paragraph_break.as_ref()
    }

    pub fn WhitespaceRebalance(&self) -> &dyn IWhitespaceRebalanceEngine {
        self.whitespace.as_ref()
    }

    pub fn MarkupExport(&self) -> &dyn IMarkupExportEngine {
        self.markup_export.as_ref()
    }
    pub fn MarkupImport(&self) -> &dyn IMarkupImportEngine {
        self.markup_import.as_ref()
    }

    pub fn ParagraphMove(&self) -> &dyn IParagraphMoveEngine {
        self.paragraph_move.as_ref()
    }

    pub fn ApplyStyle(&self) -> &dyn IApplyStyleEngine {
        self.apply_style.as_ref()
    }

    pub fn SelectionDeletion(&self) -> &dyn ISelectionDeletionEngine {
        self.deletion.as_ref()
    }

    pub fn SelectionReplacement(&self) -> &dyn ISelectionReplacementEngine {
        self.replacement.as_ref()
    }

    pub fn ControlInsertion(&self) -> &dyn IControlInsertionEngine {
        self.insertion.as_ref()
    }

    pub fn DragEditing(&self) -> &dyn IDragEditEngine {
        self.drag.as_ref()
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
        let ctx = InputMethodContext::new(&frame.input_method, dispatch, prepare);
        let result = self.input_method.Dispatch(&ctx, event);
        // A synchronous listener may have installed a different Document.
        // Acknowledgement belongs to the frame that consumed the packet.
        if frame.IsCurrentSelection(selection) {
            frame.RecordImeSequence(event.Sequence());
        }
        result
    }

    pub fn WillChangeFocus(
        &self,
        frame: &LocalFrameEditing,
        dispatch: &dyn core::editing::editing_event_dispatch::EditingEventDispatch,
        prepare: &dyn Fn(u32),
    ) {
        let ctx = InputMethodContext::new(&frame.input_method, dispatch, prepare);
        self.input_method.WillChangeFocus(&ctx);
    }
}

pub struct LocalFrameEditing {
    editor: OnceCell<Rc<PageEditingOwners>>,
    pending_kill_ring_sequence: Cell<bool>,
    selections: Rc<SelectionState>,
    input_method: InputMethodSession,
    ime_sequence: Cell<u64>,
    selection: RefCell<Option<Rc<PageFrameSelection>>>,
    appearance: Cell<CaretAppearance>,
}

impl LocalFrameEditing {
    pub fn new(selections: Rc<SelectionState>) -> Self {
        Self {
            editor: OnceCell::new(),
            pending_kill_ring_sequence: Cell::new(false),
            selections,
            input_method: InputMethodSession::default(),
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

    pub fn GetActiveEditContext(&self) -> Option<Rc<dyn ActiveEditContext>> {
        self.input_method.GetActiveEditContext()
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

    fn WithCaret(&self, frame: &dyn ICaretFrame, run: impl FnOnce(&CaretContext<'_>) -> bool) -> bool {
        let Some(selection) = self.FrameSelection() else { return false };
        run(&CaretContext {
            selection: &selection,
            frame,
            appearance: &self.appearance,
        })
    }

    pub fn DidBindEditorDocument(&self) {
        self.input_method.Reset();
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

    /// Dispatchers can be created before the frame binds a selection.
    pub fn MatchesSelection(&self, bound: Option<&Rc<PageFrameSelection>>) -> bool {
        match (self.selection.borrow().as_ref(), bound) {
            (Some(current), Some(owner)) => Rc::ptr_eq(current, owner),
            (None, None) => true,
            _ => false,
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
