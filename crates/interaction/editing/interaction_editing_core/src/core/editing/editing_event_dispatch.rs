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
//! below the facade (`frame_editing`,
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
        command::FrameHostCommand, paragraph_editing_context::EditingAborted,
    },
    editing_owners::{InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners},
    ime::active_edit_context::ActiveEditContext,
    kill_ring::RequiredKillRingPlatform,
    local_frame_selection::PageFrameSelection,
    serializers::selection_markup::RetainedFragment,
};

#[derive(Clone, Copy, Debug)]
pub enum TextInputError {
    DetachedTarget,
    NotTextEvent,
    Editor(&'static str),
}
impl std::fmt::Display for TextInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for TextInputError {}

impl TextInputError {
    pub fn Message(self) -> &'static str {
        match self {
            Self::DetachedTarget => "Editor text input detached target",
            Self::NotTextEvent => "Editor text input event subclass",
            Self::Editor(error) => error,
        }
    }
}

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
    /// FrameSelection::Contains (frame_selection.cc:931-970). Use the
    /// selection owner installed on this input's frame.
    fn SelectionContains(
        &self,
        settings: &super::editing_behavior::InteractionTextSettings,
        point: &foundation::PhysicalOffset,
    ) -> Result<bool, super::frame_selection_positions::SelectionPositionsError>;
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
    /// The active EditContext, if one was installed on this frame.
    /// Command probes leave the input method and its live Range unallocated.
    fn GetActiveEditContext(&self) -> Option<Rc<dyn ActiveEditContext>>;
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
    ) -> Result<bool, TextInputError>;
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
        let frame = self.FrameSelection();
        frame.PrepareEditing();
        let selection = frame.Current().ok_or("ClipboardCommands selected range")?;
        let context = self.TextFragmentContext(selection).ok_or("CreateFragmentFromText context")?;
        crate::core::editing::serializers::selection_markup::CreateFragmentFromText(
            self.Document(),
            &self.EditorCommandMutationEmitter(),
            &context,
            text,
        )
        .map_err(|_| "CreateFragmentFromText")
    }
    /// ClipboardCommands supplies the editor selection. DragController
    /// supplies the drop caret instead (drag_controller.cc:175-218).
    fn TextFragmentContext(
        &self,
        selection: layout::values::DOMSelection,
    ) -> Option<crate::core::editing::serializers::serialization::TextFragmentContext<u64>> {
        let frame = self.FrameSelection();
        frame.SelectionView().WithEditingPositions(frame.DocumentOwner(), |positions| {
            let separator = self.EditingOwners().ime_typing.editor.DefaultParagraphSeparator();
            positions.FragmentFromTextContext(selection, separator)
        })?
    }

    /// HTMLSelectElement::SelectAll for the focused <select>
    /// (FrameSelection::SelectAll, frame_selection.cc).
    fn SelectAllSelectControl(&self, node: u64) -> bool;
    /// FrameSelection::SelectAll with visible handles (frame_selection.cc:1122-1126).
    fn ShowSelectionContextMenu(&self);
    /// The EditorCommand executions that leave the Editor for frame services
    /// (EventHandler::BubblingScroll for the scroll commands, ChromeClient
    /// print, SpellChecker, FindBuffer and the image resource observer).
    fn ExecuteFrameHostCommand(
        &self,
        action: FrameHostCommand,
    ) -> Result<bool, EditorCommandError>;
    fn TypingEngine(&self)
        -> Option<&dyn super::commands::typing::ITypingEngine>;
    fn ParagraphBreakEngine(&self)
        -> Option<&dyn super::commands::paragraph_break::IParagraphBreakEngine>;
    fn WhitespaceRebalanceEngine(&self)
        -> Option<&dyn super::commands::whitespace_rebalance::IWhitespaceRebalanceEngine>;
    fn MarkupExportEngine(&self)
        -> Option<&dyn super::serializers::markup_export::IMarkupExportEngine>;
    fn MarkupImportEngine(&self)
        -> Option<&dyn super::serializers::markup_import::IMarkupImportEngine>;
    fn ParagraphMoveEngine(&self)
        -> Option<&dyn super::commands::paragraph_move::IParagraphMoveEngine>;
    fn ApplyStyleEngine(&self)
        -> Option<&dyn super::commands::apply_style_command::IApplyStyleEngine>;
    fn SelectionDeletionEngine(&self)
        -> Option<&dyn super::commands::selection_deletion::ISelectionDeletionEngine>;
    fn SelectionReplacementEngine(&self)
        -> Option<&dyn super::commands::selection_replacement::ISelectionReplacementEngine>;
    fn ControlInsertionEngine(&self) -> Option<&dyn super::control_insertion::IControlInsertionEngine>;
}
