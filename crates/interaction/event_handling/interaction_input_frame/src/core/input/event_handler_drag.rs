//! Blink drag target event ordering. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]
//! EventHandler's target drag transaction, event_handler.cc:1376-1520.
//! Call-scoped ports dispatch against canonical DOM identities; no borrows of
//! retained state survive author callbacks.
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer, dom::events::event::EventTargetRef,
    dom::events::node_event_targets::DomEventTargets,
    input::event_handling_util::WebInputEventResult,
};
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[derive(Default)]
pub struct EventHandlerDragState {
    target: RefCell<Option<EventTargetRef>>,
    only_drag_over: Cell<bool>,
}
impl EventHandlerDragState {
    pub fn OnlyDragOver(&self) -> bool {
        self.only_drag_over.get()
    }
    pub fn SetOnlyDragOver(&self, value: bool) {
        self.only_drag_over.set(value);
    }
    pub fn Clear(&self) {
        self.target.borrow_mut().take();
        self.only_drag_over.set(false);
    }
    pub fn Target(&self) -> Option<EventTargetRef> {
        self.target.borrow().clone()
    }
    pub fn SetTarget(&self, target: Option<EventTargetRef>) {
        self.target.replace(target);
    }
}

// Kept: EventHandler's frame operations in event_handler.cc:1376-1523.
// Each local frame lends hit testing, scrolling and dispatch for one call.
pub trait IDragTargetFrame {
    fn HasView(&self) -> bool;
    fn GetDocument(&self) -> Rc<DomEventTargets>;
    fn HitTestInnerElement(&self, event: &WebMouseEvent) -> Option<EventTargetRef>;
    fn UpdateAutoscroll(&self, target: Option<&EventTargetRef>, event: &WebMouseEvent);
    /// None means a local DOM target. A child may return kNotHandled,
    /// which must not cause a second dispatch to the frame owner.
    fn DispatchToLocalFrame(
        &self,
        target: &EventTargetRef,
        input: &DragTargetInput<'_>,
    ) -> Option<WebInputEventResult>;
    fn DispatchSourceDrag(&self, event: &WebMouseEvent);
    fn DispatchDrag(
        &self,
        kind: &str,
        target: &EventTargetRef,
        related: Option<&EventTargetRef>,
        event: &WebMouseEvent,
        data: &Rc<DataTransfer>,
    ) -> WebInputEventResult;
    fn ClearDragState(&self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragTargetPhase {
    Update,
    Cancel,
    Drop,
}

pub struct DragTargetInput<'a> {
    pub phase: DragTargetPhase,
    pub state: &'a EventHandlerDragState,
    pub frame: &'a dyn IDragTargetFrame,
    pub event: &'a WebMouseEvent,
    pub data: &'a Rc<DataTransfer>,
}
