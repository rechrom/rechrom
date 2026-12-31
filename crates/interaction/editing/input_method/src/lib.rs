//! WebFrameWidgetImpl's input method entry points and the old frame's
//! focus transition (focus_controller.cc:2397-2398). The caller owns the
//! input turn and the acknowledgement sequence.

#![allow(non_snake_case)]

mod controller;

pub use controller::InputMethodEngine;
use interaction_editing_core::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
    ime::local_input_method_controller::PageCompositionGeometry,
};
use interaction_input::host::input_event::{CompositionEvent, TextInputEvent};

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
    dispatch: &'a dyn EditingEventDispatch,
    geometry: PageCompositionGeometry<'a>,
}

impl<'a> InputMethodContext<'a> {
    pub fn new(dispatch: &'a dyn EditingEventDispatch, prepare: &'a dyn Fn(u32)) -> Self {
        Self {
            dispatch,
            geometry: PageCompositionGeometry(prepare),
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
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
