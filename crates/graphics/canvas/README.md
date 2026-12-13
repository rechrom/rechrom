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
| `canvas_2d` | `core/html/canvas`, `modules/canvas/canvas2d`, `platform/geometry/path_builder` | `HTMLCanvasElementState`, `CanvasRenderingContext` / `CanvasContextFactory` / `CanvasContextType`, `CanvasContextCreationAttributesCore`, `CanvasDrawnElementOrder`, `CanvasRenderingContext2D` with its backend interface, `DrawElementImage`, `CanvasPath` (`canvas_path`), `Path2D` (`path_2d`) and Blink's platform `Path` / `PathBuilder` over the translated SkPath (`path_builder`; the `foundation` geometry root names no Skia). |
| `canvas` | facade | Re-exports only. |

```text
canvas (facade)
  -> canvas_2d -> canvas_record -> canvas_resource
                -> canvas_resource
```

## Boundaries

- Inputs are the element's attribute values, a context factory and the
  `Canvas2DHost` / `Canvas2DBackend` services injected by the embedding
  (browser). Outputs are `CanvasPaintResource` frames and published child
  records, shared by `Arc`.
- Canvas names no other engine: never `webapi`, `javascript`, DOM, Layout,
  Paint, compositor or raster (guard: `tools/crate_ladder`
  `canvas_and_gpu_name_no_script`). Script bindings live in
  `webapi_canvas`; WebGL contexts (`webgl`, `gpu_webgl`) implement
  `CanvasRenderingContext`.
- Canvas2D raster playback (PaintOp execution) is the raster service's;
  canvas records commands and leases only.
