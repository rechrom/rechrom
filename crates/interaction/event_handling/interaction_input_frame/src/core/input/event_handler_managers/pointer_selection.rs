use super::super::mouse_selection_frame::{
    ActivateFocusedTextControlSelection, WithMouseSelection,
};
use super::*;
use interaction_editing::SelectionControllerServices;
use interaction_editing::{
    FrameMouseSelection, IPointerSelectionEngine, MouseEventWithSelectionHit,
};

/// The selection parent pairs the frame client with its own pointer engine.
/// Both borrows expire at the end of this dispatch.
pub struct PointerSelectionBinding<'call, 'scope> {
    pub client: &'call dyn IPointerSelection<'scope>,
    pub engine: &'call dyn IPointerSelectionEngine,
}

// Kept: a frame with native selection lends its SelectionController
// and editing dispatch to one input. The generic event managers
// must also run on frames that have none of these owners.
pub trait IPointerSelection<'scope> {
    fn Dispatcher(&self) -> &dyn LocalFrameEventDispatch<'scope>;
    /// Bind selection geometry and its document owners for one manager call.
    fn BindMouseSelection<'a>(
        &'a self,
        state: Rc<SelectionControllerState>,
        services: &'a dyn SelectionControllerServices,
    ) -> FrameMouseSelection<'a>;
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
}

// Each manager operation keeps the pair selected on entry. Reentrant
// input binds its own pair, without changing the interrupted call.
impl<'scope> PointerSelectionBinding<'_, 'scope> {
    pub(super) fn IsOverSharedHighlight(
        &self,
        turn: &dyn EventHandlerTurn<'scope>,
        frame: &Rc<()>,
        hit: &Hit,
    ) -> bool {
        use interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType;
        WithMouseSelection(turn, frame, self, |selection| {
            selection.AnnotationAtHit(hit) == Some(MarkerAnnotationType::SharedHighlight)
        })
    }

    pub(super) fn InitializeSelectionState(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
    ) {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.InitializeSelectionState(frame)
        })
    }

    pub(super) fn HasExtendedSelection(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
    ) -> bool {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.HasExtendedSelection(frame)
        })
    }

    pub(super) fn HandleRepeatedTapDown(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &WebMouseEvent,
        result: &Hit,
    ) -> bool {
        let handled = WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine
                .HandleMousePressEvent(frame, &MouseEventWithSelectionHit { event, hit: result })
        });
        ActivateFocusedTextControlSelection(self.client.Dispatcher());
        handled
    }

    pub(super) fn UpdateSelectionForContextMenuEvent(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        event: interaction_editing::SelectionContextMenuEvent,
        hit: &Hit,
        position: (f64, f64),
    ) {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.UpdateSelectionForContextMenuEvent(frame, event, hit, position)
        })
    }

    pub(super) fn HandleGestureLongPress(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &Hit,
    ) -> bool {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.HandleGestureLongPress(
                frame,
                result,
                foundation::RuntimeEnabledFeatures::LongPressLinkSelectTextEnabled(),
            )
        })
    }

    pub(super) fn HandleGestureTwoFingerTap(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        result: &Hit,
    ) {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.HandleGestureTwoFingerTap(frame, result)
        })
    }

    pub(super) fn PassMousePressEventToSubframe(
        &self,
        member: &FrameSelectionController,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) {
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.PassMousePressEventToSubframe(
                frame,
                &MouseEventWithSelectionHit {
                    event: &event.event,
                    hit: &event.result,
                },
            )
        });
        ActivateFocusedTextControlSelection(self.client.Dispatcher());
    }

    pub(super) fn UpdateSelectionForMouseDrag(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
    ) {
        let dispatcher = self.client.Dispatcher();
        let has_view = dispatcher.View().is_some();
        let point = member.State().LastKnownMousePositionInRootFrame();
        WithMouseSelection(turn, &member.frame_, self, |frame| {
            self.engine.UpdateSelectionForMouseDragInRootFrame(
                frame,
                (point.x() as f64, point.y() as f64),
                has_view,
            )
        });
        ActivateFocusedTextControlSelection(dispatcher);
    }

    pub(super) fn HandleMousePressEvent(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        let dispatcher = self.client.Dispatcher();
        let document = dispatcher.GetDocument();
        let frame = FrameMousePress {
            dispatcher,
            drag: member.Drag(turn, dispatcher),
        };
        member.RunDefault(turn, event, self, |manager, ports, hit| {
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

    pub(super) fn HandleSelectionDrag(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        member.RunDefault(turn, event, self, |manager, ports, hit| {
            manager.HandleSelectionDrag(ports, hit)
        })
    }

    pub(super) fn HandleMouseReleaseEvent(
        &self,
        member: &FrameMouseEventManager,
        turn: &dyn EventHandlerTurn<'scope>,
        event: &MouseEventWithHitTestResults,
    ) -> WebInputEventResult {
        member.RunDefault(turn, event, self, |manager, ports, hit| {
            manager.HandleMouseReleaseEventWithDefaultPorts(ports, hit)
        })
    }
}
