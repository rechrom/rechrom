//! MouseEventManager::HandleDrag and TryStartDrag, mouse_event_manager.cc:924-1092.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use interaction_input::public::common::input::web_pointer_properties::{PointF, PointerType};
pub use interaction_input_frame::core::input::drag_source::{
    DragAndDropToolType, DragHandlingResult, DragSourceEnd, DragSourceFrame, DragSourceInput,
    IDragSourceEngine,
};

pub struct DragSourceEngine;

impl IDragSourceEngine for DragSourceEngine {
    // web_frame_widget_impl.cc:752-791. Complete dispatch before clearing Page state.
    fn EndDrag(&self, input: DragSourceEnd<'_, '_>) {
        let DragSourceEnd {
            turn,
            local_root,
            event,
            operation,
        } = input;
        turn.Frame(local_root)
            .Handler()
            .DragSourceEndedAt(turn, event, operation);
        turn.Dispatcher(local_root)
            .GetPage()
            .GetDragController()
            .DragEnded();
    }

    fn HandleInput(&self, input: &DragSourceInput<'_, '_>) -> DragHandlingResult {
        use DragAndDropToolType::*;
        use DragHandlingResult::*;
        let frame = &input.frame;
        let button = matches!(input.initiator, kMouse | kStylusViaButton);
        if frame.MayStartDrag() {
            let elapsed = input
                .event
                .TimeStamp()
                .ToInternalValue()
                .saturating_sub(input.pressed_at.ToInternalValue());
            let delay = i64::try_from(input.text_drag_delay.as_micros()).unwrap_or(i64::MAX);
            if !self.ResolveSource(frame, input.origin, elapsed < delay) {
                frame.StopTrackingDrag();
            }
        }
        if !frame.MayStartDrag() {
            return if button && !frame.MaySelectOrAutoscroll() {
                kHandledDragNotStarted
            } else {
                kNotHandled
            };
        }

        let current = frame.LocalPosition(input.event.PositionInRootFrame());
        if button && !current.is_some_and(|point| self.ThresholdExceeded(input, point)) {
            // Keep tracking the press so the next move can cross the threshold.
            frame.ResetSource();
            return kHandledDragNotStarted;
        }
        let started = current.is_some_and(|point| self.TryStartDrag(input, point));
        if started {
            let interrupt = if input.suppress_pointer_stream {
                Some(match input.initiator {
                    kMouse => PointerType::kMouse,
                    kFinger => PointerType::kTouch,
                    _ => PointerType::kPen,
                })
            } else {
                button.then_some(PointerType::kMouse)
            };
            frame.DragStarted(input.initiator, interrupt, input.event.TimeStamp());
        } else {
            frame.ClearTransfer();
            frame.ResetSource();
        }
        frame.StopTrackingDrag();
        if started {
            kHandledDragStarted
        } else {
            kHandledDragNotStarted
        }
    }
}

impl DragSourceEngine {
    // mouse_event_manager.cc:1232-1246 uses the per-axis distance.
    fn ThresholdExceeded(&self, input: &DragSourceInput<'_, '_>, point: PointF) -> bool {
        (point.x() as i32).abs_diff(input.origin.x() as i32) >= input.threshold
            || (point.y() as i32).abs_diff(input.origin.y() as i32) >= input.threshold
    }

    // mouse_event_manager.cc:936-950. Resolve against the original press
    // before checking the movement threshold, including delayed text drags.
    fn ResolveSource(&self, frame: &DragSourceFrame<'_, '_>, origin: PointF, delayed: bool) -> bool {
        if let Some(node) = frame.HitTestMouseDownReadOnly(origin) {
            let source = frame.DraggableNode(&node, origin, delayed);
            frame.SetSource(source.as_ref());
        } else {
            frame.ResetSource();
        }
        frame.HasSource()
    }

    // mouse_event_manager.cc:1021-1092. The Page owns the transfer. Re-read
    // the live source after dispatch, which may detach the frame or navigate.
    fn TryStartDrag(&self, input: &DragSourceInput<'_, '_>, current: PointF) -> bool {
        let frame = &input.frame;
        frame.ClearTransfer();
        frame.CreateWritableTransfer();
        if !frame.PopulateTransfer(input.origin, current) {
            return false;
        }
        if !frame.DispatchDragStart() || !frame.HasLiveSource() {
            return false;
        }
        if frame.IsPasswordSelection() {
            return false;
        }
        frame.ProtectTransfer();
        if frame.StartSystemDrag(input.event, input.origin) {
            return true;
        }
        frame.DispatchDragEnd(input.event);
        false
    }
}
