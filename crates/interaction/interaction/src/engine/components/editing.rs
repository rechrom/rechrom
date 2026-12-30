use super::*;
use crate::embedder::hit_test::{CaretPositionQuery, HitTestPositionData};
use crate::events::TimeTicks;
use crate::input_events::InputEvent;
use crate::mutation::{InteractionFragmentSource, SelectionEdit};
use crate::queries::{DOMSelectionSnapshot, TextControlSelectionSnapshot, TextInputState};

use crate::editor::{
    DocumentEditorCommandOperation, DocumentEditorCommandResult, EditorCommandError,
};

// Kept: the editor supplies a command entity across a synchronous Trusted Types callback.
pub trait IPreparedEditorCommand {
    fn IsValueInterpretedAsHtml(&self) -> bool;
    fn Execute(&self, value: &str) -> Result<bool, EditorCommandError>;
}

pub(crate) fn unavailable_command(
    operation: DocumentEditorCommandOperation,
) -> DocumentEditorCommandResult {
    match operation {
        DocumentEditorCommandOperation::Value => DocumentEditorCommandResult::Text(String::new()),
        _ => DocumentEditorCommandResult::Boolean(false),
    }
}

// Kept: hosts can supply IME input and text state without the native editor.
pub trait IEditingEngine: 'static {
    fn HandleKeyboardEvent(
        &self,
        _ctx: &KeyboardEditContext<'_, '_>,
        _event: &crate::events::KeyboardEventRef,
    ) {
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
        _value: &str,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        Ok(unavailable_command(operation))
    }
    fn PrepareCommand<'a>(
        &self,
        _frame: &Interaction<'a>,
        _document: &InteractionDocument,
        _name: &str,
    ) -> Result<Option<Box<dyn IPreparedEditorCommand + 'a>>, EditorCommandError> {
        Ok(None)
    }

    fn Attach(&self, _ctx: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
        fragments: InteractionFragmentSource<'_>,
    ) -> InputResult;
    fn TextInputState(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<TextInputState>;
    fn HasTextInputState(&self, frame: &Interaction<'_>, document: &InteractionDocument) -> bool {
        self.TextInputState(frame, document).is_some()
    }
    fn NeedsAppearanceUpdate(&self, _frame: &Interaction<'_>) -> bool {
        false
    }
    fn UpdateAppearance(&self, _frame: &Interaction<'_>, _restart: bool) -> bool {
        false
    }
}

pub struct EditingEngine;
impl IEditingEngine for EditingEngine {
    fn HandleKeyboardEvent(
        &self,
        ctx: &KeyboardEditContext<'_, '_>,
        event: &crate::events::KeyboardEventRef,
    ) {
        if ctx.HasNativeSelection() {
            ctx.HandleSourceKeyboardEvent(event);
        }
    }
    fn FrameHasComposition(&self, turn: &DispatchContext<'_, '_, '_>) -> Option<bool> {
        turn.0.KeyboardFrameHasComposition()
    }
    fn HasActiveEditContext(&self, turn: &DispatchContext<'_, '_, '_>) -> bool {
        turn.0
            .InputMethodState()
            .is_some_and(|state| state.GetActiveEditContext().is_some())
    }
    fn FinishComposition(&self, ctx: &FocusContext<'_>, element: u64) {
        ctx.units.Editor().FinishComposition(element);
    }
    fn SetKillRing(
        &self,
        frame: &Interaction<'_>,
        ring: Rc<dyn crate::embedder::editing::KillRingPlatform>,
    ) {
        frame.units.Editor().ime_typing.editor.SetKillRing(ring);
    }

    fn DragCaretNodeWillBeRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        ctx.units
            .event_handling
            .DragController()
            .DragCaretNodeWillBeRemoved(&ctx.targets.DocumentOwner(), ctx.document, node);
    }
    fn WillChangeInputMethodFocus(&self, turn: &DispatchContext<'_, '_, '_>) {
        use crate::editing_unit::input_method_controller::{
            PageCompositionGeometry, WillChangeFocus,
        };
        WillChangeFocus(
            turn.0,
            &PageCompositionGeometry(&|_| {
                if let Some(geometry) = turn.0.turn.editing_geometry {
                    geometry.AssertPrepared();
                }
            }),
        );
    }
    fn Command(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: &str,
    ) -> Result<DocumentEditorCommandResult, EditorCommandError> {
        frame.NativeDocumentEditorCommand(document, operation, name, value)
    }
    fn PrepareCommand<'a>(
        &self,
        frame: &Interaction<'a>,
        document: &InteractionDocument,
        name: &str,
    ) -> Result<Option<Box<dyn IPreparedEditorCommand + 'a>>, EditorCommandError> {
        Ok(frame
            .NativePrepareDocumentEditorCommand(document, name)?
            .map(|command| Box::new(command) as Box<dyn IPreparedEditorCommand + 'a>))
    }

    fn Attach(&self, ctx: AttachedFrame<'_>) {
        ctx.frame.FrameEditing().DidBindDocument();
    }
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
        fragments: InteractionFragmentSource<'_>,
    ) -> InputResult {
        let Some(source) = frame.units.event_handling.Source() else {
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
        let listeners = frame.listeners.borrow().clone();
        crate::event_handling_unit::event_handler_binding::DispatchEditorInput(
            focused,
            listeners,
            input,
            fragments,
            frame.ScriptInvocation(),
        )
    }
    fn TextInputState(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<TextInputState> {
        frame.ReadTextInputState(document)
    }
    fn HasTextInputState(&self, frame: &Interaction<'_>, document: &InteractionDocument) -> bool {
        frame.HasTextInputState(document)
    }
    fn NeedsAppearanceUpdate(&self, frame: &Interaction<'_>) -> bool {
        frame.NeedsAppearanceUpdate()
    }
    fn UpdateAppearance(&self, frame: &Interaction<'_>, restart: bool) -> bool {
        frame.UpdateAppearance(restart)
    }
}

/// Frame retained by a hit node. The query borrows it only for the
/// synchronous read, including when the DOM already has a view open.
pub struct SelectionGeometry<'a>(pub(crate) &'a crate::editing_unit::FrameEditing);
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

// Kept: one selection client per Document, including across nested focus changes.
pub trait ISelectionFocus: 'static {
    fn DidAttachFocusedDocument(&self) {}
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams);
    fn DidChangeFocus(&self) {}
    fn SetFrameIsFocused(&self, _focused: bool) {}
    fn PageActivationChanged(&self) {}
}

/// Borrows the frame dispatcher for this input only. No hit or document snapshot.
pub struct PointerSelectionContext<'call, 'scope>(
    pub(crate) &'call crate::event_handling_unit::event_handler_binding::manager_dispatch::BoundFrameDispatch<'scope>,
);

// Kept: selection handles and selection reads can be used without IME input.
pub trait ISelectionEngine: 'static {
    fn BindPointerSelection<'call, 'scope>(
        &'call self,
        _ctx: PointerSelectionContext<'call, 'scope>,
    ) -> Option<&'call dyn IPointerSelection<'scope>> {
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
        _node: u64,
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
    fn AbsoluteSelectionBounds(&self, _frame: &Interaction<'_>) -> Option<gfx::Rect> {
        None
    }

    fn ContainsPoint(
        &self,
        _ctx: &SelectionGeometry<'_>,
        _point: &foundation::PhysicalOffset,
    ) -> bool {
        false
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
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _node: u64,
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

pub struct SelectionEngine;
impl ISelectionEngine for SelectionEngine {
    fn BindPointerSelection<'call, 'scope>(
        &'call self,
        ctx: PointerSelectionContext<'call, 'scope>,
    ) -> Option<&'call dyn IPointerSelection<'scope>> {
        ctx.0.dispatcher.frame_selection.as_ref()?;
        Some(ctx.0)
    }
    fn CapsLockStateMayHaveChanged(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        element: &crate::events::EventTargetRef,
    ) -> Result<(), &'static str> {
        if turn.0.frame_selection.is_none() {
            return Ok(());
        }
        crate::event_handling_unit::keyboard_event_manager::caps_lock::CapsLockStateMayHaveChanged(
            turn.0, element,
        )
    }
    fn BindFocus(&self, ctx: SelectionFocusContext<'_>) -> Option<Rc<dyn ISelectionFocus>> {
        Some(crate::editing_unit::selection_focus::Bind(ctx))
    }
    fn PositionForPoint(
        &self,
        geometry: &SelectionGeometry<'_>,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        geometry.0.NativePositionForPoint(hit)
    }
    fn CaretPosition(
        &self,
        geometry: &SelectionGeometry<'_>,
        node: u64,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        geometry.0.NativeCaretPosition(node, query)
    }

    fn CurrentSelection(
        &self,
        frame: &Interaction<'_>,
        document: &dom::Document,
    ) -> Option<layout::values::DOMSelection> {
        crate::embedder::editing::CurrentDOMSelectionForFocus(
            document,
            &frame.units.editing.selections,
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
    fn AbsoluteSelectionBounds(&self, frame: &Interaction<'_>) -> Option<gfx::Rect> {
        Some(frame.FrameSelectionOwner()?.AbsoluteSelectionBounds())
    }

    fn ContainsPoint(
        &self,
        ctx: &SelectionGeometry<'_>,
        point: &foundation::PhysicalOffset,
    ) -> bool {
        ctx.0.NativeSelectionContains(point)
    }
    fn VisibleSelectionInDomTreeIsNone(&self, ctx: &SelectionGeometry<'_>) -> bool {
        ctx.0.NativeVisibleSelectionInDomTreeIsNone()
    }
    fn DidSplitTextNode(&self, ctx: &ObservedDocument<'_>, old: usize) {
        interaction_editing::core::editing::selection_editor::DidSplitTextNode(
            ctx.document,
            &ctx.units.editing.selections,
            old,
        );
    }
    fn DidMergeTextNodes(
        &self,
        ctx: &ObservedDocument<'_>,
        merged: usize,
        removed: usize,
        removed_index: usize,
        old_length: usize,
    ) {
        interaction_editing::core::editing::selection_editor::DidMergeTextNodes(
            ctx.document,
            &ctx.units.editing.selections,
            merged,
            removed,
            removed_index,
            old_length,
        );
    }
    fn DidUpdateCharacterData(
        &self,
        ctx: &ObservedDocument<'_>,
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    ) {
        interaction_editing::core::editing::selection_editor::DidUpdateCharacterData(
            ctx.document,
            &ctx.units.editing.selections,
            node,
            offset,
            old_length,
            new_length,
        );
    }
    fn NodeWillBeRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        interaction_editing::core::editing::selection_editor::NodeWillBeRemoved(
            ctx.document,
            &ctx.units.editing.selections,
            node,
        );
    }

    fn SetRange(&self, frame: &Interaction<'_>, range: Option<dom::DOMStaticRange>) -> bool {
        frame.NativeSetDOMSelectionFromRange(range)
    }
    fn SetControlRange(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        node: u64,
        range: TextControlSelectionSnapshot,
    ) -> bool {
        frame.NativeSetTextControlSelectionRange(
            document,
            node,
            range.start,
            range.end,
            range.backward,
        )
    }

    fn MoveHandle(&self, frame: &Interaction<'_>, edit: SelectionEdit) {
        let Some(selection) = frame.FrameSelectionOwner() else {
            return;
        };
        match edit {
            SelectionEdit::SelectBetween { base, extent } => {
                selection.MoveRangeSelection(base, extent)
            }
            SelectionEdit::MoveExtent(point) => selection.MoveRangeSelectionExtent(point),
            SelectionEdit::MoveCaret(point) => selection.MoveCaretSelection(point),
        }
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
        frame.DOMSelectionSnapshot(document)
    }
    fn RangeSnapshot(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        frame.DOMSelectionRangeSnapshot(document)
    }
    fn Text(&self, frame: &Interaction<'_>) -> Vec<u16> {
        frame.DOMSelectionText()
    }
    fn ControlSnapshot(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        frame.TextControlSelectionSnapshot(document, id)
    }
}
