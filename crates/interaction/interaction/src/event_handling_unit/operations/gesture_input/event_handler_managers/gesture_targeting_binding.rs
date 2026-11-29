//! EventHandler gesture targeting leaves over the canonical per-frame owners.
//! Source: event_handler.cc:1826-1868,1875-2026,2146-2182.
//! EventHandler retains routing/order; the touch-adjustment candidate is the
//! PointerEventManager frame's (`PagePointerContext`).
use super::*;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameRegistry;
use crate::core::input::event_handler::gesture::UnboundedGestureTarget;
use foundation::gfx;

/// EventHandler's gesture-targeting leaves for one frame, constructed once
/// with its EventHandler members; each call binds the input's turn.
#[derive(Default)]
pub struct PageGestureTargetingOperations {
    errors: InputErrors,
}
impl PageGestureTargetingOperations {
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.errors.Finish()
    }
    pub fn SubframeForActiveUnboundedElement<'scope>(
        &self,
        _: &dyn PageEventHandlerFrameRegistry<'scope>,
        _: gfx::PointF,
    ) -> Option<UnboundedGestureTarget<'scope>> {
        // This source branch has no owner when the source runtime feature is
        // disabled. If enabled, expose the missing live overlay connection.
        if foundation::RuntimeEnabledFeatures::UnboundedElementEnabled() {
            self.errors.Fault(PointerInputError::SourceLeaf(
                "EventHandler::GetTargetSubframeForActiveUnboundedElement",
            ));
        }
        None
    }
}
