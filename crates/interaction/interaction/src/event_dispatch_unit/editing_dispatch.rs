//! The frame's turn dispatcher as the LocalFrame services of Blink's editing
//! classes (`interaction_editing`'s `EditingEventDispatch`): the frame's
//! editing owners held by its units, the canonical dispatch leaves of
//! [`EventDispatcher`], and the few frame services above the editing crate
//! (EventHandler scrolling, the <select> default handler).
//! Each method lends a live owner or dispatches synchronously; nothing is
//! copied or queued here.
use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;
use interaction_editing::core::editing::{
    commands::command::FrameHostCommand,
    editing_event_dispatch::{EditingEventDispatch, EditorCommandError, WidgetInputHandlingFlag},
    editing_owners::{InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners},
    ime::active_edit_context::ActiveEditContext,
    local_frame_selection::PageFrameSelection,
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
use layout::values::SelectionState;

use super::dispatcher::EventDispatcher;

impl EditingEventDispatch for EventDispatcher<'_, '_> {
    fn Document(&self) -> &InteractionDocument {
        &self.document
    }
    fn BoundFrameSelection(&self) -> Option<&Rc<PageFrameSelection>> {
        self.frame_selection.as_ref()
    }
    fn SelectionContains(
        &self,
        settings: &interaction_editing::core::editing::editing_behavior::InteractionTextSettings,
        point: &foundation::PhysicalOffset,
    ) -> interaction_editing::SelectionContainmentResult {
        let (Some(engine), Some(frame)) = (
            self.units.components.selection.as_deref(),
            self.BoundFrameSelection(),
        ) else {
            return Ok(false);
        };
        engine.ContainsPointForInput(
            &crate::engine::components::SelectionGeometry(&self.units),
            interaction_editing::SelectionContainment { frame, settings },
            point,
        )
    }
    fn EditingSelectionState(&self) -> Rc<SelectionState> {
        self.units.editing.Selections().clone()
    }
    fn EditingOwners(&self) -> Rc<PageEditingOwners> {
        self.units.Editor().clone()
    }
    fn ExistingEditingOwners(&self) -> Option<&PageEditingOwners> {
        self.units.editing.ExistingEditor()
    }
    fn GetActiveEditContext(&self) -> Option<Rc<dyn ActiveEditContext>> {
        self.units.editing.GetActiveEditContext()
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
        data: Option<&[u16]>,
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
    fn HandleTextInputEvent(
        &self,
        data: &[u16],
        underlying: Option<EventRef>,
        kind: interaction_event_dispatch::core::events::text_event::TextEventInputType,
    ) -> Result<bool, crate::editing_unit::text_input::TextInputError> {
        use crate::editing_unit::text_input::PageEventHandlerTextInput;
        PageEventHandlerTextInput::new(self).HandleTextInputEvent(data, underlying, kind)
    }
    fn CompositionEventQueueScope(&self) -> EventQueueScope<'_> {
        EventDispatcher::CompositionEventQueueScope(self)
    }
    fn CompositionEventsAreScoped(&self) -> bool {
        EventDispatcher::CompositionEventsAreScoped(self)
    }

    fn SelectAllSelectControl(&self, node: u64) -> bool {
        self.units.components.default_actions.as_ref().is_some_and(|actions| {
            actions.SelectAllSelectControl(&crate::engine::components::DispatchContext(self), node)
        })
    }
    fn ShowSelectionContextMenu(&self) {
        use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;

        // Blink: frame_selection.cc:1122-1126. Use the selecting frame's
        // input turn. The menu's handled state is not the command result.
        if let Some((handler, turn)) = self.EventHandlerForTurn() {
            handler.ShowNonLocatedContextMenu(&*turn, None, MenuSourceType::kTouch);
        }
    }
    fn ExecuteFrameHostCommand(
        &self,
        action: FrameHostCommand,
    ) -> Result<bool, EditorCommandError> {
        use interaction_scrolling::core::input::scroll_manager::{
            ScrollDirection as D, ScrollGranularity as G,
        };
        use FrameHostCommand as F;
        let (direction, granularity) = match action {
            F::ScrollPageBackward => (D::kScrollBlockDirectionBackward, G::kScrollByPage),
            F::ScrollPageForward => (D::kScrollBlockDirectionForward, G::kScrollByPage),
            F::ScrollLineUp => (D::kScrollUpIgnoringWritingMode, G::kScrollByLine),
            F::ScrollLineDown => (D::kScrollDownIgnoringWritingMode, G::kScrollByLine),
            F::ScrollToBeginningOfDocument => {
                (D::kScrollBlockDirectionBackward, G::kScrollByDocument)
            }
            F::ScrollToEndOfDocument => {
                (D::kScrollBlockDirectionForward, G::kScrollByDocument)
            }
            F::Print => {
                return Err(EditorCommandError::RequiredPort("ChromeClient::Print"))
            }
            F::IgnoreSpelling => {
                return Err(EditorCommandError::RequiredPort(
                    "SpellChecker::IgnoreSpelling",
                ))
            }
            F::FindString => {
                return Err(EditorCommandError::RequiredPort(
                    "Editor::FindString native FindBuffer",
                ))
            }
            F::PasteFromImageUrl => {
                return Err(EditorCommandError::RequiredPort(
                    "ClipboardCommands image resource observer",
                ))
            }
        };
        self.FrameSelection().PrepareEditing();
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
                .and_then(|node| node.ToNode().map(|node| node.Id()))
                .map(|node| scroll.KeyboardScrollNode(node)),
            false,
        ))
    }
    fn TypingEngine(&self) -> Option<&dyn interaction_editing::ITypingEngine> {
        self.units.components.editing.as_deref()?.TypingEngine()
    }
    fn ParagraphBreakEngine(&self) -> Option<&dyn interaction_editing::IParagraphBreakEngine> {
        self.units.components.editing.as_deref()?.ParagraphBreakEngine()
    }
    fn WhitespaceRebalanceEngine(&self) -> Option<&dyn interaction_editing::IWhitespaceRebalanceEngine> {
        self.units.components.editing.as_deref()?.WhitespaceRebalanceEngine()
    }
    fn MarkupExportEngine(&self) -> Option<&dyn interaction_editing::IMarkupExportEngine> {
        self.units.components.editing.as_deref()?.MarkupExportEngine()
    }
    fn MarkupImportEngine(&self) -> Option<&dyn interaction_editing::IMarkupImportEngine> {
        self.units.components.editing.as_deref()?.MarkupImportEngine()
    }
    fn ParagraphMoveEngine(&self) -> Option<&dyn interaction_editing::IParagraphMoveEngine> {
        self.units.components.editing.as_deref()?.ParagraphMoveEngine()
    }
    fn ApplyStyleEngine(&self) -> Option<&dyn interaction_editing::IApplyStyleEngine> {
        self.units.components.editing.as_deref()?.ApplyStyleEngine()
    }
    fn SelectionDeletionEngine(&self) -> Option<&dyn interaction_editing::ISelectionDeletionEngine> {
        self.units
            .components
            .editing
            .as_deref()?
            .SelectionDeletionEngine()
    }
    fn SelectionReplacementEngine(&self) -> Option<&dyn interaction_editing::ISelectionReplacementEngine> {
        self.units.components.editing.as_deref()?.SelectionReplacementEngine()
    }
    fn ControlInsertionEngine(&self) -> Option<&dyn interaction_editing::IControlInsertionEngine> {
        self.units.components.editing.as_deref()?.ControlInsertionEngine()
    }
}
