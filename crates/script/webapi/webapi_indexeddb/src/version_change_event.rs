//! IDBVersionChangeEvent (modules/indexeddb/idb_version_change_event.{h,cc}
//! at 6c1d401f) and the area's event dispatch along a request's path
//! (idb_event_dispatcher.cc).

use crate::idl::IDBDataLossAmount;
use interaction::events::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface, EventRef,
    EventTarget, EventTargetRef, PhaseType, ScopedEventListenerInvoker,
};
use std::rc::Rc;

/// IDBVersionChangeEvent: an Event with the versions of a version change.
pub struct IDBVersionChangeEvent {
    base: Event,
    old_version: u64,
    new_version: Option<u64>,
    data_loss: IDBDataLossAmount,
    data_loss_message: String,
}

impl IDBVersionChangeEvent {
    /// IDBVersionChangeEvent(type, old_version, new_version) (the trusted
    /// events: Bubbles::kNo, Cancelable::kNo; idb_version_change_event.cc
    /// 35-47).
    pub fn Create(event_type: &str, old_version: u64, new_version: Option<u64>, clock: &dyn EventClock) -> EventRef {
        let mut base = Event::WithClock(event_type, Bubbles::kNo, Cancelable::kNo, ComposedMode::kScoped, clock);
        base.SetTrusted(true);
        EventRef::new(Self {
            base,
            old_version,
            new_version,
            data_loss: IDBDataLossAmount::None,
            data_loss_message: String::new(),
        })
    }

    /// IDBVersionChangeEvent::Create(type, initializer)
    /// (idb_version_change_event.cc:49-64).
    pub fn WithInitializer(
        event_type: &str,
        init: &EventInit,
        old_version: u64,
        new_version: Option<u64>,
        data_loss: IDBDataLossAmount,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            base: Event::WithInitializer(event_type, init, clock.Now()),
            old_version,
            new_version,
            data_loss,
            data_loss_message: String::new(),
        }
    }

    pub fn oldVersion(&self) -> u64 {
        self.old_version
    }
    pub fn newVersion(&self) -> Option<u64> {
        self.new_version
    }
    pub fn dataLoss(&self) -> IDBDataLossAmount {
        self.data_loss
    }
    pub fn dataLossMessage(&self) -> &str {
        &self.data_loss_message
    }
}

impl EventInterface for IDBVersionChangeEvent {
    fn BaseEvent(&self) -> &Event {
        &self.base
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.base
    }
    fn InterfaceName(&self) -> &str {
        "IDBVersionChangeEvent"
    }
}

/// A trusted Event of the request / transaction lifecycle:
/// Event::Create, CreateBubble and CreateCancelableBubble.
pub fn CreateEvent(event_type: &str, bubbles: bool, cancelable: bool, clock: &dyn EventClock) -> EventRef {
    let mut event = Event::WithClock(
        event_type,
        if bubbles { Bubbles::kYes } else { Bubbles::kNo },
        if cancelable { Cancelable::kYes } else { Cancelable::kNo },
        ComposedMode::kScoped,
        clock,
    );
    event.SetTrusted(true);
    EventRef::new(event)
}

/// What a dispatch reports to the IDB lifecycle that follows it.
pub struct DispatchOutcome {
    /// Event::defaultPrevented (DispatchEventResult::kCanceledByEventHandler).
    pub canceled: bool,
    /// Event::LegacyDidListenersThrow.
    pub listeners_threw: bool,
}

/// IDBEventDispatcher::Dispatch (idb_event_dispatcher.cc:38-70): capture
/// from the last target down, the target, then bubble up the path
/// (`targets[0]` the event's target: request -> transaction -> database).
pub fn Dispatch(
    event: &EventRef,
    targets: &[Rc<EventTarget>],
    invoker: &dyn ScopedEventListenerInvoker,
) -> DispatchOutcome {
    let Some(first) = targets.first() else {
        return DispatchOutcome {
            canceled: false,
            listeners_threw: false,
        };
    };
    let current = |target: &Rc<EventTarget>| -> EventTargetRef { target.clone() };
    event.borrow_mut().BaseEventMut().SetTarget(Some(current(first)));
    event.borrow_mut().BaseEventMut().SetEventPhase(PhaseType::kCapturingPhase);
    let mut done = false;
    for target in targets.iter().skip(1).rev() {
        event.borrow_mut().BaseEventMut().SetCurrentTarget(Some(current(target)));
        target.FireEventListenersWithInvoker(event, Some(invoker));
        if event.borrow().BaseEvent().PropagationStopped() {
            done = true;
            break;
        }
    }
    if !done {
        event.borrow_mut().BaseEventMut().SetEventPhase(PhaseType::kAtTarget);
        event.borrow_mut().BaseEventMut().SetCurrentTarget(Some(current(first)));
        first.FireEventListenersWithInvoker(event, Some(invoker));
        let stop = {
            let event = event.borrow();
            let base = event.BaseEvent();
            base.PropagationStopped() || !base.bubbles() || base.cancelBubble()
        };
        if !stop {
            event.borrow_mut().BaseEventMut().SetEventPhase(PhaseType::kBubblingPhase);
            for target in targets.iter().skip(1) {
                event.borrow_mut().BaseEventMut().SetCurrentTarget(Some(current(target)));
                target.FireEventListenersWithInvoker(event, Some(invoker));
                let stop = {
                    let event = event.borrow();
                    let base = event.BaseEvent();
                    base.PropagationStopped() || base.cancelBubble()
                };
                if stop {
                    break;
                }
            }
        }
    }
    let mut borrowed = event.borrow_mut();
    let base = borrowed.BaseEventMut();
    base.SetCurrentTarget(None);
    base.SetEventPhase(PhaseType::kNone);
    DispatchOutcome {
        canceled: base.defaultPrevented(),
        listeners_threw: base.LegacyDidListenersThrow(),
    }
}
