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
   ├─ IQuadOrderEngine = QuadOrderEngine
   └─ RendererBackend<Target = T> = SoftwareRenderer
      └─ IVideoSamplingEngine = VideoSamplingEngine
```

| Package | Direct dependencies in this family | What the caller gets |
| --- | --- | --- |
| [renderer](renderer/src/lib.rs) | `occlusion`, `direct_renderer`, `render_contracts` | One display transaction and public exports for assembly |
| [occlusion](occlusion/src/lib.rs) | `render_contracts` | In-place reduction of overdraw using the selected thresholds |
| [direct_renderer](direct/direct_renderer/src/lib.rs) | `quad_order`, `render_contracts` | Damage tracking, pass allocation, clipping and recovery across draws |
| [quad_order](direct/quad_order/src/lib.rs) | `render_contracts` | Back-to-front pass-local indices and optional borrowed BSP fragments |
| [software_renderer](software/software_renderer/src/lib.rs) | `render_contracts`, `video_sampling` | Software playback, retained pass bitmaps, filters and host storage |
| [video_sampling](software/video_sampling/src/lib.rs) | None | Tightly packed RGBA8 pixels sampled from a leased NV12 video resource |
| [render_contracts](render_contracts/src/lib.rs) | None | Engine and backend interfaces, settings, shared geometry and output values |

The [browser display](../browser/browser/src/display_engines.rs) chooses
the concrete backend. Its type stays local to `DirectRendererEngine<B>`.
A caller can replace the whole direct renderer without supplying a backend
or a quad walk. To replace one stage, assemble from the leaves up through
the `renderer` and `software_renderer` exports. The `direct/` and `software/`
directories group related packages. Each package has a flat `src/` tree.

```rust
use renderer::{
    DirectRendererEngine, IQuadOrderEngine, IRendererEngine, OcclusionEngine,
    QuadOrderEngine, RendererEngine, RendererSettings,
};
use software_renderer::{IVideoSamplingEngine, RenderTarget, SoftwareRenderer, VideoSamplingEngine};

fn display(
    order: Box<dyn IQuadOrderEngine>,
    video: Box<dyn IVideoSamplingEngine>,
) -> Box<dyn IRendererEngine<RenderTarget>> {
    let settings = RendererSettings {
        partial_swap_enabled: true,
        ..Default::default()
    };
    let culler = OcclusionEngine::new(settings.occlusion_culler_settings.clone());
    let backend = SoftwareRenderer::new(Default::default(), video);
    let direct = DirectRendererEngine::new(settings, backend, order);
    Box::new(RendererEngine::new(Box::new(culler), Box::new(direct)))
}

let renderer = display(Box::new(QuadOrderEngine), Box::new(VideoSamplingEngine));
```

Calls to `Renderer::new(backend)` migrate to this assembly. The public
renderer type parameter changes from the backend to its target. Replace
`renderer_skia::RendererSkiaBackend` with `software_renderer::SoftwareRenderer`
and import target and surface types from `software_renderer`. For the
visible window, pass the raster service's font settings as the first
argument to `SoftwareRenderer::new`. The copy path uses
`SoftwareRenderer::default()`, which supplies the default fonts and a
fresh video sampler through the same constructor.

## A frame through the display

The compositor's [`IRenderPassEngine`](../compositor/compositor/src/frame.rs)
builds passes for submission. Viz aggregates them. On the display side
`DirectRendererEngine` keeps backing requirements, damage and draw
decisions together. The backend owns the pixels and identifies passes
that can be drawn directly by their consumers.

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
   for the failed frame. Dropping the renderer releases its child engines.
5. [Tab copies](../browser/browser_app/src/display/tab_frames.rs) draw a
   separate `AggregateForCopy` transaction without consuming window damage
   or presentation feedback.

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

A bypass must work for every reference to the child. The backend reports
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

The [display tests](../browser/browser/src/display_engines/tests.rs)
change the visible rect, observe the quad order and fail inside a BSP
visit. The video test presents one surface first at source size and then
scaled. It checks the lease identity, sampler output, short-buffer failure,
retry, independent copy, exit from bypass and teardown. The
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
| Direct renderer and software backend, external culler and order | 3,452,016 | 2,729,392 | 797,245 |
| Direct renderer, software backend and order, external culler | 3,469,960 | 2,744,443 | 802,828 |
| Defaults at `ce9b5fa8b` | 3,491,316 | 2,760,739 | 808,474 |
| Defaults at `b8e1aea24` | 3,492,583 | 2,761,612 | 807,907 |
| All except the externally supplied video sampler | 3,457,436 | 2,730,074 | 801,722 |
| Current defaults | 3,494,996 | 2,763,753 | 809,641 |
| Change with defaults from `ce9b5fa8b` | +3,680 | +3,014 | +1,167 |

The base link map keeps `Render` and excludes `OcclusionEngine`,
`DirectRendererEngine`, `QuadOrderEngine` and `SoftwareRenderer`.
The external sampler probe keeps the software backend and excludes
`video_sampling` and `MapVideoResourceForRead`. The full set is the
smallest self-contained software renderer shipped here. Replacing services
changes which shared dependencies remain reachable, so individual size
differences can overlap. These measurements cover the renderer in
isolation. Whole-browser size and timing remain unmeasured.
