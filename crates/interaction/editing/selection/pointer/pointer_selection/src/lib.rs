//! Blink core/editing/selection_controller.cc:72-136,417-826,951-1356,1430-1489.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Mouse and gesture calls share the state owned by the frame's event handler.

#![allow(non_snake_case)]

pub mod controller;
mod gesture;

use controller::SelectionController;
pub use interaction_editing_core::core::editing::{
    frame_selection_positions::PointerHitResult,
    selection_controller::{
        MouseEventWithSelectionHit, SelectionContextMenuEvent, SelectionControllerState,
    },
};
use interaction_editing_core::core::editing::{
    local_frame_selection::FrameSelectionValue, selection_controller::SelectionState,
};
pub use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
pub use pointer_selection_commit::{
    IPointerSelectionCommitEngine, PointerSelectionCommit, PointerSelectionCommitEngine,
    SetSelectionOptions,
};
pub use pointer_selection_frame::{
    CanStartSelectionForTarget, FrameFlatSelection, FrameMouseSelection, MouseSelectionError,
    MouseSelectionSettings, SelectionControllerServices,
};

// Kept: the page selects one pointer policy. Event handling lends the live
// frame and original hit only during a synchronous mouse or gesture call.
pub trait IPointerSelectionEngine {
    fn InitializeSelectionState(&self, frame: &FrameMouseSelection<'_>);
    /// FrameSelection can change without a pointer hit or input dispatch.
    fn NotifySelectionChanged(&self, state: &SelectionControllerState, value: &FrameSelectionValue);
    fn HasExtendedSelection(&self, frame: &FrameMouseSelection<'_>) -> bool;
    fn HandleMousePressEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    ) -> bool;
    fn HandleMouseDraggedEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        mouse_down: (f64, f64),
    ) -> WebInputEventResult;
    fn HandleMouseReleaseEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        drag_start: (f64, f64),
    ) -> bool;
    fn UpdateSelectionForMouseDragInRootFrame(
        &self,
        frame: &FrameMouseSelection<'_>,
        root_position: (f64, f64),
        has_content_layout: bool,
    );
    fn PassMousePressEventToSubframe(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    );
    fn UpdateSelectionForContextMenuEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: SelectionContextMenuEvent,
        hit: &PointerHitResult,
        position: (f64, f64),
    );
    fn HandleGestureLongPress(
        &self,
        frame: &FrameMouseSelection<'_>,
        hit: &PointerHitResult,
        long_press_link_select_text: bool,
    ) -> bool;
    fn HandleGestureTwoFingerTap(&self, frame: &FrameMouseSelection<'_>, hit: &PointerHitResult);
}

pub use pointer_selection_range::{
    EventTargetRef, FrameSelectionPosition, IPointerSelectionRangeEngine,
    PointerSelectionExpansion, PointerSelectionExtension, PointerSelectionRangeEngine,
};

pub struct PointerSelectionEngine {
    ranges: Box<dyn IPointerSelectionRangeEngine>,
    commit: Box<dyn IPointerSelectionCommitEngine>,
}

impl PointerSelectionEngine {
    pub fn new(
        ranges: Box<dyn IPointerSelectionRangeEngine>,
        commit: Box<dyn IPointerSelectionCommitEngine>,
    ) -> Self {
        Self { ranges, commit }
    }
}

impl Default for PointerSelectionEngine {
    fn default() -> Self {
        Self::new(
            Box::new(PointerSelectionRangeEngine),
            Box::new(PointerSelectionCommitEngine),
        )
    }
}

impl IPointerSelectionEngine for PointerSelectionEngine {
    fn InitializeSelectionState(&self, frame: &FrameMouseSelection<'_>) {
        SelectionController::new(frame, self).InitializeSelectionState()
    }
    // selection_controller.cc:1471-1489 and frame_selection.cc:1180-1182.
    // A drag that collapses the selection must stop extending on the next step.
    fn NotifySelectionChanged(
        &self,
        state: &SelectionControllerState,
        value: &FrameSelectionValue,
    ) {
        state.gesture_state.selection_state.set(match value.0 {
            None => SelectionState::kHaveNotStartedSelection,
            Some(selection) if selection.anchor == selection.focus => SelectionState::kPlacedCaret,
            Some(_) => SelectionState::kExtendedSelection,
        });
    }
    fn HasExtendedSelection(&self, frame: &FrameMouseSelection<'_>) -> bool {
        SelectionController::new(frame, self).HasExtendedSelection()
    }
    fn HandleMousePressEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    ) -> bool {
        SelectionController::new(frame, self).HandleMousePressEvent(event, frame)
    }
    fn HandleMouseDraggedEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        mouse_down: (f64, f64),
    ) -> WebInputEventResult {
        SelectionController::new(frame, self).HandleMouseDraggedEvent(event, mouse_down, frame)
    }
    fn HandleMouseReleaseEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
        drag_start: (f64, f64),
    ) -> bool {
        SelectionController::new(frame, self).HandleMouseReleaseEvent(event, drag_start, frame)
    }
    fn UpdateSelectionForMouseDragInRootFrame(
        &self,
        frame: &FrameMouseSelection<'_>,
        root_position: (f64, f64),
        has_content_layout: bool,
    ) {
        SelectionController::new(frame, self).UpdateSelectionForMouseDragInRootFrame(
            root_position,
            has_content_layout,
            frame,
        )
    }
    fn PassMousePressEventToSubframe(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: &MouseEventWithSelectionHit<'_>,
    ) {
        SelectionController::new(frame, self).PassMousePressEventToSubframe(event, frame)
    }
    fn UpdateSelectionForContextMenuEvent(
        &self,
        frame: &FrameMouseSelection<'_>,
        event: SelectionContextMenuEvent,
        hit: &PointerHitResult,
        position: (f64, f64),
    ) {
        SelectionController::new(frame, self)
            .UpdateSelectionForContextMenuEvent(event, hit, position, frame);
    }
    fn HandleGestureLongPress(
        &self,
        frame: &FrameMouseSelection<'_>,
        hit: &PointerHitResult,
        long_press_link_select_text: bool,
    ) -> bool {
        SelectionController::new(frame, self).HandleGestureLongPress(
            hit,
            long_press_link_select_text,
            frame,
        )
    }
    fn HandleGestureTwoFingerTap(&self, frame: &FrameMouseSelection<'_>, hit: &PointerHitResult) {
        SelectionController::new(frame, self).HandleGestureTwoFingerTap(hit, frame)
    }
}
