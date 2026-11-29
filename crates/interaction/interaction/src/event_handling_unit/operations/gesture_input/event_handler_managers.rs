//! The frame dispatcher's operations for EventHandler's SelectionController,
//! MouseEventManager and GestureManager members (core/input/
//! event_handler_managers.rs). Chromium: event_handler.cc:269-302,327-351,
//! 856-1356,1689-1749,2470-2493,2583; mouse_event_manager.cc:135-157,
//! 376-526,541-775,818-939,1130-1163,1256-1263; selection_controller.h:79-81,
//! selection_controller.cc:1430-1524; gesture_manager.cc:79-835.
//!
//! The operation owners are constructed once per frame with its
//! EventHandlingUnit entry and hold the frame's retained manager states. The
//! members reach them through the input's turn (`EventHandlerTurn::
//! Dispatcher`, the binding's `BoundFrameDispatch`), which binds the frame's
//! dispatcher for that call only; no listener scope or Layout loan is
//! retained. Infallible source interfaces record their first failure, which
//! the turn drains through [`EventHandlerManagersFinish`] before returning an
//! input result.
mod context_menu;
mod gesture_targeting_binding;
mod mouse_view;
use super::super::*;
use super::{Context, PageGestureHit, PointerBorrow, SelectionPorts};
use crate::event_handling_unit::event_handler_frame::{PageEventHandlerFrameRegistry, PageEventHandlerNodes};
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::adapter::{
    page_pointer_hit_test::PagePointerGeometry,
    source_input_managers::ResidentCursorOwners,
};
use crate::core::input::{
    event_handler::{
        HitTestResult as Hit,
        MouseEventWithHitTestResults, NodeRef,
    },
    gesture_manager::{GestureEventWithHitTestResults, GestureManager},
    mouse_event_manager::MouseEventManager,
    pointer_event_manager::{PointerEventManager, PointerMouseManager},
};
pub use gesture_targeting_binding::PageGestureTargetingOperations;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DragOperation, events::ui_event::InputDeviceCapabilitiesRef,
    input::event_handling_util::WebInputEventResult,
};
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_input_event::Type, web_mouse_event::WebMouseEvent,
    web_pointer_properties::PointF,
};
use interaction_scrolling::core::input::scroll_manager::ScrollManager;
use crate::native_interaction::InteractionError;
use crate::core::input::mouse_event_manager::{MouseFeatures, MouseFrameViewPort};
use mouse_view::{PageEventHandlerMouseFeatures, PageEventHandlerMouseView};

/// One member's input failure sink. The first failure of an input is kept
/// and later calls of the same input return their rejected value; the turn
/// drains it at the input's end, so the next input starts unfailed.
#[derive(Default)]
pub(crate) struct InputErrors {
    failed: Cell<bool>,
    error: RefCell<Option<PointerInputError>>,
}
impl InputErrors {
    pub(crate) fn Fault(&self, error: PointerInputError) {
        if !self.failed.replace(true) {
            *self.error.borrow_mut() = Some(error);
        }
    }
    pub(crate) fn Failed(&self) -> bool {
        self.failed.get()
    }
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.failed.set(false);
        self.error.borrow_mut().take().map_or(Ok(()), Err)
    }
}

/// The frame's identity and retained manager states, shared by its
/// SelectionController, MouseEventManager and GestureManager members (they
/// share one failure sink, as their source calls interleave).
pub(crate) struct FrameManagerState {
    pub(crate) identity: Rc<()>,
    pub(crate) owners: ResidentCursorOwners,
    pub(crate) errors: InputErrors,
}

/// The frame's services bound to one call of the input's turn: its
/// dispatcher, resident geometry, scroll controls and ScrollManager.
pub(crate) struct FrameCallServices<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
    pub(crate) nodes: Rc<PageEventHandlerNodes>,
    pub(crate) geometry: Rc<dyn PagePointerGeometry>,
    pub(crate) controls: Rc<PagePointerScrollControlOwners>,
    pub(crate) scroll: Rc<ScrollManager>,
}
impl<'scope> FrameCallServices<'scope> {
    /// The frame's services for this call. The turn bound the frame (and
    /// checked its geometry and scroll owners) before its EventHandler ran.
    pub(crate) fn Bind(turn: &dyn PageEventHandlerFrameRegistry<'scope>, identity: &Rc<()>) -> Self {
        let dispatcher = turn.InputDispatcher(identity);
        let pointer = dispatcher
            .units
            .event_handling
            .pointer_binding
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's resident geometry");
        let scroll = dispatcher
            .units
            .scrolling
            .native_scroll
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's ScrollManager")
            .ScrollManager();
        let nodes = PageEventHandlerNodes::new(dispatcher.KeyboardTargets(), pointer.geometry.clone());
        Self {
            dispatcher,
            nodes,
            geometry: pointer.geometry,
            controls: pointer.controls,
            scroll,
        }
    }
}

impl FrameManagerState {
    fn Call<'a, 'scope>(&'a self, turn: &'a dyn PageEventHandlerFrameRegistry<'scope>) -> InputCall<'a, 'scope> {
        let services = FrameCallServices::Bind(turn, &self.identity);
        debug_assert!(Rc::ptr_eq(
            &self.owners.selection,
            &services.dispatcher.units.event_handling.source_input.selection
        ));
        let binding = turn;
        let view = PageEventHandlerMouseView {
            dispatcher: services.dispatcher.clone(),
            registry: binding,
            identity: &self.identity,
            modifiers: binding.Modifiers(),
            page_active: binding.PageActive(&self.identity),
            cursor_visible: binding.CursorVisible(&self.identity),
            errors: &self.errors,
        };
        InputCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            nodes: services.nodes,
            geometry: services.geometry,
            controls: services.controls,
            scroll: services.scroll,
            view,
            features: PageEventHandlerMouseFeatures,
            errors: &self.errors,
        }
    }
}

/// The dispatcher's operations for the SelectionController member.
pub struct PageSelectionControllerOperations(Rc<FrameManagerState>);
/// The dispatcher's operations for the MouseEventManager member.
pub struct PageMouseEventManagerOperations(Rc<FrameManagerState>);
/// The dispatcher's operations for the GestureManager member.
pub struct PageGestureManagerOperations(Rc<FrameManagerState>);

/// The frame dispatcher's operations for EventHandler's members, constructed
/// once per frame over the frame's retained manager states.
pub(crate) struct PageEventHandlerOperations {
    pub(crate) selection_controller: PageSelectionControllerOperations,
    pub(crate) mouse_event_manager: PageMouseEventManagerOperations,
    pub(crate) keyboard_event_manager:
        crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerOperations,
    pub(crate) pointer_event_manager:
        super::super::event_handler_pointer::PagePointerEventManagerOperations,
    pub(crate) gesture_manager: PageGestureManagerOperations,
    pub(crate) gesture_targeting: PageGestureTargetingOperations,
}

impl PageEventHandlerOperations {
    pub(crate) fn new(identity: Rc<()>, owners: &ResidentCursorOwners) -> Self {
        let shared = Rc::new(FrameManagerState {
            identity: identity.clone(),
            owners: owners.clone(),
            errors: InputErrors::default(),
        });
        Self {
            selection_controller: PageSelectionControllerOperations(shared.clone()),
            mouse_event_manager: PageMouseEventManagerOperations(shared.clone()),
            keyboard_event_manager:
                crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerOperations::new(
                    identity.clone(),
                    owners,
                ),
            pointer_event_manager:
                super::super::event_handler_pointer::PagePointerEventManagerOperations::new(
                    identity.clone(),
                    owners,
                ),
            gesture_manager: PageGestureManagerOperations(shared),
            gesture_targeting: PageGestureTargetingOperations::new(identity, owners),
        }
    }
}

/// Drains every member's failure of the input that just ended; all are
/// drained even after one has failed.
pub(crate) fn EventHandlerManagersFinish(
    operations: &PageEventHandlerOperations,
) -> Result<(), InteractionError> {
    let shared = operations.mouse_event_manager.0.errors.Finish();
    let pointer = operations.pointer_event_manager.Finish();
    let targeting = operations.gesture_targeting.Finish();
    let keyboard = operations.keyboard_event_manager.Finish();
    shared
        .and(pointer)
        .and(targeting)
        .map_err(|error| InteractionError::SourceInput(error.to_string()))?;
    keyboard.map_err(|error| InteractionError::SourceInput(error.into()))
}

/// One call of a frame manager member bound to the input's turn.
struct InputCall<'a, 'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    owners: &'a ResidentCursorOwners,
    nodes: Rc<PageEventHandlerNodes>,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    scroll: Rc<ScrollManager>,
    view: PageEventHandlerMouseView<'a, 'scope>,
    features: PageEventHandlerMouseFeatures,
    errors: &'a InputErrors,
}

impl<'a, 'scope> InputCall<'a, 'scope> {
    fn Fault(&self, error: PointerInputError) {
        self.errors.Fault(error);
    }
    fn Run<T>(&self, rejected: T, run: impl FnOnce() -> Result<T, PointerInputError>) -> T {
        if self.errors.Failed() {
            return rejected;
        }
        match run() {
            Ok(value) => value,
            Err(error) => {
                self.Fault(error);
                rejected
            }
        }
    }
    fn WithPointer<T>(
        &self,
        rejected: T,
        run: impl FnOnce(
            &PointerEventManager<'_>,
            &super::super::pointer_input::PagePointerContext<'_, '_, '_>,
        ) -> Result<T, PointerInputError>,
    ) -> T {
        self.Run(rejected, || {
            let (value, _) = self.dispatcher.WithPointerManager(
                self.owners,
                self.geometry.clone(),
                self.controls.clone(),
                run,
            )?;
            Ok(value)
        })
    }
    fn Defaults(&self) -> gesture_mouse_defaults::PageGestureMouseDefaults<'_, 'scope, 'scope> {
        gesture_mouse_defaults::PageGestureMouseDefaults::new(
            &self.dispatcher,
            self.owners,
            self.geometry.clone(),
            self.controls.clone(),
        )
    }
    fn WithSelection<T>(
        &self,
        rejected: T,
        run: impl FnOnce(&Rc<mouse_selection::PageMouseSelection<'_, 'scope, 'scope>>) -> T,
    ) -> T {
        self.Run(rejected, || {
            let services = mouse_selection_services::PageMouseSelectionServicesOwner::new(
                &self.dispatcher,
                self.owners,
                self.geometry.clone(),
                self.controls.clone(),
            );
            let selection = mouse_selection::PageMouseSelection::new(
                &self.dispatcher,
                self.geometry.clone(),
                &services,
            );
            let value = run(&selection);
            if let Some(error) = selection.TakeError() {
                return Err(match error {
                    mouse_selection::MouseSelectionError::SourceLeaf(leaf) => {
                        PointerInputError::SourceLeaf(leaf)
                    }
                    mouse_selection::MouseSelectionError::Geometry(error) => {
                        PointerInputError::GestureSelection(format!("{error:?}"))
                    }
                });
            }
            Ok(value)
        })
    }
    fn WithGesture<T>(
        &self,
        rejected: T,
        run: impl FnOnce(
            &GestureManager<'_, PageGestureHit, ScrollManager>,
            &Context<'_, '_, '_, '_>,
        ) -> T,
    ) -> T {
        self.WithPointer(rejected, |pointer, ctx| {
            let context = Rc::new(Context {
                pointer: ctx,
                errors: Default::default(),
            });
            let selection = Rc::new(gesture_selection::PageGestureSelection::new(
                &self.dispatcher,
                self.geometry.clone(),
            ));
            let gesture = GestureManager::WithState(
                self.owners.gesture.clone(),
                context.clone(),
                self.scroll.clone(),
                context.clone(),
                Rc::new(PointerBorrow(pointer)),
                Rc::new(SelectionPorts {
                    selection: selection.clone(),
                    errors: context.errors.clone(),
                    pointer_error: &ctx.error,
                    defaults: self.Defaults(),
                }),
            );
            let value = run(&gesture, context.as_ref());
            if let Some(error) = selection.TakeError() {
                return Err(PointerInputError::GestureSelection(format!("{error:?}")));
            }
            if let Some(error) = context.errors.borrow_mut().take() {
                return Err(error);
            }
            Ok(value)
        })
    }
    fn Target(&self, node: &NodeRef) -> Option<EventTargetRef> {
        let target = self.nodes.EventTarget(node);
        if target.is_none() {
            self.Fault(PointerInputError::DetachedTarget);
        }
        target
    }
    fn Node(&self, target: Option<EventTargetRef>) -> Option<NodeRef> {
        let target = target?;
        let node = self.nodes.NodeForTarget(&target);
        if node.is_none() {
            self.Fault(PointerInputError::DetachedTarget);
        }
        node
    }
    fn Mouse(&self) -> MouseEventManager {
        MouseEventManager::WithState(self.owners.mouse.clone())
    }
}


impl PageSelectionControllerOperations {
    pub fn InitializeSelectionState<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithSelection((), |s| s.Controller().InitializeSelectionState());
    }
    pub fn NotifySelectionChanged<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithSelection((), |s| s.Controller().NotifySelectionChanged());
    }
    pub fn HasExtendedSelection<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> bool {
        let c = self.0.Call(turn);
        c.WithSelection(false, |s| s.Controller().HasExtendedSelection())
    }
    pub fn PassMousePressEventToSubframe<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &MouseEventWithHitTestResults) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.Defaults()
                .PassPressToSubframe(&event.event, &event.result)
        });
    }
}

impl PageMouseEventManagerOperations {
    pub fn DragSourceEndedAt<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebMouseEvent, operation: DragOperation) {
        let c = self.0.Call(turn);
        c.Run((), || {
            mouse_drag::EndDrag(
                &c.dispatcher,
                &c.owners,
                c.geometry.clone(),
                c.controls.clone(),
                event,
                operation,
            )
        });
    }
    pub fn Clear<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithPointer((), |_, pointer| {
            let drag = mouse_drag::PageMouseDrag { pointer };
            c.Mouse().ClearWithDragPorts(&drag.Ports());
            Ok(())
        });
    }
    pub fn SetElementUnderMouse<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, target: Option<NodeRef>, event: &WebMouseEvent) {
        let c = self.0.Call(turn);
        let target = target.as_ref().and_then(|n| c.Target(n));
        c.WithPointer((), |_, ctx| {
            PointerMouseManager::SetElementUnderMouse(ctx, target, event);
            Ok(())
        });
    }
    pub fn NodeChildrenWillBeRemoved<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, container: &NodeRef) {
        let c = self.0.Call(turn);
        let Some(target) = c.Target(container) else {
            return;
        };
        c.Run((), || {
            let owner = c.dispatcher.document.borrow();
            c.Mouse().NodeChildrenWillBeRemovedWithRelations(
                &MouseRemovalRelations {
                    document: owner.GetDocument(),
                    targets: &c.dispatcher.targets,
                },
                c.features
                    .BoundaryEventDispatchTracksNodeRemovalEnabled(),
                &target,
            );
            Ok(())
        });
    }
    pub fn NodeWillBeRemoved<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, node: &NodeRef) {
        let c = self.0.Call(turn);
        let Some(target) = c.Target(node) else {
            return;
        };
        c.Run((), || {
            let owner = c.dispatcher.document.borrow();
            c.Mouse().NodeWillBeRemovedWithRelations(
                &MouseRemovalRelations {
                    document: owner.GetDocument(),
                    targets: &c.dispatcher.targets,
                },
                c.features
                    .BoundaryEventDispatchTracksNodeRemovalEnabled(),
                &target,
            );
            Ok(())
        });
    }
    pub fn HandlePseudoElementRemoval<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, pseudo: &NodeRef) {
        let c = self.0.Call(turn);
        let Some(target) = c.Target(pseudo) else {
            return;
        };
        c.Run((), || {
            let owner = c.dispatcher.document.borrow();
            c.Mouse().HandlePseudoElementRemovalWithRelations(
                &MouseRemovalRelations {
                    document: owner.GetDocument(),
                    targets: &c.dispatcher.targets,
                },
                c.features
                    .BoundaryEventDispatchTracksNodeRemovalEnabled(),
                &target,
            );
            Ok(())
        });
    }
    pub fn UpdateSelectionForMouseDrag<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithSelection((), |s| {
            let point = c.owners.mouse.LastKnownMousePositionInRootFrame();
            s.Controller().UpdateSelectionForMouseDragInRootFrame(
                (point.x() as f64, point.y() as f64),
                c.view.HasView(),
                s.as_ref(),
            );
        });
    }
    pub fn HandleMousePressEventUpdateStates<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebMouseEvent) {
        let c = self.0.Call(turn);
        c.Run((), || {
            let p = event.PositionInRootFrame();
            let p = c.view.HasView().then(|| {
                c.view
                    .ConvertIntPointFromRootFrame(PointF::new(p.x().floor(), p.y().floor()))
            });
            c.owners
                .mouse
                .HandleMousePressEventUpdateStates(event, p);
            c.owners.selection.SetMouseDownMayStartSelect(false);
            Ok(())
        });
    }
    pub fn SetMousePressNode<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, node: NodeRef) {
        let c = self.0.Call(turn);
        let target = c.Target(&node);
        c.Run((), || {
            c.owners.mouse.SetMousePressNode(target.as_ref());
            Ok(())
        });
    }
    pub fn MousePressNode<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> Option<NodeRef> {
        let c = self.0.Call(turn);
        c.Node(c.owners.mouse.MousePressNode())
    }
    pub fn SetClickCount<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, count: i32) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.SetClickCount(count);
            Ok(())
        });
    }
    pub fn SetMouseDownElement<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, node: Option<NodeRef>) {
        let c = self.0.Call(turn);
        let target = node.as_ref().and_then(|n| c.Target(n));
        c.Run((), || {
            c.owners.mouse.SetMouseDownElement(target.as_ref());
            Ok(())
        });
    }
    pub fn InvalidateClick<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.InvalidateClick();
            Ok(())
        });
    }
    pub fn HandleMouseFocus<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        result: &Hit,
        capabilities: &InputDeviceCapabilitiesRef,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, || {
            if c.dispatcher.units.focus.focus_navigation.borrow().is_none() {
                return Err(PointerInputError::SourceLeaf(
                    "FocusController LocalFrame owner",
                ));
            }
            let ports = crate::event_handling_unit::mouse_focus::PageMouseFocus::new(
                c.dispatcher.document.clone(),
                c.dispatcher.targets.clone(),
                c.dispatcher.units.state.clone(),
                c.dispatcher.units.editing.editor.clone(),
                c.dispatcher.units.editing.selections.clone(),
                c.dispatcher.units.event_handling.mouse_frame_geometry.borrow().clone(),
                c.dispatcher.focus_services.clone(),
                Rc::new(|| {
                    if let Err(error) = c.dispatcher.FocusNativeDocumentView() {
                        c.Fault(error);
                    }
                }),
                Rc::new(c.dispatcher.clone()),
            );
            let frame_view_scrollbar =
                match result.GetScrollbar() {
                    None => false,
                    Some(scrollbar) => {
                        let owner = scrollbar.NativeScrollbarOwner().ok_or(
                            PointerInputError::SourceLeaf("HitTestResult native scrollbar owner"),
                        )?;
                        // The result roots this exact native owner for the query.
                        let native = unsafe { owner.Get().as_ref() }
                            .ok_or(PointerInputError::DetachedTarget)?;
                        native
                            .InputScrollState()
                            .ok_or(PointerInputError::SourceLeaf("Scrollbar::GetLayoutBox"))?
                            .is_layout_view
                    }
                };
            let hit = crate::event_handling_unit::mouse_focus::PageMouseFocusHit {
                over_scrollbar: result.GetScrollbar().is_some(),
                frame_view_scrollbar,
            };
            Ok(crate::event_handling_unit::mouse_focus::HandleMouseFocus(
                &c.owners.mouse,
                &ports,
                &hit,
                Some(capabilities),
            ))
        })
    }
    pub fn HandleMousePressEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, || {
            c.Defaults()
                .Press(&event.event, &event.location, &event.result)
        })
    }
    pub fn SetLastKnownMousePosition<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebMouseEvent) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.SetLastKnownMousePosition(event);
            Ok(())
        });
    }
    pub fn HandleSvgPanIfNeeded<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, release: bool) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.Mouse()
                .HandleSvgPanIfNeeded(&c.view, release);
            Ok(())
        });
    }
    pub fn ClearDragHeuristicState<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.ClearDragHeuristicState();
            Ok(())
        });
    }
    pub fn HandleMouseDraggedEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, || {
            c.Defaults()
                .Drag(&event.event, &event.location, &event.result)
        })
    }
    pub fn ReleaseMousePress<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.ReleaseMousePress();
            Ok(())
        });
    }
    pub fn HandleMouseReleaseEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        c.Run(WebInputEventResult::kNotHandled, || {
            c.Defaults()
                .Release(&event.event, &event.location, &event.result)
        })
    }
    pub fn HandleMouseReleaseEventUpdateStates<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.HandleMouseReleaseEventUpdateStates();
            Ok(())
        });
    }
    pub fn SetElementUnderMouseAndDispatchMouseUp<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        target: Option<NodeRef>,
        event: &WebMouseEvent,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        let target = target.as_ref().and_then(|n| c.Target(n));
        c.WithPointer(WebInputEventResult::kNotHandled, |_, ctx| {
            PointerMouseManager::SetElementUnderMouse(ctx, target.clone(), event);
            Ok(PointerMouseManager::DispatchMouseEvent(
                ctx,
                target,
                "mouseup",
                event,
                &c.owners.mouse.LastKnownMousePositionInRootFrame(),
            )
            .1)
        })
    }
    pub fn GetElementUnderMouse<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> Option<NodeRef> {
        let c = self.0.Call(turn);
        c.Node(c.owners.mouse.GetElementUnderMouse())
    }
    pub fn SetMouseDownMayStartAutoscroll<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.SetMouseDownMayStartAutoscroll();
            Ok(())
        });
    }
    pub fn RecomputeMouseHoverStateIfNeeded<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithPointer((), |_, pointer| {
            let drag = mouse_drag::PageMouseDrag { pointer };
            c.Mouse().RecomputeMouseHoverStateWithPorts(
                &c.view,
                &c.features,
                &drag,
                c.dispatcher.units.event_dispatch.clock.as_ref(),
            );
            Ok(())
        });
    }
    pub fn MarkHoverStateDirty<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.Mouse().MarkHoverStateDirty(&c.view);
            Ok(())
        });
    }
    pub fn SetLastMousePositionAsUnknown<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.Run((), || {
            c.owners.mouse.SetLastMousePositionAsUnknown();
            Ok(())
        });
    }
    pub fn DispatchContextMenuEvent<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        target: Option<NodeRef>,
        event: &WebMouseEvent,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        let target = target.as_ref().and_then(|n| c.Target(n));
        c.WithPointer(WebInputEventResult::kNotHandled, |_, ctx| {
            let dispatch = ctx.MouseDispatch();
            let result = c
                .Mouse()
                .DispatchContextMenuEventWithDispatch(
                    &dispatch,
                    target.as_ref(),
                    event,
                    Some(c.owners.mouse.LastKnownMousePositionInRootFrame()),
                    event.pointer_properties.id,
                    crate::core::input::mouse_event_manager::PointerTypeName(
                        event.pointer_properties.pointer_type,
                    ),
                )
                .1;
            if let Some(result) = dispatch.result.get() {
                ctx.result.set(Some(result));
            }
            Ok(result)
        })
    }
}

impl PageGestureManagerOperations {
    pub fn HandleTouchDragEnd<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebMouseEvent, operation_is_none: bool) {
        let c = self.0.Call(turn);
        c.WithGesture((), |manager, _| {
            manager.HandleTouchDragEnd(event, operation_is_none)
        });
    }
    pub fn GetPointerIdFromWebGestureEvent<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event: &WebGestureEvent) -> i32 {
        let c = self.0.Call(turn);
        c.WithGesture(0, |manager, _| {
            manager.GetPointerIdFromWebGestureEvent(event)
        })
    }
    pub fn Clear<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithGesture((), |manager, _| manager.Clear());
    }
    pub fn GetHitTypeForGestureType<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>, event_type: Type) -> u32 {
        let c = self.0.Call(turn);
        c.WithGesture(0, |manager, _| manager.GetHitTypeForGestureType(event_type))
    }
    pub fn HandleGestureEventInFrame<'scope>(
        &self,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
        event: &GestureEventWithHitTestResults<Hit>,
    ) -> WebInputEventResult {
        let c = self.0.Call(turn);
        c.WithGesture(WebInputEventResult::kNotHandled, |manager, context| {
            manager.HandleGestureEventInFrame(&GestureEventWithHitTestResults {
                event: event.event.clone(),
                location: event.location.clone(),
                result: PageGestureHit {
                    result: event.result.clone(),
                    document: c.dispatcher.document.clone(),
                    targets: c.dispatcher.targets.clone(),
                    controls: c.controls.clone(),
                    error: context.errors.clone(),
                },
            })
        })
    }
    pub fn GestureContextMenuDeferred<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) -> bool {
        let c = self.0.Call(turn);
        c.WithGesture(false, |manager, _| manager.GestureContextMenuDeferred())
    }
    pub fn ResetLongTapContextMenuStates<'scope>(&self, turn: &dyn PageEventHandlerFrameRegistry<'scope>) {
        let c = self.0.Call(turn);
        c.WithGesture((), |manager, _| manager.ResetLongTapContextMenuStates());
    }
}
