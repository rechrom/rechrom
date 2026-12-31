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
/// The drag target out of its user-agent shadow trees, as
/// HitTestResult::SetToShadowHostIfInUAShadowRoot (hit_test_result.cc:
/// 282-302) does for the hit's node; author shadow roots keep their
/// ownership.
fn DragTargetOutOfUserAgentShadow(
    document: &DomEventTargets,
    element: &EventTargetRef,
) -> Option<EventTargetRef> {
    document.RelatedNode(element, |d, mut node| {
        while let Some(root) = d.ContainingShadowRoot(node) {
            if d.ShadowRootMode(root)
                != Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
            {
                break;
            }
            node = d.OwnerShadowHost(node)?;
        }
        Some(node)
    })
}
#[derive(Default)]
pub struct EventHandlerDragState {
    target: RefCell<Option<EventTargetRef>>,
    only_drag_over: Cell<bool>,
}
impl EventHandlerDragState {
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

// Kept: the replaceable target side of EventHandler::UpdateDragAndDrop,
// CancelDragAndDrop and PerformDragAndDrop (event_handler.cc:1376-1523).
pub trait IDragTargetEngine {
    fn HandleInput(&self, input: &DragTargetInput<'_>) -> WebInputEventResult;
}

pub struct DragTargetEngine;
impl IDragTargetEngine for DragTargetEngine {
    fn HandleInput(&self, input: &DragTargetInput<'_>) -> WebInputEventResult {
        let port = input.frame;
        let state = input.state;
        let event = input.event;
        let data = input.data;
        match input.phase {
            DragTargetPhase::Update => self.UpdateDragAndDrop(input),
            DragTargetPhase::Cancel | DragTargetPhase::Drop => {
                let target = state.Target();
                let result = target.map_or(WebInputEventResult::kNotHandled, |target| {
                    if let Some(result) = port.DispatchToLocalFrame(&target, input) {
                        return result;
                    }
                    if input.phase == DragTargetPhase::Cancel {
                        port.DispatchSourceDrag(event);
                        port.DispatchDrag("dragleave", &target, None, event, data);
                        WebInputEventResult::kNotHandled
                    } else {
                        port.DispatchDrag("drop", &target, None, event, data)
                    }
                });
                port.ClearDragState();
                state.Clear();
                result
            }
        }
    }
}
impl DragTargetEngine {
    fn UpdateDragAndDrop(&self, input: &DragTargetInput<'_>) -> WebInputEventResult {
        let (port, state, event, data) = (input.frame, input.state, input.event, input.data);
        use WebInputEventResult::kNotHandled;
        if !port.HasView() {
            return kNotHandled;
        }
        let target = port
            .HitTestInnerElement(event)
            .and_then(|element| DragTargetOutOfUserAgentShadow(&port.GetDocument(), &element));
        port.UpdateAutoscroll(target.as_ref(), event);
        let old = state.Target();
        let same = match (&old, &target) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let mut result = kNotHandled;
        if !same {
            // event_handler.cc:1416-1454. Enter the new target first.
            // The old child still needs the *update* at the new coordinates
            // to hit-test the exit and deliver its own dragleave.
            if let Some(target) = &target {
                result = port.DispatchToLocalFrame(target, input).unwrap_or_else(|| {
                    port.DispatchSourceDrag(event);
                    port.DispatchDrag("dragenter", target, old.as_ref(), event, data)
                });
            }
            if let Some(old) = &old {
                if let Some(child_result) = port.DispatchToLocalFrame(old, input) {
                    result = child_result;
                } else {
                    port.DispatchDrag("dragleave", old, target.as_ref(), event, data);
                }
            }
            if target.is_some() {
                state.only_drag_over.set(true);
            }
        } else if let Some(target) = &target {
            result = port.DispatchToLocalFrame(target, input).unwrap_or_else(|| {
                if !state.only_drag_over.get() {
                    port.DispatchSourceDrag(event);
                }
                let result = port.DispatchDrag("dragover", target, None, event, data);
                state.only_drag_over.set(false);
                result
            });
        }
        state.SetTarget(target);
        result
    }
}
