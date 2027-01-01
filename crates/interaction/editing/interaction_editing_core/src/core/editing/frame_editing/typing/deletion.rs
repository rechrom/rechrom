//! Call-scoped TypingCommand deletion ports. Geometry is queried against the
//! current resident owner; every elementary mutation is applied synchronously
//! through the existing StructuralCommand and CompositeEditCommand undo owner.
use super::*;
use crate::core::editing::{
    commands::{
        paragraph_editing_context::{EditResult, EditingAborted},
        typing_command::{kKillRing, kSmartDelete},
    },
    text_granularity::TextGranularity,
    visible_selection::VisibleSelection,
};

impl Host<'_, '_> {
    pub(crate) fn ReadDeletionGeometry<T>(
        &self,
        read: impl FnOnce(
            &crate::core::editing::editing_position_context::typing_deletion_geometry::Geometry<'_>,
        ) -> T,
    ) -> EditResult<T> {
        let settings = self
            .Frame()
            .InteractionTextSettings()
            .ok_or(EditingAborted)?;
        self.Frame()
            .WithSelectionModifier(&settings, |flat, engine| {
                use crate::core::editing::editing_position_context::typing_deletion_geometry::Geometry;
                read(&Geometry::new(*flat, engine))
            })
            .ok_or(EditingAborted)
    }

    pub(crate) fn DeletionAtCaret(
        &self,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
        edit: impl FnOnce(
            &crate::core::editing::commands::structural_editing_context::StructuralCommand,
            &crate::core::editing::position::Position<u64>,
        ) -> EditResult<bool>,
    ) -> EditResult<bool> {
        structural::DeletionAtCaret(self, command, edit)
    }
}
// Editor::AddToKillRing's reads (editor.cc:705-713).
impl Host<'_, '_> {
    pub(crate) fn NeedsLayoutTreeUpdate(&self) -> bool {
        self.commands
            .selection
            .document
            .borrow()
            .GetDocument()
            .Lifecycle()
            .GetState()
            < dom::document_lifecycle::LifecycleState::StyleClean
    }
    pub(crate) fn PlainText(&self, selection: &ImeTypingSelection) -> foundation::String {
        use crate::core::editing::{
            editing_position_context::RangePositions,
            iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
        };
        let text = self
            .Frame()
            .SelectionView()
            .WithEditingPositions(&self.commands.selection.document, |ctx| {
                let (range, _) = ctx
                    .SelectionRangeWithDirection(selection.0)
                    .expect("valid native kill-ring selection");
                let (start, end) = RangePositions(range);
                text_iterator::PlainText(ctx, &start, &end, TextIteratorBehavior::default())
            })
            .expect("native TextIterator unavailable for kill ring");
        foundation::String::from_utf16(&text)
    }
}
impl Host<'_, '_> {
    pub(crate) fn HasFrame(&self) -> bool {
        self.Frame().IsAvailable()
    }
    pub(crate) fn IsSelectionDirectional(&self) -> bool {
        self.Frame().SelectionIsDirectional()
    }
    pub(crate) fn UpdateStyleAndLayoutForEditing(&self) {
        self.Frame().PrepareEditing();
    }
    pub(crate) fn RawDOMSelection(&self, selection: &ImeTypingSelection) -> VisibleSelection<u64> {
        structural::RawDeletionSelection(selection)
    }
    pub(crate) fn SelectionAnchorContainer(&self, selection: &ImeTypingSelection) -> Option<u64> {
        let position = selection.0.anchor;
        let node = position.node_id?;
        ReadNode(
            &self.commands.selection.document,
            node,
            |document, _, index| {
                if matches!(
                    position.anchor,
                    layout::values::EditingPositionAnchorType::BeforeAnchor
                        | layout::values::EditingPositionAnchorType::AfterAnchor
                ) {
                    document
                        .Node(index)
                        .Parent()
                        .map(|parent| document.Node(parent).Id())
                } else {
                    Some(node)
                }
            },
        )
        .flatten()
    }
    pub(crate) fn ShouldUndoOfDeleteSelectText(&self) -> bool {
        self.Frame()
            .InteractionTextSettings()
            .expect("native editing settings")
            .editing_behavior
            .ShouldUndoOfDeleteSelectText()
    }
    pub(crate) fn SuppressScrollAnchoring(
        &self,
        anchor: Option<&u64>,
    ) -> layout::queries::SuppressScrollAnchorScope {
        self.Frame().SuppressScrollAnchoringForNode(anchor.copied())
    }
    pub(crate) fn AddToKillRing(&self, selection: &ImeTypingSelection) -> EditResult {
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .AddToKillRing(selection, self)
            .map_err(|_| EditingAborted)
    }
    pub(crate) fn NotifyAccessibilityOfDeletionInTextField(&self, selection: &ImeTypingSelection) {
        self.Frame()
            .NotifyAccessibilityOfDeletionInTextField(selection.0);
    }
    pub(crate) fn DeleteSelectionIfRange(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
        smart: bool,
        expand_special: bool,
    ) -> EditResult<ImeTypingSelection> {
        structural::DeleteWithExpansion(self, selection, command, smart, expand_special)
            .ok_or(EditingAborted)
    }
}

pub(in crate::core::editing::frame_editing) fn Delete(
    commands: &FrameEditingCommands<'_>,
    granularity: TextGranularity,
    direction: DeleteDirection,
    kill_ring: bool,
) -> EditResult {
    let root = commands.selection.Root().ok_or(EditingAborted)?;
    let current = commands
        .selection
        .frame
        .as_ref()
        .and_then(|frame| frame.Current())
        .ok_or(EditingAborted)?;
    let host = Host { commands, root };
    let settings = host
        .Frame()
        .InteractionTextSettings()
        .ok_or(EditingAborted)?;
    let smart = settings.smart_insert_delete_enabled
        && host.Frame().SelectionControllerFlags().0 == TextGranularity::kWord;
    let options = if kill_ring { kKillRing } else { 0 } | if smart { kSmartDelete } else { 0 };
    commands
        .selection
        .editor
        .ime_typing
        .typing
        .DeleteKeyPressed(
            &host,
            host.TypingEngine().ok_or(EditingAborted)?,
            &ImeTypingSelection(current),
            options,
            granularity,
            direction,
        )
}

pub(in crate::core::editing::frame_editing) fn DeleteRange(
    commands: &FrameEditingCommands<'_>,
    forward: bool,
    kill_ring: bool,
) -> EditResult {
    let root = commands.selection.Root().ok_or(EditingAborted)?;
    let current = ImeTypingSelection(
        commands
            .selection
            .frame
            .as_ref()
            .and_then(|frame| frame.Current())
            .ok_or(EditingAborted)?,
    );
    let host = Host { commands, root };
    if kill_ring {
        host.AddToKillRing(&current)?;
    }
    let settings = host
        .Frame()
        .InteractionTextSettings()
        .ok_or(EditingAborted)?;
    let smart = settings.smart_insert_delete_enabled
        && host.Frame().SelectionControllerFlags().0 == TextGranularity::kWord;
    let command = CompositeEditCommand::new(current.clone(), current.clone());
    let ending = structural::DeleteWithExpansion(&host, &current, &command, smart, true)
        .ok_or(EditingAborted)?;
    host.AppliedEditing(
        &ending,
        &command,
        if forward {
            InputType::kDeleteContentForward
        } else {
            InputType::kDeleteContentBackward
        },
        None,
        false,
        false,
    );
    Ok(())
}
