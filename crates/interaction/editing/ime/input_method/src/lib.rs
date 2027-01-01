//! WebFrameWidgetImpl's input method entry points and the old frame's
//! focus transition (focus_controller.cc:2397-2398). The caller owns the
//! input turn and the acknowledgement sequence.

#![allow(non_snake_case, non_camel_case_types)]

mod controller;
mod frame;
mod range;
mod selection;
mod widget;

pub use composition_markers::{
    CompositionMarkerContext, CompositionMarkerEffect, CompositionMarkerEngine,
    CompositionMarkerUpdate, ICompositionMarkerEngine, ImeSpanType, ImeTextSpan,
};
use controller::InputMethodControllerState;
use frame::PageCompositionGeometry;
use interaction_editing_core::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
    ime::active_edit_context::ActiveEditContext,
};
use interaction_input::host::input_event::{CompositionEvent, TextInputEvent};
use std::{cell::RefCell, rc::Rc};

/// The page chooses the marker policy once. Each native composition
/// borrows that same instance, including commits during a focus change.
pub struct InputMethodEngine {
    markers: Box<dyn ICompositionMarkerEngine>,
}
impl InputMethodEngine {
    pub fn new(markers: Box<dyn ICompositionMarkerEngine>) -> Self {
        Self { markers }
    }
}
impl Default for InputMethodEngine {
    fn default() -> Self {
        Self::new(Box::new(CompositionMarkerEngine))
    }
}

/// One LocalFrame's current Document. Listener reentry can replace it while
/// a controller for the previous Document is still finishing a transaction.
#[derive(Default)]
pub struct InputMethodSession {
    state: RefCell<Option<Rc<InputMethodControllerState>>>,
}
impl InputMethodSession {
    fn State(&self) -> Rc<InputMethodControllerState> {
        self.state
            .borrow_mut()
            .get_or_insert_with(Default::default)
            .clone()
    }
    pub fn GetActiveEditContext(&self) -> Option<Rc<dyn ActiveEditContext>> {
        self.state.borrow().as_ref()?.GetActiveEditContext()
    }
    pub fn Reset(&self) {
        self.state.take();
    }
}

/// Borrow the original UTF-16 offsets and spans for one listener turn.
#[derive(Clone, Copy)]
pub enum InputMethodEvent<'a> {
    Composition(&'a CompositionEvent),
    TextInput(&'a TextInputEvent),
}

impl InputMethodEvent<'_> {
    pub fn Sequence(self) -> u64 {
        match self {
            Self::Composition(event) => event.ime_sequence,
            Self::TextInput(event) => event.ime_sequence,
        }
    }
}

/// What the widget's IME entry reports to the host: the root editable
/// element the controller edited, and whether a commit was refused.
#[derive(Clone, Copy, Debug, Default)]
pub struct ImeInputResult {
    pub target_node_id: Option<u64>,
    pub default_prevented: bool,
}

/// The focused frame supplies live state. Only the native implementation
/// needs a controller, command history or the layout preparation barrier.
pub struct InputMethodContext<'a> {
    session: &'a InputMethodSession,
    dispatch: &'a dyn EditingEventDispatch,
    geometry: PageCompositionGeometry<'a>,
}

impl<'a> InputMethodContext<'a> {
    pub fn new(
        session: &'a InputMethodSession,
        dispatch: &'a dyn EditingEventDispatch,
        prepare: &'a dyn Fn(u32),
    ) -> Self {
        Self {
            session,
            dispatch,
            geometry: PageCompositionGeometry(prepare),
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }

    /// Associate the originating EditContext with the current frame.
    pub fn SetActiveEditContext(&self, context: Option<Rc<dyn ActiveEditContext>>) {
        self.session.State().SetActiveEditContext(context);
    }

    pub fn FocusedElement(&self) -> Option<u64> {
        self.dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(|element| element.Id())
    }
}

// Kept: the embedding can replace native preedit, commit and focus handling
// together while retaining the frame's keyboard commands and caret.
pub trait IInputMethodEngine: 'static {
    fn Dispatch(&self, ctx: &InputMethodContext<'_>, event: InputMethodEvent<'_>)
        -> ImeInputResult;
    fn WillChangeFocus(&self, ctx: &InputMethodContext<'_>);
}
