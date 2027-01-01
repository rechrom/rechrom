use super::*;
use crate::embedder::hit_test::{CaretPositionQuery, HitTestPositionData};
use crate::events::TimeTicks;
use crate::input_events::InputEvent;
use crate::mutation::SelectionEdit;
use crate::queries::{DOMSelectionSnapshot, TextControlSelectionSnapshot, TextInputState, TextInputTarget};

use crate::editor::{
    DocumentEditorCommandOperation, DocumentEditorCommandResult, DocumentEditorCommandValue,
};

/// Synchronous selection notification for the installed editor. The frame
/// may replace its Document during focus dispatch.
pub struct SelectionChangeContext<'a> {
    pub id: InteractionFrameId,
    pub document: &'a InteractionDocument,
    pub(crate) editing: &'a interaction_editing::LocalFrameEditing,
}

// Kept: hosts can supply IME input and text state without the native editor.
pub trait IEditingEngine: 'static {
    fn TypingEngine(&self) -> Option<&dyn ITypingEngine> {
        None
    }

    fn ParagraphBreakEngine(&self) -> Option<&dyn IParagraphBreakEngine> {
        None
    }

    fn WhitespaceRebalanceEngine(&self) -> Option<&dyn IWhitespaceRebalanceEngine> {
        None
    }

    fn MarkupExportEngine(&self) -> Option<&dyn IMarkupExportEngine> {
        None
    }

    fn MarkupImportEngine(&self) -> Option<&dyn IMarkupImportEngine> {
        None
    }

    fn ParagraphMoveEngine(&self) -> Option<&dyn IParagraphMoveEngine> {
        None
    }

    fn ApplyStyleEngine(&self) -> Option<&dyn IApplyStyleEngine> {
        None
    }

    fn SelectionDeletionEngine(&self) -> Option<&dyn ISelectionDeletionEngine> {
        None
    }

    fn SelectionReplacementEngine(&self) -> Option<&dyn ISelectionReplacementEngine> {
        None
    }

    fn ControlInsertionEngine(&self) -> Option<&dyn IControlInsertionEngine> {
        None
    }

    /// No editable drop default unless the installed editor supplies it.
    fn DragEditEngine(&self) -> Option<&dyn IDragEditEngine> {
        None
    }

    /// Return true when EventHandler should mark this TextEvent handled.
    fn HandleTextEvent(&self, _ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        Ok(false)
    }
    fn SelectionChanged(&self, _ctx: &SelectionChangeContext<'_>, _change: SelectionChange) {}
    fn HandleKeyboardEvent(
        &self,
        _ctx: &KeyboardEditContext<'_, '_>,
        _event: &crate::events::KeyboardEventRef,
    ) {
    }
    fn ExecutePasteGlobalSelection(&self, _ctx: &EditorCommandContext<'_>) -> Result<bool, &'static str> {
        Ok(false)
    }
    fn FrameHasComposition(&self, _turn: &DispatchContext<'_, '_, '_>) -> Option<bool> {
        None
    }
    fn HasActiveEditContext(&self, _turn: &DispatchContext<'_, '_, '_>) -> bool {
        false
    }
    fn FinishComposition(&self, _ctx: &FocusContext<'_>, _element: u64) {}
    fn SetKillRing(
        &self,
        _frame: &Interaction<'_>,
        _ring: Rc<dyn crate::embedder::editing::KillRingPlatform>,
    ) {
    }

    fn DragCaretNodeWillBeRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}
    /// Commit an active composition before the focused element changes.
    fn WillChangeInputMethodFocus(&self, _turn: &DispatchContext<'_, '_, '_>) {}
    fn Command(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        operation: DocumentEditorCommandOperation,
        _name: &str,
        _value: DocumentEditorCommandValue<'_>,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        Ok(operation.Unavailable())
    }

    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
    ) -> InputResult;
    /// A pre-focus hit must respect the installed editor's keyboard policy.
    fn TextInputTarget(&self, _document: &InteractionDocument, _hit: u64) -> Option<TextInputTarget> {
        None
    }
    fn TextInputState(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<TextInputState>;
    fn HasTextInputState(&self, frame: &Interaction<'_>, document: &InteractionDocument) -> bool {
        self.TextInputState(frame, document).is_some()
    }
    fn NextCaretBlinkDeadline(&self, _frame: &Interaction<'_>) -> Option<std::time::Instant> {
        None
    }
    fn NeedsAppearanceUpdate(&self, _frame: &Interaction<'_>) -> bool {
        false
    }
    fn UpdateAppearance(&self, _frame: &Interaction<'_>, _restart: bool) -> bool {
        false
    }
}

pub use interaction_editing::{
    EditingEngine, IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEngine,
    InputMethodEvent, SelectionChange,
    DeleteDirection, ITextInsertionEngine, ITypingDeletionEngine, ITypingEngine, ImeTypingSelection,
    InsertedText, TextInsertionContext, TextInsertionEngine, TextInsertionResult, TypingBreak,
    TypingContext, TypingDeletionContext, TypingDeletionEngine, TypingDeletionResult, TypingEngine,
    TypingText,
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakEngine, ParagraphBreakPosition,
    ParagraphBreakResult, ParagraphExit,
    IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceEngine, WhitespaceRebalanceMode,
    WhitespaceRebalanceResult,
    IMarkupExportEngine, MarkupExportEngine, MarkupNodeContext, MarkupRangeContext,
    MarkupRangeResult, MarkupRangeSource,
    IMarkupImportEngine, MarkupImportContext, MarkupImportEngine, MarkupImportResult, MarkupSource,
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveEngine, ParagraphMoveResult, ParagraphTransferContext,
    ApplyStyleContext, ApplyStyleEngine, CaretStyleContext, CaretStyleResult, IApplyStyleEngine,
    StyleApplication, StyleApplicationResult,
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionEngine,
    SelectionDeletionOptions, SelectionDeletionResult,
    FragmentInsertionContext, FragmentInsertionEngine, FragmentPreparationContext,
    INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine, SmartReplaceEngine,
    ReplacementRange, StructuralCommand,
    FragmentPreparationEngine, IFragmentInsertionEngine, IFragmentPreparationEngine,
    ISelectionReplacementEngine, ReplacementFragment, ReplacementText, SelectionReplacementEngine,
    ReplacementResult, ReplacementAborted,
    ControlInsertionContext, ControlInsertionEngine, ControlKind, IControlInsertionEngine,
    IDragEditEngine, DragEditContext, DragEditEngine, DragFragment, DropContent, DropInsertion,
    ITextInputEngine, TextInputContext, TextInputEngine, TextInputError,
    IFormatCommandEngine, FormatCommandContext, FormatCommandEngine,
    IMoveCommandEngine, MoveCommandContext, MoveCommandEngine,
    ISelectionCommandEngine,
    DeleteCommandContext, DeleteCommandEngine, IDeleteCommandEngine,
    IHistoryCommandEngine, HistoryCommandContext, HistoryCommandEngine,
    BlockElementFormatter, BlockFormattingContext, BlockFormattingEngine, BlockFormattingResult,
    IBlockFormattingEngine,
    HistoryDirection, HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
    ITypingCommandEngine, TypingCommandContext, TypingCommandEngine, SelectionCommandContext, SelectionCommandEngine,
    IFragmentCommandEngine, FragmentCommandContext, FragmentCommandEngine,
    IListCommandEngine, ListCommandContext, ListCommandEngine,
    IStyleCommandEngine, StyleCommandContext, StyleCommandEngine,
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, IClipboardCommandEngine,
    EditingCommandType, EditingTriState, EditorCommandContext, EditorCommandEngine,
    EditorCommandError, EditorCommandSource, IEditorCommandEngine,
};

impl Interaction<'_> {
    fn TextInputInfoContext<'a>(&'a self, document: &'a InteractionDocument) -> TextInputInfoContext<'a> {
        TextInputInfoContext {
            document,
            selections: &self.units.selections,
            focused: self.units.state.borrow().focused_element.map(dom::Element::Id),
            ime_sequence: self.units.AttachedEditing().ImeSequence(),
        }
    }
}

impl IEditingEngine for EditingEngine {
    fn TypingEngine(&self) -> Option<&dyn ITypingEngine> {
        Some(self.Typing())
    }

    fn ParagraphBreakEngine(&self) -> Option<&dyn IParagraphBreakEngine> {
        Some(self.ParagraphBreak())
    }

    fn WhitespaceRebalanceEngine(&self) -> Option<&dyn IWhitespaceRebalanceEngine> {
        Some(self.WhitespaceRebalance())
    }

    fn MarkupExportEngine(&self) -> Option<&dyn IMarkupExportEngine> {
        Some(self.MarkupExport())
    }

    fn MarkupImportEngine(&self) -> Option<&dyn IMarkupImportEngine> {
        Some(self.MarkupImport())
    }

    fn ParagraphMoveEngine(&self) -> Option<&dyn IParagraphMoveEngine> {
        Some(self.ParagraphMove())
    }

    fn ApplyStyleEngine(&self) -> Option<&dyn IApplyStyleEngine> {
        Some(self.ApplyStyle())
    }

    fn SelectionDeletionEngine(&self) -> Option<&dyn ISelectionDeletionEngine> {
        Some(self.SelectionDeletion())
    }

    fn SelectionReplacementEngine(&self) -> Option<&dyn ISelectionReplacementEngine> {
        Some(self.SelectionReplacement())
    }

    fn ControlInsertionEngine(&self) -> Option<&dyn IControlInsertionEngine> {
        Some(self.ControlInsertion())
    }

    fn DragEditEngine(&self) -> Option<&dyn IDragEditEngine> {
        Some(self.DragEditing())
    }

    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError> {
        self.DispatchTextEvent(ctx)
    }

    fn SelectionChanged(&self, ctx: &SelectionChangeContext<'_>, change: SelectionChange) {
        ctx.editing.SelectionChanged(change);
    }

    fn HandleKeyboardEvent(
        &self,
        ctx: &KeyboardEditContext<'_, '_>,
        event: &crate::events::KeyboardEventRef,
    ) {
        ctx.WithEditCommands(|dispatch, commands| {
            self.HandleEditorKeyboardEvent(dispatch, event, commands)
        });
    }
    fn ExecutePasteGlobalSelection(&self, ctx: &EditorCommandContext<'_>) -> Result<bool, &'static str> {
        self.ExecuteBinding(ctx, "")
    }
    fn FrameHasComposition(&self, turn: &DispatchContext<'_, '_, '_>) -> Option<bool> {
        let focused = turn.0.units.state.borrow().focused_element?.Id();
        Some(turn.0.units.selections.Composition(focused).is_some())
    }
    fn HasActiveEditContext(&self, turn: &DispatchContext<'_, '_, '_>) -> bool {
        turn.0.units.AttachedEditing().GetActiveEditContext().is_some()
    }
    fn FinishComposition(&self, ctx: &FocusContext<'_>, element: u64) {
        ctx.units.selections.SetComposition(element, None);
    }
    fn SetKillRing(
        &self,
        frame: &Interaction<'_>,
        ring: Rc<dyn crate::embedder::editing::KillRingPlatform>,
    ) {
        frame.units.Editor().ime_typing.editor.SetKillRing(ring);
    }

    fn DragCaretNodeWillBeRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        if let Some(input) = ctx.units.Input() {
            input.DragController().DragCaretNodeWillBeRemoved(
                &ctx.targets.DocumentOwner(), ctx.document, node,
            );
        }
    }
    fn WillChangeInputMethodFocus(&self, turn: &DispatchContext<'_, '_, '_>) {
        self.WillChangeFocus(turn.0.units.AttachedEditing(), turn.0.Editing(), &|_| {
            if let Some(geometry) = turn.0.turn.editing_geometry {
                geometry.AssertPrepared();
            }
        });
    }
    fn Command(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: DocumentEditorCommandValue<'_>,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        let dispatch = frame.Dispatcher(document, None);
        self.DocumentEditorCommand(dispatch.Editing(), operation, name, value)
    }

    fn Attach(&self, ctx: AttachedFrame<'_>) {
        ctx.frame.units.AttachedEditing().DidBindEditorDocument();
    }
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
    ) -> InputResult {
        let Some(source) = frame.units.Input().and_then(|input| input.Source()) else {
            return Ok(InteractionResult::default());
        };
        if !Rc::ptr_eq(document, &source.document) {
            return Err(InteractionError::DetachedFrame);
        }
        let domain = source.Domain()?;
        let Some(identity) = domain.FocusedLocalFrameInWidgetIdentity() else {
            return Ok(InteractionResult::default());
        };
        let focused = domain
            .SourceOf(&identity)
            .ok_or(InteractionError::DetachedFrame)?;
        if focused.interaction.FrameSelectionOwner().is_none() {
            return Ok(InteractionResult::default());
        }
        let event = match input {
            InputEvent::Composition(event) => InputMethodEvent::Composition(event),
            InputEvent::TextInput(event) => InputMethodEvent::TextInput(event),
            _ => return Err(InteractionError::InvalidPacket("expected composition or text input")),
        };
        let listeners = frame.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::WithEditorInputBinding(
            focused,
            listeners,
            input,
            frame.ScriptInvocation(),
            &|dispatch| {
                let result = self.DispatchInputMethod(
                    dispatch.units.AttachedEditing(),
                    dispatch.Editing(),
                    &|_| {
                        if let Some(geometry) = dispatch.turn.editing_geometry {
                            geometry.AssertPrepared();
                        }
                    },
                    event,
                );
                crate::event_dispatcher::DispatchEventResult {
                    target_node_id: result.target_node_id,
                    default_prevented: result.default_prevented,
                    ..Default::default()
                }
            },
        )
    }
    fn TextInputTarget(&self, document: &InteractionDocument, hit: u64) -> Option<TextInputTarget> {
        self.TextInputInfo().Target(document, hit)
    }
    fn TextInputState(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<TextInputState> {
        self.TextInputInfo().State(&frame.TextInputInfoContext(document))
    }
    fn HasTextInputState(&self, frame: &Interaction<'_>, document: &InteractionDocument) -> bool {
        self.TextInputInfo().HasState(&frame.TextInputInfoContext(document))
    }
    fn NextCaretBlinkDeadline(&self, frame: &Interaction<'_>) -> Option<std::time::Instant> {
        self.NextCaretBlinkDeadline(frame.units.AttachedEditing())
    }
    fn NeedsAppearanceUpdate(&self, frame: &Interaction<'_>) -> bool {
        self.NeedsCaretUpdate(frame.units.AttachedEditing(), frame)
    }
    fn UpdateAppearance(&self, frame: &Interaction<'_>, restart: bool) -> bool {
        self.UpdateCaret(frame.units.AttachedEditing(), frame, restart)
    }
}

/// Live frame for a hit or selection bounds. The query borrows it only for the
/// synchronous read, including when the DOM already has a view open.
pub struct SelectionGeometry<'a>(pub(crate) &'a crate::frame::FrameUnits);
impl SelectionGeometry<'_> {
    pub fn FrameId(&self) -> Option<InteractionFrameId> {
        self.0
            .frame_host
            .borrow()
            .as_ref()
            .map(|binding| binding.frame)
    }
}

/// A synchronous visitor. The live flat-tree traversal must not escape the
/// selection query or be materialized into a second list of node IDs.
pub type LayoutSelectionVisitor<'a> = dyn FnMut(
        Option<
            layout::values::LayoutSelectionRange<
                layout::queries::selection::LayoutSelectionNodes<'_>,
            >,
        >,
    ) + 'a;

/// The Document's focus controller is ready, before its first focus event.
/// Bind only the selection state needed for this Document.
pub struct SelectionFocusContext<'a> {
    pub attached: AttachedFrame<'a>,
    pub(crate) actions:
        &'a Rc<interaction_focus::core::page::focus_navigation_owner::PageFocusNavigationActions>,
}

pub use interaction_focus::ISelectionFocus;
pub use interaction_editing::ControlSelectionSource;

/// The caller lends its Document and frame for this change only. Default
/// actions can call the same installed engine without creating a script turn.
pub struct ControlSelectionContext<'a> {
    pub document: &'a InteractionDocument,
    pub node: u64,
    pub source: ControlSelectionSource,
    units: &'a crate::frame::FrameUnits,
}

impl ControlSelectionContext<'_> {
    pub fn IsFocused(&self) -> bool {
        self.units
            .state
            .borrow()
            .focused_element
            .map(dom::Element::Id)
            == Some(self.node)
    }
}

impl crate::frame::FrameUnits {
    pub(crate) fn QuerySelectionBounds(&self) -> Option<gfx::Rect> {
        self.SelectionEngine()?
            .AbsoluteSelectionBounds(&SelectionGeometry(self))
    }

    pub(crate) fn SetControlRange(
        &self,
        document: &InteractionDocument,
        node: u64,
        range: TextControlSelectionSnapshot,
        source: ControlSelectionSource,
    ) -> bool {
        if self
            .event_dispatch
            .dispatch_state
            .borrow()
            .as_ref()
            .is_some_and(|dispatch| !dispatch.MatchesDocument(document))
        {
            return false;
        }
        self.SelectionEngine().is_some_and(|engine| {
            engine.SetControlRange(
                &ControlSelectionContext {
                    document,
                    node,
                    source,
                    units: self,
                },
                range,
            )
        })
    }
}

/// Borrows the frame dispatcher for this input only. No hit or document snapshot.
pub struct PointerSelectionContext<'call, 'scope>(
    pub(crate) &'call crate::event_handling_unit::event_handler_binding::manager_dispatch::BoundFrameDispatch<'scope>,
);

impl DispatchContext<'_, '_, '_> {
    pub(crate) fn SelectionIsRange(&self) -> bool {
        self.0.units.SelectionEngine()
            .is_some_and(|selection| selection.IsRange(self))
    }
}

// Kept: selection handles and selection reads can be used without IME input.
pub trait ISelectionEngine: 'static {
    /// The selection can change outside an input turn, including script writes.
    fn NotifySelectionController(
        &self,
        _state: &SelectionControllerState,
        _value: &FrameSelectionValue,
    ) {
    }

    /// FrameSelection::IsRange for mouse focus and label click forwarding.
    fn IsRange(&self, _turn: &DispatchContext<'_, '_, '_>) -> bool {
        false
    }
    /// Node::CanStartSelection after the label's style and layout update.
    fn CanStartSelection(&self, _turn: &DispatchContext<'_, '_, '_>, _node: u64) -> bool {
        false
    }
    /// Form reset or history restoration changed the control's value.
    fn DidResetControlValue(&self, _turn: &DispatchContext<'_, '_, '_>, _node: u64) {}
    fn BindPointerSelection<'call, 'scope>(
        &'call self,
        _ctx: PointerSelectionContext<'call, 'scope>,
    ) -> Option<PointerSelectionBinding<'call, 'scope>> {
        None
    }
    fn CapsLockStateMayHaveChanged(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        _element: &crate::events::EventTargetRef,
    ) -> Result<(), &'static str> {
        Ok(())
    }
    fn BindFocus(&self, _ctx: SelectionFocusContext<'_>) -> Option<Rc<dyn ISelectionFocus>> {
        None
    }
    /// HitTestResult::GetPosition for a normal layout hit.
    fn PositionForPoint(
        &self,
        _geometry: &SelectionGeometry<'_>,
        _hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        None
    }
    /// Display locks, generated content and image maps use a node boundary.
    fn CaretPosition(
        &self,
        _geometry: &SelectionGeometry<'_>,
        _node: dom::Node,
        _query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        None
    }

    fn CurrentSelection(
        &self,
        _frame: &Interaction<'_>,
        _document: &dom::Document,
    ) -> Option<layout::values::DOMSelection> {
        None
    }
    fn WithLayoutSelection(
        &self,
        _frame: &Interaction<'_>,
        _document: &dom::Document,
        read: &mut LayoutSelectionVisitor<'_>,
    ) {
        read(None)
    }
    fn CaretBounds(
        &self,
        _frame: &PageFrameSelection,
        _query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect> {
        None
    }
    fn ContextMenuSelection(&self, _frame: &PageFrameSelection) -> Option<NonLocatedSelection> {
        None
    }
    fn AbsoluteSelectionBounds(&self, _geometry: &SelectionGeometry<'_>) -> Option<gfx::Rect> {
        None
    }

    fn ContainsPoint(
        &self,
        _ctx: &SelectionGeometry<'_>,
        _point: &foundation::PhysicalOffset,
    ) -> bool {
        false
    }
    /// Native input already has the frame and the text settings for this
    /// turn. A custom selection owner may answer from its resident state.
    fn ContainsPointForInput(
        &self,
        geometry: &SelectionGeometry<'_>,
        _selection: SelectionContainment<'_>,
        point: &foundation::PhysicalOffset,
    ) -> SelectionContainmentResult {
        Ok(self.ContainsPoint(geometry, point))
    }
    fn VisibleSelectionInDomTreeIsNone(&self, _ctx: &SelectionGeometry<'_>) -> bool {
        true
    }
    fn DidSplitTextNode(&self, _ctx: &ObservedDocument<'_>, _old: usize) {}
    fn DidMergeTextNodes(
        &self,
        _ctx: &ObservedDocument<'_>,
        _merged: usize,
        _removed: usize,
        _removed_index: usize,
        _old_length: usize,
    ) {
    }
    fn DidUpdateCharacterData(
        &self,
        _ctx: &ObservedDocument<'_>,
        _node: usize,
        _offset: usize,
        _old_length: usize,
        _new_length: usize,
    ) {
    }
    fn NodeWillBeRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}

    fn SetRange(&self, _frame: &Interaction<'_>, _range: Option<dom::DOMStaticRange>) -> bool {
        false
    }
    fn SetControlRange(
        &self,
        _ctx: &ControlSelectionContext<'_>,
        _range: TextControlSelectionSnapshot,
    ) -> bool {
        false
    }

    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn MoveHandle(&self, frame: &Interaction<'_>, edit: SelectionEdit);
    fn AnimateAutoscroll(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _now: TimeTicks,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn Snapshot(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        None
    }
    fn RangeSnapshot(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.Snapshot(frame, document)
    }
    fn Text(&self, _frame: &Interaction<'_>) -> Vec<u16> {
        Vec::new()
    }
    fn ControlSnapshot(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        None
    }
}

pub use interaction_editing::SelectionEngine;

impl ObservedDocument<'_> {
    // frame_selection.cc:485-542. A synchronous observer may still belong to
    // an earlier Document. Check the owner without borrowing the DOM again.
    fn FrameSelection(
        &self,
    ) -> Option<Rc<crate::editing_unit::frame_selection::PageFrameSelection>> {
        let selection = self.units.AttachedEditing().FrameSelection()?;
        Rc::ptr_eq(selection.DocumentOwner(), &self.targets.DocumentOwner()).then_some(selection)
    }
}

impl ISelectionEngine for SelectionEngine {
    fn NotifySelectionController(
        &self,
        state: &SelectionControllerState,
        value: &FrameSelectionValue,
    ) {
        self.Pointer().NotifySelectionChanged(state, value);
    }

    fn Attach(&self, ctx: AttachedFrame<'_>) {
        ctx.frame.units.AttachedEditing().DidBindSelectionDocument();
    }

    fn IsRange(&self, turn: &DispatchContext<'_, '_, '_>) -> bool {
        self.HasRange(turn.Document(), &turn.0.units.selections)
    }
    fn CanStartSelection(&self, turn: &DispatchContext<'_, '_, '_>, node: u64) -> bool {
        let dispatcher = turn.0;
        if let Some(geometry) = dispatcher.turn.editing_geometry {
            return geometry.CanStartSelection(node);
        }
        // HTMLLabelElement::DefaultEventHandler reads Node::CanStartSelection
        // after GetDocument().UpdateStyleAndLayout(kInput)
        // (html_label_element.cc:222-240) inside the click an input turn
        // dispatches, which lends no prepared editing geometry: read the
        // frame's live selection geometry, as the EventHandler's mouse
        // selection does.
        let Some(target) = dispatcher.targets.ResolveTarget(node) else {
            return false;
        };
        let (Some(selection), Some(focus)) = (dispatcher.BoundSelection(), dispatcher.BoundFocus()) else {
            return false;
        };
        interaction_editing::CanStartSelectionForTarget(
            dispatcher,
            focus,
            selection.InteractionTextSettings().as_ref(),
            &target,
        )
    }
    fn DidResetControlValue(&self, turn: &DispatchContext<'_, '_, '_>, node: u64) {
        self.Controls().DidResetControlValue(
            turn.Document(),
            node,
            &turn.0.units.selections,
        );
    }
    fn BindPointerSelection<'call, 'scope>(
        &'call self,
        ctx: PointerSelectionContext<'call, 'scope>,
    ) -> Option<PointerSelectionBinding<'call, 'scope>> {
        ctx.0.dispatcher.BoundSelection()?;
        Some(PointerSelectionBinding {
            client: ctx.0,
            engine: self.Pointer(),
        })
    }
    fn CapsLockStateMayHaveChanged(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        element: &crate::events::EventTargetRef,
    ) -> Result<(), &'static str> {
        if turn.0.BoundSelection().is_none() {
            return Ok(());
        }
        crate::event_handling_unit::keyboard_event_manager::caps_lock::CapsLockStateMayHaveChanged(
            turn.0, element,
        )
    }
    fn BindFocus(&self, ctx: SelectionFocusContext<'_>) -> Option<Rc<dyn ISelectionFocus>> {
        Some(crate::editing_unit::selection_focus::Bind(self, ctx))
    }
    fn PositionForPoint(
        &self,
        geometry: &SelectionGeometry<'_>,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        self.QueryPositionForPoint(geometry, hit)
    }
    fn CaretPosition(
        &self,
        geometry: &SelectionGeometry<'_>,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        self.QueryCaretPosition(geometry, node, query)
    }

    fn CurrentSelection(
        &self,
        frame: &Interaction<'_>,
        document: &dom::Document,
    ) -> Option<layout::values::DOMSelection> {
        crate::embedder::editing::CurrentDOMSelectionForFocus(
            document,
            &frame.units.selections,
        )
    }
    fn WithLayoutSelection(
        &self,
        frame: &Interaction<'_>,
        document: &dom::Document,
        read: &mut LayoutSelectionVisitor<'_>,
    ) {
        interaction_editing::core::editing::editing_position_context::WithLayoutSelection(
            document,
            self.CurrentSelection(frame, document),
            read,
        )
    }
    fn CaretBounds(
        &self,
        frame: &PageFrameSelection,
        query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect> {
        self.Geometry().CaretBounds(frame, query)
    }
    fn ContextMenuSelection(&self, frame: &PageFrameSelection) -> Option<NonLocatedSelection> {
        self.Geometry().ContextMenuSelection(frame)
    }
    fn AbsoluteSelectionBounds(&self, geometry: &SelectionGeometry<'_>) -> Option<gfx::Rect> {
        let frame = interaction_editing::ISelectionGeometry::FrameSelection(geometry)?;
        self.Geometry().AbsoluteSelectionBounds(&frame)
    }

    fn ContainsPoint(
        &self,
        ctx: &SelectionGeometry<'_>,
        point: &foundation::PhysicalOffset,
    ) -> bool {
        self.QuerySelectionContains(ctx, point)
    }
    fn ContainsPointForInput(
        &self,
        _geometry: &SelectionGeometry<'_>,
        selection: SelectionContainment<'_>,
        point: &foundation::PhysicalOffset,
    ) -> SelectionContainmentResult {
        self.Geometry().ContainsPoint(selection, point)
    }
    fn VisibleSelectionInDomTreeIsNone(&self, ctx: &SelectionGeometry<'_>) -> bool {
        self.QueryVisibleSelectionInDomTreeIsNone(ctx)
    }
    fn DidSplitTextNode(&self, ctx: &ObservedDocument<'_>, old: usize) {
        if let Some(selection) = ctx.FrameSelection() {
            self.ApplyMutation(&selection, ctx.document, SelectionMutation::SplitText { old });
        }
    }
    fn DidMergeTextNodes(
        &self,
        ctx: &ObservedDocument<'_>,
        merged: usize,
        removed: usize,
        removed_index: usize,
        old_length: usize,
    ) {
        if let Some(selection) = ctx.FrameSelection() {
            self.ApplyMutation(
                &selection,
                ctx.document,
                SelectionMutation::MergeText {
                    merged,
                    removed,
                    removed_index,
                    old_length,
                },
            );
        }
    }
    fn DidUpdateCharacterData(
        &self,
        ctx: &ObservedDocument<'_>,
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    ) {
        if let Some(selection) = ctx.FrameSelection() {
            self.ApplyMutation(
                &selection,
                ctx.document,
                SelectionMutation::CharacterData {
                    node,
                    offset,
                    old_length,
                    new_length,
                },
            );
        }
    }
    fn NodeWillBeRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        if let Some(selection) = ctx.FrameSelection() {
            self.ApplyMutation(&selection, ctx.document, SelectionMutation::RemoveNode { node });
        }
    }

    fn SetRange(&self, frame: &Interaction<'_>, range: Option<dom::DOMStaticRange>) -> bool {
        frame.FrameSelectionOwner()
            .is_some_and(|selection| self.DOM().SetRange(&selection, range))
    }
    fn SetControlRange(
        &self,
        ctx: &ControlSelectionContext<'_>,
        range: TextControlSelectionSnapshot,
    ) -> bool {
        let selection = ctx.units.AttachedEditing().FrameSelection();
        let focused_selection = selection.as_deref().filter(|selection| {
            ctx.IsFocused() && Rc::ptr_eq(selection.DocumentOwner(), ctx.document)
        });
        self.Controls().SetSelectionRange(
            &TextControlSelectionContext {
                document: ctx.document,
                id: ctx.node,
                selections: &ctx.units.selections,
                focused_selection,
                client: ctx.units,
            },
            range,
            ctx.source,
        )
    }

    fn MoveHandle(&self, frame: &Interaction<'_>, edit: SelectionEdit) {
        let Some(selection) = frame.FrameSelectionOwner() else {
            return;
        };
        self.ApplyHandleEdit(&selection, edit);
    }
    fn AnimateAutoscroll(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        now: TimeTicks,
    ) -> Result<(), InteractionError> {
        frame
            .AnimateSelectionAutoscroll(document, now)
            .map_err(InteractionError::SourceInput)
    }
    fn Snapshot(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.ReadDOMSelection(
            frame.FrameSelectionOwner().as_deref()?,
            document,
            DOMSelectionQuery::Endpoints,
        )
    }
    fn RangeSnapshot(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        self.ReadDOMSelection(
            frame.FrameSelectionOwner().as_deref()?,
            document,
            DOMSelectionQuery::PrimaryRange,
        )
    }
    fn Text(&self, frame: &Interaction<'_>) -> Vec<u16> {
        frame
            .FrameSelectionOwner()
            .map_or_else(Vec::new, |selection| self.DOM().Text(&selection))
    }
    fn ControlSnapshot(
        &self,
        _frame: &Interaction<'_>,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        self.Controls().Snapshot(document, id)
    }
}
