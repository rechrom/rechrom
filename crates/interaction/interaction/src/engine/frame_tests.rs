//! Exercise LocalFrame membership and the installed dispatch engine without
//! requiring a LayoutView, widget or browser scheduler.

use super::components::{
    DispatchContext, DispatchEventResult, EventDispatch, EventDispatchEngine, IEventDispatchEngine,
    InteractionComponents,
};
use super::{Interaction, InteractionEngine, InteractionFrameId};
use crate::input_events::HostEventClock;
use std::cell::Cell;
use std::rc::{Rc, Weak};

fn attach(engine: &InteractionEngine, id: InteractionFrameId) {
    attach_with_events(engine, id, crate::embedder::DocumentEventEngine::default());
}

fn attach_with_events(engine: &InteractionEngine, id: InteractionFrameId, events: crate::embedder::DocumentEventEngine) {
    let registration = events.RegisterDefaultActions(|registry| {
        engine.components.RegisterDefaultActions(registry);
    });
    let selections = Default::default();
    let frame = Interaction::from_components(
        Some(Box::new(super::document_events::FrameInteraction::new(
            engine.components.clone(),
            Rc::new(crate::event_handling_unit::FrameEventHandling::new(
                engine.event_handling().Page().clone(),
            )),
            &selections,
        ))),
        Rc::new(|_| {}),
        None,
        selections,
        registration.Bind(Rc::new(HostEventClock)),
    );
    frame.units.event_dispatch.Attach(id, &Default::default());
    engine.AttachFrame(id, frame);
}

#[test]
fn detaching_one_frame_preserves_the_other_frames_drag_and_in_flight_turn() {
    let engine = InteractionEngine::default();
    attach(&engine, 1);
    attach(&engine, 2);
    let page = engine.event_handling().Page();
    let second = engine.Frame(&2).unwrap();
    let owner = second.units.AttachedInput();
    let key = owner.ExecutionContextKey();
    let drag = owner.DragController();
    drag.SetExecutionContext(key);
    let weak = Rc::downgrade(owner);

    engine.DetachFrame(&1);
    assert!(page.Frame(1).is_none());
    assert!(drag.ObservesExecutionContext(key));
    assert!(Rc::ptr_eq(&page.Frame(2).unwrap(), owner));

    engine.DetachFrame(&2);
    assert!(page.Frame(2).is_none());
    assert!(!drag.ObservesExecutionContext(key));
    assert!(weak.upgrade().is_some());
    drop(second);
    assert!(weak.upgrade().is_none());
}

#[test]
fn detach_callback_can_reuse_a_frame_id_without_losing_the_new_input_binding() {
    struct ReplaceOnce(Weak<InteractionEngine>, Cell<bool>);
    impl IEventDispatchEngine for ReplaceOnce {
        fn Detach(&self, id: InteractionFrameId) {
            if !self.1.replace(true) {
                let engine = self.0.upgrade().unwrap();
                assert!(engine.Frame(&id).is_none());
                attach(&engine, id);
            }
        }
        fn Dispatch(
            &self,
            turn: &DispatchContext<'_, '_, '_>,
            dispatch: EventDispatch<'_>,
        ) -> DispatchEventResult {
            EventDispatchEngine.Dispatch(turn, dispatch)
        }
    }

    let engine = Rc::new(InteractionEngine::default());
    let events = crate::embedder::DocumentEventEngine::new(Box::new(ReplaceOnce(
        Rc::downgrade(&engine), Cell::new(false),
    )));
    attach_with_events(&engine, 7, events);
    let page = engine.event_handling().Page();
    let old = page.Frame(7).unwrap();
    let drag = old.DragController();
    drag.SetExecutionContext(old.ExecutionContextKey());
    engine.DetachFrame(&7);

    assert!(!drag.ObservesExecutionContext(old.ExecutionContextKey()));
    let replacement = engine.Frame(&7).unwrap();
    let current = page.Frame(7).unwrap();
    assert!(!Rc::ptr_eq(&old, &current));
    assert!(Rc::ptr_eq(replacement.units.AttachedInput(), &current));
    engine.DetachFrame(&7);
    assert!(page.Frame(7).is_none());
}

#[test]
fn cursor_update_visits_only_current_scroll_frames_before_the_installed_handler() {
    use super::components::{
        CursorUpdateRequest, IEventHandlingEngine, IScrollingEngine, InputResult, ScrollFrame,
    };
    use crate::embedder::scroll::ScrollSourceType;
    use crate::event_handling_unit::CursorUpdate;
    use crate::input_events::{BorrowedInputPacket, InputEvent};
    use crate::mutation::InteractionDocument;
    use std::cell::RefCell;

    type Calls = Rc<RefCell<Vec<(InteractionFrameId, &'static str)>>>;
    struct Scroll(Weak<InteractionEngine>, Calls, Cell<bool>);
    impl IScrollingEngine for Scroll {
        fn EnsureFrameScroll(&self, frame: ScrollFrame<'_>) {
            assert!(frame.autoscroll.is_none());
            self.1.borrow_mut().push((frame.id, "scroll"));
            if !self.2.replace(true) {
                let page = self.0.upgrade().unwrap();
                page.DetachFrame(&2);
                attach(&page, 2);
            }
        }

        fn SetProgrammaticScrollOffset(
            &self,
            _: InteractionFrameId,
            _: u64,
            _: gfx::Vector2dF,
            _: bool,
            _: ScrollSourceType,
        ) {
            unreachable!()
        }
    }

    struct Handler(Calls);
    impl IEventHandlingEngine for Handler {
        fn Input(
            &self,
            _: &Interaction<'_>,
            _: &InteractionDocument,
            _: &InputEvent,
            _: Option<BorrowedInputPacket<'_>>,
        ) -> InputResult {
            unreachable!()
        }

        fn UpdateCursor(&self, request: CursorUpdateRequest<'_>) -> CursorUpdate {
            self.0.borrow_mut().push((request.root, "cursor"));
            assert!(request.failures.is_empty());
            if request.force {
                CursorUpdate::Overridden
            } else {
                CursorUpdate::Coalesced
            }
        }
    }

    let calls = Calls::default();
    let page = Rc::new_cyclic(|weak| {
        InteractionEngine::new(InteractionComponents {
            scrolling: Some(Box::new(Scroll(weak.clone(), calls.clone(), Cell::new(false)))),
            handling: Some(Box::new(Handler(calls.clone()))),
            ..Default::default()
        })
    });
    attach(&page, 1);
    attach(&page, 2);
    assert_eq!(page.UpdateCursor(1, true, &mut Vec::new()), CursorUpdate::Overridden);
    assert_eq!(calls.take(), [(1, "scroll"), (1, "cursor")]);
    assert_eq!(page.UpdateCursor(1, false, &mut Vec::new()), CursorUpdate::Coalesced);
    assert_eq!(calls.take(), [(1, "scroll"), (2, "scroll"), (1, "cursor")]);
}

#[test]
fn cursor_lifecycle_distinguishes_missing_and_wheel_only_handlers() {
    use super::components::{ScrollControlsEngine, WheelEventHandlingEngine, WheelInputEngine};
    use crate::event_handling_unit::CursorUpdate;
    let mut parts = InteractionComponents::default();
    parts.handling = None;
    let page = InteractionEngine::new(parts);
    assert_eq!(page.UpdateCursor(1, false, &mut Vec::new()), CursorUpdate::NotReady);
    assert!(page.event_handling.get().is_none());

    let wheel = InteractionEngine::new(InteractionComponents {
        handling: Some(Box::new(WheelEventHandlingEngine::new(
            Box::new(WheelInputEngine),
            Box::new(ScrollControlsEngine),
        ))),
        ..Default::default()
    });
    assert_eq!(wheel.UpdateCursor(1, true, &mut Vec::new()), CursorUpdate::Coalesced);
}

#[test]
fn document_event_queries_do_not_install_widget_state() {
    use crate::embedder::DocumentEventEngine;
    use crate::events::{Event, EventRef};
    use crate::frame::PointerCaptureError;

    let engine = DocumentEventEngine::new(Box::new(EventDispatchEngine));
    let document: crate::InteractionDocument = Default::default();
    let root = {
        let owner = document.borrow();
        let tree = owner.GetDocument();
        tree.Node(tree.Root()).Id()
    };
    let registration = engine.RegisterDefaultActions(|_| {}).Attach(
        1, &document, Rc::new(|_| {}), Default::default(), Rc::new(HostEventClock),
    );
    let frame = registration.Frame();
    assert!(frame.units.Input().is_none());
    let event = EventRef::new(Event::CreateCancelableBubble("click", &HostEventClock));
    frame.DispatchEventForBindings(event, root, &document);
    assert!(!frame.Query().HasTransientUserActivation());
    assert!(!frame.Query().HasStickyUserActivation());
    assert!(!frame.Query().HasPointerCapture(&document, 1, root));
    assert_eq!(frame.SetPointerCapture(&document, 1, root), Err(PointerCaptureError::NoActivePointer));
    assert!(frame.Query().DragCaretSelection().is_none());
    assert!(!frame.TakeUnbufferedInputRequest());
    assert!(frame.units.Input().is_none());
}

#[test]
fn default_actions_are_scoped_to_the_document_and_can_delegate_or_consume() {
    use crate::engine::components::{IDefaultActionEngine, NodeActionContext};
    use crate::events::{Event, EventRef};
    use crate::mutation::{InteractionDocument, ScriptInvocation};
    use dom::default_actions::{
        DocumentDefaultAction, DocumentDefaultActionRegistry, IDocumentDefaultActionEngine,
    };
    use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Actions(Cell<usize>, Cell<usize>);
    impl IDocumentDefaultActionEngine for Actions {
        fn Action(
            &self, _: &RefCell<dom::DOM>, _: u64, _: &str, _: Option<u64>,
        ) -> Option<DocumentDefaultAction> {
            self.0.set(self.0.get() + 1);
            None
        }
    }
    impl IDefaultActionEngine for Actions {
        fn DefaultEventHandler(
            &self,
            ctx: &NodeActionContext<'_, '_, '_>,
            node: &EventTargetRef,
            event: &EventRef,
            _: Option<&dyn ScriptInvocation>,
        ) {
            self.1.set(self.1.get() + 1);
            if event.borrow().BaseEvent().r#type() == "delegate" {
                ctx.DocumentDefaultEventHandler(node, event);
            }
        }
    }
    let engine = crate::embedder::DocumentEventEngine::default();
    let actions = Rc::new(Actions::default());
    for (id, expected) in [(1, (1, 2)), (2, (3, 2)), (3, (3, 2))] {
        let document: InteractionDocument = Default::default();
        let root = {
            let owner = document.borrow();
            let tree = owner.GetDocument();
            tree.Node(tree.Root()).Id()
        };
        let registration = engine.RegisterDefaultActions(|registry| {
            if id != 3 {
                registry.RegisterDocumentActions(actions.clone());
            }
            if id == 1 {
                registry.RegisterInteractionActions(actions.clone());
            }
        });
        let events = registration.Attach(
            id, &document, Rc::new(|_| {}), Default::default(), Rc::new(HostEventClock),
        );
        assert!(events.Frame().units.interaction.is_none());
        for kind in ["delegate", "consume"] {
            let event = EventRef::new(Event::CreateCancelableBubble(kind, &HostEventClock));
            events.Frame().DispatchNativeDOMEvent(event, root, &document);
        }
        assert_eq!((actions.0.get(), actions.1.get()), expected);
    }
}
