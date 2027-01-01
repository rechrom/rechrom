//! Blink drag target event ordering. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]
//! EventHandler's target drag transaction, event_handler.cc:1376-1520.
//! Call-scoped ports dispatch against canonical DOM identities; no borrows of
//! retained state survive author callbacks.
use interaction_default::core::page::drag_controller::{DragTargetAction, DragTargetOperation};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, dom::events::node_event_targets::DomEventTargets,
    input::event_handling_util::WebInputEventResult,
};
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
pub use interaction_input_frame::core::input::event_handler_drag::{
    DragTargetInput, DragTargetPhase, IDragTargetFrame,
};
use interaction_input_frame::core::input::{
    event_handler::EventHandlerTurn, mouse_drag_frame::FrameDragTarget,
};
use std::rc::Rc;

/// The drag target out of its user-agent shadow trees, as
/// HitTestResult::SetToShadowHostIfInUAShadowRoot (hit_test_result.cc:
/// 282-302) does for the hit's node; author shadow roots keep their
/// ownership.
fn DragTargetOutOfUserAgentShadow(
    document: &DomEventTargets,
    element: &EventTargetRef,
) -> Option<EventTargetRef> {
    document.RelatedNode(element, |d, mut node| {
        while let Some(root) = d.ContainingShadowRoot(node) {
            if d.ShadowRootMode(root)
                != Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
            {
                break;
            }
            node = d.OwnerShadowHost(node)?;
        }
        Some(node)
    })
}
/// One widget transaction. DOM phases across local frames use the same engine.
pub struct DragTargetTurn<'a, 'scope> {
    pub turn: &'a dyn EventHandlerTurn<'scope>,
    pub local_root: &'a Rc<()>,
    pub event: &'a WebMouseEvent,
    pub action: &'a DragTargetAction,
}

// Kept: the replaceable target side of EventHandler::UpdateDragAndDrop,
// CancelDragAndDrop and PerformDragAndDrop (event_handler.cc:1376-1523).
pub trait IDragTargetEngine {
    // web_frame_widget_impl.cc:650-750,1499-1525. Enter the Page controller
    // once and use this same engine for updates in each destination frame.
    fn HandleDrag(
        &self,
        input: DragTargetTurn<'_, '_>,
    ) -> Result<DragTargetOperation, &'static str> {
        let DragTargetTurn {
            turn,
            local_root,
            action,
            event,
        } = input;
        let dispatcher = turn.Dispatcher(local_root);
        let handler = turn.Frame(local_root).Handler();
        let drag = dispatcher.GetPage().GetDragController();
        // The Page's DragController observes this frame's Document while it runs
        // the drop target (ExecutionContextLifecycleObserver).
        drag.SetExecutionContext(dispatcher.ExecutionContextIdentity());
        let dispatch = |input: &DragTargetInput<'_>| self.HandleInput(input);
        let target = FrameDragTarget::new(turn, &*dispatcher, &handler, &dispatch);
        target.HandleTargetDrag(&drag, action, event)
    }

    fn HandleInput(&self, input: &DragTargetInput<'_>) -> WebInputEventResult;
}

pub struct DragTargetEngine;
impl IDragTargetEngine for DragTargetEngine {
    fn HandleInput(&self, input: &DragTargetInput<'_>) -> WebInputEventResult {
        let port = input.frame;
        let state = input.state;
        let event = input.event;
        let data = input.data;
        match input.phase {
            DragTargetPhase::Update => self.UpdateDragAndDrop(input),
            DragTargetPhase::Cancel | DragTargetPhase::Drop => {
                let target = state.Target();
                let result = target.map_or(WebInputEventResult::kNotHandled, |target| {
                    if let Some(result) = port.DispatchToLocalFrame(&target, input) {
                        return result;
                    }
                    if input.phase == DragTargetPhase::Cancel {
                        port.DispatchSourceDrag(event);
                        port.DispatchDrag("dragleave", &target, None, event, data);
                        WebInputEventResult::kNotHandled
                    } else {
                        port.DispatchDrag("drop", &target, None, event, data)
                    }
                });
                port.ClearDragState();
                state.Clear();
                result
            }
        }
    }
}
impl DragTargetEngine {
    fn UpdateDragAndDrop(&self, input: &DragTargetInput<'_>) -> WebInputEventResult {
        let (port, state, event, data) = (input.frame, input.state, input.event, input.data);
        use WebInputEventResult::kNotHandled;
        if !port.HasView() {
            return kNotHandled;
        }
        let target = port
            .HitTestInnerElement(event)
            .and_then(|element| DragTargetOutOfUserAgentShadow(&port.GetDocument(), &element));
        port.UpdateAutoscroll(target.as_ref(), event);
        let old = state.Target();
        let same = match (&old, &target) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let mut result = kNotHandled;
        if !same {
            // event_handler.cc:1416-1454. Enter the new target first.
            // The old child still needs the *update* at the new coordinates
            // to hit-test the exit and deliver its own dragleave.
            if let Some(target) = &target {
                result = port.DispatchToLocalFrame(target, input).unwrap_or_else(|| {
                    port.DispatchSourceDrag(event);
                    port.DispatchDrag("dragenter", target, old.as_ref(), event, data)
                });
            }
            if let Some(old) = &old {
                if let Some(child_result) = port.DispatchToLocalFrame(old, input) {
                    result = child_result;
                } else {
                    port.DispatchDrag("dragleave", old, target.as_ref(), event, data);
                }
            }
            if target.is_some() {
                state.SetOnlyDragOver(true);
            }
        } else if let Some(target) = &target {
            result = port.DispatchToLocalFrame(target, input).unwrap_or_else(|| {
                if !state.OnlyDragOver() {
                    port.DispatchSourceDrag(event);
                }
                let result = port.DispatchDrag("dragover", target, None, event, data);
                state.SetOnlyDragOver(false);
                result
            });
        }
        state.SetTarget(target);
        result
    }
}
