# Viz assembly

A window shares one [VizEngine](viz/src/engine.rs) across its Pages. It
accepts moved compositor frames, selects a display root, lends active
frames to aggregation and retires the submissions the renderer drew.
The [window](../browser/browser_window/src/controller/window_runtime.rs) owns a separate
scheduler so it can receive a BeginFrame or a swap acknowledgement while
the display thread is drawing.

The scheduler and the submitted frame share `viz_common::begin_frame::BeginFrameId`.
[SurfaceBeginFrameState](surfaces/display_damage/src/engine.rs) tracks expected
frames and acknowledgements for each producer. Compare sequence numbers only
within one source. Display damage tracks this state per Surface. The window
tracks it per document and may stop waiting for late input before Viz receives
a real acknowledgement.

## Select the engines

Each path in the right column is a Cargo package. The directories
`surfaces/` and `aggregation/` group their respective bases and children.

```text
Display
└── IVizEngine = VizEngine                                 viz/
    ├── ISurfaceEngine = SurfaceEngine                     surfaces/surface_store/
    │   └── IDisplayDamageEngine = DisplayDamageEngine     surfaces/display_damage/
    └── ISurfaceAggregationEngine = SurfaceAggregationEngine  aggregation/aggregator/
        └── IFrameResolutionEngine = FrameResolutionEngine    aggregation/frame_resolution/

Window presentation
└── IDisplaySchedulerEngine<T> = DisplaySchedulerEngine<T>  display_scheduler/
```

The two branches share [surface_data](surface_data/src/lib.rs). Its
`SurfaceSource` lends active frames and answers range and damage queries.
[viz_common](viz_common/src/lib.rs) supplies the compositor frame values
used by cc, Viz and Renderer. Neither shared package selects an engine.

Use [viz::embedder](viz/src/lib.rs) or `browser::viz_engines` to supply
the children. This example keeps the built-in Surface service and injects
only frame resolution. Existing callers can replace `VizEngine::New()`
with `VizEngine::default()` and import `IVizEngine` for the command methods.

```rust
use viz::{IVizEngine, VizEngine};
use viz::embedder::{IFrameResolutionEngine, SurfaceAggregationEngine, SurfaceEngine};

fn display(resolver: Box<dyn IFrameResolutionEngine>) -> Box<dyn IVizEngine> {
    let aggregation = SurfaceAggregationEngine::new(resolver);
    Box::new(VizEngine::new(
        Box::new(SurfaceEngine::default()),
        Box::new(aggregation),
    ))
}
```

Install the result in [DisplayEngines::viz](../browser/browser/src/display_engines.rs).
To change damage tracking, supply `SurfaceEngine::new(damage)` in the
first slot. The [dependency check](../../tools/crate_ladder/tests/ladder.rs)
`viz_packages_follow_assembly` keeps the facade on its direct children.
The facade also re-exports the scheduler for window assembly. The
scheduler has no crate dependencies.

[Prewalk, pass copying and merging](aggregation/aggregator/src/aggregate.rs)
share one walk and the same retained pass identities inside `aggregator`.
The [Surface manager](surfaces/surface_store/src/manager.rs) and
[Surface](surfaces/surface_store/src/surface.rs) manage one activation
graph inside `surface_store`. These are private implementation choices of
each default engine. GPU and Skia drawing, output devices and thread
creation stay outside Viz.

## Follow one frame

1. The facade validates the public ID and pass list. The
   [Surface engine](surfaces/surface_store/src/engine.rs) admits the frame
   before changing activation dependencies. It asks the selected
   [damage engine](surfaces/display_damage/src/engine.rs) to compare the
   incoming frame with the previous active frame, queues it and returns
   retired resources. The [manager](surfaces/surface_store/src/manager.rs)
   owns allocation groups, references and activation.
2. The [aggregation engine](aggregation/aggregator/src/engine.rs) selects
   retained display history for both display paths. A thumbnail gets fresh
   pass and resource IDs. Both paths borrow the same selected
   [frame resolver](aggregation/frame_resolution/src/engine.rs), including
   while walking embedded surfaces. Prewalk and pass copying use one
   resolution per Surface. A rejected frame contributes no passes and
   may be retried in the next aggregation.
3. The [display renderer](../renderer/README.md#name-and-upstream-scope)
   borrows one [VizOutput](aggregation/aggregator/src/output.rs).
   It owns the aggregated passes, resource leases, destinations and draw
   receipt. `PresentationFrames` and `DidDraw` match both the surface and
   submission. An old receipt cannot clear newer damage. Drop the output
   of `AggregateForCopy` after rendering the copy. Destroying a Surface
   releases its pass and resource mappings before its ID can be reused.
   The old placement stays until the next display damages the exposed area.
4. The [scheduler](display_scheduler/src/engine.rs) controls deadlines
   and in-flight swaps. Set `browser_app::Options::display_scheduler` to
   `Some(Box::new(scheduler))` to move an instance to the presentation
   thread in either native or headless mode. The default allows multiple
   swaps per VSync with one outstanding swap. A queued draw consumes a
   slot until the display acknowledges or skips it.

The [Viz tests](viz/src/tests.rs) exercise nested rejection, retry, stale
receipts, partial updates and immediate reuse of a destroyed Surface ID.
The [display test](../browser/browser_window/src/controller/display.rs)
`tab_preview_survives_eviction_and_reactivation` injects a one-shot refusal
and checks the two colors in the thumbnail after eviction. The
[window test](../browser/browser_window/src/controller/window_runtime.rs)
`queued_draw_throttles_resize_until_display_completes_it` hands off a
scheduler with one outstanding swap and a two-slot budget.
