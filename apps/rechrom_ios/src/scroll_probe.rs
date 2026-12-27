//! Optional entry points for the separate scroll probe. Observe existing
//! trace spans without introducing a second timing path in any engine.
use browser_app::layout::BrowserLayout;
use browser_tracing as trace;
use std::ffi::c_char;

// The measurement strip covers the browser's top row.
pub(super) const LAYOUT: BrowserLayout = BrowserLayout::MOBILE_TOP;

#[no_mangle]
extern "C" fn rechrom_probe_toolbar_height() -> u32 {
    LAYOUT.top_height()
}

// Called from the probe's serial recording queue. Record a clock marker in
// the trace to align its relative time with the caller's media time.
#[no_mangle]
extern "C" fn rechrom_probe_trace_start(clock: extern "C" fn() -> f64) -> bool {
    let mut categories = vec![
        "compositor",
        "compositor.draw",
        "compositor.input",
        "compositor.scheduler",
        "compositor.raster",
        "renderer",
        "input",
    ];
    // Priority geometry can produce a span per layer per frame. Keep it
    // separate from the normal latency capture, especially on long pages.
    if std::env::var_os("RECHROM_PROBE_TILE_TRACE").is_some() {
        categories.push("compositor.tile");
    }
    if trace::start(trace::StartOptions {
        // Six rapid flings with heavy raster work exceed 250k events.
        max_events: 500_000,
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

type Emit = extern "C" fn(*const c_char, f64, f64, f64, u64);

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
    for event in &snapshot.instants {
        let tag = match event.name.as_str() {
            "Touch.PanDelta" => {
                emit(
                    c"panDelta".as_ptr(),
                    epoch + event.start_ns as f64 * 1e-9,
                    0.,
                    event.fields.get("dy").copied().unwrap_or_default(),
                    event.fields.get("id").copied().unwrap_or_default() as u64,
                );
                continue;
            }
            "Touch.Async" => Some(c"asyncTouch"),
            "Touch.Blocking" => Some(c"blockingTouch"),
            "Touch.Document" => Some(c"documentTouch"),
            "Touch.Ack" => Some(c"touchAck"),
            "Touch.Defer" => Some(c"panDeferred"),
            "Window.Expected" => Some(c"windowExpected"),
            "Window.Empty" => Some(c"windowEmpty"),
            "Window.Prepared" => Some(c"windowPrepared"),
            "Window.Tick" => Some(c"windowTick"),
            "Window.Draw" => Some(c"windowDraw"),
            "Window.Aggregate" => Some(c"aggregate"),
            "Window.Aggregated" => Some(c"aggregatedSurface"),
            "Window.SwapAck" => Some(c"swapAck"),
            "FlingStart" => None,
            _ => continue,
        };
        if let Some(tag) = tag {
            let id = event.fields.get("id").copied().unwrap_or_default();
            // iOS preserves the final UITouch timestamp in host seconds.
            // Do not add the trace epoch again when exporting this value.
            if matches!(event.name.as_str(), "Touch.Async" | "Touch.Blocking") {
                if let Some(&sample) = event.fields.get("sample_time") {
                    if sample.is_finite() && sample > 0. {
                        emit(c"touchSample".as_ptr(), sample, 0., id, 0);
                    }
                }
            }
            emit(
                tag.as_ptr(),
                epoch + event.start_ns as f64 * 1e-9,
                0.,
                id,
                event.fields.get("present_sequence").copied().unwrap_or_default() as u64,
            );
            continue;
        }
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
        if span.category == "compositor.tile" {
            let field = |key: &str| span.fields.get(key).copied().unwrap_or(0.);
            let sample = |name: &std::ffi::CStr, value, id| {
                emit(
                    name.as_ptr(),
                    epoch + span.start_ns as f64 * 1e-9,
                    span.duration_ns as f64 * 1e-9,
                    value,
                    id,
                );
            };
            match span.name.as_str() {
                "Compositor.Tile.UpdatePriorityGeometry" => {
                    let tree = field("tree") as u64;
                    sample(c"tileVisibleBottom", field("visible_y") + field("visible_height"), tree);
                    sample(c"tileSkewBottom", field("skewport_y") + field("skewport_height"), tree);
                    sample(c"tileInterestBottom", field("eventually_y") + field("eventually_height"), tree);
                }
                "Compositor.Tile.AssignMemoryAndSelectRasterWork" => {
                    sample(c"tileAssign", field("scheduled_raster_tiles"), field("stop_reason") as u64);
                    sample(c"tileBytes", field("final_memory_bytes"), 0);
                }
                "Compositor.Tile.TrimPrepaint" => sample(c"tileTrim", field("freed_tiles"), 0),
                "Compositor.Tile.Prepare" => sample(c"tilePrepare", 0., 0),
                _ => {}
            }
            continue;
        }
        let name = match span.name.as_str() {
            "RasterTask" => c"rasterTask",
            "Impl.Tick" => c"compositorTick",
            "PageCompositor.PhysicalBeginFrame" => c"physicalBeginFrame",
            "Compositor.Input.ScrollBegin" => c"scrollBegin",
            "Compositor.Input.ScrollUpdate" => c"scrollUpdate",
            "Compositor.Input.Dispatch" => c"inputDispatch",
            "Compositor.Scheduler.BeginImplFrameDeadline" => c"implDeadline",
            "Compositor.Scheduler.PendingBeginFrame" => c"pendingBeginFrame",
            "Compositor.Draw.PrepareToDraw" => c"prepareDraw",
            "Compositor.Draw.UpdateTreeDrawProperties" => c"drawProperties",
            "Compositor.Draw.CalculateProperties" => c"calculateProperties",
            "Compositor.Draw.OcclusionWalk" => c"occlusionWalk",
            "TouchAdmission" => c"touchAdmission",
            "Page.DispatchFrameInput" => c"documentInput",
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
            span.fields
                .get("missing_tiles")
                .or_else(|| span.fields.get("delta_y"))
                .or_else(|| span.fields.get("sequence"))
                .copied()
                .unwrap_or(0.),
            0,
        );
    }
    emit(
        c"traceDropped".as_ptr(),
        epoch,
        0.,
        snapshot.dropped_events as f64,
        0,
    );
    true
}
