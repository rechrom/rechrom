//! The failure sink of EventHandler's gesture-targeting leaves
//! (event_handler.cc:1826-2182), which the frame's dispatcher records a
//! missing source leaf in (`LocalFrameEventDispatch::MissingSourceLeaf`).
use super::*;

/// Constructed once with the frame's EventHandler members; drained at each
/// input's end.
#[derive(Default)]
pub struct PageGestureTargetingOperations {
    errors: InputErrors,
}
impl PageGestureTargetingOperations {
    pub(crate) fn Fault(&self, leaf: &'static str) {
        self.errors.Fault(PointerInputError::SourceLeaf(leaf));
    }
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.errors.Finish()
    }
}
