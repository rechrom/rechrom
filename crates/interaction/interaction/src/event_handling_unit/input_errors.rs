//! The input failures of the frame's EventHandler members. A frame leaf the
//! Page cannot answer records its first failure in the frame's sink; the
//! input's turn drains every sink at the input's end
//! (`event_handler_binding::EventHandlerManagersFinish`), so the next input
//! starts unfailed.
use std::cell::{Cell, RefCell};

#[derive(Debug)]
pub enum PointerInputError {
    MissingGeometry,
    MissingScrollControls,
    Geometry(crate::hit_testing_unit::pointer_hit_test::PointerGeometryError),
    PointQuery(interaction_hit_testing::resident::ResidentCursorGeometryError),
    DOM(interaction_default::default_actions_unit::popup_lifecycle::PointerDomError),
    Conversion(crate::input_event::WebInputConversionError),
    DetachedTarget,
    LocalFrameRouting,
    SourceLeaf(&'static str),
    GestureSelection(String),
    DragImage(String),
}
impl std::fmt::Display for PointerInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PointerInputError {}

/// One member's input failure sink. The first failure of an input is kept
/// and later calls of the same input return their rejected value; the turn
/// drains it at the input's end, so the next input starts unfailed.
#[derive(Default)]
pub(crate) struct InputErrors {
    failed: Cell<bool>,
    error: RefCell<Option<PointerInputError>>,
}
impl InputErrors {
    pub(crate) fn Fault(&self, error: PointerInputError) {
        if !self.failed.replace(true) {
            *self.error.borrow_mut() = Some(error);
        }
    }
    pub(crate) fn Failed(&self) -> bool {
        self.failed.get()
    }
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.failed.set(false);
        self.error.borrow_mut().take().map_or(Ok(()), Err)
    }
}
