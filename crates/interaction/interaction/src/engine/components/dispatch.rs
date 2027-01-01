use crate::event_handling_unit::event_handler_binding::frame_handler::{FrameEventHandler, IFrameEventHandler};
use super::*;
use crate::event_handling_unit::CursorUpdate;
use crate::hit_testing_unit::cursor::ResidentCursorImageFailure;
use crate::input_events::{BorrowedInputPacket, InputEvent};
use crate::mutation::{DragOperation, DragTargetAction, DragTargetOperation};
use crate::mutation::EventHandlerTimerTask;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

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

/// One lifecycle update. Only the installed handler decides whether this
/// widget needs a cursor hit test or just its pending scrollbar activities.
pub struct CursorUpdateRequest<'a> {
    pub(in crate::engine) controllers: &'a crate::event_handling_unit::PageInputControllers,
    pub root: InteractionFrameId,
    pub force: bool,
    pub failures: &'a mut Vec<ResidentCursorImageFailure>,
}

impl CursorUpdateRequest<'_> {
    pub fn Refresh(self) -> CursorUpdate {
        self.controllers.UpdateCursor(
            self.root,
            CursorRefresh::Lifecycle { force: self.force },
            self.failures,
        )
    }

    pub fn FlushScrollbarActivities(self) {
        self.controllers.FlushScrollbarActivities(self.root);
    }
}

/// Bind the selected autoscroll engine to its local root once. The host
/// holds the input controllers weakly so that the widget can be released.
pub struct AutoscrollBinding<'a> {
    pub(in crate::engine) host: Rc<dyn crate::frame_host::FrameHost>,
    pub(in crate::engine) controllers: &'a Rc<crate::event_handling_unit::PageInputControllers>,
    pub(in crate::engine) output: &'a interaction_output::OutputUnit,
}

impl AutoscrollBinding<'_> {
    pub fn Install(self, engine: Rc<dyn IAutoscrollEngine>) {
        let root = crate::frame_host::FrameHostBinding {
            frame: self.host.Root(),
            host: self.host,
        };
        let stop = crate::event_handling_unit::event_handler_frame::PageAutoscrollHost(
            root,
            self.controllers,
            Some(self.output.Emitter()),
        );
        // Root lookup may have reentered and installed the shared owner.
        self.controllers.autoscroll_services.borrow_mut().get_or_insert_with(|| {
            crate::event_handling_unit::mouse_autoscroll::PageMouseAutoscroll::new(engine, stop)
        });
    }
}

// Kept: widget event handling can be supplied independently of DOM dispatch.
pub trait IEventHandlingEngine: 'static {
    fn BindAutoscroll(&self, _binding: AutoscrollBinding<'_>) {}
    fn DragSourceEngine(&self) -> Option<&dyn interaction_event_handling::IDragSourceEngine> {
        None
    }
    fn ListensForCursorRefresh(&self, _refresh: CursorRefresh) -> bool {
        true
    }
    fn SelectCursor(&self, _input: CursorInput<'_>) -> CursorSelection {
        Ok(None)
    }
    fn CaretBrowsingEnabled(&self, _turn: &DispatchContext<'_, '_, '_>) -> bool {
        false
    }
    fn NodeWillBeRemoved(&self, _ctx: &ObservedDocument<'_>, _node: usize) {}
    // Existing custom handlers receive post-layout updates unless they opt out.
    fn ListensForPostLayoutHover(&self) -> bool {
        true
    }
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
    fn UpdateCursor(&self, _request: CursorUpdateRequest<'_>) -> CursorUpdate {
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
    scroll_controls: Box<dyn IScrollControlsEngine<dyn IFrameScrollbars>>,
}

impl WheelEventHandlingEngine {
    pub fn new(
        wheel: Box<dyn IWheelInputEngine>,
        scroll_controls: Box<dyn IScrollControlsEngine<dyn IFrameScrollbars>>,
    ) -> Self {
        Self { wheel, scroll_controls }
    }
}

impl Default for WheelEventHandlingEngine {
    fn default() -> Self {
        Self::new(Box::new(WheelInputEngine), Box::new(ScrollControlsEngine))
    }
}

impl IEventHandlingEngine for WheelEventHandlingEngine {
    fn ListensForCursorRefresh(&self, _refresh: CursorRefresh) -> bool {
        false
    }
    fn ListensForPostLayoutHover(&self) -> bool {
        false
    }
    fn Attach(&self, ctx: AttachedFrame<'_>) -> Option<HandlerRegistration> {
        ctx.frame
            .units
            .scrolling
            .BindScrollbars(&ctx.frame.units, self.scroll_controls.as_ref());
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
    fn UpdateCursor(&self, request: CursorUpdateRequest<'_>) -> CursorUpdate {
        request.FlushScrollbarActivities();
        CursorUpdate::Coalesced
    }
}

impl IEventHandlingEngine for EventHandlingEngine {
    fn BindAutoscroll(&self, binding: AutoscrollBinding<'_>) {
        binding.Install(self.AutoscrollEngine());
    }
    fn DragSourceEngine(&self) -> Option<&dyn interaction_event_handling::IDragSourceEngine> {
        Some(EventHandlingEngine::DragSourceEngine(self))
    }
    fn ListensForCursorRefresh(&self, refresh: CursorRefresh) -> bool {
        EventHandlingEngine::ListensForCursorRefresh(self, refresh)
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
        let Some(frame) = ctx.units.Input() else { return };
        let target = ctx.targets.Target(ctx.document.NodeHandle(node));
        let relations = crate::event_dispatcher::MouseRemovalRelations {
            document: ctx.document,
            targets: ctx.targets,
        };
        self.NotifyNodeWillBeRemoved(&NodeRemoval::new(
            &target,
            &relations,
            &frame.source_input.mouse,
            frame.PointerState(),
        ));
    }
    fn ListensForPostLayoutHover(&self) -> bool {
        EventHandlingEngine::ListensForPostLayoutHover(self)
    }
    fn HoveredElementDetached(&self, ctx: &ObservedDocument<'_>) {
        let Some(frame) = ctx.units.Input() else { return };
        if self.ShouldScheduleHoverUpdate(frame.Page().IsCursorVisible()) {
            if let Some(handler) = frame.Handler() {
                handler.ScheduleHoverStateUpdate();
            }
        }
    }
    fn ElementRemoved(&self, ctx: &ObservedDocument<'_>, node: usize) {
        if let Some(pointer) = ctx.units.Input().and_then(|input| input.PointerState()) {
            let target = ctx.targets.Target(ctx.document.NodeHandle(node));
            self.NotifyElementRemoved(&ElementRemoval::new(&target, pointer));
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
            .BindPointerControls(&ctx.frame.units, self.ScrollControls());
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
        frame.DragSourceEndedAt(document, event, operation, EventHandlingEngine::DragSourceEngine(self))
    }
    fn CaptureMouse(&self, frame: &Interaction<'_>, capture: bool) {
        frame.CaptureMouseEventsToWidget(capture)
    }
    fn Hover(
        &self,
        frame: &Interaction<'_>,
        document: &InteractionDocument,
    ) -> Result<(), InteractionError> {
        frame.RecomputeMouseHoverState(document, self)
    }
    fn Timer(
        &self,
        frame: &Interaction<'_>,
        task: &EventHandlerTimerTask,
    ) -> Result<(), InteractionError> {
        frame.RunEventHandlerTimer(task, self)
    }
    fn UpdateCursor(&self, request: CursorUpdateRequest<'_>) -> CursorUpdate {
        request.Refresh()
    }
}
