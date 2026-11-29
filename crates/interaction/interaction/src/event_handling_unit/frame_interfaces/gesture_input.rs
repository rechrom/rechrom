//! Call-scoped GestureManager ports over the existing pointer/selection owners.
//! Targeting follows EventHandler.cc; no resident Layout loan crosses script.
pub mod event_handler_managers;
use super::pointer_input::{PagePointerContext, PointerInputError};
use super::*;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::hit_testing_unit::pointer_hit_test::PointerHitResult;
use crate::core::input::{
    gesture_manager::{GestureEventWithHitTestResults, GesturePointer},
    mouse_event_manager::DragHandlingResult,
    pointer_event_manager::{PointerEventManager, PointerMouseManager},
};
use interaction_event_dispatch::core::{
    events::pointer_event_factory::PointerTargetRef,
    input::event_handling_util::WebInputEventResult,
};
use interaction_input::public::common::input::web_gesture_event::WebGestureEvent;

/// GestureManager's hit-test result (core `FrameGestureHit`) over this
/// frame's resolution.
pub(crate) type PageGestureHit = crate::core::input::event_handler_managers::FrameGestureHit;
/// The frame's resolution of a gesture HitTestResult: its nodes as the
/// frame Document's EventTargets and its scrollbar's gesture handling.
pub(crate) struct PageGestureHitFrame {
    pub(crate) targets: Rc<DomEventTargets>,
    pub(crate) controls: Rc<PagePointerScrollControlOwners>,
    pub(crate) error: Rc<RefCell<Option<PointerInputError>>>,
}
impl crate::core::input::event_handler_managers::GestureHitFrame for PageGestureHitFrame {
    fn EventTarget(
        &self,
        node: Option<&interaction_hit_testing::core::layout::hit_test_result::NodeRef>,
    ) -> Option<EventTargetRef> {
        // A node of another frame's Document (a root-frame retargeted
        // HitTestResultAtLocation) resolves to no target of this frame, as
        // LocalFrameDOMDispatch::EventTargetForNode does.
        let node = node?;
        if !Rc::ptr_eq(node.DocumentOwner(), &self.targets.DocumentOwner()) {
            return None;
        }
        self.targets.ResolveTarget(node.DOMNodeId()?)
    }
    fn HandleScrollbarGestureTapOrPress(
        &self,
        result: &PointerHitResult,
        event: &WebGestureEvent,
    ) -> bool {
        let Some(owner) = result
            .GetScrollbar()
            .and_then(|s| s.NativeScrollbarOwner())
            .cloned()
        else {
            return false;
        };
        match self.controls.HandleGestureTapOrPress(owner, event) {
            Ok(handled) => handled,
            Err(_) => {
                self.error
                    .borrow_mut()
                    .get_or_insert(PointerInputError::SourceLeaf(
                        "Scrollbar::HandleGestureTapOrPress",
                    ));
                false
            }
        }
    }
}
struct Context<'scope, 'call, 'listener, 'frame> {
    pointer: &'scope PagePointerContext<'call, 'listener, 'frame>,
    errors: Rc<RefCell<Option<PointerInputError>>>,
}
struct PointerBorrow<'a>(&'a PointerEventManager<'a>);
impl GesturePointer for PointerBorrow<'_> {
    fn PrimaryPointerdownCanceled(&self, id: u32) -> bool {
        self.0.PrimaryPointerdownCanceled(id)
    }
    fn GetPointerIdForTouchGesture(&self, id: u32) -> i32 {
        self.0.GetPointerIdForTouchGesture(id)
    }
    fn GetPointerDownTarget(&self, id: i32) -> Option<PointerTargetRef> {
        self.0.GetPointerDownTarget(id)
    }
    fn GetPointerUpTarget(&self, id: i32) -> Option<PointerTargetRef> {
        self.0.GetPointerUpTarget(id)
    }
    fn RemovePointerTargets(&self, id: i32) {
        self.0.RemovePointerTargets(id);
    }
}
impl crate::core::input::event_handler_managers::GestureMouseFrame for Context<'_, '_, '_, '_> {
    fn SetElementUnderMouseAndDispatchMouseEvent(
        &self,
        node: Option<EventTargetRef>,
        kind: &str,
        event: &WebMouseEvent,
        down: Option<PointerTargetRef>,
        up: Option<PointerTargetRef>,
    ) -> WebInputEventResult {
        PointerMouseManager::SetElementUnderMouse(self.pointer, node.clone(), event);
        if kind == "click" {
            PointerMouseManager::DispatchMouseClickIfNeeded(
                self.pointer,
                node,
                None,
                event,
                event.pointer_properties.id,
                crate::core::input::mouse_event_manager::PointerTypeName(
                    event.pointer_properties.pointer_type,
                ),
                down,
                up,
            );
            return self
                .pointer
                .result
                .get()
                .map_or(WebInputEventResult::kNotHandled, |result| {
                    if result.default_prevented {
                        WebInputEventResult::kHandledApplication
                    } else {
                        WebInputEventResult::kNotHandled
                    }
                });
        }
        let last = self
            .pointer
            .owners
            .mouse
            .LastKnownMousePositionInRootFrame();
        PointerMouseManager::DispatchMouseEvent(self.pointer, node, kind, event, &last).1
    }
    fn HandleDragDropIfPossible(
        &self,
        event: &GestureEventWithHitTestResults<PageGestureHit>,
        pointer_id: i32,
    ) -> DragHandlingResult {
        match super::mouse_drag::HandleTouchDrag(
            self.pointer.dispatcher,
            self.pointer.owners,
            self.pointer.geometry.clone(),
            self.pointer.controls.clone(),
            event,
            pointer_id,
        ) {
            Ok(result) => result,
            Err(error) => {
                self.pointer.Fault(error);
                DragHandlingResult::kNotHandled
            }
        }
    }
}
