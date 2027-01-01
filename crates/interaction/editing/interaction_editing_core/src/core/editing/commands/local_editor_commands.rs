//! Resident FrameSelection operations and the command event gate.
//! Command routing lives in editor_commands.
use crate::core::editing::editing_event_dispatch::{EditingEventDispatch, EditorCommandError};
use interaction_event_dispatch::core::events::input_event::InputType;

pub mod editor_command_queries;
pub mod editor_target_ranges;
use crate::core::editing::commands::command::EditingCommandType;
use crate::core::editing::{
    editing_position_context::EditingPositionContext,
    frame_selection_select_all::SelectAllFacts,
    local_frame_selection::FrameSelectionValue as S,
};
use layout::values::DOMSelection;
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
    pub(crate) fn Facts(&self) -> Option<SelectAllFacts> {
        self.0.SelectAllFacts()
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
        let result = self.0.FrameSelection().WithSelectionModifier(&settings, |flat, engine| {
            use crate::core::editing::{
                editing_position_context::NativeDOMSelection,
                frame_selection_modify::PrepareSelectionModification,
            };
            PrepareSelectionModification(
                engine, flat, flat.FlatSelectionPositions(selection), state, alteration,
                direction, granularity,
                |s| S(NativeDOMSelection(&s.anchor, &s.focus, s.affinity)),
            )
        });
        if result.is_none() {
            self.1.set(Some("resident selection movement geometry"));
        }
        result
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
    /// Release keyboard state before layout. The frame checks its document
    /// again after layout and ends the position borrow before event dispatch.
    pub(crate) fn WithCommandSelection<T>(
        &self,
        read: impl FnOnce(&EditingPositionContext<'_>, Option<DOMSelection>, Option<u64>) -> T,
    ) -> Option<T> {
        let frame = self.FrameSelection();
        let selection = frame.Current();
        let focused = self.KeyboardState().borrow().focused_element.map(dom::Element::Id);
        frame.SelectionView().WithEditingPositions(frame.DocumentOwner(), |positions| {
            read(positions, selection, focused)
        })
    }

    pub fn SelectionHasFocus(&self) -> Option<bool> {
        self.WithCommandSelection(|ctx, selection, focused| ctx.SelectionHasFocus(selection, focused))
    }

    pub(crate) fn SelectAllFacts(&self) -> Option<SelectAllFacts> {
        self.WithCommandSelection(|ctx, selection, focused| ctx.SelectAllFacts(selection, focused))
    }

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
    /// DispatchBeforeInputEditorCommand (editing_utilities.cc). The caller
    /// has resolved the binding's input type and any undo-step target.
    pub fn EditingBeforeInput(
        &self,
        command: EditingCommandType,
        input_type: InputType,
        history_root: Option<u64>,
    ) -> Result<bool, EditorCommandError> {
        if input_type == InputType::kNone {
            return Ok(true);
        }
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
