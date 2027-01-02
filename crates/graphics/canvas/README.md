# canvas

Side engine (AGENTS.md 1.4) for HTML canvas: the element's rendering-context
ownership, the Canvas2D context and its drawElementImage recorder, and the
immutable frames and child records canvas hands to Paint, Layerize and
Raster. Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

DOM and WebGL use the `canvas_element` facade. The full `canvas` facade
also exports the Canvas2D recorder and bitmaprenderer for script and raster.

## Packages

| Package | Responsibility |
|---|---|
| `canvas_resource` | Immutable `Canvas2DImage`, `CanvasPixelSnapshot` and `CanvasPaintResource` frames. |
| `canvas_record` | Element and document identities, child paint records, publication and read leases. |
| `canvas_element` | HTMLCanvasElement and OffscreenCanvas context ownership, dimension parsing, resizing, placeholders, child geometry and frame publication. |
| `canvas_2d` | 2D and bitmaprenderer context implementations, drawing state, paths over SkPath, image operations, text and drawElementImage recording. |
| `canvas` | Full facade over `canvas_element` and `canvas_2d`. |

```text
DOM, WebGL ──> canvas_element ──> canvas_record ──> canvas_resource
                     ↑                                   ↑
canvas ──────> canvas_2d ────────────────────────────────┘
```

## Context ownership

`GetCanvasRenderingContext` selects a single context family. It calls the
injected factory only for an unclaimed canvas. A failed creation leaves the
canvas available. Repeated requests for the selected family use the same
context. Only its implementation knows the concrete owner type.

```rust
let mut factory = Canvas2DContextFactory::new(host, backend);
let mut element = HTMLCanvasElementState::new(300, 150);
element.GetCanvasRenderingContext(&mut factory, "2d", attributes)?;
let handle = element.ContextHandle::<CanvasRenderingContext2D>()?;
```

`CanvasContextHandle::FromContext` checks the owner type and clones the
shared handle. Pixels and the drawing state stay with the same owner.
Factories retain no extra handle. The same rule applies on worker threads.

## Boundaries

- Inputs are the element's attribute values, a context factory and the
  `Canvas2DHost` / `Canvas2DBackend` services injected by the embedding
  (browser). The host supplies what Blink reads from the canvas element and
  its document: `setFont`'s parse and compute over the element's style,
  text shaping through the document's FontEngine (PlainTextPainter),
  `currentcolor`, `direction: inherit`, drawElementImage records and
  DidDraw. The backend is the canvas resource provider: it plays the
  recorded `Canvas2DOp`s, snapshots, reads and writes pixels. Outputs are
  `CanvasPaintResource` frames (a 2D canvas republishes the same pixel
  `Arc` while its content revision is unchanged) and published child
  records, shared by `Arc`.
- Canvas2D uses `css_parser`'s
  colour parser (ParseCanvasColorString) and `font_contracts`'
  FontDescription / PlainTextPaint values.
- Canvas names no other engine: never `webapi`, `javascript`, DOM, Layout,
  Paint, compositor or raster (guard: `tools/crate_ladder`
  `canvas_and_gpu_name_no_script`). Script bindings live in
  `webapi_canvas`; WebGL contexts (`webgl`, `gpu_webgl`) implement
  `CanvasRenderingContext`.
- Canvas2D raster playback (PaintOp execution) is the raster service's;
  canvas records commands and leases only.
