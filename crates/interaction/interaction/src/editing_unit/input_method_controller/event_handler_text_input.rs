//! EventHandler text input over the canonical Page dispatch. Source:
//! event_handler.cc:2504-2535; node.cc:3406-3437. The Editor half
//! (Editor::HandleTextEvent, Editor::CanEdit) is `interaction_editing`'s
//! `editor_text_event`; this transaction is its [`EditorTextInputHost`].
use crate::core::input::event_handler::{self, EventHandlerTextInput};
use crate::event_dispatch_unit::dispatcher::{DispatchEventResult, EventDispatcher};
use interaction_editing::core::editing::ime::local_input_method_controller::editor_text_event::{
    self, EditorTextInputHost,
};
pub use interaction_editing::core::editing::ime::local_input_method_controller::editor_text_event::TextInputError;
use interaction_event_dispatch::core::{
    dom::events::event::{EventInterface, EventRef, EventTargetRef},
    events::text_event::{TextEvent, TextEventInputType},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// This transaction owns only cloned Rc handles. No DOM or Layout borrow spans
/// dispatch, and a listener can synchronously enter the same retained owners.
#[derive(Clone)]
pub struct PageEventHandlerTextInput<'listener, 'frame> {
    dispatcher: EventDispatcher<'listener, 'frame>,
    failed: Rc<Cell<bool>>,
    error: Rc<RefCell<Option<TextInputError>>>,
    dispatched: Rc<Cell<DispatchEventResult>>,
}
impl<'listener: 'frame, 'frame> PageEventHandlerTextInput<'listener, 'frame> {
    pub fn new(dispatcher: &EventDispatcher<'listener, 'frame>) -> Rc<Self> {
        Rc::new(Self {
            dispatcher: dispatcher.clone(),
            failed: Rc::new(Cell::new(false)),
            error: Rc::new(RefCell::new(None)),
            dispatched: Rc::new(Cell::new(DispatchEventResult::default())),
        })
    }
    fn Fault(&self, error: TextInputError) {
        if !self.failed.replace(true) {
            *self.error.borrow_mut() = Some(error);
        }
    }
    pub fn TakeError(&self) -> Option<TextInputError> {
        self.error.borrow_mut().take()
    }
    pub fn Finish(&self) -> Result<(), TextInputError> {
        match self.TakeError() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    pub fn TakeDispatchResult(&self) -> DispatchEventResult {
        self.dispatched.take()
    }
    pub fn HandleTextInputEvent(
        &self,
        text: &[u16],
        underlying: Option<EventRef>,
        kind: TextEventInputType,
    ) -> bool {
        event_handler::HandleTextInputEvent(text, underlying, kind, self)
    }
    /// Source EditorCommand execution can dispatch a text event through its
    /// existing caller; bind the same native default owner for that scope.
    pub(crate) fn WithDefaultHandling<T>(&self, run: impl FnOnce() -> T) -> T {
        let context = self.clone();
        let previous = self.dispatcher.TextInputDefaultHandler();
        self.dispatcher
            .SetTextInputDefaultHandler(Some(Rc::new(move |event| {
                context.DefaultTextInputEventHandler(event)
            })));
        let _binding = DefaultBinding {
            dispatcher: &self.dispatcher,
            previous,
        };
        run()
    }
    pub(crate) fn CanEdit(&self) -> bool {
        editor_text_event::EditorCanEdit(&self.dispatcher, self)
    }
    fn DefaultTextInputEventHandler(&self, event: &EventRef) {
        event_handler::DefaultTextInputEventHandler(event, self)
    }
}
struct DefaultBinding<'scope, 'listener, 'frame> {
    dispatcher: &'scope EventDispatcher<'listener, 'frame>,
    previous: Option<Rc<dyn Fn(&EventRef) + 'frame>>,
}
impl Drop for DefaultBinding<'_, '_, '_> {
    fn drop(&mut self) {
        self.dispatcher
            .SetTextInputDefaultHandler(self.previous.take());
    }
}
/// The Editor reaches EventHandler::HandleTextInputEvent through this
/// transaction (Editor::InsertText's `frame.GetEventHandler()`).
impl<'listener: 'frame, 'frame> EditorTextInputHost for PageEventHandlerTextInput<'listener, 'frame> {
    fn HandleTextInputEvent(&self, text: &[u16], underlying: Option<EventRef>) -> bool {
        PageEventHandlerTextInput::HandleTextInputEvent(
            self,
            text,
            underlying,
            TextEventInputType::Keyboard,
        )
    }
    fn Fault(&self, error: TextInputError) {
        PageEventHandlerTextInput::Fault(self, error)
    }
    fn Failed(&self) -> bool {
        self.failed.get()
    }
}
impl<'listener: 'frame, 'frame> EventHandlerTextInput
    for PageEventHandlerTextInput<'listener, 'frame>
{
    type InputType = TextEventInputType;
    fn EventTargetNodeForDocument(&self) -> Option<EventTargetRef> {
        self.dispatcher
            .KeyboardTargets()
            .EventTargetNodeForDocument(self.dispatcher.KeyboardState().borrow().focused_node_id)
    }
    fn CreateTextEvent(&self, text: &[u16], kind: TextEventInputType) -> EventRef {
        let mut event = TextEvent::new(
            Some(self.dispatcher.KeyboardTargets().WindowView()),
            text,
            kind,
            self.dispatcher.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        EventRef::new(event)
    }
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) {
        if self.failed.get() {
            return;
        }
        if self.dispatcher.KeyboardTargets().TargetNodeId(target).is_none() {
            self.Fault(TextInputError::DetachedTarget);
            return;
        }
        self.WithDefaultHandling(|| {
            let (_, result) = self
                .dispatcher
                .DispatchCanonicalKeyboardEvent(target, event.clone());
            self.dispatched.set(result);
        });
    }
    fn EditorHandleTextEvent(&self, event: &EventRef) -> bool {
        editor_text_event::EditorHandleTextEvent(&self.dispatcher, self, event)
    }
}
