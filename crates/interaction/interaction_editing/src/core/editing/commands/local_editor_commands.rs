//! Editor::Command execution (editor_command.cc) over the frame's editing
//! owners and its [`EditingEventDispatch`]: InternalCommand dispatch, the
//! movement, selection, mark and transpose commands here, and the sibling
//! clipboard, query, target-range, link, list and style families.
use crate::core::editing::editing_event_dispatch::{EditorCommandError, EditingEventDispatch};
use interaction_event_dispatch::core::events::input_event::InputType;

pub mod clipboard_commands;
pub mod editor_command_queries;
pub mod editor_target_ranges;
mod insert_link_commands;
mod list_indent_commands;
mod style_commands;
use crate::core::editing::editing_position_context::{
    EditorSelectionGeometryQuery as EQ, EditorSelectionGeometryResult as ER,
};
use crate::core::editing::local_frame_selection::{
    CompositionTextQuery as Q, CompositionTextResult as R, FrameSelectionValue as S,
};
use crate::core::editing::commands::{
    editor_command_table::{EditingCommandType, EditorCommandSource},
    editor_selection_commands,
};
use crate::core::editing::set_selection_options::SetSelectionOptions;
use crate::core::editing::{
    commands::{
        editor_command_input_type::SelectionModifyDirection, editor_command_table::ExecuteFunction,
    },
    frame_selection_modify::{PreparedSelectionModification, SelectionModificationState},
    selection_modifier::SelectionModifyAlteration,
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::{Event, EventInterface, EventRef},
    event_dispatch_result::DispatchEventResult,
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};

/// The mark and transpose commands' frame leaves (editor_command.cc).
pub struct ExtendedContext<'a>(&'a dyn EditingEventDispatch, u128);
impl ExtendedContext<'_> {
    pub(crate) fn CurrentVisibleSelection(&self) -> Option<DOMSelection> {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
    }
    pub(crate) fn MarkVisibleSelection(&self) -> Option<DOMSelection> {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.EditingOwners().ime_typing.editor.Mark().map(|s| s.0))
    }
    pub(crate) fn MarkIsDirectional(&self) -> bool {
        self.0.EditingOwners().ime_typing.editor.MarkIsDirectional()
    }
    pub(crate) fn SetMarkFromCurrentSelection(&self) {
        self.0.EditingOwners().ime_typing.editor.SetMarkSelection(
            self.CurrentVisibleSelection()
                .map(crate::core::editing::ime::local_input_method_controller::ImeTypingSelection),
            self.0.FrameSelection().SelectionIsDirectional(),
        );
    }
    pub(crate) fn UnionMarkAndSelection(
        &self,
        mark: DOMSelection,
        selection: DOMSelection,
    ) -> Result<Option<DOMSelection>, EditorCommandError> {
        match self
            .0
            .EditorSelectionGeometry(EQ::Union { selection, mark })?
        {
            ER::Selection(selection) => Ok(selection),
            _ => Err(EditorCommandError::RequiredPort("mark selection union")),
        }
    }
    pub(crate) fn SetSelection(&self, selection: DOMSelection, options: SetSelectionOptions) {
        self.0
            .FrameSelection()
            .SetSelection(Some(selection), options);
    }
    pub(crate) fn DeleteSelectionWithKillRing(&self) -> Result<(), EditorCommandError> {
        crate::core::editing::ime::local_input_method_controller::DeleteEditorSelection(self.0)
            .map_err(EditorCommandError::Aborted)
    }
    pub(crate) fn UpdateStyleAndLayout(&self) {
        self.0.FrameSelection().PrepareEditing();
    }
}
impl ExtendedContext<'_> {
    pub(crate) fn PrepareForEditing(&self) {
        self.0.FrameSelection().PrepareEditing();
    }
    pub(crate) fn ComputeRangeAndText(
        &self,
    ) -> Result<Option<(dom::DOMStaticRange, [u16; 2])>, EditorCommandError> {
        let Some(selection) = self.0.FrameSelection().Current() else {
            return Ok(None);
        };
        let ER::Range(range) = self.0.EditorSelectionGeometry(EQ::Transpose(selection))? else {
            return Err(EditorCommandError::RequiredPort("transpose range"));
        };
        let Some(range) = range else {
            return Ok(None);
        };
        let Some(R::Text(text)) = self.0.FrameSelection().CompositionText(Q::Text {
            range,
            original: false,
        }) else {
            return Err(EditorCommandError::RequiredPort("transpose PlainText"));
        };
        Ok(<[u16; 2]>::try_from(text).ok().map(|text| (range, text)))
    }
    pub(crate) fn DispatchBeforeInput(
        &self,
        range: &dom::DOMStaticRange,
        text: &[u16; 2],
    ) -> Result<bool, EditorCommandError> {
        let Some(target) = self
            .0
            .KeyboardTargets()
            .EventTargetNodeForDocument(self.0.KeyboardState().borrow().focused_element)
        else {
            return Ok(true);
        };
        let range =
            editor_target_ranges::StaticRangeForInputEvent(self.0.Document().clone(), *range)
                .map_err(|_| EditorCommandError::RequiredPort("transpose StaticRange"))?;
        let ranges = [range];
        let mut event = interaction_event_dispatch::core::events::input_event::InputEvent::CreateBeforeInputUTF16(
            interaction_event_dispatch::core::events::input_event::InputType::kInsertTranspose,
            std::rc::Rc::from(text.as_slice()),
            interaction_event_dispatch::core::events::input_event::EventIsComposing::kNotComposing,
            Some(&ranges),
            self.0.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        Ok(self
            .0
            .DispatchEvent(&target, EventRef::new(event))
            == DispatchEventResult::kNotCanceled)
    }
    pub(crate) fn IsDocumentAttached(&self) -> bool {
        self.0.FrameSelection().IsAvailable()
            && self
                .0
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
                == self.1
    }
    pub(crate) fn SelectRangeIfDifferent(&self, range: &dom::DOMStaticRange) {
        let selection = DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        };
        if self
            .0
            .FrameSelection()
            .CreateVisibleSelection(Some(selection))
            != self.CurrentVisibleSelection()
        {
            self.0
                .FrameSelection()
                .SetSelectionAndEndTyping(Some(selection));
        }
    }
    pub(crate) fn ReplaceSelection(&self, text: &[u16; 2]) -> Result<(), EditorCommandError> {
        if !self.IsDocumentAttached() {
            return Ok(());
        }
        crate::core::editing::ime::local_input_method_controller::ReplaceEditorSelectionText(
            self.0,
            text,
            interaction_event_dispatch::core::events::input_event::InputType::kInsertTranspose,
        )
        .map_err(EditorCommandError::RequiredPort)
    }
}

/// FrameSelection::SelectAll / Modify's reach into the frame: focused
/// controls, selectstart dispatch and the resident selection geometry
/// (frame_selection.cc:583-715,1049-1130).
pub(crate) struct MovementContext<'a>(
    &'a dyn EditingEventDispatch,
    std::cell::Cell<Option<&'static str>>,
);
impl MovementContext<'_> {
    /// The command's event dispatcher (the input turn's).
    pub(crate) fn Dispatch(&self) -> &dyn EditingEventDispatch {
        self.0
    }
    pub(crate) fn SelectFocusedControl(&self) -> Result<bool, &'static str> {
        let focused = self.0.KeyboardState().borrow().focused_element.map(dom::Element::Id);
        Ok(focused.is_some_and(|node| {
            self.0.SelectAllSelectControl(node)
        }))
    }
    pub(crate) fn Facts(
        &self,
    ) -> Option<crate::core::editing::frame_selection_select_all::SelectAllFacts>
    {
        match self.0.FrameSelection().CompositionText(Q::SelectAllFacts {
            selection: self.0.FrameSelection().Current(),
            focused: self.0.KeyboardState().borrow().focused_element.map(dom::Element::Id),
        })? {
            R::SelectAllFacts(facts) => Some(facts),
            _ => None,
        }
    }
    pub(crate) fn EditingIgnoresContent(&self, root: u64) -> bool {
        let owner = self.0.Document().borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(root)
            .is_none_or(|node| document.EditingIgnoresContent(node))
    }
    pub(crate) fn DispatchSelectStartForSelectAll(&self, target: u64) -> DispatchEventResult {
        let Some(target) = self.0.KeyboardTargets().ResolveTarget(target) else {
            return DispatchEventResult::kNotCanceled;
        };
        self.0
            .DispatchEvent(
                &target,
                EventRef::new(Event::CreateCancelableBubble(
                    "selectstart",
                    self.0.EventClock(),
                )),
            )
    }
    pub(crate) fn IsConnected(&self, root: u64) -> bool {
        let owner = self.0.Document().borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(root)
            .is_some_and(|node| document.IsConnectedToDocument(node))
    }
    pub(crate) fn SelectAllChildren(&self, root: u64, canonicalize: bool) -> S {
        use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};
        let selection = {
            let owner = self.0.Document().borrow();
            let document = owner.GetDocument();
            document.FindNodeById(root).map(|node| DOMSelection {
                anchor: EditingPosition::new(root, 0),
                focus: EditingPosition::new(root, document.Node(node).Children().len()),
                affinity: EditingTextAffinity::Downstream,
            })
        };
        if canonicalize {
            self.0.FrameSelection().PrepareEditing();
            S(self.0.FrameSelection().CreateVisibleSelection(selection))
        } else {
            S(selection)
        }
    }
    pub(crate) fn ShowSelectionContextMenu(&self) -> Result<(), &'static str> {
        Err("SelectAll touch context menu services")
    }
}
impl MovementContext<'_> {
    pub(crate) fn PrepareModification(
        &self,
        selection: &S,
        state: SelectionModificationState,
        alteration: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
        granularity: TextGranularity,
    ) -> Option<PreparedSelectionModification<S>> {
        let selection = selection.0?;
        let Some(settings) = self.0.FrameSelection().InteractionTextSettings() else {
            self.1.set(Some("selection movement editing environment"));
            return None;
        };
        match self.0.FrameSelection().CompositionText(Q::ModifySelection {
            selection,
            state,
            alteration,
            direction,
            granularity,
            behavior: settings.editing_behavior,
            ui_locale: settings.ui_locale,
        }) {
            Some(R::ModifiedSelection(result)) => Some(result),
            _ => {
                self.1.set(Some("resident selection movement geometry"));
                None
            }
        }
    }
    pub(crate) fn IsRange(&self, selection: &S) -> bool {
        selection.0.is_some_and(|s| s.anchor != s.focus)
    }
    pub(crate) fn CurrentVisibleSelectionIsCaret(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|s| s.anchor == s.focus)
    }
    pub(crate) fn DispatchSelectStart(&self) -> DispatchEventResult {
        let Some(target) = self
            .0
            .FrameSelection()
            .Current()
            .and_then(|s| s.anchor.node_id)
            .and_then(|id| self.0.KeyboardTargets().ResolveTarget(id))
        else {
            return DispatchEventResult::kNotCanceled;
        };
        self.0
            .DispatchEvent(
                &target,
                EventRef::new(Event::CreateCancelableBubble(
                    "selectstart",
                    self.0.EventClock(),
                )),
            )
    }
    pub(crate) fn CanonicalizeSelection(&self, selection: &S) -> S {
        S(self.0.FrameSelection().CreateVisibleSelection(selection.0))
    }
    pub(crate) fn BeginAXSelectionIntent(
        &self,
        _intent: interaction_event_dispatch::core::dom::events::event_dispatcher::AXSelectionIntent,
    ) -> Option<()> {
        // Native AX intent scopes are not yet exposed by the frame host;
        // FrameSelection still emits its existing accessibility change effect.
        None
    }
}
impl<'d> dyn EditingEventDispatch + 'd {
    fn EditorSelectionGeometry(&self, query: EQ) -> Result<ER, EditorCommandError> {
        let settings = self.FrameSelection().InteractionTextSettings().ok_or(
            EditorCommandError::RequiredPort("editor selection environment"),
        )?;
        match self
            .FrameSelection()
            .CompositionText(Q::EditorSelectionGeometry {
                query,
                behavior: settings.editing_behavior,
                ui_locale: settings.ui_locale,
            }) {
            Some(R::EditorSelectionGeometry(result)) => Ok(result),
            _ => Err(EditorCommandError::RequiredPort(
                "resident editor selection geometry",
            )),
        }
    }
    fn CanExecuteVisibleSelectionCommand(&self, source: EditorCommandSource) -> bool {
        if source == EditorCommandSource::kDom
            && self
                .InputMethodState()
                .as_ref()
                .is_some_and(|state| state.GetActiveEditContext().is_some())
        {
            return false;
        }
        self.FrameSelection().PrepareEditing();
        if source == EditorCommandSource::kMenuOrKeyBinding
            && !matches!(
                self.FrameSelection().CompositionText(Q::SelectionFocus {
                    selection: self.FrameSelection().Current(),
                    focused: self.KeyboardState().borrow().focused_element.map(dom::Element::Id)
                }),
                Some(R::SelectionFocus(true))
            )
        {
            return false;
        }
        let Some(selection) = self
            .FrameSelection()
            .CreateVisibleSelection(self.FrameSelection().Current())
        else {
            return false;
        };
        if selection.anchor != selection.focus {
            return true;
        }
        let owner = self.Document().borrow();
        selection.anchor.node_id.is_some_and(|node| {
            dom_values::editable::IsEditable(
                &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                node,
                Default::default(),
            )
        })
    }
    pub fn ExecuteExtendedSelectionCommand(
        &self,
        command: EditingCommandType,
        source: EditorCommandSource,
    ) -> Option<Result<bool, EditorCommandError>> {
        let execute = command.Descriptor()?.execute;
        use ExecuteFunction as F;
        let granularity = match execute {
            F::ExecuteSelectWord => Some(TextGranularity::kWord),
            F::ExecuteSelectLine => Some(TextGranularity::kLine),
            F::ExecuteSelectParagraph => Some(TextGranularity::kParagraph),
            F::ExecuteSelectSentence => Some(TextGranularity::kSentence),
            _ => None,
        };
        let marks = matches!(
            execute,
            F::ExecuteSetMark
                | F::ExecuteSelectToMark
                | F::ExecuteSwapWithMark
                | F::ExecuteDeleteToMark
        );
        if granularity.is_none() && !marks && execute != F::ExecuteTranspose {
            return None;
        }
        if !self.CanExecuteVisibleSelectionCommand(source) {
            return Some(Ok(false));
        }
        let context = ExtendedContext(
            self,
            self.Document().borrow().GetDocument().RootHandle().Identity(),
        );
        if let Some(granularity) = granularity {
            return Some((|| {
                let Some(selection) = self.FrameSelection().Current() else {
                    return Ok(false);
                };
                let ER::Selection(selection) = self.EditorSelectionGeometry(EQ::Expand {
                    selection,
                    granularity,
                })?
                else {
                    return Err(EditorCommandError::RequiredPort(
                        "selection granularity expansion",
                    ));
                };
                let Some(selection) = selection else {
                    return Ok(false);
                };
                self.FrameSelection().SetSelection(
                    Some(selection),
                    SetSelectionOptions {
                        should_close_typing: true,
                        ..Default::default()
                    },
                );
                Ok(true)
            })());
        }
        if marks {
            if execute != F::ExecuteSetMark && context.MarkVisibleSelection().is_none() {
                return Some(Ok(false));
            }
            return editor_selection_commands::ExecuteMarkCommand(&context, execute);
        }
        if !crate::core::editing::ime::local_input_method_controller::CanExecuteEditingCommand(self) {
            return Some(Ok(false));
        }
        Some(editor_selection_commands::ExecuteTranspose(&context))
    }
    pub fn ExecuteSelectionCommand(
        &self,
        command: ExecuteFunction,
        source: crate::core::editing::commands::editor_command_table::EditorCommandSource,
    ) -> Option<Result<bool, EditorCommandError>> {
        use crate::core::editing::{
            commands::editor_command_table::EditorCommandSource as Source,
            set_selection_options::SetSelectionBy,
        };
        if source == Source::kDom
            && self
                .InputMethodState()
                .as_ref()
                .is_some_and(|state| state.GetActiveEditContext().is_some())
            && matches!(
                command,
                ExecuteFunction::ExecuteSelectAll | ExecuteFunction::ExecuteUnselect
            )
        {
            return Some(Ok(false));
        }
        match command {
            ExecuteFunction::ExecuteSelectAll => {
                self.FrameSelection().PrepareEditing();
                let context = MovementContext(self, std::cell::Cell::new(None));
                use crate::core::editing::frame_selection_select_all::EnabledSelectAllForSource;
                let Some(facts) = context.Facts() else {
                    return Some(Err(EditorCommandError::RequiredPort(
                        "resident SelectAll geometry",
                    )));
                };
                let by = if source == Source::kDom {
                    SetSelectionBy::kSystem
                } else {
                    SetSelectionBy::kUser
                };
                if !EnabledSelectAllForSource(&facts, by) {
                    return Some(Ok(false));
                }
                Some(
                    self.FrameSelection()
                        .SelectAll(&context, by)
                        .map(|()| true)
                        .map_err(EditorCommandError::RequiredPort),
                )
            }
            ExecuteFunction::ExecuteUnselect => {
                self.FrameSelection().PrepareEditing();
                let Some(selection) = self
                    .FrameSelection()
                    .CreateVisibleSelection(self.FrameSelection().Current())
                else {
                    return Some(Ok(false));
                };
                if selection.anchor == selection.focus {
                    let editable = {
                        let owner = self.Document().borrow();
                        selection.anchor.node_id.is_some_and(|node| {
                            dom_values::editable::IsEditable(
                                &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                                node,
                                Default::default(),
                            )
                        })
                    };
                    if !editable {
                        return Some(Ok(false));
                    }
                }
                self.FrameSelection().ClearSelection();
                Some(Ok(true))
            }
            _ => None,
        }
    }
    pub fn ExecuteMovementCommand(
        &self,
        command: ExecuteFunction,
    ) -> Option<Result<bool, EditorCommandError>> {
        if let Some((alteration, direction)) =
            crate::core::editing::commands::move_commands::PageMovement(command)
        {
            return Some((|| {
                self.FrameSelection().PrepareEditing();
                let Some(selection) = self.FrameSelection().Current() else {
                    return Ok(false);
                };
                let settings = self.FrameSelection().InteractionTextSettings().ok_or(
                    EditorCommandError::RequiredPort("page movement environment"),
                )?;
                let ER::Selection(selection) = self.EditorSelectionGeometry(EQ::Page {
                    page_overlap_limit: self.FrameSelection().PageOverlapLimit(),
                    selection,
                    directional: self.FrameSelection().SelectionIsDirectional(),
                    focused: self.KeyboardState().borrow().focused_element.map(dom::Element::Id),
                    alteration,
                    direction,
                })?
                else {
                    return Err(EditorCommandError::RequiredPort("page selection movement"));
                };
                let Some(selection) = selection else {
                    return Ok(false);
                };
                self.FrameSelection().SetSelection(Some(selection),crate::core::editing::commands::move_commands::PageMovementSelectionOptions(alteration,settings.editing_behavior));
                Ok(true)
            })());
        }
        let (alteration, direction, granularity, returns_modified) =
            crate::core::editing::commands::move_commands::Movement(command)?;
        self.FrameSelection().PrepareEditing();
        if !self.FrameSelection().IsAvailable() {
            return Some(Ok(false));
        }
        let context = MovementContext(self, std::cell::Cell::new(None));
        let modified = self
            .FrameSelection()
            .Modify(&context, alteration, direction, granularity);
        Some(
            context
                .1
                .get()
                .map_or(Ok(!returns_modified || modified), |error| {
                    Err(EditorCommandError::RequiredPort(error))
                }),
        )
    }
}

/// EditorCommand::CanEditRichly / VisibleSelectionIsRange for
/// InputTypeFromCommandType (editor_command.cc), over the frame's selection.
struct CommandInputType<'a>(&'a dyn EditingEventDispatch);
impl crate::core::editing::commands::editor_command_input_type::CommandInputTypeContext
    for CommandInputType<'_>
{
    fn CanEditRichly(&self) -> bool {
        crate::core::editing::ime::local_input_method_controller::PasteCanEditRichly(self.0)
    }
    fn VisibleSelectionIsRange(&self) -> bool {
        self.0
            .FrameSelection()
            .CreateVisibleSelection(self.0.FrameSelection().Current())
            .is_some_and(|selection| selection.anchor != selection.focus)
    }
}

/// Editor::Command execution: EditorCommand::Execute (editor_command.cc
/// :2096-2198) with its InternalCommand dispatch to the command families.
impl<'d> dyn EditingEventDispatch + 'd {
    pub fn ExecuteEditorCommand(
        &self,
        command: EditingCommandType,
    ) -> Result<bool, EditorCommandError> {
        self.ExecuteEditorCommandWithValue(command, "")
    }
    pub fn ExecuteEditorCommandWithValue(
        &self,
        command: EditingCommandType,
        value: &str,
    ) -> Result<bool, EditorCommandError> {
        self.ExecuteEditorCommandFromSource(command, value, EditorCommandSource::kMenuOrKeyBinding)
    }
    pub fn ExecuteEditorCommandFromSource(
        &self,
        command: EditingCommandType,
        value: &str,
        source: EditorCommandSource,
    ) -> Result<bool, EditorCommandError> {
        use crate::core::editing::{
            commands::{
                editor_command_input_type::InputTypeFromCommandType,
                editor_command_table::ExecuteFunction as F,
            },
            ime::local_input_method_controller as editor,
            text_granularity::TextGranularity as G,
        };
        let Some(descriptor) = command.Descriptor() else {
            return Ok(false);
        };
        // editor_command.cc EditorCommand::Execute: `if
        // (!CanExecute(triggering_event)) return false;` for every source. A
        // key binding (kMenuOrKeyBinding) is gated too: MoveDown, MoveToEndOf
        // Line, ... are EnabledInEditableTextOrCaretBrowsing, so an arrow,
        // Home or End key over a caret in non-editable content is not handled
        // by the Editor and reaches KeyboardEventManager's scroll default
        // (keyboard_event_manager.cc DefaultKeyboardEventHandler). The
        // enabled checks of a key binding first update the editing lifecycle
        // (EnabledInEditableText: UpdateStyleAndLayout(kEditing)).
        if source == EditorCommandSource::kMenuOrKeyBinding {
            self.FrameSelection().PrepareEditing();
        }
        let can_execute = descriptor
            .CanExecute(&editor_command_queries::CommandQuery(self), source)
            .map_err(EditorCommandError::RequiredPort)?;
        if !can_execute {
            return Ok(false);
        }
        if descriptor.execute == F::ExecuteDefaultParagraphSeparator {
            use crate::core::editing::editor::EditorParagraphSeparator;
            let separator = if value.eq_ignore_ascii_case("div") {
                Some(EditorParagraphSeparator::kIsDiv)
            } else if value.eq_ignore_ascii_case("p") {
                Some(EditorParagraphSeparator::kIsP)
            } else {
                None
            };
            if let Some(separator) = separator {
                self.EditingOwners()
                    .ime_typing
                    .editor
                    .SetDefaultParagraphSeparator(separator);
            }
            return Ok(true);
        }
        if let Some(result) = self.ExecuteMovementCommand(descriptor.execute) {
            return result;
        }
        if let Some(result) = self.ExecuteSelectionCommand(descriptor.execute, source) {
            return result;
        }
        if let Some(result) = self.ExecuteExtendedSelectionCommand(command, source) {
            return result;
        }
        if let Some(result) = self.ExecuteStyleCommand(command, value, source) {
            return result;
        }
        if let Some(result) = self.ExecuteListIndentCommand(command, source) {
            return result;
        }
        if let Some(result) = self.ExecuteInsertLinkCommand(command, value, source) {
            return result;
        }
        if let Some(result) = self.ExecuteFrameHostCommand(descriptor.execute) {
            return result;
        }
        if matches!(
            descriptor.execute,
            F::ExecuteUndo
                | F::ExecuteRedo
                | F::InsertCommands_ExecuteInsertLineBreak
                | F::InsertCommands_ExecuteInsertParagraph
                | F::InsertCommands_ExecuteInsertNewline
                | F::InsertCommands_ExecuteInsertNewlineInQuotedContent
                | F::InsertCommands_ExecuteInsertTab
                | F::InsertCommands_ExecuteInsertBacktab
                | F::InsertCommands_ExecuteInsertText
        ) {
            if !matches!(descriptor.execute, F::ExecuteUndo | F::ExecuteRedo)
                && source == EditorCommandSource::kMenuOrKeyBinding
                && !editor::CanExecuteEditingCommand(self)
            {
                return Ok(false);
            }
            let owners = self.EditingOwners();
            if (descriptor.execute == F::ExecuteUndo
                && !owners.ime_typing.editor.GetUndoStack().CanUndo())
                || (descriptor.execute == F::ExecuteRedo
                    && !owners.ime_typing.editor.GetUndoStack().CanRedo())
            {
                return Ok(false);
            }
            let identity = self.Document().borrow().GetDocument().RootHandle().Identity();
            if !self.EditingBeforeInputFromSource(
                command,
                InputTypeFromCommandType(command, &CommandInputType(self)),
                source,
            )? {
                return Ok(true);
            }
            if !self.FrameSelection().IsAvailable()
                || self.Document().borrow().GetDocument().RootHandle().Identity() != identity
            {
                return Ok(false);
            }
            if source == EditorCommandSource::kMenuOrKeyBinding
                && self
                    .InputMethodState()
                    .as_ref()
                    .is_some_and(|state| state.GetActiveEditContext().is_some())
                && matches!(
                    descriptor.execute,
                    F::InsertCommands_ExecuteInsertTab
                        | F::InsertCommands_ExecuteInsertBacktab
                        | F::InsertCommands_ExecuteInsertNewline
                        | F::InsertCommands_ExecuteInsertLineBreak
                )
            {
                return Ok(true);
            }
            self.FrameSelection().PrepareEditing();
            return Ok(editor::ExecuteTypingEditorCommand(self, descriptor.execute, value, source));
        }
        if let Some(result) = clipboard_commands::ExecuteFromSource(self, descriptor.execute, source)
        {
            return result.map_err(EditorCommandError::RequiredPort);
        }
        let deletion = match descriptor.execute {
            F::ExecuteDelete => Some((G::kCharacter, false, true, false)),
            F::ExecuteDeleteBackward | F::ExecuteDeleteBackwardByDecomposingPreviousCharacter => {
                Some((G::kCharacter, false, false, true))
            }
            F::ExecuteDeleteForward | F::ExecuteForwardDelete => {
                Some((G::kCharacter, true, false, true))
            }
            F::ExecuteDeleteToBeginningOfLine => Some((G::kLineBoundary, false, true, false)),
            F::ExecuteDeleteToEndOfLine => Some((G::kLineBoundary, true, true, false)),
            F::ExecuteDeleteToBeginningOfParagraph => {
                Some((G::kParagraphBoundary, false, true, false))
            }
            F::ExecuteDeleteToEndOfParagraph => Some((G::kParagraphBoundary, true, true, false)),
            F::ExecuteDeleteWordBackward => Some((G::kWord, false, true, false)),
            F::ExecuteDeleteWordForward => Some((G::kWord, true, true, false)),
            F::ExecuteYank | F::ExecuteYankAndSelect => None,
            _ => return Ok(false),
        };
        if source == EditorCommandSource::kMenuOrKeyBinding
            && !editor::CanExecuteEditingCommand(self)
        {
            return Ok(false);
        }
        if descriptor.execute == F::ExecuteDelete
            && !self
                .FrameSelection()
                .CreateVisibleSelection(self.FrameSelection().Current())
                .is_some_and(|s| s.anchor != s.focus)
        {
            return Ok(false);
        }
        if let Some((granularity, forward, kill_ring, typing)) = deletion {
            let input_type = InputTypeFromCommandType(command, &CommandInputType(self));
            let identity = self.Document().borrow().GetDocument().RootHandle().Identity();
            if !self.EditingBeforeInputFromSource(command, input_type, source)? {
                return Ok(true);
            }
            if !self.FrameSelection().IsAvailable()
                || self.Document().borrow().GetDocument().RootHandle().Identity() != identity
            {
                return Ok(false);
            }
            if let Some(context) = self
                .InputMethodState()
                .as_ref()
                .and_then(|state| state.GetActiveEditContext())
            {
                use EditingCommandType as C;
                match command {
                    C::DeleteBackward => {
                        context.DeleteBackward();
                        return Ok(true);
                    }
                    C::DeleteForward => {
                        context.DeleteForward();
                        return Ok(true);
                    }
                    C::DeleteWordBackward => {
                        context.DeleteWordBackward();
                        return Ok(true);
                    }
                    C::DeleteWordForward => {
                        context.DeleteWordForward();
                        return Ok(true);
                    }
                    _ => {}
                }
            }
            self.FrameSelection().PrepareEditing();
            editor::ExecuteDeleteWithDirection(
                self,
                self.Document().clone(),
                self.EditingOwners(),
                self.EditingSelectionState(),
                self.KeyboardState(),
                self.EditorCommandMutationEmitter(),
                self.FrameSelection().clone(),
                granularity,
                forward,
                kill_ring,
                typing,
                descriptor.execute == F::ExecuteDelete,
            )
            .map_err(EditorCommandError::Aborted)
        } else {
            self.FrameSelection().PrepareEditing();
            editor::ExecuteYank(
                self,
                self.Document().clone(),
                self.EditingOwners(),
                self.EditingSelectionState(),
                self.KeyboardState(),
                self.EditorCommandMutationEmitter(),
                self.FrameSelection().clone(),
                descriptor.execute == F::ExecuteYankAndSelect,
            )
            .map_err(EditorCommandError::KillRing)
        }
    }
    /// EditorCommand::Execute's beforeinput gate: a DOM (execCommand) source
    /// dispatches no beforeinput.
    pub fn EditingBeforeInputFromSource(
        &self,
        command: EditingCommandType,
        input_type: InputType,
        source: EditorCommandSource,
    ) -> Result<bool, EditorCommandError> {
        if source == EditorCommandSource::kDom {
            return Ok(true);
        }
        self.EditingBeforeInput(command, input_type)
    }
    /// DispatchBeforeInputEditorCommand (editing_utilities.cc): beforeinput
    /// at the undo step's root editable element or the focused element,
    /// with the command's target ranges.
    fn EditingBeforeInput(
        &self,
        command: EditingCommandType,
        input_type: InputType,
    ) -> Result<bool, EditorCommandError> {
        if input_type == InputType::kNone {
            return Ok(true);
        }
        use EditingCommandType as C;
        let history_root =
            if foundation::RuntimeEnabledFeatures::UseUndoStepElementDispatchBeforeInputEnabled()
                && matches!(command, C::Undo | C::Redo)
            {
                let owners = self.EditingOwners();
                let stack = owners.ime_typing.editor.GetUndoStack();
                let step = if command == C::Undo {
                    stack.LastUndoStep()
                } else {
                    stack.LastRedoStep()
                };
                step.and_then(|step| {
                    let owner = self.Document().borrow();
                    dom_values::editable::RootEditableElement(
                        &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                        step.StartingSelection().0.anchor.node_id?,
                        Default::default(),
                    )
                })
            } else {
                None
            };
        let targets = self.KeyboardTargets();
        let Some(target) = history_root
            .and_then(|root| targets.ResolveTarget(root))
            .or_else(|| {
                targets.EventTargetNodeForDocument(self.KeyboardState().borrow().focused_element)
            })
        else {
            return Ok(true);
        };
        let ranges = self.EditorCommandTargetRanges(command)?;
        let mut event =
            interaction_event_dispatch::core::events::input_event::InputEvent::CreateBeforeInputDataUTF16(
                input_type,
                None,
                interaction_event_dispatch::core::events::input_event::EventIsComposing::kNotComposing,
                ranges.as_deref(),
                self.EventClock(),
            );
        event.BaseEventMut().SetTrusted(true);
        Ok(self.DispatchEvent(&target, EventRef::new(event)) == DispatchEventResult::kNotCanceled)
    }
}
