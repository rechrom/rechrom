//! The frame's dispatcher bound to one input, as core/input names it
//! (`LocalFrameEventDispatch`): its DOM dispatch and the frame interfaces
//! EventHandler's manager members are constructed over for one call
//! (pointer, keyboard, selection, mouse and gesture), over the frame's
//! facade owners (`PageEventHandlerOperations`) and this input's binding.
use std::cell::Cell;
use std::rc::Rc;

use super::BindingRegistry;
use crate::engine::components::{DispatchContext, PopupInput};
use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations;
use crate::event_handling_unit::input_errors::PointerInputError;
use crate::core::input::event_handler::{
    LocalFrameDOMDispatch, LocalFrameEventDispatch, };
use crate::core::input::event_handler_managers::*;
use interaction_editing::core::editing::{
    frame_mouse_selection::{FrameMouseSelection, SelectionControllerServices},
    frame_selection_positions::SelectionFrameView,
    selection_controller::SelectionControllerState,
};
use crate::core::input::pointer_event_manager::{PointerPanAction, PointerTouchAction};
use crate::core::input::pointer_event_manager_frame::{EventHandlerClass, MouseFrameDispatch};
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use crate::core::frame::local_frame_view::{
    LocalFramePage, LocalFrameView, LocalFrameViewOwners,
};
use crate::core::input::gesture_manager::{GestureScrollableArea, GestureSettings};
use crate::event_dispatch_unit::dispatcher::MouseFrameGeometryRef;
use interaction_input::public::common::input::web_pointer_properties::PointF;
use interaction_event_dispatch::core::{
    dom::events::event::{EventClock, EventRef, EventTargetRef},
    dom::events::event_dispatch_result::DispatchEventResult,
    dom::events::simulated_click_options::SimulatedClickCreationScope,
    events::simulated_event_util::RequiredSimulatedEventInput,
};

/// One frame's dispatcher lent to one input's turn
/// (`EventHandlerTurn::Dispatcher`); dropped when the call returns.
pub(crate) struct BoundFrameDispatch<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
    pub(crate) registry: Rc<BindingRegistry<'scope>>,
    pub(crate) operations: Rc<PageEventHandlerOperations>,
}

impl BoundFrameDispatch<'_> {
    fn PointerPopupInput(&self, input: PopupInput<'_>) {
        if let Err(error) = self.dispatcher.HandlePopupInput(input) {
            self.operations.pointer_errors.Fault(PointerInputError::DOM(error));
        }
    }
}

impl LocalFrameDOMDispatch for BoundFrameDispatch<'_> {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult {
        LocalFrameDOMDispatch::DispatchEvent(&self.dispatcher, target, event)
    }
    fn DispatchScopedEvent(&self, target: &EventTargetRef, event: EventRef) {
        LocalFrameDOMDispatch::DispatchScopedEvent(&self.dispatcher, target, event)
    }
    fn DispatchSimulatedClick(
        &self,
        target: &EventTargetRef,
        underlying: Option<&EventRef>,
        scope: SimulatedClickCreationScope,
    ) -> Result<(), RequiredSimulatedEventInput> {
        LocalFrameDOMDispatch::DispatchSimulatedClick(&self.dispatcher, target, underlying, scope)
    }
    fn Clock(&self) -> &dyn EventClock {
        LocalFrameDOMDispatch::Clock(&self.dispatcher)
    }
    fn GetDocument(
        &self,
    ) -> Rc<interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets> {
        LocalFrameDOMDispatch::GetDocument(&self.dispatcher)
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        LocalFrameDOMDispatch::Selection(&self.dispatcher)
    }
    fn FocusedNodeId(&self) -> Option<u64> {
        LocalFrameDOMDispatch::FocusedNodeId(&self.dispatcher)
    }
    fn EventTargetForNode(&self, node: &dom::Node) -> Option<EventTargetRef> {
        LocalFrameDOMDispatch::EventTargetForNode(&self.dispatcher, node)
    }
    fn NodeForEventTarget(&self, target: &EventTargetRef) -> Option<dom::Node> {
        LocalFrameDOMDispatch::NodeForEventTarget(&self.dispatcher, target)
    }
    fn IsElementNode(&self, node: dom::Node) -> bool {
        LocalFrameDOMDispatch::IsElementNode(&self.dispatcher, node)
    }
    fn NodeHasLayoutObject(&self, node: dom::Node) -> bool {
        LocalFrameDOMDispatch::NodeHasLayoutObject(&self.dispatcher, node)
    }
    fn HoverElement(&self) -> Option<dom::Node> {
        LocalFrameDOMDispatch::HoverElement(&self.dispatcher)
    }
    fn HasActiveElement(&self) -> bool {
        LocalFrameDOMDispatch::HasActiveElement(&self.dispatcher)
    }
    fn HasFrame(&self) -> bool {
        LocalFrameDOMDispatch::HasFrame(&self.dispatcher)
    }
    fn UpdateDocumentHoverActiveState(
        &self,
        active: bool,
        update_active_chain: bool,
        node: Option<&dom::Node>,
    ) {
        LocalFrameDOMDispatch::UpdateDocumentHoverActiveState(
            &self.dispatcher,
            active,
            update_active_chain,
            node,
        )
    }
}
impl<'scope> IPointerSelection<'scope> for BoundFrameDispatch<'scope> {
    fn Dispatcher(&self) -> &dyn LocalFrameEventDispatch<'scope> {
        self
    }
    fn BindMouseSelection<'a>(
        &'a self,
        state: Rc<SelectionControllerState>,
        view: Rc<dyn SelectionFrameView + 'a>,
        services: &'a dyn SelectionControllerServices,
    ) -> Rc<FrameMouseSelection<'a>> {
        FrameMouseSelection::new(
            &self.dispatcher,
            self.dispatcher.focus_services.clone().expect("native selection requires a bound focus owner"),
            state,
            view,
            services,
        )
    }
    fn IsRange(&self) -> bool {
        self.dispatcher.units.Editor().DocumentSelectionIsRange(&self.dispatcher.document)
    }
    fn ClearSelection(&self) {
        self.dispatcher.units.editing.selections.Clear();
    }
    fn IsNodeFullyContainedInSelection(&self, element: &EventTargetRef) -> bool {
        let Some(selection) = self.dispatcher.units.editing.selections.DOMSelection() else {
            return false;
        };
        self.dispatcher.targets
            .ReadNode(element, |document, index| {
                interaction_editing::core::editing::editing_utilities::IsNodeFullyContainedInDOMSelection(
                    document, &selection, index,
                )
            })
            .unwrap_or(false)
    }
    fn FrameSelectionContains(&self, point: PointF) -> bool {
        let Some(settings) = self.GetPage().GetTextSettings() else {
            self.Fault(PointerInputError::SourceLeaf("Settings drag selection containment"));
            return false;
        };
        let Some(selection) = &self.dispatcher.frame_selection else { return false };
        match interaction_editing::core::editing::frame_selection_positions::ContainsPoint(
            selection.clone(),
            self.dispatcher.document.clone(),
            &crate::core::input::mouse_selection_frame::FrameSelectionView::new(self.View(), self.GetPage()),
            settings,
            foundation::PhysicalOffset::new(
                foundation::LayoutUnit::FromFloatRound(point.x()),
                foundation::LayoutUnit::FromFloatRound(point.y()),
            ),
            self.View().is_some(),
        ) {
            Ok(contains) => contains,
            Err(_) => {
                self.Fault(PointerInputError::SourceLeaf(
                    "FrameSelection::Contains drag geometry",
                ));
                false
            }
        }
    }
    fn CanStartSelection(&self, node: &EventTargetRef) -> bool {
        let Some(focus) = &self.dispatcher.focus_services else { return false };
        let positions = interaction_editing::core::editing::frame_selection_positions::FrameSelectionPositions::new(
            &self.dispatcher,
            focus.clone(),
            self.dispatcher.units.event_handling.source_input.SelectionController().clone(),
            self.GetPage().GetTextSettings(),
        );
        positions.CanStartSelection(node)
    }
    fn EditingDispatch(
        &self,
    ) -> &dyn interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch {
        &self.dispatcher
    }
}

impl<'scope> LocalFrameEventDispatch<'scope> for BoundFrameDispatch<'scope> {
    fn PointerSelection(&self) -> Option<&dyn IPointerSelection<'scope>> {
        self.dispatcher.units.components.selection.as_ref()?
            .BindPointerSelection(crate::engine::components::PointerSelectionContext(self))
    }
    fn KeyboardFrame(&self) -> Rc<dyn KeyboardEventManagerFrame<'scope> + '_> {
        Rc::new(self.operations.keyboard_event_manager.Call(&*self.registry))
    }
    fn View(&self) -> Option<Rc<dyn LocalFrameView + '_>> {
        let frame = self
            .dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone()?;
        frame
            .HasFrameView()
            .then(|| Rc::new(PageLocalFrameView { bound: self, frame }) as Rc<dyn LocalFrameView + '_>)
    }
    fn GetPage(&self) -> Rc<dyn LocalFramePage + '_> {
        Rc::new(PageLocalFramePage { bound: self })
    }
    fn MouseCoordinateContext(
        &self,
    ) -> interaction_event_dispatch::core::events::mouse_event::MouseCoordinateContext {
        self.dispatcher.MouseCoordinateContext()
    }
    fn MissingSourceLeaf(&self, leaf: &'static str) {
        self.operations
            .gesture_targeting
            .Fault(PointerInputError::SourceLeaf(leaf));
    }
    fn InputFailed(&self, failure: String) {
        self.Fault(PointerInputError::GestureSelection(failure));
    }
    fn InputFocus(&self) -> Option<&dyn crate::engine::components::IInputFocus> {
        self.dispatcher.InputFocus()
    }
    fn HasMousePage(&self) -> bool {
        self.dispatcher.units.event_handling.mouse_frame_geometry.borrow().is_some()
    }
    fn AnchorTrackerOnMouseMove(
        &self,
        event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    ) {
        self.dispatcher.HandlePopupInput(PopupInput::MouseMove(event))
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn RecheckMenuSafeTriangle(&self) {
        if let Err(error) = self.dispatcher.HandlePopupInput(PopupInput::RecheckMenuTriangle) {
            std::panic::panic_any(error);
        }
    }
    fn ExecutionContextIdentity(&self) -> usize {
        self.dispatcher.units.event_handling.ExecutionContextKey()
    }
    fn HasContentLayoutObject(&self) -> bool {
        self.FrameGeometry().is_some_and(|frame| frame.HasContentLayout())
    }
    fn NotifyUserActivation(&self) {
        let event_handling = &self.dispatcher.units.event_handling;
        event_handling.source_input.pointer_frame.activation.borrow_mut().Activate(
            interaction_input::public::common::frame::user_activation_state::UserActivationNotificationType::kInteraction,
            self.dispatcher.units.event_dispatch.clock.Now(),
        );
        self.dispatcher.NotifyWidgetUserInteraction();
    }
    fn AcceptsLoadDrops(&self) -> bool {
        self.FrameGeometry().is_some_and(|frame| frame.AcceptsLoadDrops())
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool) {
        let Some(frame) = self.FrameGeometry() else {
            return;
        };
        let active = self
            .dispatcher
            .units
            .event_handling
            .source_input
            .pointer_frame
            .activation
            .borrow()
            .IsActive(self.dispatcher.units.event_dispatch.clock.Now());
        frame.LoadDroppedURL(url, foreground, active);
    }
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool) {
        // EventTarget::ToNode.
        let Some(node) = target.ToNode() else {
            return;
        };
        let changed = {
            let mut owner = self.dispatcher.document.borrow_mut();
            let d = owner.GetDocumentMut();
            node.Index(d)
                .is_some_and(|node| d.SetFileInputCanReceiveDroppedFiles(node, value))
        };
        if changed {
            if let Some(frame) = self.FrameGeometry() {
                frame.DragTargetStateChanged();
            }
        }
    }
    fn FileInput(
        &self,
        target: &EventTargetRef,
    ) -> Option<
        Rc<dyn interaction_default::core::html::forms::file_input_type::FileInputDropOperations + '_>,
    > {
        let node = crate::event_dispatch_unit::dom_event::HostTargetId(target)?;
        Some(Rc::new(crate::event_handling_unit::file_input_drop::DropFiles {
            dispatcher: &self.dispatcher,
            node,
        }))
    }
    fn StopNodeAutoscroll(&self, node: u64) {
        if let Some(actions) = &self.dispatcher.units.components.default_actions {
            actions.StopSelectAutoscroll(&DispatchContext(&self.dispatcher), node);
        }
    }
    fn HasEventHandlers(&self, class: EventHandlerClass) -> bool {
        let interest = self.dispatcher.units.event_dispatch.listener_interest.borrow().clone();
        interest.as_ref().is_some_and(|interest| match class {
            EventHandlerClass::kPointerEvent => interest.HasPointerEventHandlers(),
            EventHandlerClass::kPointerRawUpdateEvent => {
                interest.HasPointerRawUpdateEventHandlers()
            }
            EventHandlerClass::kTouchEvent => interest.HasTouchEventHandlers(),
        })
    }
    fn HasBlockingTouchHandlerInAncestorPath(&self, node: &EventTargetRef) -> bool {
        let Some(interest) = self.dispatcher.units.event_dispatch.listener_interest.borrow().clone()
        else {
            return false;
        };
        let owner = self.dispatcher.document.borrow();
        let d = owner.GetDocument();
        if interest.HasBlockingTouchHandler(d.RootHandle(), 0) {
            return true;
        }
        let Some(node) = node.ToNode() else {
            return false;
        };
        let mut current = node.Index(d);
        while let Some(index) = current {
            if interest.HasBlockingTouchHandler(d.RootHandle(), d.Node(index).Id()) {
                return true;
            }
            current = d.Node(index).Parent();
        }
        false
    }
    fn HasEventListeners(&self, target: &EventTargetRef, event_type: &str) -> bool {
        self.dispatcher.HasEventListeners(target, event_type)
    }
    fn BoundaryDOM(
        &self,
    ) -> Rc<dyn interaction_event_dispatch::core::input::boundary_event_dispatcher::BoundaryEventDOM + '_>
    {
        Rc::new(crate::event_dispatch_unit::dispatcher::PageBoundaryDOM {
            document: &self.dispatcher.document,
            targets: &self.dispatcher.targets,
            listener_interest: &self.dispatcher.units.event_dispatch.listener_interest,
        })
    }
    fn MouseDispatch(&self) -> Rc<dyn MouseFrameDispatch + '_> {
        Rc::new(crate::event_dispatch_unit::dispatcher::PageMouseBoundaryDispatch {
            dispatcher: &self.dispatcher,
            coordinates: self.dispatcher.MouseCoordinateContext(),
            result: Cell::new(None),
        })
    }
    fn AnchorElementInteractionTrackerOnPointerEvent(
        &self,
        target: &EventTargetRef,
        event: &PointerEventRef,
    ) {
        self.PointerPopupInput(PopupInput::TrackAnchor(event, target));
    }
    fn HandlePopoverLightDismiss(&self, event: &PointerEventRef, target: &EventTargetRef) {
        self.PointerPopupInput(PopupInput::DismissPopover(event, target));
    }
    fn HandleDialogLightDismiss(&self, event: &PointerEventRef, target: &EventTargetRef) {
        self.PointerPopupInput(PopupInput::DismissDialog(event, target));
    }
    fn HandlePointerEventsForInterestFor(&self, target: &EventTargetRef, event_type: &str) {
        self.PointerPopupInput(PopupInput::Interest(target, event_type));
    }
    fn RequestUnbufferedInputEvents(&self) {
        self.dispatcher
            .units
            .event_handling
            .source_input
            .pointer_frame
            .unbuffered_requested
            .set(true);
    }
    // frame_->GetWidgetForLocalRoot()->ProcessTouchAction: the local root's
    // widget, also for a pointer the local root routed to a child frame's
    // manager (EventHandler::HandlePointerEvent).
    fn SetTouchAction(&self, action: PointerTouchAction) {
        match self.LocalRootSource() {
            Some(root) => root
                .interaction
                .units
                .event_handling
                .source_input
                .pointer_frame
                .touch_action
                .set(action),
            None => self.dispatcher.units.event_handling.source_input.pointer_frame.touch_action.set(action),
        }
    }
    // frame_->GetWidgetForLocalRoot()->SetPanAction.
    fn SetPanAction(&self, action: PointerPanAction) {
        match self.LocalRootSource() {
            Some(root) => root
                .interaction
                .units
                .event_handling
                .source_input
                .pointer_frame
                .pan_action
                .set(action),
            None => self.dispatcher.units.event_handling.source_input.pointer_frame.pan_action.set(action),
        }
    }
}

/// The frame's LocalFrameView for one call: the frame's resident geometry
/// (coordinate mapping, lifecycle) and the embedding's frame view owners
/// (registered scrollable areas). A missing owner
/// fails the input through the frame's shared failure sink.
struct PageLocalFrameView<'b, 'scope> {
    bound: &'b BoundFrameDispatch<'scope>,
    frame: MouseFrameGeometryRef,
}
impl BoundFrameDispatch<'_> {
    fn FrameViewOwners(&self) -> &Rc<LocalFrameViewOwners> {
        &self.dispatcher.units.event_handling.source_input.frame_view
    }
    fn Fault(&self, error: PointerInputError) {
        self.operations.frame.errors.Fault(error);
    }
    /// The frame's hit-test geometry over its FrameView.
    fn Geometry(&self) -> Option<Rc<crate::hit_testing_unit::pointer_hit_test::FramePointerGeometry>> {
        let geometry = self.dispatcher.units.PointerGeometry();
        if geometry.is_none() {
            self.Fault(PointerInputError::MissingGeometry);
        }
        geometry
    }
    /// LocalFrame::LocalFrameRoot()'s source (its WebFrameWidget's input
    /// state), from the input's frame tree.
    fn LocalRootSource(&self) -> Option<Rc<super::PageEventHandlerSource>> {
        let domain = self.registry.root.Domain().ok()?;
        domain.SourceOf(&domain.LocalFrameRootIdentity())
    }
    /// The embedding's LocalFrame geometry owner.
    fn FrameGeometry(&self) -> Option<MouseFrameGeometryRef> {
        self.dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone()
    }
}
impl LocalFrameView for PageLocalFrameView<'_, '_> {
    fn ConvertFromRootFrame(&self, point: PointF) -> Option<PointF> {
        self.frame.ConvertFromRootFrame(point)
    }
    fn UpdateAllLifecyclePhasesExceptPaint(&self) -> bool {
        let geometry = self.bound.dispatcher.units.PointerGeometry();
        let Some(geometry) = geometry else {
            self.bound.Fault(PointerInputError::MissingGeometry);
            return false;
        };
        match geometry.PrepareLifecycleExceptPaint() {
            Ok(()) => true,
            Err(error) => {
                self.bound.Fault(PointerInputError::Geometry(error));
                false
            }
        }
    }
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>> {
        let areas = self.bound.FrameViewOwners().scrollable_areas.borrow().clone();
        match areas {
            Some(areas) => areas.ScrollableAreas(),
            None => {
                self.bound.Fault(PointerInputError::SourceLeaf(
                    "LocalFrameView::ScrollableAreas gesture cancellation",
                ));
                Vec::new()
            }
        }
    }
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool {
        self.frame.WithLayoutOutput(read)
    }
    fn ConvertToRootFrame(&self, rect: gfx::Rect) -> Option<gfx::Rect> {
        self.frame.NonLocatedRectToRootFrame(rect)
    }
    fn ConvertRectFromRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        self.frame.NonLocatedRectFromRootFrame(rect)
    }
    fn ConvertPointToRootFrame(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point> {
        self.frame.NonLocatedPointToRootFrame(point)
    }
    fn FrameToViewport(&self, point: gfx::Point) -> Option<gfx::Point> {
        self.frame.DragFrameToViewport(point)
    }
    fn HitTest(
        &self,
        location: HitTestLocation,
        request: u32,
    ) -> Option<crate::core::input::event_handler::HitTestResult> {
        match self.bound.Geometry()?.HitTest(location, request) {
            Ok(hit) => Some(hit.result),
            Err(error) => {
                self.bound.Fault(PointerInputError::Geometry(error));
                None
            }
        }
    }
    fn HitTestAdjustmentRect(
        &self,
        point: PointF,
        size: foundation::PhysicalSize,
    ) -> Option<(HitTestLocation, crate::core::input::event_handler::HitTestResult)> {
        match self.bound.Geometry()?.HitTestAdjustmentRect(point, size) {
            Ok(hit) => Some((hit.location, hit.result)),
            Err(error) => {
                self.bound.Fault(PointerInputError::Geometry(error));
                None
            }
        }
    }
    fn BestTouchAdjustment(
        &self,
        candidate: crate::core::input::touch_adjustment::TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &crate::core::input::event_handler::HitTestResult,
        facts: &crate::core::input::pointer_event_manager_frame::FramePointerFrame<'_, '_>,
    ) -> Option<(u64, gfx::Point)> {
        let hit = crate::hit_testing_unit::pointer_hit_test::PointerHit {
            location: location.clone(),
            result: result.clone(),
        };
        match self.bound.Geometry()?.BestTouchAdjustment(candidate, &hit, facts) {
            Ok(value) => value,
            Err(error) => {
                self.bound.Fault(PointerInputError::Geometry(error));
                None
            }
        }
    }
    fn HitTestNode(&self, node: u64) -> Option<dom::Node> {
        match self.bound.Geometry()?.EventHandlerHitTestNode(node) {
            Ok(node) => node.map(|hit| hit.node),
            Err(error) => {
                self.bound.Fault(PointerInputError::Geometry(error));
                None
            }
        }
    }
    fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> PointerTouchAction {
        self.bound.Geometry().map_or(PointerTouchAction::kAuto, |geometry| {
            PointerTouchAction(geometry.EffectiveTouchAction(node, stylus).bits() as u32)
        })
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool {
        self.bound
            .Geometry()
            .is_some_and(|geometry| geometry.ChildrenOrSiblingsAffectedByActiveOrHover(node))
    }
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> (f32, f32) {
        self.bound.Geometry().map_or((width, height), |geometry| {
            let size = geometry.GetHitTestRectForAdjustment(width, height);
            (size.width.ToFloat(), size.height.ToFloat())
        })
    }
    fn LayoutViewportScrollOffset(&self) -> PointF {
        let (x, y) = self.frame.LayoutViewportScrollOffset().unwrap_or((0, 0));
        PointF::new(x as f32, y as f32)
    }
    fn LayoutZoomFactor(&self) -> f32 {
        self.frame.LayoutZoomFactor().expect("prepared native frame zoom")
    }
    fn ScrollControls(&self) -> Rc<dyn crate::core::frame::local_frame_view::FrameScrollControls> {
        self.bound
            .dispatcher
            .units
            .event_handling
            .pointer_binding
            .borrow()
            .as_ref()
            .expect("the input's turn binds the frame's scroll controls")
            .controls
            .clone()
    }
    fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>> {
        self.frame.AutoscrollLayoutForNode(node)
    }
}

/// The frame's Page for one call: its Settings, the input's FocusController
/// activity, ChromeClient cursor visibility and modifiers, and the frame
/// view's pointer lock and visual viewport.
struct PageLocalFramePage<'b, 'scope> {
    bound: &'b BoundFrameDispatch<'scope>,
}
impl PageLocalFramePage<'_, '_> {
    fn Frame(&self) -> Option<MouseFrameGeometryRef> {
        self.bound
            .dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone()
    }
    fn Identity(&self) -> &Rc<()> {
        &self.bound.operations.frame.identity
    }
}
impl LocalFramePage for PageLocalFramePage<'_, '_> {
    fn GetSettings(&self) -> Option<GestureSettings> {
        Some(self.bound.FrameViewOwners().settings.get())
    }
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings> {
        self.bound
            .dispatcher
            .units
            .PointerGeometry()?
            .InteractionTextSettings()
    }
    fn ContextMenuCoordinates(
        &self,
    ) -> Option<crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates> {
        self.Frame()?.NonLocatedContextMenuCoordinates()
    }
    fn IsPageActive(&self) -> bool {
        self.bound.registry.PageActive(self.Identity())
    }
    fn IsCursorVisible(&self) -> Option<bool> {
        self.bound.registry.CursorVisible(self.Identity())
    }
    fn IsPointerLocked(&self) -> Option<bool> {
        Some(self.Frame()?.PointerLockPosition().is_some())
    }
    fn CurrentModifierState(&self) -> i32 {
        self.bound.registry.Modifiers()
    }
    fn FocusDocumentView(&self) {
        if let Some(focus) = self.bound.dispatcher.InputFocus() {
            focus.FocusDocumentView();
        }
    }
    fn GetDragController(
        &self,
    ) -> Rc<interaction_default::core::page::drag_controller::DragController> {
        self.bound.dispatcher.units.event_handling.DragController()
    }
    fn GetAutoscrollController(
        &self,
    ) -> Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState>
    {
        self.bound.dispatcher.units.event_handling.AutoscrollController()
    }
    fn GetChromeClient(
        &self,
    ) -> Option<Rc<interaction_default::core::page::chrome_client::DragSourceChromeClient<'_>>> {
        // frame_->GetPage()->GetChromeClient() and the source LocalFrame.
        let errors = &self.bound.operations.frame.errors;
        let frame = self.Frame()?;
        Some(Rc::new(
            interaction_default::core::page::chrome_client::DragSourceChromeClient {
                chrome: frame.chrome.clone(),
                host: frame.host.clone(),
                frame: frame.frame,
                failed: Box::new(move || errors.Failed()),
            },
        ))
    }
    fn DeviceScaleFactor(&self) -> f32 {
        self.bound.Geometry().map_or(1.0, |geometry| geometry.DeviceScaleFactor())
    }
    fn PageScaleFactor(&self) -> f32 {
        self.bound.Geometry().map_or(1.0, |geometry| geometry.PageScaleFactor())
    }
    fn GetMouseSelectionSettings(
        &self,
    ) -> interaction_editing::core::editing::frame_mouse_selection::MouseSelectionSettings {
        // Settings.json5:431,979,1260. A Page keeps its preferences across
        // LocalFrame and Document replacements.
        let page = self.bound.dispatcher.units.event_handling.Page();
        interaction_editing::core::editing::frame_mouse_selection::MouseSelectionSettings {
            select_trailing_whitespace: page.preferences.select_trailing_whitespace,
            left_click_to_handle_suggestion: page.preferences.left_click_to_handle_suggestion,
            spellcheck_enabled_by_default: true,
            middle_click_paste_allowed: true,
        }
    }
    fn GetAutoscrollHost(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollStopServices + '_>>
    {
        Some(self.bound.dispatcher.units.event_handling.AutoscrollServices()?.StopHost())
    }
    fn ScheduleAnimation(&self) {
        if let Some(frame) = self.Frame() {
            frame.ScheduleAutoscrollAnimation();
        }
    }
    fn ViewportToRootFrame(&self, point: PointF) -> Option<PointF> {
        let coordinates = self.Frame()?.NonLocatedContextMenuCoordinates()?;
        Some(PointF::new(
            point.x() / coordinates.visual_viewport_scale + coordinates.visual_viewport_offset.x(),
            point.y() / coordinates.visual_viewport_scale + coordinates.visual_viewport_offset.y(),
        ))
    }
    fn RootFrameToViewport(&self, point: PointF) -> Option<PointF> {
        self.Frame()?.RootFrameToViewport(point)
    }
}
