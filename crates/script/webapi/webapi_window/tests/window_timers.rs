//! DOMTimer registration through the generated Window members on the realm
//! global (`window_global::WindowGlobalScope::Invoke`) and the timer task
//! source's selection (`TakeTimerTask`). Moved from the facade's
//! `window_bindings.rs` tests.

use javascript::javascript_runtime::{
    HostBindingKind, HostBindingMember, HostCall, HostObjectRef, HostOperation, HostSymbol,
    HostValue,
};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webapi_window::performance::WindowPerformanceTiming;
use webapi_window::timers::{MAX_TIMER_NESTING_LEVEL, MINIMUM_NESTED_TIMER_INTERVAL_MS};
use webapi_window::window_global::{WindowGlobalScope, WindowTimerTask};

/// The member function of the generated Window operation `member`.
fn window_operation(member: &str) -> HostBindingMember {
    let window = webapi_window::bindings::INTERFACES
        .iter()
        .copied()
        .find(|entry| entry.name == "Window")
        .expect("the generated Window");
    let index = window
        .members
        .iter()
        .position(|entry| entry.name == member)
        .expect("a Window operation") as u32;
    webapi_bindings::binding_member::BindingMemberOf(window, index, HostBindingKind::Operation)
        .expect("a Window member function")
}

/// The generated wrapper's call: the global receiver, the selected overload
/// (1: a source string handler), the converted arguments.
fn register(window: &mut WindowGlobalScope, member: &str, delay: f64) -> u64 {
    let args = [
        HostValue::Object(HostObjectRef { id: 0 }),
        HostValue::Number(1.0),
        HostValue::String(member.into()),
        HostValue::Number(delay),
    ];
    let result = window
        .Invoke(
            &HostCall {
                receiver: 0,
                operation: HostOperation::kCall,
                member: "",
                symbol: HostSymbol::kNone,
                arguments: &args,
                binding: Some(window_operation(member)),
            },
            None,
        )
        .expect("a generated Window member");
    if let HostValue::Number(id) = result.value {
        id as u64
    } else {
        panic!("timer id")
    }
}

fn cancel(window: &mut WindowGlobalScope, member: &str, id: u64) {
    window.Invoke(
        &HostCall {
            receiver: 0,
            operation: HostOperation::kCall,
            member: "",
            symbol: HostSymbol::kNone,
            arguments: &[
                HostValue::Object(HostObjectRef { id: 0 }),
                HostValue::Number(id as f64),
            ],
            binding: Some(window_operation(member)),
        },
        None,
    );
}

fn take_timer(window: &mut WindowGlobalScope) -> Option<WindowTimerTask> {
    window.TakeTimerTask(Instant::now())
}

#[test]
fn timer_deadline_index_preserves_ties_cancellation_and_interval_reentry() {
    let mut window =
        WindowGlobalScope::new("test".into(), Rc::new(WindowPerformanceTiming::new()));
    let first = register(&mut window, "setTimeout", 1000.0);
    let interval = register(&mut window, "setInterval", 1000.0);
    let later = register(&mut window, "setTimeout", 1000.0);
    // Equal due times are deterministic here; the public registration path
    // normally calls Instant::now separately for each timer.
    let due = Instant::now() - Duration::from_millis(10);
    for (id, deadline) in [
        (first, due),
        (interval, due),
        (later, due + Duration::from_millis(1)),
    ] {
        window.timers.SetDueForTesting(id, deadline);
    }
    assert_eq!(window.timers.Next(), Some((first, due)));
    cancel(&mut window, "clearTimeout", first);
    cancel(&mut window, "cancelAnimationFrame", 999999);
    assert_eq!(window.timers.Next(), Some((interval, due)));
    assert!(matches!(take_timer(&mut window), Some(WindowTimerTask::Timer(timer)) if timer.repeating));
    assert!(window.timers.Get(interval).unwrap().due > due);
    assert_eq!(window.timers.DeadlineCount(), window.timers.Len());
    // A selected interval is already rescheduled before its callback can
    // cancel itself or register another timer.
    cancel(&mut window, "clearInterval", interval);
    let nested = register(&mut window, "setTimeout", 0.0);
    assert_eq!(window.timers.Next().unwrap().0, later);
    assert!(matches!(take_timer(&mut window), Some(WindowTimerTask::Timer(timer)) if !timer.repeating));
    assert_eq!(window.timers.Next().unwrap().0, nested);
    assert!(take_timer(&mut window).is_some());
    assert!(window.timers.IsEmpty());
    assert_eq!(window.timers.DeadlineCount(), 0);
    assert_eq!(window.timers.Next(), None);

    // Blink DOMTimer clamps deeply nested one-shot timers, and raises a
    // fast interval to the same floor after repeated fires cross the
    // nesting threshold.
    window.timers.SetNestingLevel(MAX_TIMER_NESTING_LEVEL);
    let clamped = register(&mut window, "setTimeout", 0.0);
    assert_eq!(window.timers.Get(clamped).unwrap().nesting_level, 7);
    assert_eq!(
        window.timers.Get(clamped).unwrap().interval_ms,
        MINIMUM_NESTED_TIMER_INTERVAL_MS
    );
    cancel(&mut window, "clearTimeout", clamped);

    window.timers.SetNestingLevel(0);
    let fast_interval = register(&mut window, "setInterval", 0.0);
    assert_eq!(window.timers.Get(fast_interval).unwrap().interval_ms, 1.0);
    for _ in 0..6 {
        window.timers.SetDueForTesting(fast_interval, due);
        assert!(take_timer(&mut window).is_some());
    }
    assert_eq!(
        window.timers.Get(fast_interval).unwrap().interval_ms,
        MINIMUM_NESTED_TIMER_INTERVAL_MS
    );
}
