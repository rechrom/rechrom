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
// The drop target port is the local root's FrameDragTarget
// (mouse_drag_frame.rs): its frame, Document, hit test, autoscroll and drag
// event dispatch.
use super::mouse_drag_frame::FrameDragTarget;
impl EventHandlerDragState {
    pub fn Clear(&self) {
        self.target.borrow_mut().take();
        self.only_drag_over.set(false);
    }
    pub fn UpdateDragAndDrop(
        &self,
        port: &FrameDragTarget<'_, '_>,
        event: &WebMouseEvent,
        data: &Rc<DataTransfer>,
    ) -> WebInputEventResult {
        use WebInputEventResult::kNotHandled;
        if !port.HasView() {
            return kNotHandled;
        }
        let target = port
            .HitTestInnerElement(event)
            .and_then(|element| DragTargetOutOfUserAgentShadow(&port.GetDocument(), &element));
        port.UpdateAutoscroll(target.as_ref(), event);
        let old = self.target.borrow().clone();
        let same = match (&old, &target) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let mut result = kNotHandled;
        if !same {
            if let Some(target) = &target {
                port.DispatchSourceDrag(event);
                result = port.DispatchDrag("dragenter", target, old.as_ref(), event, data);
            }
            if let Some(old) = &old {
                port.DispatchDrag("dragleave", old, target.as_ref(), event, data);
            }
            if target.is_some() {
                self.only_drag_over.set(true);
            }
        } else if let Some(target) = &target {
            if !self.only_drag_over.get() {
                port.DispatchSourceDrag(event);
            }
            result = port.DispatchDrag("dragover", target, None, event, data);
            self.only_drag_over.set(false);
        }
        self.target.replace(target);
        result
    }
    pub fn CancelDragAndDrop(
        &self,
        port: &FrameDragTarget<'_, '_>,
        event: &WebMouseEvent,
        data: &Rc<DataTransfer>,
    ) {
        let target = self.target.borrow().clone();
        if let Some(target) = target {
            port.DispatchSourceDrag(event);
            port.DispatchDrag("dragleave", &target, None, event, data);
        }
        port.ClearDragState();
        self.Clear();
    }
    pub fn PerformDragAndDrop(
        &self,
        port: &FrameDragTarget<'_, '_>,
        event: &WebMouseEvent,
        data: &Rc<DataTransfer>,
    ) -> WebInputEventResult {
        let target = self.target.borrow().clone();
        let result = target.map_or(WebInputEventResult::kNotHandled, |target| {
            port.DispatchDrag("drop", &target, None, event, data)
        });
        port.ClearDragState();
        self.Clear();
        result
    }
}
