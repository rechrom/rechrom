//! WebFrameWidgetImpl drag dispatch. The keyboard and gesture children
//! live alongside this package under event_handling/.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15

// Source: web_frame_widget_impl.cc:650-750,1499-1525 (DragTargetDragEnter,
// DragTargetDragOver, DragTargetDragLeave, DragTargetDrop and
// DragTargetDragEnterOrOver): the widget hands each drag target action to
// GetPage()->GetDragController() with *local_root_->GetFrame(), whose
// EventHandler and Document the controller reaches as the frame's drop
// target (core `FrameDragTarget`) for this input's turn.
pub fn DragTarget<'scope>(
    turn: &dyn crate::core::input::event_handler::EventHandlerTurn<'scope>,
    local_root: &std::rc::Rc<()>,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    engine: &dyn interaction_drag::IDragTargetEngine,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, &'static str> {
    use crate::core::input::mouse_drag_frame::FrameDragTarget;
    let dispatcher = turn.Dispatcher(local_root);
    let handler = turn.Frame(local_root).Handler();
    let drag = dispatcher.GetPage().GetDragController();
    // The Page's DragController observes this frame's Document while it runs
    // the drop target (ExecutionContextLifecycleObserver).
    drag.SetExecutionContext(dispatcher.ExecutionContextIdentity());
    let target = FrameDragTarget::new(turn, &*dispatcher, &handler, engine);
    target.HandleTargetDrag(&drag, action, event)
}

// Source: web_frame_widget_impl.cc:752-791 (DragSourceEndedAt and its
// DragSourceSystemDragEnded runner): the local root's EventHandler routes
// the completion (event_handler.cc:2477-2493), then the Page's
// DragController ends the drag.
pub fn DragSourceEndedAt<'scope>(
    turn: &dyn crate::core::input::event_handler::EventHandlerTurn<'scope>,
    local_root: &std::rc::Rc<()>,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
) {
    turn.Frame(local_root)
        .Handler()
        .DragSourceEndedAt(turn, event, operation);
    // DragSourceSystemDragEnded: GetPage()->GetDragController().DragEnded().
    turn.Dispatcher(local_root)
        .GetPage()
        .GetDragController()
        .DragEnded();
}
