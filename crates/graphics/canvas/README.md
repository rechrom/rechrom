# canvas

Side engine (AGENTS.md 1.4) for HTML canvas: the element's rendering-context
ownership, the Canvas2D context and its drawElementImage recorder, and the
immutable frames and child records canvas hands to Paint, Layerize and
Raster. Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

Other crates name only the `canvas` facade. It re-exports the same module
paths (`canvas::canvas_2d`, `canvas::child_paint_record`,
`canvas::draw_element_image`, `canvas::html_canvas_element`, ...) and root
types it had as a single package.

## Packages

Dependencies point down this list. Internal packages never name the facade.

| Package | Blink area | Contents |
|---|---|---|
| `canvas_resource` | `platform/graphics/canvas_resource*`, StaticBitmapImage | `CanvasPixelSnapshot` (a context's immutable output) and `CanvasPaintResource` (the frame Layout/Paint/Raster consume). |
| `canvas_record` | cc PaintRecord leases for canvas children | `CanvasElementIdentity`, `CanvasChildPaintRecord`, `CanvasRecordReadLease` / `CanvasRecord`, `CanvasChildRecordPublication`, `CanvasDocumentIdentity`, `CanvasSnapshotReplacement`, `CanvasRecordWithSnapshots`. |
| `canvas_2d` | `core/html/canvas`, `modules/canvas/canvas2d`, `platform/geometry/path_builder` | `HTMLCanvasElementState`, `CanvasRenderingContext` / `CanvasContextFactory` / `CanvasContextType`, `CanvasContextCreationAttributesCore`, `CanvasDrawnElementOrder`, `CanvasRenderingContext2D` (`canvas_2d`: BaseRenderingContext2D's state stack, transforms, styles, rect / path / image / text draws, clip, hit tests, getImageData / putImageData, the Draw / CompositedDraw pipeline recording `Canvas2DOp`s, `RestoreMatrixClipStack` after each flush) with its `Canvas2DHost` / `Canvas2DBackend` services, `CanvasRenderingContext2DState` and its keyword values, `CanvasStyle` and colour parsing (`canvas_style`, over `css_parser`'s colour parser), `CanvasGradient`, `CanvasPattern` and the `Canvas2DImage` source frame, `ImageDataBuffer`, `TextMetrics`, `CanvasException`, `DrawElementImage`, `CanvasPath` (`canvas_path`), `Path2D` (`path_2d`) and Blink's platform `Path` / `PathBuilder` over the translated SkPath (`path_builder`; the `foundation` geometry root names no Skia). |
| `canvas` | facade | Re-exports only. |

```text
canvas (facade)
  -> canvas_2d -> canvas_record -> canvas_resource
                -> canvas_resource
```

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
- Canvas2D values it names below itself are roots only: `css_parser`'s
  colour parser (ParseCanvasColorString) and `font_engine`'s
  FontDescription / PlainTextPaint values.
- Canvas names no other engine: never `webapi`, `javascript`, DOM, Layout,
  Paint, compositor or raster (guard: `tools/crate_ladder`
  `canvas_and_gpu_name_no_script`). Script bindings live in
  `webapi_canvas`; WebGL contexts (`webgl`, `gpu_webgl`) implement
  `CanvasRenderingContext`.
- Canvas2D raster playback (PaintOp execution) is the raster service's;
  canvas records commands and leases only.
