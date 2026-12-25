//! Optional entry points for the separate scroll probe. Observe existing
//! trace spans without introducing a second timing path in any engine.
use browser_tracing as trace;
use std::ffi::c_char;

#[no_mangle]
extern "C" fn rechrom_probe_toolbar_height() -> u32 {
    browser_app::layout::BrowserLayout::MOBILE.top_height()
}

// Called from the probe's serial recording queue. Record a clock marker in
// the trace to align its relative time with the caller's media time.
#[no_mangle]
extern "C" fn rechrom_probe_trace_start(clock: extern "C" fn() -> f64) -> bool {
    let categories = [
        "compositor",
        "compositor.draw",
        "compositor.raster",
        "renderer",
        "input",
    ];
    if trace::start(trace::StartOptions {
        included_categories: categories.into_iter().map(str::to_owned).collect(),
        ..Default::default()
    })
    .is_err()
    {
        return false;
    }
    trace::instant("renderer", "Probe.Clock", &[("media", clock())]);
    true
}

type Emit = extern "C" fn(*const c_char, f64, f64, f64);

type Fling = extern "C" fn(f64, f64, f64, f64, f64);

#[no_mangle]
extern "C" fn rechrom_probe_trace_stop(emit: Emit, fling: Fling) -> bool {
    let Ok(id) = trace::stop() else { return false };
    let Ok(snapshot) = trace::snapshot(Some(id)) else {
        return false;
    };
    let Some(start) = snapshot.instants.iter().find(|e| e.name == "Probe.Clock") else {
        return false;
    };
    let Some(media) = start.fields.get("media") else {
        return false;
    };
    let epoch = media - start.start_ns as f64 * 1e-9;
    for event in snapshot.instants.iter().filter(|e| e.name == "FlingStart") {
        let value = |key: &str| event.fields.get(key).copied().unwrap_or(f64::NAN);
        fling(
            epoch + event.start_ns as f64 * 1e-9,
            value("release_x"),
            value("release_y"),
            value("first_step_s"),
            value("velocity_y"),
        );
    }
    for span in snapshot.spans.iter().filter(|s| !s.incomplete) {
        let name = match span.name.as_str() {
            "RasterTask" => c"rasterTask",
            "Impl.Tick" => c"compositorTick",
            "Renderer.DrawFrame" => c"rendererDraw",
            "Compositor.Draw.CalculateRenderPasses"
                if span.fields.contains_key("missing_tiles") =>
            {
                c"tileStats"
            }
            _ => continue,
        };
        emit(
            name.as_ptr(),
            epoch + span.start_ns as f64 * 1e-9,
            span.duration_ns as f64 * 1e-9,
            span.fields.get("missing_tiles").copied().unwrap_or(0.),
        );
    }
    emit(
        c"traceDropped".as_ptr(),
        epoch,
        0.,
        snapshot.dropped_events as f64,
    );
    true
}
