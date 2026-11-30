//! The frame's facade owners of EventHandler's member frame interfaces
//! (the keyboard frame owner) and the failure sinks the frame's dispatcher
//! leaves fault, constructed once per frame with its EventHandlingUnit
//! entry. The input's turn drains every sink through
//! [`EventHandlerManagersFinish`] before returning an input result.
use std::rc::Rc;

use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameRegistry;
use crate::event_handling_unit::input_errors::InputErrors;
use crate::native_interaction::InteractionError;

/// The frame's identity and the failure sink its LocalFrameView, Page and
/// selection leaves share (their source calls interleave).
pub(crate) struct FrameManagerState {
    pub(crate) identity: Rc<()>,
    pub(crate) errors: InputErrors,
}

/// The frame's dispatcher bound to one call of the input's turn.
pub(crate) struct FrameCallServices<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
}
impl<'scope> FrameCallServices<'scope> {
    /// The frame's services for this call. The turn bound the frame before
    /// its EventHandler ran.
    pub(crate) fn Bind(turn: &dyn PageEventHandlerFrameRegistry<'scope>, identity: &Rc<()>) -> Self {
        Self {
            dispatcher: turn.InputDispatcher(identity),
        }
    }
}

/// The frame's facade owners of EventHandler's members: the shared frame
/// state, the KeyboardEventManager interfaces' owner and the failure sinks.
pub(crate) struct PageEventHandlerOperations {
    pub(crate) frame: Rc<FrameManagerState>,
    pub(crate) keyboard_event_manager:
        crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerFrameOwner,
    /// The failure sink of the frame's pointer-stream leaves
    /// (popup light dismiss and interest-for).
    pub(crate) pointer_errors: InputErrors,
    /// The failure sink of the leaves the frame has no owner for
    /// (`LocalFrameEventDispatch::MissingSourceLeaf`).
    pub(crate) gesture_targeting: InputErrors,
}

impl PageEventHandlerOperations {
    pub(crate) fn new(identity: Rc<()>) -> Self {
        Self {
            frame: Rc::new(FrameManagerState {
                identity: identity.clone(),
                errors: InputErrors::default(),
            }),
            keyboard_event_manager:
                crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerFrameOwner::new(
                    identity,
                ),
            pointer_errors: InputErrors::default(),
            gesture_targeting: InputErrors::default(),
        }
    }
}

/// Drains every member's failure of the input that just ended; all are
/// drained even after one has failed.
pub(crate) fn EventHandlerManagersFinish(
    operations: &PageEventHandlerOperations,
) -> Result<(), InteractionError> {
    let shared = operations.frame.errors.Finish();
    let pointer = operations.pointer_errors.Finish();
    let targeting = operations.gesture_targeting.Finish();
    let keyboard = operations.keyboard_event_manager.Finish();
    shared
        .and(pointer)
        .and(targeting)
        .map_err(|error| InteractionError::SourceInput(error.to_string()))?;
    keyboard.map_err(|error| InteractionError::SourceInput(error.into()))
}
