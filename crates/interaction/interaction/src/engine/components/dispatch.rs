use crate::event_handling_unit::event_handler_binding::frame_handler::{FrameEventHandler, IFrameEventHandler};
use super::*;
use crate::event_handling_unit::CursorUpdate;
use crate::hit_testing_unit::cursor::ResidentCursorImageFailure;
use crate::input_events::{BorrowedInputPacket, InputEvent};
use crate::mutation::{DragOperation, DragTargetAction, DragTargetOperation};
use crate::mutation::EventHandlerTimerTask;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

// Kept: the embedder can replace Node and Window delivery independently
// of the input managers and the frame's registration lifecycle.
pub trait IEventDispatchEngine: 'static {
    fn Attach(&self, _frame: AttachedFrame<'_>) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn Dispatch(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        dispatch: EventDispatch<'_>,
    ) -> DispatchEventResult;
}

impl IEventDispatchEngine for EventDispatchEngine {
    fn Dispatch(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        dispatch: EventDispatch<'_>,
    ) -> DispatchEventResult {
        self.DispatchEvent(dispatch)
    }
}

/// A registration is retained only by the attached Document. The frame's
/// native handlers hold weak references, including during listener reentry.
pub struct HandlerRegistration {
    _owner: Rc<dyn std::any::Any>,
}

impl HandlerRegistration {
    pub fn new<T: 'static>(owner: Rc<T>) -> Self {
        Self { _owner: owner }
    }
}

// Kept: widget event handling can be supplied independently of DOM dispatch.
pub trait IEventHandlingEngine: 'static {
    fn AutoscrollEngine(&self) -> Option<Rc<dyn IAutoscrollEngine>> {
        None
    }
    fn DragSourceEngine(&self) -> Option<&dyn interaction_event_handling::IDragSourceEngine> {
        None
    }
    fn SelectCursor(&self, _input: CursorInput<'_>) -> CursorSelection {
        Ok(None)
    }
    fn CaretBrowsingEnabled(&self, _turn: &DispatchContext<'_, '_, '_>) -> bool {
        false
    }
    fn NodeWillBeRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}
    fn HoveredElementDetached(&self, _ctx: &ObservedDocument<'_>) {}
    fn ElementRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}
    fn ValidateInput(
        &self,
        _frame: &Interaction<'_>,
        _input: &InputEvent,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn Attach(&self, _frame: AttachedFrame<'_>) -> Option<HandlerRegistration> {
        None
    }
    fn Detach(&self, _id: InteractionFrameId) {}
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> InputResult;
    fn DragTarget(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _event: &WebMouseEvent,
        _action: &DragTargetAction,
    ) -> Result<Option<DragTargetOperation>, InteractionError> {
        Ok(None)
    }
    fn DragSourceEnded(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
        _event: &WebMouseEvent,
        _operation: DragOperation,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn CaptureMouse(&self, _frame: &Interaction<'_>, _capture: bool) {}
    fn Hover(
        &self,
        _frame: &Interaction<'_>,
        _document: &InteractionDocument,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn Timer(
        &self,
        _frame: &Interaction<'_>,
        _task: &EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        Ok(())
    }
    fn UpdateCursor(
        &self,
        _page: &crate::InteractionEngine,
        _root: InteractionFrameId,
        _force: bool,
        _failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> CursorUpdate {
        CursorUpdate::NotReady
    }
}

fn AttachWidget(
    ctx: AttachedFrame<'_>,
    handler: Option<Box<dyn IFrameEventHandler>>,
) -> Option<HandlerRegistration> {
    Some(HandlerRegistration::new(
        crate::event_handling_unit::AttachEventHandler(
            ctx.frame,
            ctx.id,
            ctx.document,
            ctx.services,
            handler,
        ),
    ))
}

/// Wheel-only ingress. The full handler uses the same per-frame turn.
/// Other device classes stay unhandled.
pub struct WheelEventHandlingEngine {
    wheel: Box<dyn IWheelInputEngine>,
}

impl WheelEventHandlingEngine {
    pub fn new(wheel: Box<dyn IWheelInputEngine>) -> Self {
        Self { wheel }
    }
}

impl Default for WheelEventHandlingEngine {
    fn default() -> Self {
        Self::new(Box::new(WheelInputEngine))
    }
}

impl IEventHandlingEngine for WheelEventHandlingEngine {
    fn Attach(&self, ctx: AttachedFrame<'_>) -> Option<HandlerRegistration> {
        ctx.frame
            .units
            .scrolling
            .BindScrollbars(Rc::downgrade(&ctx.frame.units));
        AttachWidget(ctx, None)
    }
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> InputResult {
        crate::event_handling_unit::event_handler_binding::DispatchWheel(
            self.wheel.as_ref(), frame, document, input, packet,
        )
    }
    fn UpdateCursor(
        &self,
        page: &crate::InteractionEngine,
        root: InteractionFrameId,
        _force: bool,
        _failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> CursorUpdate {
        page.EnsureScrollOwners();
        page.event_handling().Page().FlushScrollbarActivities(root);
        CursorUpdate::Coalesced
    }
}

impl IEventHandlingEngine for EventHandlingEngine {
    fn AutoscrollEngine(&self) -> Option<Rc<dyn IAutoscrollEngine>> {
        Some(EventHandlingEngine::AutoscrollEngine(self))
    }
    fn DragSourceEngine(&self) -> Option<&dyn interaction_event_handling::IDragSourceEngine> {
        Some(EventHandlingEngine::DragSourceEngine(self))
    }
    fn SelectCursor(&self, input: CursorInput<'_>) -> CursorSelection {
        EventHandlingEngine::SelectCursor(self, input)
    }
    fn CaretBrowsingEnabled(&self, turn: &DispatchContext<'_, '_, '_>) -> bool {
        turn.0
            .InputFrame()
            .is_some_and(|frame| frame.caret_browsing_enabled.get())
    }
    fn NodeWillBeRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        let input = &ctx.units.event_handling.source_input;
        let target = ctx.targets.Target(ctx.document.NodeHandle(node));
        let relations = crate::event_dispatcher::MouseRemovalRelations {
            document: ctx.document,
            targets: ctx.targets,
        };
        let track =
            foundation::RuntimeEnabledFeatures::BoundaryEventDispatchTracksNodeRemovalEnabled();
        crate::core::input::mouse_event_manager::MouseEventManager::WithState(input.mouse.clone())
            .NodeWillBeRemovedWithRelations(&relations, track, &target);
        if let Some(pointer) = ctx.units.event_handling.PointerState() {
            pointer.NodeWillBeRemovedWithRelations(&relations, track, &target);
        }
    }
    fn HoveredElementDetached(&self, ctx: &ObservedDocument<'_>) {
        let frame = &ctx.units.event_handling;
        if frame.Page().IsCursorVisible() {
            if let Some(handler) = frame.Handler() {
                handler.ScheduleHoverStateUpdate();
            }
        }
    }
    fn ElementRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        if let Some(pointer) = ctx.units.event_handling.PointerState() {
            let target = ctx.targets.Target(ctx.document.NodeHandle(node));
            pointer.ElementRemoved(&target);
        }
    }
    fn ValidateInput(
        &self,
        frame: &Interaction<'_>,
        input: &InputEvent,
    ) -> Result<(), InteractionError> {
        if matches!(
            input,
            InputEvent::Touch(_) | InputEvent::Pointer(_) | InputEvent::Gesture(_)
        ) && frame.units.scrolling.Controls().is_none()
        {
            return Err(InteractionError::SourceInput(
                "native pointer geometry is not bound".into(),
            ));
        }
        Ok(())
    }
    fn Attach(&self, ctx: AttachedFrame<'_>) -> Option<HandlerRegistration> {
        ctx.frame
            .units
            .scrolling
            .BindPointerControls(&ctx.frame.units);
        AttachWidget(ctx, Some(Box::new(FrameEventHandler::default())))
    }
    fn Input(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        input: &InputEvent,
        packet: Option<BorrowedInputPacket<'_>>,
    ) -> InputResult {
        if matches!(input, InputEvent::Wheel(_)) {
            return crate::event_handling_unit::event_handler_binding::DispatchWheel(
                self.WheelInput(), frame, document, input, packet,
            );
        }
        frame.DispatchWidgetInput(self, input, document, packet)
    }
    fn DragTarget(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        event: &WebMouseEvent,
        action: &DragTargetAction,
    ) -> Result<Option<DragTargetOperation>, InteractionError> {
        frame.HandleTargetDrag(document, event, action, self.DragTargetEngine()).map(Some)
    }
    fn DragSourceEnded(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
        event: &WebMouseEvent,
        operation: DragOperation,
    ) -> Result<(), InteractionError> {
        frame.DragSourceEndedAt(document, event, operation)
    }
    fn CaptureMouse(&self, frame: &Interaction<'_>, capture: bool) {
        frame.CaptureMouseEventsToWidget(capture)
    }
    fn Hover(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Result<(), InteractionError> {
        frame.RecomputeMouseHoverState(document, self.HoverEngine())
    }
    fn Timer(
        &self,
        frame: &Interaction<'_>,
        task: &EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        frame.RunEventHandlerTimer(task, self.HoverEngine())
    }
    fn UpdateCursor(
        &self,
        page: &crate::InteractionEngine,
        root: InteractionFrameId,
        force: bool,
        failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> CursorUpdate {
        page.EnsureScrollOwners();
        page.event_handling().Page().UpdateCursor(
            root,
            crate::event_handling_unit::CursorRefresh::Lifecycle { force },
            failures,
        )
    }
}
