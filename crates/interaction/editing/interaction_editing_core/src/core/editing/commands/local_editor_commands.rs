//! Resident FrameSelection operations and the command event gate.
//! Command routing lives in editor_commands.
use crate::core::editing::editing_event_dispatch::{EditingEventDispatch, EditorCommandError};
use interaction_event_dispatch::core::events::input_event::InputType;

pub mod editor_command_queries;
pub mod editor_target_ranges;
use crate::core::editing::commands::editor_command_table::{
    EditingCommandType, EditorCommandSource,
};
use crate::core::editing::local_frame_selection::{
    CompositionTextQuery as Q, CompositionTextResult as R, FrameSelectionValue as S,
};
use crate::core::editing::set_selection_options::SetSelectionBy;
use crate::core::editing::{
    commands::editor_command_input_type::SelectionModifyDirection,
    frame_selection_modify::{PreparedSelectionModification, SelectionModificationState},
    selection_modifier::SelectionModifyAlteration,
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::{Event, EventInterface, EventRef},
    event_dispatch_result::DispatchEventResult,
};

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
        let focused = self
            .0
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        Ok(focused.is_some_and(|node| self.0.SelectAllSelectControl(node)))
    }
    pub(crate) fn Facts(
        &self,
    ) -> Option<crate::core::editing::frame_selection_select_all::SelectAllFacts> {
        match self.0.FrameSelection().CompositionText(Q::SelectAllFacts {
            selection: self.0.FrameSelection().Current(),
            focused: self
                .0
                .KeyboardState()
                .borrow()
                .focused_element
                .map(dom::Element::Id),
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
        self.0.DispatchEvent(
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
        self.0.DispatchEvent(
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
    /// frame_selection.cc:583-715. Each modification has a fresh error slot,
    /// including modifications made by reentrant selectstart listeners.
    pub fn ModifySelection(
        &self,
        alteration: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
        granularity: TextGranularity,
    ) -> Result<bool, EditorCommandError> {
        let context = MovementContext(self, std::cell::Cell::new(None));
        let changed = self
            .FrameSelection()
            .Modify(&context, alteration, direction, granularity);
        match context.1.get() {
            Some(error) => Err(EditorCommandError::RequiredPort(error)),
            None => Ok(changed),
        }
    }

    /// frame_selection.cc:1049-1130. The selection owner resolves the focused
    /// control and checks the live document again after selectstart.
    pub fn SelectAll(&self, by: SetSelectionBy) -> Result<bool, EditorCommandError> {
        use crate::core::editing::frame_selection_select_all::EnabledSelectAllForSource;
        let context = MovementContext(self, std::cell::Cell::new(None));
        let facts = context.Facts().ok_or(EditorCommandError::RequiredPort(
            "resident SelectAll geometry",
        ))?;
        if !EnabledSelectAllForSource(&facts, by) {
            return Ok(false);
        }
        self.FrameSelection()
            .SelectAll(&context, by)
            .map(|()| true)
            .map_err(EditorCommandError::RequiredPort)
    }
}

impl<'d> dyn EditingEventDispatch + 'd {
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
