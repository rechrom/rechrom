//! The frame's turn dispatcher as the LocalFrame services of Blink's editing
//! classes (`interaction_editing`'s `EditingEventDispatch`): the frame's
//! editing owners held by its units, the canonical dispatch leaves of
//! [`EventDispatcher`], and the few frame services above the editing crate
//! (EventHandler scrolling, the <select> and text-control default handlers).
//! Each method lends a live owner or dispatches synchronously; nothing is
//! copied or queued here.
use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;
use interaction_editing::core::editing::{
    commands::editor_command_table::ExecuteFunction,
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError, WidgetInputHandlingFlag},
    editing_owners::{InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners},
    ime::input_method_controller::{InputMethodControllerState, ScopedCompositionEvents},
    local_frame_selection::PageFrameSelection,
    serializers::selection_markup::RetainedFragment,
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer,
    dom::events::{
        event::{EventClock, EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
        node_event_targets::DomEventTargets,
        scoped_event_queue::EventQueueScope,
    },
    events::input_event::InputType,
};
use layout::editing::SelectionState;

use super::dispatcher::EventDispatcher;
use crate::event_handling_unit::source_input_managers::PointerFrameInputState;

/// WebFrameWidgetImpl's handling-input flag is the frame's pointer input
/// state's `handling_input_event`.
impl WidgetInputHandlingFlag for PointerFrameInputState {
    fn HandlingInputEvent(&self) -> bool {
        self.handling_input_event.get()
    }
    fn SetHandlingInputEvent(&self, handling: bool) {
        self.handling_input_event.set(handling);
    }
}

impl EditingEventDispatch for EventDispatcher<'_, '_> {
    fn Document(&self) -> &InteractionDocument {
        &self.document
    }
    fn FrameSelection(&self) -> &Rc<PageFrameSelection> {
        &self.frame_selection
    }
    fn EditingSelectionState(&self) -> Rc<SelectionState> {
        self.units.editing.selections.clone()
    }
    fn EditingOwners(&self) -> Rc<PageEditingOwners> {
        self.units.editing.editor.clone()
    }
    fn InputMethodState(&self) -> Option<Rc<InputMethodControllerState>> {
        EventDispatcher::InputMethodState(self)
    }
    fn KeyboardTargets(&self) -> Rc<DomEventTargets> {
        self.targets.clone()
    }
    fn KeyboardState(&self) -> Rc<RefCell<UserInteractionState>> {
        self.units.state.clone()
    }
    fn EventClock(&self) -> &dyn EventClock {
        self.units.event_dispatch.clock.as_ref()
    }
    fn EditorCommandMutationEmitter(&self) -> InteractionDOMMutationEmitter {
        self.emit.clone()
    }
    fn EditorCommandEventQueueScope(&self) -> EventQueueScope<'_> {
        EventDispatcher::EditorCommandEventQueueScope(self)
    }
    fn WidgetInputHandling(&self) -> Option<Rc<dyn WidgetInputHandlingFlag>> {
        EventDispatcher::InputFrame(self).map(|frame| frame as Rc<dyn WidgetInputHandlingFlag>)
    }
    fn HasTransientUserActivation(&self) -> bool {
        // Source clipboard_commands.cc:135-148. KeyboardEventManager activates
        // the frame before dispatch; listeners can also consume that
        // activation, so the live state is read at the call.
        let frame = EventDispatcher::InputFrame(self)
            .expect("clipboard activation permission requires its LocalFrame input owner");
        let active = frame
            .activation
            .borrow()
            .IsActive(self.units.event_dispatch.clock.Now());
        active
    }
    fn HasAttributeEventListener(&self, node: u64, event_type: &str) -> bool {
        EventDispatcher::HasAttributeEventListener(self, node, event_type)
    }

    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> NativeDispatchEventResult {
        EventDispatcher::DispatchCanonicalEventTarget(self, target, event).0
    }
    fn DispatchCompositionEvent(
        &self,
        target: &EventTargetRef,
        event_type: &'static str,
        data: &[u16],
        scoped: bool,
    ) {
        EventDispatcher::CompositionDispatchEvent(self, target, event_type, data, scoped);
    }
    fn DispatchBeforeInputEvent(
        &self,
        target: &EventTargetRef,
        input_type: InputType,
        data: &[u16],
        composing: bool,
    ) -> NativeDispatchEventResult {
        EventDispatcher::CompositionBeforeInput(self, target, input_type, data, composing)
    }
    fn DispatchInputEvent(
        &self,
        target: u64,
        data: &[u16],
        input_type: InputType,
        composing: bool,
        transfer: Option<Rc<DataTransfer>>,
    ) {
        EventDispatcher::CompositionDispatchInputWithTransfer(
            self, target, data, input_type, composing, transfer,
        );
    }
    fn DispatchTextEvent(
        &self,
        target: &EventTargetRef,
        data: &[u16],
        composing: bool,
    ) -> NativeDispatchEventResult {
        EventDispatcher::CompositionDispatchTextInput(self, target, data, composing)
    }
    fn DispatchIncrementalTextEvent(
        &self,
        target: &EventTargetRef,
        data: &[u16],
    ) -> NativeDispatchEventResult {
        EventDispatcher::TypingDispatchIncrementalTextInput(self, target, data)
    }
    fn DispatchEditorCommandTextEvent(
        &self,
        data: &[u16],
        line_break: bool,
    ) -> Option<NativeDispatchEventResult> {
        EventDispatcher::EditorCommandDispatchTextInput(self, data, line_break)
    }
    fn CompositionEventQueueScope(&self) -> Box<dyn ScopedCompositionEvents + '_> {
        EventDispatcher::CompositionEventQueueScope(self)
    }
    fn CompositionEventsAreScoped(&self) -> bool {
        EventDispatcher::CompositionEventsAreScoped(self)
    }

    fn CreatePasteTextFragment(&self, text: &[u16]) -> Result<RetainedFragment, &'static str> {
        EventDispatcher::CreatePasteTextFragment(self, text)
    }
    fn SelectAllSelectControl(&self, node: u64) -> bool {
        crate::default_actions_unit::input_type::SelectAllSelectControl(&self.Context(), node)
    }
    fn ExecuteFrameHostCommand(
        &self,
        action: ExecuteFunction,
    ) -> Option<Result<bool, EditorCommandError>> {
        use interaction_scrolling::core::input::scroll_manager::{
            ScrollDirection as D, ScrollGranularity as G,
        };
        use ExecuteFunction as F;
        let (direction, granularity) = match action {
            F::ExecuteScrollPageBackward => (D::kScrollBlockDirectionBackward, G::kScrollByPage),
            F::ExecuteScrollPageForward => (D::kScrollBlockDirectionForward, G::kScrollByPage),
            F::ExecuteScrollLineUp => (D::kScrollUpIgnoringWritingMode, G::kScrollByLine),
            F::ExecuteScrollLineDown => (D::kScrollDownIgnoringWritingMode, G::kScrollByLine),
            F::ExecuteScrollToBeginningOfDocument => {
                (D::kScrollBlockDirectionBackward, G::kScrollByDocument)
            }
            F::ExecuteScrollToEndOfDocument => {
                (D::kScrollBlockDirectionForward, G::kScrollByDocument)
            }
            F::ExecutePrint => {
                return Some(Err(EditorCommandError::RequiredPort("ChromeClient::Print")))
            }
            F::ExecuteIgnoreSpelling => {
                return Some(Err(EditorCommandError::RequiredPort(
                    "SpellChecker::IgnoreSpelling",
                )))
            }
            F::ExecuteFindString => {
                return Some(Err(EditorCommandError::RequiredPort(
                    "Editor::FindString native FindBuffer",
                )))
            }
            F::ClipboardCommands_ExecutePasteFromImageUrl => {
                return Some(Err(EditorCommandError::RequiredPort(
                    "ClipboardCommands image resource observer",
                )))
            }
            _ => return None,
        };
        Some((|| {
            self.frame_selection.PrepareEditing();
            let scroll = self
                .EditorScroll()
                .ok_or(EditorCommandError::RequiredPort(
                    "EventHandler retained ScrollManager",
                ))?;
            Ok(scroll.ScrollManager().BubblingScroll(
                direction,
                granularity,
                None,
                self.units
                    .event_handling
                    .source_input
                    .mouse
                    .MousePressNode()
                    .and_then(|node| node.NodeId())
                    .map(|node| scroll.KeyboardScrollNode(node)),
                false,
            ))
        })())
    }
    fn TextAreaFilterBeforeTextInserted(
        &self,
        text: &mut Vec<u16>,
        current: &[u16],
        max: i32,
        focused: bool,
        selected_text: Option<&[u16]>,
    ) -> bool {
        interaction_default::core::html::forms::html_text_area_element::FilterBeforeTextInserted(
            text,
            current,
            max,
            focused,
            selected_text,
        )
    }
    fn TextAreaComputeLengthForAPIValue(&self, text: &[u16]) -> usize {
        interaction_default::core::html::forms::html_text_area_element::ComputeLengthForAPIValue(
            text,
        )
    }
    fn TextFieldFilterBeforeTextInserted(
        &self,
        text: &mut Vec<u16>,
        old_length: usize,
        selection_length: usize,
        max: i32,
    ) -> bool {
        interaction_default::core::html::forms::text_field_input_type::FilterBeforeTextInserted(
            text,
            old_length,
            selection_length,
            max,
        )
    }
}
