# Raster

A Page uses one `IRasterEngine` for tile work, UI resources, source drag
replay and immutable video export. The compositor selects the work. Raster
owns the allocation, admits one writer, and publishes the result for Viz
and Renderer. The window producer has a separate engine and resource IDs.

## Assembly

```text
raster/                                package group
├── raster/                            RasterEngine and resource leases
│   ├── src/assembly.rs                RasterComponents and Page defaults
│   ├── src/engine.rs                  write sessions, publication and mapping
│   └── src/png.rs                     screenshot encoding
├── raster_contracts/                  interfaces and borrowed TileTarget
├── replay/                            package group
│   ├── paint_replay/                  PaintReplayEngine
│   │   ├── src/tile.rs                target, caches and child selection
│   │   ├── src/replay.rs              canvas, drawing and cache algorithms
│   │   ├── src/drag.rs                source records and shaped link text
│   │   └── src/canvas_2d.rs           Canvas2D and nested canvas images
│   ├── display_list/                  DisplayListEngine
│   └── source/                        package group
│       ├── raster_source/             RasterSourceEngine
│       └── opaque_raster/             OpaqueRasterEngine
├── image_scaler/                      ImageScalerEngine
└── ui_surface/                        UiSurfaceEngine
```

Each package has a `src/lib.rs` entry point. Use the [raster exports](raster/src/lib.rs)
from other families. A replacement can implement the interfaces in
[raster_contracts](raster_contracts/src/lib.rs) without depending on a
concrete provider. Every implementation depends on that shared package.
The remaining direct dependencies within Raster match the default assembly.

| Package | Direct implementation dependencies | Caller receives |
| --- | --- | --- |
| `raster` | `paint_replay`, `image_scaler`, `ui_surface` | One provider for a command buffer |
| `paint_replay` | `raster_source`, `display_list` | Replay on the caller's borrowed target |
| `raster_source` | `opaque_raster` | A prepared clip and transform, or an early exit |

| Slot in `RasterComponents` | Interface | Default and lifetime |
| --- | --- | --- |
| `playback` | `ITilePlaybackEngine` | `PaintReplayEngine` replays the selected source. Its record shader cache has a 64 MiB limit in the Page defaults. |
| `drag` | `IDragReplayEngine` | The same `Arc<PaintReplayEngine>` reuses typefaces and font settings when replaying a cc record or a shaped link. |
| `scaler` | cc's `IImageScaler` | `ImageScalerEngine` resamples a decoded subset. The decode cache can retain this instance after frame sink shutdown without keeping the replay caches alive. |
| `surfaces` | `IUiSurfaceEngine` | `UiSurfaceEngine` creates compatible source bitmaps, borrowed surfaces and owned surfaces. The parent still allocates and publishes shared images. |

Build the four services before calling `RasterEngine::new`. This standalone
example supplies its own replay cache budget and command-buffer ID.

```rust
use raster::{DisplayListEngine, ImageScalerEngine, IRasterEngine, OpaqueRasterEngine,
             PaintReplayEngine, RasterComponents, RasterEngine, RasterSourceEngine,
             UiSurfaceEngine};
use std::sync::Arc;

let source = RasterSourceEngine::new(Box::new(OpaqueRasterEngine));
let replay = Arc::new(PaintReplayEngine::new(
    8 * 1024 * 1024,
    Default::default(),
    Box::new(source),
    Box::new(DisplayListEngine),
));
let components = RasterComponents {
    playback: replay.clone(),
    drag: replay,
    scaler: Arc::new(ImageScalerEngine),
    surfaces: Box::new(UiSurfaceEngine),
};
let engine: Arc<dyn IRasterEngine> =
    Arc::new(RasterEngine::new(7, Default::default(), components));
assert!(engine.Shutdown().is_ok());
```

For a [Page](../../browser/README.md), start with
`browser::default_raster_components(context.options.fonts.render)`, replace
the desired fields and call `browser::NewPageRasterEngine(components, allocator)`.
The browser assigns a unique command-buffer identity. The widget shares
that instance with the tile and UI clients. `RasterComponents::default()`
uses the standalone font defaults.

## Tile playback

[PaintReplayEngine](replay/paint_replay/src/tile.rs) wraps the unpublished
pixels using the format, color space and LCD settings supplied by cc.
It calls two children and unwinds the target even on failure.

1. [IRasterSourceEngine](replay/source/raster_source/src/lib.rs) intersects
   the tile and playback bounds. A full transparent clear precedes the clip.
   A partial transparent clear follows the clip and transform. For an opaque
   source it calls [IOpaqueRasterEngine](replay/source/opaque_raster/src/lib.rs)
   before clipping. The existing `CalculateClearForOpaqueRasterRects`
   translation computes a device-space edge band. The canvas replaces only
   the band with the source background, preserving its interior.
2. [IDisplayListEngine](replay/display_list/src/lib.rs) replays the list at
   least once, sharing the caller's image provider and scroll offsets.
   Scrolling contents reuse this instance, with one replay per nested list.
   The shared `cc_paint::DisplayItemList` still selects operations by clip
   and tracks folded operations.

These responsibilities follow Chromium's [RasterSource](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/raster/raster_source.cc#L44-L155)
and [DisplayItemList](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/paint/display_item_list.cc#L85-L128).
The compositor retains tile scheduling and [UI resource sizing](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/layer_tree_host_impl.cc#L5611-L5750).
Its [software decode cache](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/tiles/software_image_decode_cache_utils.cc#L189-L263)
retains decode policy and lends the subset and destination to the scaler.

## Tile publication

1. cc supplies a preferred resource ID, size, pixel format and color space.
   Use the returned shared image's actual allocation ID. A live immutable
   reader or another writer prevents admission. A session abandoned before
   playback restores the previous publication.
2. `RasterBufferSession::Playback` checks for reusable tile content and
   intersects the dirty rect with the content rect when applicable. A rounded
   region may require full clip context. In that case the engine lends a
   scratch tile and copies the complete dirty intersection back on success.
3. The selected engine receives the call-scoped `RasterPlayback` and
   `TileTarget`. Its mutable slice borrows unpublished storage. Neither
   the allocation owner nor a completion token crosses this interface.
   A failure after writing invalidates the resource. The next attempt
   repaints it in full.
4. Success publishes an immutable lease and advances the release count.
   `Shutdown` reports `WouldBlock` while a writer is active. Readers can
   outlive the shared image. Renderer maps a compatible lease with
   `MapResourceForRead` or `MapVideoResourceForRead`. Video export retains
   the decoder's NV12 planes without copying them into a tile.

See Chromium's [zero-copy playback](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/raster/zero_copy_raster_buffer_provider.cc#L108-L160)
and [PlaybackToMemory](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/raster/raster_buffer_provider.cc#L60-L94).

## Other callers and verification

Renderer picture quads, standalone `RasterizePaintOps*`, document bitmaps,
image orientation and resize helpers, and Canvas2D use the exported Skia
operations directly. They have their own targets and lifetimes. Changing
the Page's tile service affects only cc-selected tile playback.

The [component tests](raster/tests/components.rs) exercise partial replay,
failure after mutation, retry, independent drag and surface selection and
scaler lifetime through `dyn IRasterEngine`. They also change the selected
source and edge band and inspect the resulting pixels. The
[Page presenter test](../../browser/browser/src/page/synchronous_presenter/present.rs)
checks the selected display-list instance on two documents and a retained repaint.
`crate_ladder` checks the package edges separately.
