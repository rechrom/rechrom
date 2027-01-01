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
    let frame = Interaction::from_components(
        engine.components.clone(),
        engine.event_handling().Page().clone(),
        Rc::new(|_| {}),
        None,
        Default::default(),
        Rc::new(HostEventClock),
    );
    engine.AttachFrame(id, frame);
}

#[test]
fn detaching_one_frame_preserves_the_other_frames_drag_and_in_flight_turn() {
    let engine = InteractionEngine::default();
    attach(&engine, 1);
    attach(&engine, 2);
    let page = engine.event_handling().Page();
    let second = engine.Frame(&2).unwrap();
    let owner = &second.units.event_handling;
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

    let engine = Rc::new_cyclic(|weak| {
        InteractionEngine::new(InteractionComponents {
            events: Box::new(ReplaceOnce(weak.clone(), Cell::new(false))),
            ..Default::default()
        })
    });
    attach(&engine, 7);
    let page = engine.event_handling().Page();
    let old = page.Frame(7).unwrap();
    let drag = old.DragController();
    drag.SetExecutionContext(old.ExecutionContextKey());
    engine.DetachFrame(&7);

    assert!(!drag.ObservesExecutionContext(old.ExecutionContextKey()));
    let replacement = engine.Frame(&7).unwrap();
    let current = page.Frame(7).unwrap();
    assert!(!Rc::ptr_eq(&old, &current));
    assert!(Rc::ptr_eq(&replacement.units.event_handling, &current));
    engine.DetachFrame(&7);
    assert!(page.Frame(7).is_none());
}
