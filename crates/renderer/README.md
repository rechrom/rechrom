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
[SoftwareRenderer](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/software_renderer.h#L30-L48)
and draws on the CPU through Skia Canvas. Chromium uses `SkiaRenderer` for
the GPU path. Its renderer process has a much broader scope.

## Assembly

```text
IRendererEngine<T> = RendererEngine<T>
├─ IOcclusionEngine = OcclusionEngine
└─ IDirectRendererEngine<T> = DirectRendererEngine<B>
   ├─ RendererBackend<Target = T> = SoftwareRenderer
   └─ IQuadOrderEngine = QuadOrderEngine
```

| Package | Direct dependencies in this family | What the caller gets |
| --- | --- | --- |
| [renderer](renderer/src/lib.rs) | `occlusion`, `direct_renderer`, `render_contracts` | One display transaction and public exports for assembly |
| [occlusion](occlusion/src/lib.rs) | `render_contracts` | In-place reduction of overdraw using the selected thresholds |
| [direct_renderer](direct/direct_renderer/src/lib.rs) | `quad_order`, `render_contracts` | Damage tracking, pass allocation, clipping and recovery across draws |
| [quad_order](direct/quad_order/src/lib.rs) | `render_contracts` | Back-to-front pass-local indices and optional borrowed BSP fragments |
| [software_renderer](software/software_renderer/src/lib.rs) | `render_contracts` | Software playback, retained pass bitmaps, filters and host storage |
| [render_contracts](render_contracts/src/lib.rs) | None | Engine and backend interfaces, settings, shared geometry and output values |

The [browser display](../browser/browser/src/display_engines.rs) chooses
the concrete backend. Its type stays local to `DirectRendererEngine<B>`.
A caller can replace the whole direct renderer without supplying a backend
or a quad walk. To replace one stage, assemble from the leaves up through
the `renderer` exports.

```rust
use renderer::{
    DirectRendererEngine, IQuadOrderEngine, IRendererEngine, OcclusionEngine,
    QuadOrderEngine, RendererEngine, RendererSettings,
};
use software_renderer::{RenderTarget, SoftwareRenderer};

fn display(order: Box<dyn IQuadOrderEngine>) -> Box<dyn IRendererEngine<RenderTarget>> {
    let settings = RendererSettings {
        partial_swap_enabled: true,
        ..Default::default()
    };
    let culler = OcclusionEngine::new(settings.occlusion_culler_settings.clone());
    let direct = DirectRendererEngine::new(settings, SoftwareRenderer::default(), order);
    Box::new(RendererEngine::new(Box::new(culler), Box::new(direct)))
}

let renderer = display(Box::new(QuadOrderEngine));
```

Calls to `Renderer::new(backend)` migrate to this assembly. The public
renderer type parameter changes from the backend to its target. For the
visible window, supply `SoftwareRenderer::new(fonts)` with the same
font settings as the raster service. The copy path keeps its original
default font settings and creates fresh pass storage per copy.

## A frame through the display

1. The [window](../browser/browser_app/src/display.rs) and
   [synchronous presenter](../browser/browser/src/page/synchronous_presenter/present.rs)
   submit a target to their resident renderer. The direct renderer validates
   it before the culler can change any quad. The culler borrows the aggregate
   in place. The direct renderer then borrows the same aggregate for drawing.
   See Chromium [Display::DrawAndSwap](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/display.cc#L938-L969).
2. [DirectRendererEngine](direct/direct_renderer/src/engine.rs) binds the
   target and determines which passes need backings. It combines root
   damage with framebuffer repair. A retained root with no damage can skip
   the entire walk. Each drawn pass gets a scissor and a borrowed sink.
3. [QuadOrderEngine](direct/quad_order/src/engine.rs) skips invisible quads,
   flushes a 3D sorting context at each boundary and emits ordinary quads
   directly. The [BSP walk](direct/quad_order/src/walk.rs) borrows the
   original shared transforms. DirectRenderer sets scissor once per polygon
   and submits each split fragment to the same backend. See Chromium
   [DirectRenderer::DrawRenderPass](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/direct_renderer.cc#L781-L872).
4. On success the backend releases the target. A draw error aborts the
   frame, discards partially written backings and forces a full redraw on
   the next call. The caller supplies a new target and withholds `DidDraw`
   for the failed frame. Dropping the renderer releases both services.
5. [Tab copies](../browser/browser_app/src/display/tab_frames.rs) draw a
   separate `AggregateForCopy` transaction without consuming window damage
   or presentation feedback.

The [display test](../browser/browser/src/display_engines/tests.rs) changes
the visible rect through the selected culler, observes the draw order and
fails inside a BSP visit. It checks pixel ownership, an independent copy,
idle reuse, recovery and teardown. The
[crate ladder](../../tools/crate_ladder/tests/ladder.rs) checks the package
map separately.

## Isolated Wasm link comparison

Compared with `ce9b5fa8b`, using the same cached dependencies, Rust 1.98.0,
`wasm32-wasip1-threads`, opt-level 1, 16 codegen units, LTO off, panic
abort and tail calls. Each stripped probe exports `create`, `render` and
`destroy` for a boxed `IRendererEngine<RenderTarget>`. The optimized column uses
Binaryen 134 with `-Oz --strip-debug --strip-producers`. The last column
compresses the optimized module. All sizes are bytes.

| Built-in services | Raw | Optimized | Brotli 11 |
| --- | ---: | ---: | ---: |
| Renderer with external culler and direct renderer | 248,109 | 197,547 | 71,833 |
| Add occlusion only | 334,712 | 265,151 | 94,894 |
| Direct renderer and Skia, external culler and order | 3,449,609 | 2,727,168 | 796,591 |
| Direct renderer, Skia and quad order, external culler | 3,467,553 | 2,742,211 | 801,917 |
| Previous defaults | 3,491,316 | 2,760,739 | 808,474 |
| Defaults after the management split | 3,492,583 | 2,761,612 | 807,907 |
| Change with defaults | +1,267 | +873 | -567 |

The base link map keeps `Render` and excludes `OcclusionEngine`,
`DirectRendererEngine`, `QuadOrderEngine` and `SoftwareRenderer`.
External rows omit the supplied implementations. The full set is the
smallest self-contained software renderer shipped here. Replacing services
changes which shared dependencies remain reachable, so individual size
differences can overlap. These measurements cover the renderer in
isolation. Whole-browser size and timing remain unmeasured.
