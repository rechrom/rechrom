//! The frame services Blink's Editor, EditorCommand, ClipboardCommands,
//! TypingCommand and InputMethodController reach through their LocalFrame:
//! the frame's editing owners (LocalFrame::Selection(), GetEditor(),
//! GetInputMethodController(), GetDocument()) and the event dispatch leaves
//! those classes call (DispatchBeforeInputInsertText /
//! DispatchBeforeInputFromComposition / DispatchInputEvent in
//! editing_utilities.cc and input_method_controller.cc, Node::DispatchEvent
//! of CompositionEvent, TextEvent, ClipboardEvent and selectstart,
//! EventQueueScope). The facade's per-turn EventDispatcher implements it
//! (`interaction::event_dispatch_unit::editing_dispatch`); the editing code
//! below the facade (`ime::local_input_method_controller`,
//! `commands::local_editor_commands`) runs over it synchronously, borrowing
//! the frame's live owners. No event or mutation is buffered behind it.
use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer,
    dom::events::{
        event::{EventClock, EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
        node_event_targets::DomEventTargets,
        scoped_event_queue::EventQueueScope,
    },
    events::input_event::InputType,
};
use layout::values::SelectionState;

use crate::core::editing::{
    commands::{
        editor_command_table::ExecuteFunction, paragraph_editing_context::EditingAborted,
    },
    editing_owners::{InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners},
    ime::input_method_controller::InputMethodControllerState,
    kill_ring::RequiredKillRingPlatform,
    local_frame_selection::PageFrameSelection,
    serializers::selection_markup::RetainedFragment,
};

/// Editor::Command execution failures that leave the source algorithm: a
/// missing platform kill ring, an aborted CompositeEditCommand, or a frame
/// service the embedding has not supplied.
#[derive(Debug)]
pub enum EditorCommandError {
    KillRing(RequiredKillRingPlatform),
    Aborted(EditingAborted),
    RequiredPort(&'static str),
}

// TODO(I2): merge with the other facade facets once one facade type owns them.
/// WebFrameWidgetImpl's `handling_input_event_` flag
/// (WidgetBase::input_handler().handling_input_event()), which
/// InputMethodController::SelectComposition clears around its selection
/// change (input_method_controller.cc:564-598).
// Kept: upward facet, WidgetBase::input_handler().handling_input_event() of WebFrameWidgetImpl (input_method_controller.cc:564-598); impl in interaction_event_handling (PointerFrameInputState).
pub trait WidgetInputHandlingFlag {
    fn HandlingInputEvent(&self) -> bool;
    fn SetHandlingInputEvent(&self, handling: bool);
}

// TODO(I2): merge with the other facade facets once one facade type owns them.
/// The LocalFrame services of the editing classes; see the module comment.
// Kept: upward facet, the LocalFrame (EventHandler, EventDispatcher, InputMethodController, FrameSelection owners) the editing classes reach through frame_; impl in interaction (event_dispatch_unit EventDispatcher).
pub trait EditingEventDispatch {
    // --- LocalFrame owners -------------------------------------------------

    /// LocalFrame::GetDocument(): the frame's live DOM owner.
    fn Document(&self) -> &InteractionDocument;
    /// LocalFrame::Selection().
    fn BoundFrameSelection(&self) -> Option<&Rc<PageFrameSelection>>;
    fn FrameSelection(&self) -> &Rc<PageFrameSelection> {
        self.BoundFrameSelection().expect("native editing requires a bound selection")
    }
    /// The text-control selection endpoints LayoutNG paints from.
    fn EditingSelectionState(&self) -> Rc<SelectionState>;
    /// LocalFrame::GetEditor(): undo stack, typing style, kill ring, IME
    /// typing state.
    fn EditingOwners(&self) -> Rc<PageEditingOwners>;
    /// Focus probes must not initialize a previously unused Editor.
    fn ExistingEditingOwners(&self) -> Option<&PageEditingOwners>;
    /// LocalFrame::GetInputMethodController()'s retained state.
    fn InputMethodState(&self) -> Option<Rc<InputMethodControllerState>>;
    /// The frame's Node / Window EventTargets over the live DOM owner.
    fn KeyboardTargets(&self) -> Rc<DomEventTargets>;
    /// The Document's focused element and focus-visible state.
    fn KeyboardState(&self) -> Rc<RefCell<UserInteractionState>>;
    /// The embedding's monotonic clock for event time stamps.
    fn EventClock(&self) -> &dyn EventClock;
    /// The frame's synchronous DOMMutation emitter (each mutation applied
    /// where the command mutates).
    fn EditorCommandMutationEmitter(&self) -> InteractionDOMMutationEmitter;
    /// EventQueueScope (scoped_event_queue.h) over the frame's ScopedEventQueue.
    fn EditorCommandEventQueueScope(&self) -> EventQueueScope<'_>;
    /// The widget's handling-input flag, when the frame has a widget.
    fn WidgetInputHandling(&self) -> Option<Rc<dyn WidgetInputHandlingFlag>>;
    /// LocalFrame::HasTransientUserActivation (clipboard_commands.cc:135-148).
    fn HasTransientUserActivation(&self) -> bool;
    /// EventTarget::GetAttributeEventListener against the retained listener
    /// map (ReplacementFragment's webkitBeforeTextInserted gate).
    fn HasAttributeEventListener(&self, node: u64, event_type: &str) -> bool;

    // --- Event dispatch ----------------------------------------------------

    /// Node::DispatchEvent of an already created trusted Event.
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult;
    /// Node::DispatchEvent / DispatchScopedEvent of a CompositionEvent
    /// (input_method_controller.cc DispatchCompositionUpdateEvent,
    /// DispatchCompositionEndEvent, compositionstart).
    fn DispatchCompositionEvent(
        &self,
        target: &EventTargetRef,
        event_type: &'static str,
        data: &[u16],
        scoped: bool,
    );
    /// DispatchBeforeInputFromComposition / DispatchBeforeInputInsertText
    /// without target ranges (input_method_controller.cc:90-121).
    fn DispatchBeforeInputEvent(
        &self,
        target: &EventTargetRef,
        input_type: InputType,
        data: &[u16],
        composing: bool,
    ) -> DispatchEventResult;
    /// DispatchInputEvent (editing_utilities.cc DispatchInputEvent /
    /// DispatchInputEventEditableContentChanged): a scoped input event at the
    /// root editable element, with the command's DataTransfer when it has one.
    /// `data` None is Blink's null String (CompositeEditCommand::
    /// TextDataForInputEvent's g_null_atom for deletions and history), which
    /// InputEvent.data reports as null, distinct from an empty string.
    fn DispatchInputEvent(
        &self,
        target: u64,
        data: Option<&[u16]>,
        input_type: InputType,
        composing: bool,
        transfer: Option<Rc<DataTransfer>>,
    );
    /// Editor::InsertText / InputMethodController::InsertText: a keyboard
    /// or composition TextEvent at the target.
    fn DispatchTextEvent(
        &self,
        target: &EventTargetRef,
        data: &[u16],
        composing: bool,
    ) -> DispatchEventResult;
    /// TypingCommand's IncrementalInsertion TextEvent (typing_command.cc:100-113).
    fn DispatchIncrementalTextEvent(
        &self,
        target: &EventTargetRef,
        data: &[u16],
    ) -> DispatchEventResult;
    /// EventHandler::HandleTextInputEvent (event_handler.cc:2504-2530).
    /// Only a command originating at a keypress supplies the underlying key.
    fn HandleTextInputEvent(
        &self,
        data: &[u16],
        underlying: Option<EventRef>,
        kind: interaction_event_dispatch::core::events::text_event::TextEventInputType,
    ) -> Result<bool, super::ime::local_input_method_controller::editor_text_event::TextInputError>;
    /// InputMethodController's EventQueueScope for its composition events.
    fn CompositionEventQueueScope(&self) -> EventQueueScope<'_>;
    /// ScopedEventQueue::ShouldQueueEvents.
    fn CompositionEventsAreScoped(&self) -> bool;

    // --- Frame services the editing classes call -------------------------

    /// CreateFragmentFromText(frame.GetEditor().SelectedRange(), text)
    /// (clipboard_commands.cc:547-553; also transpose and TypingCommand
    /// fragment insertion) over the frame's FrameSelection, Editor and
    /// Document.
    fn CreatePasteTextFragment(&self, text: &[u16]) -> Result<RetainedFragment, &'static str> {
        use crate::core::editing::editing_position_context::{
            CompositionTextQuery as Q, CompositionTextResult as V,
        };
        let frame = self.FrameSelection();
        frame.PrepareEditing();
        let Some(selection) = frame.Current() else {
            return Err("ClipboardCommands selected range");
        };
        let Some(V::FragmentFromTextContext(mut context)) =
            frame.CompositionText(Q::FragmentFromTextContext(selection))
        else {
            return Err("CreateFragmentFromText context");
        };
        context.default_paragraph_separator = self
            .EditingOwners()
            .ime_typing
            .editor
            .DefaultParagraphSeparator();
        crate::core::editing::serializers::selection_markup::CreateFragmentFromText(
            self.Document(),
            &self.EditorCommandMutationEmitter(),
            &context,
            text,
        )
        .map_err(|_| "CreateFragmentFromText")
    }
    /// HTMLSelectElement::SelectAll for the focused <select>
    /// (FrameSelection::SelectAll, frame_selection.cc).
    fn SelectAllSelectControl(&self, node: u64) -> bool;
    /// FrameSelection::SelectAll with visible handles (frame_selection.cc:1122-1126).
    fn ShowSelectionContextMenu(&self);
    /// The EditorCommand executions that leave the Editor for frame services
    /// (EventHandler::BubblingScroll for the scroll commands, ChromeClient
    /// print, SpellChecker, FindBuffer, the image resource observer); None
    /// when `action` is none of them.
    fn ExecuteFrameHostCommand(
        &self,
        action: ExecuteFunction,
    ) -> Option<Result<bool, EditorCommandError>>;
    /// HTMLTextAreaElement::HandleBeforeTextInsertedEvent's filter
    /// (html_text_area_element.cc), the textarea's BeforeTextInsertedEvent
    /// default handler.
    fn TextAreaFilterBeforeTextInserted(
        &self,
        text: &mut Vec<u16>,
        current: &[u16],
        max: i32,
        focused: bool,
        selected_text: Option<&[u16]>,
    ) -> bool;
    /// HTMLTextAreaElement::ComputeLengthForAPIValue.
    fn TextAreaComputeLengthForAPIValue(&self, text: &[u16]) -> usize;
    /// TextFieldInputType::HandleBeforeTextInsertedEvent's filter
    /// (text_field_input_type.cc), the text field's BeforeTextInsertedEvent
    /// default handler.
    fn TextFieldFilterBeforeTextInserted(
        &self,
        text: &mut Vec<u16>,
        old_length: usize,
        selection_length: usize,
        max: i32,
    ) -> bool;
}
