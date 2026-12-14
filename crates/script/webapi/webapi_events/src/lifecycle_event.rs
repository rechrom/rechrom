//! Document lifecycle Events (moved from the lifecycle entry points of
//! crates/script/webapi/webapi/src/dom_bindings/services.rs; the facade's
//! `DOMJavaScriptBindings::{Create,PrepareLifecycleEventInvocation,Finish}LifecycleEvent`
//! call these).
//!
//! Document lifecycle events originate in Open while it owns the current
//! parser runtime. Chromium still creates one native Event before capture,
//! target and bubble listener selection; every phase and retained wrapper
//! observes that same owner.
use interaction::events::{
    Bubbles, Cancelable, ComposedMode, Event as NativeEvent, EventClock, EventRef, PhaseType,
};
use interaction::events::EventPhase;

/// Creates the trusted Blink Event of a document lifecycle step, as
/// Document / LocalDOMWindow / ScriptLoader create it:
/// Event::CreateBubble(kDOMContentLoaded), and Event::Create for
/// readystatechange, load and a script element's error
/// (ScriptElementBase::DispatchErrorEvent).
pub fn CreateLifecycleEvent(clock: &dyn EventClock, event_type: &str) -> EventRef {
    assert!(matches!(
        event_type,
        "DOMContentLoaded" | "readystatechange" | "load" | "error"
    ));
    let timestamp = clock.Now();
    let mut native = NativeEvent::new(
        event_type,
        if event_type == "DOMContentLoaded" {
            Bubbles::kYes
        } else {
            Bubbles::kNo
        },
        Cancelable::kNo,
        ComposedMode::kScoped,
        timestamp,
    );
    native.SetTrusted(true);
    EventRef::new(native)
}

/// Open drives document lifecycle propagation while the parser owns the
/// current runtime. Keep the translated EventTarget listener selection on
/// the same phase/filter state that EventDispatcher would establish for
/// each invocation of the canonical Event.
pub fn PrepareLifecycleEventInvocation(native: &EventRef, phase: EventPhase, capture_listeners: bool) {
    let mut owner = native.borrow_mut();
    let event = owner.BaseEventMut();
    if event.eventPhase() == PhaseType::kAtTarget {
        event.SetFireOnlyCaptureListenersAtTarget(false);
        event.SetFireOnlyNonCaptureListenersAtTarget(false);
    }
    let native_phase = match phase {
        EventPhase::kNone => PhaseType::kNone,
        EventPhase::kCapturing => PhaseType::kCapturingPhase,
        EventPhase::kAtTarget => PhaseType::kAtTarget,
        EventPhase::kBubbling => PhaseType::kBubblingPhase,
    };
    event.SetEventPhase(native_phase);
    if phase == EventPhase::kAtTarget {
        if capture_listeners {
            event.SetFireOnlyCaptureListenersAtTarget(true);
        } else {
            event.SetFireOnlyNonCaptureListenersAtTarget(true);
        }
    }
}

pub fn FinishLifecycleEvent(native: &EventRef) {
    let mut owner = native.borrow_mut();
    let event = owner.BaseEventMut();
    if event.eventPhase() == PhaseType::kAtTarget {
        event.SetFireOnlyCaptureListenersAtTarget(false);
        event.SetFireOnlyNonCaptureListenersAtTarget(false);
    }
    event.SetEventPhase(PhaseType::kNone);
    event.SetCurrentTarget(None);
    event.SetStopPropagation(false);
    event.SetStopImmediatePropagation(false);
}
