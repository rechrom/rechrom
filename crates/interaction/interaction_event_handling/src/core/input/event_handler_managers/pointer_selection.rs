use super::*;
use interaction_editing::core::editing::{
    frame_mouse_selection::{FrameMouseSelection, SelectionControllerServices},
    frame_selection_positions::SelectionFrameView,
};
use interaction_default::core::page::drag_controller::{DragTargetAction, DragTargetOperation};

// Kept: a frame with native selection lends its SelectionController, drag
// transaction and editing dispatch to one input. The generic event managers
// must also run on frames that have none of these owners.
pub trait IPointerSelection<'scope> {
    fn Dispatcher(&self) -> &dyn LocalFrameEventDispatch<'scope>;
    /// Bind selection geometry and its document owners for one manager call.
    fn BindMouseSelection<'a>(
        &'a self,
        state: Rc<SelectionControllerState>,
        view: Rc<dyn SelectionFrameView + 'a>,
        services: &'a dyn SelectionControllerServices,
    ) -> Rc<FrameMouseSelection<'a>>;
    // MouseEventManager::HandleMouseFocus (mouse_event_manager.cc:541-639).
    fn IsRange(&self) -> bool;
    fn ClearSelection(&self);
    fn IsNodeFullyContainedInSelection(&self, element: &EventTargetRef) -> bool;

    /// LocalFrame::Selection().Contains(point) (frame_selection.cc) over the
    /// frame's selection geometry; `point` is in the frame's contents.
    fn FrameSelectionContains(
        &self,
        point: interaction_input::public::common::input::web_pointer_properties::PointF,
    ) -> bool;
    /// Node::CanStartSelection (node.cc) of one of the frame Document's
    /// Nodes, over the frame's selection positions.
    fn CanStartSelection(&self, node: &EventTargetRef) -> bool;
    /// The frame's editing dispatch (Editor, TextEvent) a drop edits through.
    fn EditingDispatch(
        &self,
    ) -> &dyn interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch;

    fn ShowKeyboardContextMenu(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        handler: &super::super::event_handler::EventHandler,
    ) {
        handler.ShowNonLocatedContextMenu(
            turn,
            None,
            interaction_input::ui::base::mojom::menu_source_type::MenuSourceType::kKeyboard,
        );
    }
    fn DragTarget(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        root: &Rc<()>,
        action: &DragTargetAction,
        event: &WebMouseEvent,
    ) -> Result<DragTargetOperation, &'static str> {
        crate::core::frame::web_frame_widget_impl::DragTarget(turn, root, action, event)
    }
    fn DragSourceEndedAt(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        root: &Rc<()>,
        event: &WebMouseEvent,
        operation: DragOperation,
    ) {
        crate::core::frame::web_frame_widget_impl::DragSourceEndedAt(turn, root, event, operation)
    }
    fn IsOverSharedHighlight(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        frame: &Rc<()>,
        hit: &Hit,
    ) -> bool {
        use interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType;
        super::super::mouse_selection_frame::AnnotationAtHit(turn, frame, self.Dispatcher(), hit)
            == Some(MarkerAnnotationType::SharedHighlight)
    }

    fn InitializeSelectionState(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
    ) {
        member.With(turn, self.Dispatcher(), &mut |controller, _| {
            controller.InitializeSelectionState()
        })
    }

    fn NotifySelectionChanged(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
    ) {
        member.With(turn, self.Dispatcher(), &mut |controller, _| {
            controller.NotifySelectionChanged()
        })
    }

    fn HasExtendedSelection(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> bool {
        let mut extended = false;
        member.With(turn, self.Dispatcher(), &mut |controller, _| {
            extended = controller.HasExtendedSelection()
        });
        extended
    }

    fn HandleRepeatedTapDown(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        result: &Hit,
    ) -> bool {
        let mut handled = false;
        member.With(turn, self.Dispatcher(), &mut |controller, prepared| {
            handled = controller
                .HandleMousePressEvent(&MouseEventWithSelectionHit { event, hit: result }, prepared)
        });
        super::super::mouse_selection_frame::ActivateFocusedTextControlSelection(self.Dispatcher());
        handled
    }

    fn HandleGestureLongPress(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &Hit,
    ) -> bool {
        let mut handled = false;
        member.With(turn, self.Dispatcher(), &mut |controller, prepared| {
            handled = controller.HandleGestureLongPress(
                result,
                foundation::RuntimeEnabledFeatures::LongPressLinkSelectTextEnabled(),
                prepared,
            )
        });
        handled
    }

    fn HandleGestureTwoFingerTap(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &Hit,
    ) {
        member.With(turn, self.Dispatcher(), &mut |controller, prepared| {
            controller.HandleGestureTwoFingerTap(result, prepared)
        })
    }

    fn PassMousePressEventToSubframe(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) {
        member.With(turn, self.Dispatcher(), &mut |controller, prepared| {
            controller.PassMousePressEventToSubframe(
                &MouseEventWithSelectionHit {
                    event: &event.event,
                    hit: &event.result,
                },
                prepared,
            )
        });
        super::super::mouse_selection_frame::ActivateFocusedTextControlSelection(self.Dispatcher());
    }

    fn HandleDragDropIfPossible(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        gesture: &GestureEventWithHitTestResults<FrameGestureHit>,
        pointer_id: i32,
    ) -> DragHandlingResult {
        let dispatcher = self.Dispatcher();
        let manager = member.Manager();
        let event =
            manager.PrepareDragDropMouseEvent(dispatcher.Clock(), &gesture.event, pointer_id);
        let drag = member.Drag(turn, dispatcher);
        manager.HandleDragDropIfPossibleWithPorts(
            &drag.Ports(),
            &DragHit { event: &event },
            gesture.event.primary_pointer_type,
        )
    }

    fn UpdateSelectionForMouseDrag(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
    ) {
        let dispatcher = self.Dispatcher();
        let has_view = dispatcher.View().is_some();
        let point = member.state_.LastKnownMousePositionInRootFrame();
        super::super::mouse_selection_frame::WithMouseSelection(
            turn,
            &member.frame_,
            dispatcher,
            |selection| {
                selection
                    .Controller()
                    .UpdateSelectionForMouseDragInRootFrame(
                        (point.x() as f64, point.y() as f64),
                        has_view,
                        selection.as_ref(),
                    )
            },
        );
    }

    fn HandleMousePressEvent(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let dispatcher = self.Dispatcher();
        let document = dispatcher.GetDocument();
        let frame = FrameMousePress {
            dispatcher,
            drag: member.Drag(turn, dispatcher),
        };
        member.RunDefault(turn, event, dispatcher, |manager, ports, hit| {
            manager.HandleMousePressEventWithDefaultPorts(&frame, &document, hit, || {
                let swallowed = ports.HandleSelectionMousePress(hit);
                let press = manager.MousePressNode();
                let may_autoscroll = ports.MouseDownMayStartSelect()
                    || press
                        .as_ref()
                        .is_some_and(|node| ports.HasUserScrollableLayoutBox(node));
                (swallowed, may_autoscroll)
            })
        })
    }

    fn HandleMouseDraggedEvent(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let dispatcher = self.Dispatcher();
        let drag = member.Drag(turn, dispatcher);
        member.RunDefault(turn, event, dispatcher, |manager, ports, hit| {
            // MouseEventManager::HandleDrag over the frame's drag
            // transaction (mouse_event_manager.cc:936-1031).
            let handle_drag = |hit: &MouseDefaultEvent<'_>, initiator| {
                manager.HandleDragWithPorts(&drag.Ports(), &DragHit { event: hit.event }, initiator)
            };
            manager.HandleMouseDraggedEventWithDefaultPorts(ports, &handle_drag, hit)
        })
    }

    fn HandleMouseReleaseEvent(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        member.RunDefault(turn, event, self.Dispatcher(), |manager, ports, hit| {
            manager.HandleMouseReleaseEventWithDefaultPorts(ports, hit)
        })
    }
}
