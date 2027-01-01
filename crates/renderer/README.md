# Display renderer

A display lends one mutable `VizOutput` and moves in a drawing target.
`IRendererEngine<T>::Render` returns the same target with a `RenderUpdate`.
The display acknowledges the successful draw to Viz and the host presents
the returned storage. The renderer never owns a Surface or a Page.

## Name and upstream scope

In Chromium, [`viz::Display`](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/display.h#L337-L344)
owns `renderer_` as a [`DirectRenderer`](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.h#L56-L87)
and owns the occlusion culler separately. `SoftwareRenderer` and
`SkiaRenderer` derive from that base. Rechrom splits the display path at
[`VizOutput`](../viz/README.md). The `viz` package aggregates surfaces and
`renderer` coordinates drawing. The `software_renderer` package follows
[SoftwareRenderer](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/software_renderer.h#L29-L48)
and draws on the CPU through Skia Canvas. Chromium uses `SkiaRenderer` for
the GPU path. Its renderer process has a much broader scope.

## Assembly

```text
IRendererEngine<T> = RendererEngine<T>
├─ IOcclusionEngine = OcclusionEngine
└─ IDirectRendererEngine<T> = DirectRendererEngine<B>
   ├─ IRenderPassPlanningEngine = RenderPassPlanningEngine
   ├─ IQuadOrderEngine = QuadOrderEngine
   └─ RendererBackend<Target = T> = SoftwareRenderer
      ├─ IPicturePlaybackEngine = PicturePlaybackEngine
      │  └─ IDisplayListEngine = DisplayListEngine (Raster)
      ├─ IRenderPassFilterEngine = RenderPassFilterEngine
      └─ IVideoSamplingEngine = VideoSamplingEngine
```

| Package | Direct dependencies in this family | What the caller gets |
| --- | --- | --- |
| [renderer](renderer/src/lib.rs) | `occlusion`, `direct_renderer`, `render_contracts` | One display transaction and public exports for assembly |
| [occlusion](occlusion/src/lib.rs) | `render_contracts` | In-place reduction of overdraw using the selected thresholds |
| [direct_renderer](direct/direct_renderer/src/lib.rs) | `render_pass_planning`, `quad_order`, `render_contracts` | Pass lifetime, damage tracking, skip decisions, clipping and recovery |
| [render_pass_planning](direct/render_pass_planning/src/lib.rs) | `render_contracts` | Backing dimensions, alpha mode and pass damage expanded for moving filters |
| [quad_order](direct/quad_order/src/lib.rs) | `render_contracts` | Back-to-front pass-local indices and optional borrowed BSP fragments |
| [software_renderer](software/software_renderer/src/lib.rs) | `render_contracts`, `software_contracts`, `picture_playback`, `pass_filters`, `video_sampling` | Draw queues, Canvas state, retained pass bitmaps and host storage |
| [software_contracts](software/software_contracts/src/lib.rs) | `render_contracts` | Borrowed software draw inputs, filter and playback interfaces, N32 bitmap storage |
| [picture_playback](software/picture_playback/src/lib.rs) | `software_contracts` | Display-list replay into the current Raster target |
| [pass_filters](software/pass_filters/src/lib.rs) | `render_contracts`, `software_contracts` | Foreground images and backdrop composition with a per-display blur cache |
| [video_sampling](software/video_sampling/src/lib.rs) | None | Tightly packed RGBA8 pixels sampled from a leased NV12 video resource |
| [render_contracts](render_contracts/src/lib.rs) | None | Engine and backend interfaces, settings, shared geometry and output values |

The [browser display](../browser/browser/src/display_engines.rs) chooses
the concrete backend. Its type stays local to `DirectRendererEngine<B>`.
A caller can replace the whole direct renderer without supplying its
backend, planner or quad walk. To replace one stage, assemble the leaves
through the `renderer` and `software_renderer` exports. The `direct/` and `software/`
directories group related packages. Each package has a flat `src/` tree.

```rust
use renderer::{
    DirectRendererEngine, IRendererEngine, OcclusionEngine, PixelTarget, QuadOrderEngine,
    RendererEngine, RendererSettings, RenderPassPlanningEngine,
};
use software_renderer::{
    PicturePlaybackEngine, RenderPassFilterEngine, SoftwareRenderer,
    VideoSamplingEngine,
};

fn display(fonts: raster::FontRenderSettings) -> Box<dyn IRendererEngine<PixelTarget>> {
    let settings = RendererSettings {
        partial_swap_enabled: true,
        ..Default::default()
    };
    let culler = OcclusionEngine::new(settings.occlusion_culler_settings.clone());
    let backend = SoftwareRenderer::new(
        Box::new(PicturePlaybackEngine::new(fonts, Box::new(raster::DisplayListEngine))),
        Box::new(RenderPassFilterEngine::default()),
        Box::new(VideoSamplingEngine),
    );
    let direct = DirectRendererEngine::new(
        settings,
        backend,
        Box::new(RenderPassPlanningEngine),
        Box::new(QuadOrderEngine),
    );
    Box::new(RendererEngine::new(Box::new(culler), Box::new(direct)))
}
```

Calls to `Renderer::new(backend)` migrate to this assembly. The public
renderer type parameter changes from the backend to its target. Replace
`renderer_skia::RendererSkiaBackend` with `software_renderer::SoftwareRenderer`
and import target and surface types from `software_renderer`. Existing
`DirectRendererEngine::new` callers insert a planner before the quad walk.
Pass the font settings and a boxed `raster::IDisplayListEngine` to
`PicturePlaybackEngine::new`. It lends that receiver to the outer list and
its scrolling children. Supply the selected filter engine before the video
sampler. The visible display uses the raster service's font
settings. Each copy uses `SoftwareRenderer::default()`, which supplies
default fonts and fresh services through the same constructor.

## A frame through the display

The compositor's [`IRenderPassEngine`](../compositor/compositor/src/frame.rs)
builds passes for submission. Viz aggregates them. The display's
[planner](direct/render_pass_planning/src/engine.rs) works on these
existing passes. It follows Chromium's [backing and scissor calculations](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.cc#L899-L1202).
The backend owns the pixels and identifies passes that can be drawn
directly by their consumers.

1. The [window](../browser/browser_window/src/controller/display.rs) and
   [synchronous presenter](../browser/browser/src/page/synchronous_presenter/present.rs)
   submit a target to their resident renderer. The direct renderer validates
   it before the culler can change any quad. The culler borrows the aggregate
   in place. The direct renderer then borrows the same aggregate for drawing.
   See Chromium [Display::DrawAndSwap](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/display.cc#L938-L969).
2. [DirectRendererEngine](direct/direct_renderer/src/engine.rs) binds the
   target and asks the planner for one requirement per backed pass. The
   same frame-local map drives eviction and allocation. Host roots acquire
   their backing before the skip decision. Child allocation waits for a
   nonempty scissor. With partial swap enabled, an undamaged retained root
   can skip drawing. For a partial redraw the planner combines root damage
   with the framebuffer damage already checked by the parent. A child
   missing its backing needs a full draw.
3. [QuadOrderEngine](direct/quad_order/src/engine.rs) skips invisible quads,
   flushes a 3D sorting context at each boundary and emits ordinary quads
   directly. The [BSP walk](direct/quad_order/src/walk.rs) borrows the
   original shared transforms. DirectRenderer sets scissor once per polygon
   and submits each split fragment to the same backend. See Chromium
   [DirectRenderer::DrawRenderPass](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.cc#L781-L872).
4. On success the backend releases the target. A draw error aborts the
   frame, discards partially written backings and forces a full redraw on
   the next call. The caller supplies a new target and withholds `DidDraw`
   for the failed frame. Dropping the renderer releases its child engines.
5. [Tab copies](../browser/browser_window/src/controller/display/tab_frames.rs) draw a
   separate `AggregateForCopy` transaction without consuming window damage
   or presentation feedback.

## Software drawing

The [pixel contract](render_contracts/src/output.rs) defines `PixelTarget`
and `PixelStorage`. The display selects an implementation of
`IRendererEngine<PixelTarget>` for the visible surface and a factory for copies.
The software backend also exports this target as `RenderTarget`.

For readback, the [window](../browser/browser_window/src/controller/window_surface.rs)
selects the page, toolbar or entire output. It passes the mapped buffer's
format and stride to the readback function selected in
[`DisplayEngines`](../browser/browser/src/display_engines.rs).
The default [`readback_rgba`](software/software_renderer/src/target.rs)
validates the rows, skips padding and returns packed RGBA bytes.
Only BGRX forces the alpha channel to 255.

The [backend](software/software_renderer/src/engine.rs) owns the target,
pass bitmaps and draw services. Its private [draw queue](software/software_renderer/src/drawing.rs)
saves the clear scissor and each quad's clip before flushing to the pass.
The [material handlers](software/software_renderer/src/materials.rs) save
the canvas, position the Picture, clip it to the content rect and restore
the canvas even if replay fails. The selected [playback engine](software/picture_playback/src/lib.rs)
borrows the original display list, scroll offsets and image animation map.
It uses Raster's display-list replay. Animated Picture frames still need a
native image resolver and take the existing unsupported-material path.

The [pass draw](software/software_renderer/src/passes.rs) chooses when to
apply a foreground filter and when to read the destination behind a child.
The [filter engine](software/pass_filters/src/engine.rs) returns a foreground
bitmap with its expanded bounds. Backdrops draw directly into the active
canvas with a borrowed mask. Cached blur reuse checks captured pixels,
filter operations, transform, bounds and opacity. Retention is limited to
one viewport each of source and filtered pixels. The backend passes the
live requirements to the cache each frame and clears it on visibility
loss or frame abort. The [bitmap contract](software/software_contracts/src/bitmap.rs)
keeps the allocation stride private and holds immutable image readers
through SkData.

## Video textures

The [software backend](software/software_renderer/src/engine.rs) chooses
whether a pass with a single video quad can be bypassed. An ordinary
texture uses the resource size. A bypass uses the transformed device size
so that interpolation happens before color conversion. Both paths call
the same sampler with a borrowed `RasterResourceLease`. The default sampler
maps it through Raster, performs centered 4:2:0 [sampling](software/video_sampling/src/conversion.rs)
and applies the frame's [transfer function](software/video_sampling/src/transfer.rs).
The [adapter](software/software_renderer/src/adapter.rs) checks the exact
byte length and transfers the RGBA buffer to SkData. Skia releases it
with the last reader. The sampler never receives the canvas or pass cache.

The setting `disable_render_pass_bypassing` forces an intermediate backing.
Otherwise a bypass must work for every reference to the child. The backend reports
the decision through `CanPassBeDrawnDirectly` for the duration of the frame.
As in Chromium's [allocation](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.cc#L158-L198)
and [draw](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.cc#L606-L619)
steps, DirectRenderer excludes that child from both backing requirements
and pass traversal. When a later opacity change requires a backing again,
the missing allocation forces a redraw even for an unchanged video frame.
For unfiltered child passes, the image shader clamps to the drawn size
and uses the allocated row stride. This keeps bilinear taps out of the
padding at the right and bottom edges of a scaled pass.

Chromium's [software texture draw](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/software_renderer.cc#L440-L492)
borrows an image from a software resource provider. Rechrom also supports
NV12 on the CPU. Its fast path follows the single-quad
[bypass decision](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/skia_renderer.cc#L2075-L2165)
and [texture color handling](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/skia_renderer.cc#L2713-L2741)
of Chromium's GPU renderer.

## Verification

The [display tests](../browser/browser/src/display_engines/tests.rs)
change the visible rect, observe the quad order and fail inside a BSP
visit. A custom planner requests an 8 × 4 backing for a 4 × 2 pass.
The injected filters see that size during retention and drawing. A failure
after foreground filtering clears the cache and the retry replays the
same Picture list. A second submission selects a backdrop filter and checks
the resulting pixels. The video test presents one surface first at source
size and then scaled. It checks the lease identity, sampler output, short-buffer failure,
retry, independent copy, opt-out from bypass and teardown. The
[crate ladder](../../tools/crate_ladder/tests/ladder.rs) checks the package
map separately.

## Isolated Wasm link comparison

Measured at `b52531f8e` against `ce9b5fa8b` with the same cached
dependencies, Rust 1.98.0,
`wasm32-wasip1-threads`, opt-level 1, 16 codegen units, LTO off, panic
abort and tail calls. Each stripped probe exports `create`, `render` and
`destroy` for a boxed `IRendererEngine<RenderTarget>`. The optimized column uses
Binaryen 134 with `-Oz --strip-debug --strip-producers`. The last column
compresses the optimized module. All sizes are bytes.

| Built-in services | Raw | Optimized | Brotli 11 |
| --- | ---: | ---: | ---: |
| Renderer with external culler and direct renderer | 248,109 | 197,547 | 71,833 |
| Add occlusion only | 334,712 | 265,151 | 94,894 |
| Direct renderer and software backend, external culler and order | 3,439,887 | 2,721,707 | 795,306 |
| Direct renderer, software backend and order, external culler | 3,457,831 | 2,736,750 | 800,583 |
| Defaults with external pass planner | 3,481,602 | 2,754,976 | 806,714 |
| Defaults with external picture replay | 3,429,624 | 2,712,253 | 792,438 |
| Defaults with external pass filters | 3,460,140 | 2,737,338 | 800,889 |
| Defaults with external video sampler | 3,445,433 | 2,722,841 | 800,347 |
| Defaults at `ce9b5fa8b` | 3,491,316 | 2,760,739 | 808,474 |
| Defaults at `9e3112a26` | 3,494,996 | 2,763,753 | 809,641 |
| Defaults at `b52531f8e` | 3,482,964 | 2,756,189 | 806,475 |
| Change with defaults from `ce9b5fa8b` | -8,352 | -4,550 | -1,999 |

The base link map keeps `Render` and excludes `OcclusionEngine`,
`DirectRendererEngine`, `QuadOrderEngine` and `SoftwareRenderer`. Each
external service probe retains its real parent. The matching map drops
the selected default planner, display-list replay, filter builder or
video mapping function. Some generic collection routines still link
from the filter archive when a caller supplies the filters. Supplying
the planner externally removes 1,362 raw bytes but adds 239 Brotli bytes
relative to the defaults.

The full set is the smallest self-contained software renderer shipped
here. Shared dependencies make the individual differences overlap.
These measurements cover the renderer in isolation. Whole-browser size
and timing remain unmeasured.

A separate Node 24 WASI run used the browser's default assembly and
the display test's 4 × 2 fixture. Two independent lifetimes each drew
one pass, copied the surface with a fresh renderer and skipped an idle
frame. Both the initial image and the copy contained eight red pixels.
The execution fixture is excluded from the size table.
