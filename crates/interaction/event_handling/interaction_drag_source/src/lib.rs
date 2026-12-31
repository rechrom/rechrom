//! MouseEventManager::HandleDrag and TryStartDrag, mouse_event_manager.cc:924-1092.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::{
        web_mouse_event::WebMouseEvent,
        web_pointer_properties::{PointF, PointerType},
    },
};

// Source: mouse_event_manager.h:30-39
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragHandlingResult {
    kNotHandled,
    kHandledDragNotStarted,
    kHandledDragStarted,
}

// Source: mouse_event_manager.h:196-207
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DragAndDropToolType {
    kUnknown = 0,
    kMouse = 1,
    kFinger = 2,
    kStylusViaGesture = 3,
    kStylusViaButton = 4,
}
// Source: mouse_event_manager.h:205
impl DragAndDropToolType {
    pub const kMaxValue: Self = Self::kStylusViaButton;
}

/// Mouse and gesture drags share the same dispatch, with the original
/// press in local frame coordinates and the current event in root space.
pub struct DragSourceInput<'a> {
    pub event: &'a WebMouseEvent,
    pub initiator: DragAndDropToolType,
    pub origin: PointF,
    pub pressed_at: TimeTicks,
    pub text_drag_delay: std::time::Duration,
    pub threshold: u32,
    pub suppress_pointer_stream: bool,
    pub frame: &'a dyn IDragSourceFrame,
}

// Kept: per-call frame effects for MouseEventManager (mouse_event_manager.cc:924-1092).
// Mouse press state, DragController, and the writable transfer stay with their owners.
pub trait IDragSourceFrame {
    fn MayStartDrag(&self) -> bool;
    fn StopTrackingDrag(&self);
    fn MaySelectOrAutoscroll(&self) -> bool;
    fn ResolveSource(&self, origin: PointF, delayed: bool) -> bool;
    fn ResetSource(&self);
    fn LocalPosition(&self, root: PointF) -> Option<PointF>;
    fn ClearTransfer(&self);
    fn PrepareTransfer(&self, origin: PointF, current: PointF) -> bool;
    fn DispatchDragStart(&self) -> bool;
    fn HasLiveSource(&self) -> bool;
    fn IsPasswordSelection(&self) -> bool;
    fn ProtectTransfer(&self);
    fn StartSystemDrag(&self, event: &WebMouseEvent, origin: PointF) -> bool;
    fn DispatchDragEnd(&self, event: &WebMouseEvent);
    fn DragStarted(
        &self,
        initiator: DragAndDropToolType,
        interrupt: Option<PointerType>,
        at: TimeTicks,
    );
}

// Kept: replaceable mouse, pen and gesture drag initiation (mouse_event_manager.cc:924-1019).
pub trait IDragSourceEngine {
    fn HandleInput(&self, input: &DragSourceInput<'_>) -> DragHandlingResult;
}

pub struct DragSourceEngine;

impl IDragSourceEngine for DragSourceEngine {
    fn HandleInput(&self, input: &DragSourceInput<'_>) -> DragHandlingResult {
        use DragAndDropToolType::*;
        use DragHandlingResult::*;
        let frame = input.frame;
        let button = matches!(input.initiator, kMouse | kStylusViaButton);
        if frame.MayStartDrag() {
            let elapsed = input
                .event
                .TimeStamp()
                .ToInternalValue()
                .saturating_sub(input.pressed_at.ToInternalValue());
            let delay = i64::try_from(input.text_drag_delay.as_micros()).unwrap_or(i64::MAX);
            if !frame.ResolveSource(input.origin, elapsed < delay) {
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
        if button && !current.is_some_and(|point| input.ThresholdExceeded(point)) {
            // Keep tracking the press so the next move can cross the threshold.
            frame.ResetSource();
            return kHandledDragNotStarted;
        }
        let started = current.is_some_and(|point| input.TryStartDrag(point));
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

impl DragSourceInput<'_> {
    // mouse_event_manager.cc:1232-1246 uses the per-axis distance.
    fn ThresholdExceeded(&self, point: PointF) -> bool {
        (point.x() as i32).abs_diff(self.origin.x() as i32) >= self.threshold
            || (point.y() as i32).abs_diff(self.origin.y() as i32) >= self.threshold
    }

    fn TryStartDrag(&self, current: PointF) -> bool {
        let frame = self.frame;
        frame.ClearTransfer();
        if !frame.PrepareTransfer(self.origin, current) || !frame.DispatchDragStart() {
            return false;
        }
        // The listener may have removed the source or navigated the page.
        if !frame.HasLiveSource() || frame.IsPasswordSelection() {
            return false;
        }
        frame.ProtectTransfer();
        if frame.StartSystemDrag(self.event, self.origin) {
            return true;
        }
        frame.DispatchDragEnd(self.event);
        false
    }
}
