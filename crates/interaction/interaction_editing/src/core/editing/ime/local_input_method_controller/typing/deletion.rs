//! Call-scoped TypingCommand deletion ports. Geometry is queried against the
//! current resident owner; every elementary mutation is applied synchronously
//! through the existing StructuralCommand and CompositeEditCommand undo owner.
use crate::core::editing::local_frame_selection::{
    TypingDeletionGeometryQuery as GeometryQuery, TypingDeletionGeometryResult as GeometryResult,
};
use super::*;
use crate::core::editing::{
    commands::{
        paragraph_editing_context::{EditResult, EditingAborted},
        typing_command::{kKillRing, kSmartDelete},
        typing_deletion::{
            BackwardDeletionGeometry, DeletionGeometryAction,
        },
    },
    text_granularity::TextGranularity,
    visible_selection::VisibleSelection,
};

impl Host<'_, '_> {
    fn DeletionGeometry(&self, query: GeometryQuery) -> EditResult<GeometryResult> {
        let settings = self
            .Frame()
            .InteractionTextSettings()
            .ok_or(EditingAborted)?;
        match self.Frame().CompositionText(Query::TypingDeletion {
            query,
            behavior: settings.editing_behavior,
            ui_locale: settings.ui_locale,
        }) {
            Some(ResultValue::TypingDeletion(result)) => Ok(result),
            _ => Err(EditingAborted),
        }
    }
    fn DeletionAction(
        &self,
        result: GeometryResult,
    ) -> EditResult<DeletionGeometryAction<ImeTypingSelection>> {
        match result {
            GeometryResult::Action(action) => Ok(match action {
                DeletionGeometryAction::None => DeletionGeometryAction::None,
                DeletionGeometryAction::Select(selection) => {
                    DeletionGeometryAction::Select(ImeTypingSelection(selection))
                }
                DeletionGeometryAction::Delete {
                    selection,
                    after_undo,
                } => DeletionGeometryAction::Delete {
                    selection: ImeTypingSelection(selection),
                    after_undo: ImeTypingSelection(after_undo),
                },
            }),
            _ => Err(EditingAborted),
        }
    }
}
// Editor::AddToKillRing's reads (editor.cc:705-713).
impl Host<'_, '_> {
    pub(crate) fn NeedsLayoutTreeUpdate(&self) -> bool {
        self.commands
            .document
            .borrow()
            .GetDocument()
            .Lifecycle()
            .GetState()
            < dom::document_lifecycle::LifecycleState::StyleClean
    }
    pub(crate) fn PlainText(&self, selection: &ImeTypingSelection) -> foundation::String {
        let range = self
            .Range(selection)
            .expect("valid native kill-ring selection");
        match self.Frame().CompositionText(Query::Text {
            range,
            original: false,
        }) {
            Some(ResultValue::Text(text)) => foundation::String::from_utf16(&text),
            _ => panic!("native TextIterator unavailable for kill ring"),
        }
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
        ReadNode(&self.commands.document, node, |document, _, index| {
            if matches!(
                position.anchor,
                layout::editing::EditingPositionAnchorType::BeforeAnchor
                    | layout::editing::EditingPositionAnchorType::AfterAnchor
            ) {
                document
                    .Node(index)
                    .Parent()
                    .map(|parent| document.Node(parent).Id())
            } else {
                Some(node)
            }
        })
        .flatten()
    }
    pub(crate) fn ShouldUndoOfDeleteSelectText(&self) -> bool {
        self.Frame()
            .InteractionTextSettings()
            .expect("native editing settings")
            .editing_behavior
            .ShouldUndoOfDeleteSelectText()
    }
    pub(crate) fn SuppressScrollAnchoring(&self, anchor: Option<&u64>) -> layout::scroll::SuppressScrollAnchorScope {
        self.Frame().SuppressScrollAnchoringForNode(anchor.copied())
    }
    pub(crate) fn BreakOutOfEmptyMailBlockquotedParagraph(
        &self,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> EditResult<bool> {
        structural::DeletionStructural(
            self,
            command,
            structural::DeletionStructuralOperation::MailBlockquote,
        )
    }
    pub(crate) fn BreakOutOfEmptyListItem(
        &self,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> EditResult<bool> {
        structural::DeletionStructural(
            self,
            command,
            structural::DeletionStructuralOperation::EmptyList,
        )
    }
    pub(crate) fn MakeEditableRootEmpty(
        &self,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> EditResult<bool> {
        structural::DeletionStructural(
            self,
            command,
            structural::DeletionStructuralOperation::EmptyRoot,
        )
    }
    pub(crate) fn BeginBackwardDeletionGeometry(
        &self,
        ending: &ImeTypingSelection,
        directional: bool,
        granularity: TextGranularity,
        kill_ring: bool,
    ) -> EditResult<BackwardDeletionGeometry<u64>> {
        match self.DeletionGeometry(GeometryQuery::BeginBackward {
            ending: ending.0,
            directional,
            granularity,
            kill_ring,
        })? {
            GeometryResult::Backward(geometry) => Ok(geometry),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn BackwardDeletionNeedsEmptyRoot(
        &self,
        geometry: &BackwardDeletionGeometry<u64>,
    ) -> EditResult<bool> {
        match self.DeletionGeometry(GeometryQuery::NeedsEmptyRoot(geometry.clone()))? {
            GeometryResult::NeedsEmptyRoot(empty) => Ok(empty),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn FinishBackwardDeletionGeometry(
        &self,
        geometry: BackwardDeletionGeometry<u64>,
        ending: &ImeTypingSelection,
        starting: &ImeTypingSelection,
        granularity: TextGranularity,
    ) -> EditResult<DeletionGeometryAction<ImeTypingSelection>> {
        self.DeletionAction(self.DeletionGeometry(GeometryQuery::FinishBackward {
            geometry,
            ending: ending.0,
            starting: starting.0,
            granularity,
        })?)
    }
    pub(crate) fn ForwardDeletionGeometry(
        &self,
        ending: &ImeTypingSelection,
        starting: &ImeTypingSelection,
        directional: bool,
        granularity: TextGranularity,
        kill_ring: bool,
    ) -> EditResult<DeletionGeometryAction<ImeTypingSelection>> {
        self.DeletionAction(self.DeletionGeometry(GeometryQuery::Forward {
            ending: ending.0,
            starting: starting.0,
            directional,
            granularity,
            kill_ring,
        })?)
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

pub(in crate::core::editing::ime::local_input_method_controller) fn Delete(
    commands: &PageCompositionCommands<'_>,
    granularity: TextGranularity,
    forward: bool,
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
            &host,
            &ImeTypingSelection(current),
            options,
            granularity,
            forward,
        )
}

pub(in crate::core::editing::ime::local_input_method_controller) fn DeleteRange(
    commands: &PageCompositionCommands<'_>,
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
