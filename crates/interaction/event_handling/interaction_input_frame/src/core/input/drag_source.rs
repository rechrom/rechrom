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

/// The local root lends its turn for WebFrameWidgetImpl::DragSourceEndedAt.
pub struct DragSourceEnd<'a, 'scope> {
    pub turn: &'a dyn super::event_handler::EventHandlerTurn<'scope>,
    pub local_root: &'a std::rc::Rc<()>,
    pub event: &'a WebMouseEvent,
    pub operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
}

// Kept: DragSourceEngine handles mouse, pen and gesture drags (mouse_event_manager.cc:924-1019)
// and finishes the same operation in web_frame_widget_impl.cc:752-791.
pub trait IDragSourceEngine {
    fn EndDrag(&self, input: DragSourceEnd<'_, '_>);
    fn HandleInput(&self, input: &DragSourceInput<'_>) -> DragHandlingResult;
}
