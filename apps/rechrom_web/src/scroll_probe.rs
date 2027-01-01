//! Test-only UI-worker access to the shared engine trace, like the iOS scroll probe.
//! The regular SDK has no recording exports.
use browser_tracing as trace;

// WheelSample is backdated to the DOM event. Mark actual worker receipt
// separately so message transit cannot look like BeginFrame overtaking input.
pub(super) fn wheel_received(sample: std::time::Instant) {
    if trace::enabled() {
        let _scope = trace::scope(trace::Context {
            input_id: trace::instant_id(sample),
            ..Default::default()
        });
        trace::instant("input", "WheelReceived", &[]);
    }
}

#[no_mangle]
extern "C" fn scroll_trace_start() -> bool {
    let Ok(extra) = super::INPUT.with_borrow(|bytes| serde_json::from_slice::<Vec<String>>(bytes))
    else {
        return false;
    };
    trace::start(trace::StartOptions {
        // The recorded trackpad replay includes pauses and long momentum tails.
        max_events: 350_000,
        included_categories: [
            "input",
            "compositor.input",
            "compositor.scheduler",
            "compositor",
            "frame",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain(extra)
        .collect(),
        ..Default::default()
    })
    .is_ok()
}

// The caller copies the JSON synchronously, before the next UI worker event.
// Reuse the existing staging buffer. Return length:address as a wasm i64.
#[no_mangle]
extern "C" fn scroll_trace_stop() -> u64 {
    let Ok(id) = trace::stop() else { return 0 };
    let Ok(snapshot) = trace::snapshot(Some(id)) else {
        return 0;
    };
    super::INPUT.with_borrow_mut(|bytes| {
        bytes.clear();
        if serde_json::to_writer(&mut *bytes, &snapshot).is_err() {
            return 0;
        }
        ((bytes.len() as u64) << 32) | (bytes.as_ptr() as u64)
    })
}
