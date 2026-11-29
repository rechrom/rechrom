//! Call-scoped GestureManager ports over the existing pointer/selection owners.
//! Targeting follows EventHandler.cc; no resident Layout loan crosses script.
pub mod event_handler_managers;
use super::pointer_input::{PagePointerContext, PointerInputError};
use super::*;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::hit_testing_unit::pointer_hit_test::PointerHitResult;
use crate::core::input::{
    gesture_manager::{
        GestureEventWithHitTestResults, GestureHitResult, GestureMouse, GesturePointer,
    },
    mouse_event_manager::{DragHandlingResult, MouseClickDispatchPort},
    pointer_event_manager::{
        PointerEventEnvironment, PointerEventManager, PointerMouseManager,
    },
};
use interaction_event_dispatch::core::{
    events::pointer_event_factory::PointerTargetRef,
    input::event_handling_util::WebInputEventResult,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation,
};
use interaction_input::{
    public::common::input::{
        web_gesture_event::WebGestureEvent,
        web_input_event::{Type, WebInputEvent},
        web_pointer_properties::{Button, PointerType},
    },
};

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
impl crate::core::input::event_handler_managers::GestureFrameHost for Context<'_, '_, '_, '_> {
    // Source: gesture_manager.cc:439-441: AnnotationAgentImpl::
    // IsOverAnnotation(current_hit_test) == kSharedHighlight
    // (annotation_agent_impl.cc), the same marker query SelectionController's
    // geometry answers for the frame's Document.
    fn IsOverSharedHighlight(&self, hit: &PageGestureHit) -> bool {
        use interaction_editing::core::editing::{
            selection_controller::SelectionGeometry, selection_hit_test::MarkerAnnotationType,
        };
        let services = super::mouse_selection_services::PageMouseSelectionServicesOwner::new(
            self.pointer.dispatcher,
            self.pointer.owners,
            self.pointer.geometry.clone(),
            self.pointer.controls.clone(),
        );
        let selection = super::mouse_selection_services::PageMouseSelection(
            self.pointer.dispatcher,
            self.pointer.geometry.clone(),
            &services,
        );
        let annotation = SelectionGeometry::AnnotationAtHit(selection.as_ref(), &hit.result);
        if let Some(error) = selection.TakeError() {
            self.pointer
                .Fault(PointerInputError::GestureSelection(format!("{error:?}")));
            return false;
        }
        annotation == Some(MarkerAnnotationType::SharedHighlight)
    }
    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: &EventRef,
    ) -> NativeDispatchEventResult {
        self.pointer.DispatchCanonical(target, event.clone())
    }
    fn NotifyUserActivation(&self, _: Option<&EventTargetRef>) {
        PointerEventEnvironment::NotifyUserActivation(
            self.pointer,
            &self.pointer.owners.pointer_frame.identity,
        );
    }
    fn CommonAncestorForClick(
        &self,
        a: &EventTargetRef,
        b: &EventTargetRef,
    ) -> Option<EventTargetRef> {
        MouseClickDispatchPort::CommonAncestorForClick(&self.pointer.MouseDispatch(), a, b)
    }
    fn ClientCoordinates(&self, event: &WebMouseEvent) -> (f64, f64) {
        let window = self.pointer.dispatcher.targets.WindowView();
        let coordinates = self.pointer.dispatcher.MouseCoordinateContext();
        let mut initializer =
            interaction_event_dispatch::core::events::mouse_event_init::MouseEventInit::default();
        interaction_event_dispatch::core::events::mouse_event::MouseEvent::SetCoordinatesFromWebPointerProperties(
            &event.pointer_properties,Some(&window),coordinates.views.as_deref(),&mut initializer);
        (initializer.client_x, initializer.client_y)
    }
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
impl GestureMouse<PageGestureHit> for Context<'_, '_, '_, '_> {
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
    fn SetMouseDownElement(&self, node: Option<EventTargetRef>) {
        self.pointer.owners.mouse.SetMouseDownElement(node.as_ref());
    }
    fn SetClickCount(&self, count: i32) {
        self.pointer.owners.mouse.SetClickCount(count);
    }
    fn HandleMouseFocusWithTouchCapabilities(&self, hit: &PageGestureHit) -> WebInputEventResult {
        let mut event = WebMouseEvent::new(
            Type::kMouseDown,
            PointF::default(),
            PointF::default(),
            Button::kNoButton,
            0,
            WebInputEvent::kIsCompatibilityEventForTouch,
            self.pointer.dispatcher.units.event_dispatch.clock.Now(),
            interaction_event_dispatch::core::events::mouse_event::MenuSourceType::kTouch,
            WebMouseEvent::kMousePointerId,
        );
        event.pointer_properties.pointer_type = PointerType::kTouch;
        self.pointer.dispatcher.HandleNativeMouseFocus(
            &self.pointer.owners.mouse,
            &event,
            hit.HasScrollbar(),
            false,
        )
    }
    fn HandleMousePressEvent(
        &self,
        event: &WebMouseEvent,
        location: &HitTestLocation,
        hit: &PageGestureHit,
    ) -> WebInputEventResult {
        match super::gesture_mouse_defaults::PageGestureMouseDefaults::new(
            self.pointer.dispatcher,
            self.pointer.owners,
            self.pointer.geometry.clone(),
            self.pointer.controls.clone(),
        )
        .Press(event, location, &hit.result)
        {
            Ok(result) => result,
            Err(error) => {
                self.pointer.Fault(error);
                WebInputEventResult::kNotHandled
            }
        }
    }
    fn HandleMouseReleaseEvent(
        &self,
        event: &WebMouseEvent,
        location: &HitTestLocation,
        hit: &PageGestureHit,
    ) -> WebInputEventResult {
        match super::gesture_mouse_defaults::PageGestureMouseDefaults::new(
            self.pointer.dispatcher,
            self.pointer.owners,
            self.pointer.geometry.clone(),
            self.pointer.controls.clone(),
        )
        .Release(event, location, &hit.result)
        {
            Ok(result) => result,
            Err(error) => {
                self.pointer.Fault(error);
                WebInputEventResult::kNotHandled
            }
        }
    }
    fn ClearDragHeuristicState(&self) {
        self.pointer.owners.mouse.ClearDragHeuristicState();
    }
    fn FocusDocumentView(&self) {
        if let Err(error) = self.pointer.dispatcher.FocusNativeDocumentView() {
            self.pointer.Fault(error);
        }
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
