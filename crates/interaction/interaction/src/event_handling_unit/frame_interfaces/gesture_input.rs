//! Call-scoped GestureManager ports over the existing pointer/selection owners.
//! Targeting follows EventHandler.cc; no resident Layout loan crosses script.
pub mod event_handler_managers;
use super::pointer_input::{PagePointerContext, PointerInputError};
use super::*;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::hit_testing_unit::pointer_hit_test::PointerHitResult;
use crate::core::input::{
    gesture_manager::{
        GestureEventWithHitTestResults, GestureFeatures, GestureFrame, GestureHitResult,
        GestureMouse, GesturePointer, GesturePointerIdLookup,
        GestureScrollableArea, GestureSettings,
    },
    mouse_event_manager::{DragHandlingResult, MouseClickDispatchPort},
    pointer_event_manager::{
        PointerEventDOMPort, PointerEventEnvironment, PointerEventManager, PointerMouseManager,
    },
};
use interaction_event_dispatch::core::{
    events::pointer_event_factory::PointerTargetRef,
    input::event_handling_util::WebInputEventResult,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_input::{
    public::common::input::{
        web_gesture_event::WebGestureEvent,
        web_input_event::{Type, WebInputEvent},
        web_pointer_properties::{Button, PointerType},
    },
};

/// LocalFrameView::ScrollableAreas for GestureManager's gesture-start
/// animation cancellation (gesture_manager.cc:216-224). EventHandler's tap
/// active-interval timer, deferred tap element and show-press timestamp are
/// core EventHandler members (event_handler.h:467-489).
pub trait GestureTimerServices {
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>>;
}
/// ChromeClientImpl's optional Autofill/RecordReplay clients and the optional
/// LocalFrameView TapFriendlinessChecker retain their original source absence.
pub trait GestureNodeObserver {
    fn DidReceiveGestureTap(&self, node: u64);
}
#[derive(Default)]
pub struct GestureObservers {
    pub autofill: Option<Rc<dyn GestureNodeObserver>>,
    pub record_replay: Option<Rc<dyn GestureNodeObserver>>,
    pub tap_friendliness: Option<Rc<dyn GestureNodeObserver>>,
}
/// The frame's gesture embedding: its scrollable areas, Settings and
/// gesture-tap observers.
pub struct GestureTargetState {
    pub timer: RefCell<Option<Rc<dyn GestureTimerServices>>>,
    pub settings: Cell<GestureSettings>,
    pub observers: RefCell<GestureObservers>,
}
impl Default for GestureTargetState {
    fn default() -> Self {
        Self {
            timer: Default::default(),
            settings: Cell::new(GestureSettings {
                modal_context_menu: true,
                ..Default::default()
            }),
            observers: Default::default(),
        }
    }
}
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
impl<'frame> Context<'_, '_, '_, 'frame> {
    fn Fault(&self, name: &'static str) {
        self.pointer.Fault(PointerInputError::SourceLeaf(name));
        if self.errors.borrow().is_none() {
            self.errors
                .borrow_mut()
                .get_or_insert(PointerInputError::SourceLeaf(name));
        }
    }
    /// The frame's EventHandler with the input's turn (frame_->
    /// GetEventHandler()).
    fn EventHandler(
        &self,
    ) -> Option<(
        Rc<crate::core::input::event_handler::EventHandler>,
        Rc<dyn crate::core::input::event_handler::EventHandlerTurn<'frame> + 'frame>,
    )> {
        let handler = self.pointer.dispatcher.EventHandlerForTurn();
        if handler.is_none() {
            self.Fault("LocalFrame::GetEventHandler outside an input turn");
        }
        handler
    }
    /// A HitTestResult of this call as GestureManager's result.
    fn Wrap(&self, result: PointerHitResult) -> PageGestureHit {
        PageGestureHit::new(
            result,
            Rc::new(PageGestureHitFrame {
                targets: self.pointer.dispatcher.targets.clone(),
                controls: self.pointer.controls.clone(),
                error: self.errors.clone(),
            }),
        )
    }
}
/// The local root's GestureManager member with the input's turn
/// (gesture_manager.cc GetPointerIdFromWebGestureEvent:
/// frame_->LocalFrameRoot().GetEventHandler().GetGestureManager()).
struct LocalRootGestureManager<'frame> {
    root: Rc<crate::core::input::event_handler::EventHandler>,
    turn: Rc<dyn crate::core::input::event_handler::EventHandlerTurn<'frame> + 'frame>,
}
impl GesturePointerIdLookup for LocalRootGestureManager<'_> {
    fn GetPointerIdFromWebGestureEvent(&self, event: &WebGestureEvent) -> i32 {
        self.root
            .GestureManager()
            .GetPointerIdFromWebGestureEvent(&*self.turn, event)
    }
}
impl<'frame> GestureFrame<PageGestureHit> for Context<'_, '_, '_, 'frame> {
    fn ActiveElementExists(&self) -> bool {
        self.pointer
            .dispatcher
            .units.state
            .borrow()
            .pressed_node_id
            .is_some()
    }
    fn Settings(&self) -> Option<GestureSettings> {
        Some(self.pointer.owners.gesture_target.settings.get())
    }
    fn Features(&self) -> GestureFeatures {
        GestureFeatures {
            touch_text_editing_redesign:
                foundation::RuntimeEnabledFeatures::TouchTextEditingRedesignEnabled(),
            touch_drag_on_short_press:
                foundation::RuntimeEnabledFeatures::TouchDragOnShortPressEnabled(),
            touch_drag_and_context_menu:
                foundation::RuntimeEnabledFeatures::TouchDragAndContextMenuEnabled(),
            text_fragment_tap_opens_context_menu:
                foundation::RuntimeEnabledFeatures::TextFragmentTapOpensContextMenuEnabled(),
            enable_unhandled_tap: false,
        }
    }
    fn HasView(&self) -> bool {
        self.pointer.frame.HasFrameView()
    }
    fn HasPage(&self) -> bool {
        self.pointer
            .dispatcher
            .document
            .borrow()
            .GetDocument()
            .IsActive()
    }
    // The frame's LocalFrame is the input turn's (LocalFrame::IsLocalRoot).
    fn IsLocalRoot(&self) -> bool {
        match self.pointer.dispatcher.EventHandlerForTurn() {
            Some((handler, turn)) => turn.Frame(handler.FrameIdentity()).IsLocalRoot(),
            None => {
                self.Fault("LocalFrame::IsLocalRoot outside an input turn");
                true
            }
        }
    }
    fn LocalRootGestureManager(&self) -> Rc<dyn GesturePointerIdLookup + '_> {
        let (handler, turn) = self
            .pointer
            .dispatcher
            .EventHandlerForTurn()
            .expect("a non-root frame's gesture runs in an input turn");
        let root = turn
            .Frame(handler.FrameIdentity())
            .LocalFrameRoot(&*turn)
            .Handler();
        Rc::new(LocalRootGestureManager { root, turn })
    }
    fn ConvertFromRootFrame(&self, point: PointF) -> HitTestLocation {
        HitTestLocation::FromPointF(
            self.pointer
                .frame
                .ConvertFromRootFrame(point)
                .unwrap_or(point),
        )
    }
    // Source: gesture_manager.cc:278-279,348-349,437-438:
    // event_handling_util::HitTestResultInFrame(frame_, location, hit_type),
    // the frame's own hit test (event_handling_util.cc).
    fn HitTestResultInFrame(&self, location: &HitTestLocation, bits: u32) -> PageGestureHit {
        let result = match self.EventHandler() {
            Some((handler, turn)) => turn
                .Frame(handler.FrameIdentity())
                .HitTesting()
                .HitTestResultInFrame(bits, location),
            None => PointerHitResult::default(),
        };
        self.Wrap(result)
    }
    // Source: gesture_manager.cc:488-489:
    // frame_->GetEventHandler().HitTestResultAtLocation(location), with
    // event_handler.h's default kReadOnly | kActive request.
    fn HitTestResultAtLocation(&self, location: &HitTestLocation) -> PageGestureHit {
        let result = match self.EventHandler() {
            Some((handler, turn)) => handler.HitTestResultAtLocation(
                &*turn,
                location,
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
                false,
            ),
            None => PointerHitResult::default(),
        };
        self.Wrap(result)
    }
    fn UpdateRootLifecycleExceptPaint(&self) -> bool {
        match self.pointer.geometry.PrepareLifecycleExceptPaint() {
            Ok(()) => true,
            Err(error) => {
                self.pointer.Fault(PointerInputError::Geometry(error));
                false
            }
        }
    }
    fn RootHasView(&self) -> bool {
        self.HasView()
    }
    fn UpdateInnerNodeFrameLifecycleExceptPaint(&self, _: &PageGestureHit) {
        self.UpdateRootLifecycleExceptPaint();
    }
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
        let selection = super::mouse_selection::PageMouseSelection::new(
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
    fn DomTreeVersion(&self) -> u64 {
        self.pointer
            .dispatcher
            .document
            .borrow()
            .GetDocument()
            .DomTreeVersion()
    }
    fn StyleVersion(&self) -> u64 {
        self.pointer
            .dispatcher
            .document
            .borrow()
            .GetDocument()
            .StyleVersion()
    }
    fn ViewForNode(&self, node: &EventTargetRef) -> Option<AbstractViewRef> {
        PointerEventDOMPort::ViewForElement(self.pointer, node)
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
    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        self.pointer
            .dispatcher
            .targets
            .NodeId(node)
            .is_some_and(|id| self.pointer.frame.HasLayoutObject(id))
    }
    fn DidDispatchMouseDown(&self, node: &EventTargetRef) {
        if let Some(id) = self.pointer.dispatcher.targets.NodeId(node) {
            let (autofill, replay) = {
                let clients = self.pointer.owners.gesture_target.observers.borrow();
                (clients.autofill.clone(), clients.record_replay.clone())
            };
            if let Some(client) = autofill {
                client.DidReceiveGestureTap(id);
            }
            if let Some(client) = replay {
                client.DidReceiveGestureTap(id);
            }
        }
    }
    fn CommonAncestorForClick(
        &self,
        a: &EventTargetRef,
        b: &EventTargetRef,
    ) -> Option<EventTargetRef> {
        MouseClickDispatchPort::CommonAncestorForClick(&self.pointer.MouseDispatch(), a, b)
    }
    fn AsElement(&self, node: Option<EventTargetRef>) -> Option<EventTargetRef> {
        node.filter(|n| PointerEventDOMPort::IsElement(self.pointer, n))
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
    fn RegisterTapEvent(&self, node: &EventTargetRef) {
        if let Some(id) = self.pointer.dispatcher.targets.NodeId(node) {
            let client = self
                .pointer
                .owners
                .gesture_target
                .observers
                .borrow()
                .tap_friendliness
                .clone();
            if let Some(client) = client {
                client.DidReceiveGestureTap(id);
            }
        }
    }
    // Source: gesture_manager.cc:575-577,619-621:
    // frame_->GetEventHandler().SendContextMenuEvent(mouse_event).
    fn SendContextMenuEvent(&self, event: &WebMouseEvent) -> WebInputEventResult {
        match self.pointer.dispatcher.EventHandlerForTurn() {
            Some((handler, turn)) => handler.SendContextMenuEvent(&*turn, event, None),
            None => {
                self.Fault("LocalFrame::GetEventHandler outside an input turn");
                WebInputEventResult::kNotHandled
            }
        }
    }
    fn SendContextMenuEventInAllowedScope(&self, event: &WebMouseEvent) {
        self.SendContextMenuEvent(event);
    }
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>> {
        match self.pointer.owners.gesture_target.timer.borrow().as_ref() {
            Some(host) => host.ScrollableAreas(),
            None => {
                self.Fault("LocalFrameView::ScrollableAreas gesture cancellation");
                Vec::new()
            }
        }
    }
    fn IsTextNode(&self, node: &EventTargetRef) -> bool {
        self.pointer
            .Read(node, |d, i| {
                d.Node(i).Type() == dom::persistent_document::DOMNodeType::kText
            })
            .unwrap_or(false)
    }
    fn IsContentEditable(&self, node: &EventTargetRef) -> bool {
        self.pointer
            .Read(node, |d, i| d.IsEditableForEditing(i))
            .unwrap_or(false)
    }
    // Source: gesture_manager.cc:682 (WebNode::IsInsideFocusableElementOr
    // ARIAWidget, web_node.cc:245-248): AXObjectCache's walk over the frame
    // Document (interaction_focus ax_object_cache).
    fn IsInsideFocusableElementOrARIAWidget(&self, node: &EventTargetRef) -> bool {
        self.pointer
            .dispatcher
            .targets
            .NodeId(node)
            .is_some_and(|id| {
                self.pointer
                    .dispatcher
                    .focus_services
                    .IsInsideFocusableElementOrARIAWidget(id)
            })
    }
    fn RootFrameToViewport(&self, point: PointF) -> Option<PointF> {
        let point = self.pointer.frame.RootFrameToViewport(point);
        if point.is_none() {
            self.Fault("VisualViewport::RootFrameToViewport");
        }
        point
    }
    // Source: gesture_manager.cc:684-694: the frame's BrowserInterfaceBroker
    // UnhandledTapNotifier, bound only under BUILDFLAG(ENABLE_UNHANDLED_TAP)
    // (Android; `enable_unhandled_tap` is false on the supported desktop
    // platforms), so the host receives no message.
    fn ShowUnhandledTapUI(&self, _: PointF) {}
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
