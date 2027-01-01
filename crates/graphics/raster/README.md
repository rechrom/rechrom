# Raster

A Page uses one [IRasterEngine](raster_contracts/src/engine.rs) for offscreen
images, tile work, UI resources and immutable video export. The compositor
selects tile work. Raster owns the allocation, admits one writer and publishes
the result for Viz and Renderer. The window producer has a separate engine
and resource IDs.

## Calls

| Caller | Entry | Result and lifetime |
| --- | --- | --- |
| Page bitmap service and drag images | `engine.Raster(request)?.IntoBitmap()?` | An immutable bitmap. Only a drag can succeed with no pixels. |
| ResourcePool and tile workers | `engine.Raster(request)` | `AllocateTile` returns a shared image, `AcquireTile` returns its exclusive writer and `Tile` publishes the result. |
| cc UI resources and the slim window sink | `engine.Raster(request)` | `UiInfo` and `UiBitmap` supply the descriptor and bitmap. `UiSurface` wraps a borrowed slice or owns storage. `UiSharedImage` allocates a backing with optional initial pixels. |
| Resource clients, decode cache and DataTransfer | `engine.Query()` | A borrowed view checks readiness and partial raster support or supplies the selected scaler and image drag receivers. |
| VideoFrameSubmitter | `engine.CreateImmutableVideoTransferableResource(frame)` | An immutable multiplanar resource with a sync token. No draw or RGBA copy is needed. |

`RasterRequest::Bitmap` respects the source orientation. `Document` borrows
the resolved SVG record. `Resize` takes the bitmap by value so an unchanged
size can return the same pixels. `ImageDrag`, `LinkDrag` and `RecordDrag`
use the selected drag service. The [Page adapter](../../browser/browser/src/image_bitmap_service.rs)
passes the same raster to Decode's bitmap requests and the downloader's
resize step. Loading headers alone requests no pixels.

The Page passes its engine directly to cc. The window has its own engine.
Each request returns `io::Result<RasterOutput<'_>>`. A tile writer can cross
the task queue. Playback borrows it and the cc image provider for one call.
Dropping an unused writer restores the previous publication. `Tile`,
`WorkSubmitted` and `Shutdown` return `Complete` on success. A UI surface
wrapping caller storage cannot outlive its mutable pixel borrow.

## Assembly

```text
raster/                                package group
├── raster/                            RasterEngine and resource leases
│   ├── src/assembly.rs                RasterComponents and Page defaults
│   ├── src/engine.rs                  write sessions, publication and mapping
│   └── src/png.rs                     screenshot encoding
├── raster_contracts/                  interfaces and borrowed targets
│   ├── src/engine.rs                  requests, results, queries and tile writer
│   ├── src/drag.rs                    drag targets, image sources and receivers
│   └── src/playback.rs                tile source and display list contracts
├── drag/                              package group
│   ├── drag_replay/                   DragReplayEngine
│   ├── link_drag/                     LinkDragEngine
│   ├── record_drag/                   RecordDragEngine
│   └── image_drag/                    ImageDragEngine
├── replay/                            package group
│   ├── paint_replay/                  PaintReplayEngine
│   ├── paint_canvas/                  shared drawing primitives
│   │   ├── src/surface.rs             borrowed targets and ReplayFonts
│   │   ├── src/replay.rs              canvas, drawing and cache algorithms
│   │   ├── src/drag_bitmap.rs         image transforms and alpha conversion
│   │   └── src/canvas_2d.rs           Canvas2D and nested canvas images
│   ├── display_list/                  DisplayListEngine
│   └── source/                        package group
│       ├── raster_source/             RasterSourceEngine
│       └── opaque_raster/             OpaqueRasterEngine
├── image_scaler/                      ImageScalerEngine
└── ui_surface/                        UiSurfaceEngine
```

Each package has a `src/lib.rs` entry point. Use the [raster exports](raster/src/lib.rs)
for Page and window assembly. The cc impl and tree packages depend directly
on [raster_contracts](raster_contracts/src/lib.rs), a shared root with no
concrete raster backend. Every implementation uses this shared package. The
remaining direct dependencies within Raster match the default assembly.

| Package | Direct implementation dependencies | Caller receives |
| --- | --- | --- |
| `raster` | `paint_replay`, `drag_replay`, `paint_canvas`, `image_scaler`, `ui_surface` | One provider for a command buffer |
| `drag_replay` | `link_drag`, `record_drag`, `image_drag`, `paint_canvas` | Straight RGBA drag image after a successful draw |
| `link_drag`, `record_drag` | `paint_canvas` | Shaped link text or a converted frame record drawn on borrowed pixels |
| `image_drag` | `paint_canvas` | Oriented bitmap or SVG record rendered at the requested size |
| `paint_replay` | `raster_source`, `display_list`, `paint_canvas` | Replay on the caller's borrowed target |
| `paint_canvas` | None | Common drawing operations with a borrowed list receiver for cc playback |
| `raster_source` | `opaque_raster` | A prepared clip and transform, or an early exit |

| Slot in `RasterComponents` | Interface | Default and lifetime |
| --- | --- | --- |
| `playback` | `ITilePlaybackEngine` | `PaintReplayEngine` replays the selected source. Its record shader cache has a 64 MiB limit in the Page defaults. |
| `drag` | `IDragReplayEngine` | `DragReplayEngine` shares `ReplayFonts` with the tile receiver. Only tiles retain a source engine and record shader cache. |
| `scaler` | cc's `IImageScaler` | `ImageScalerEngine` resamples a decoded subset. The decode cache can retain this instance after frame sink shutdown without keeping the replay caches alive. |
| `surfaces` | `IUiSurfaceEngine` | `UiSurfaceEngine` creates compatible source bitmaps, borrowed surfaces and owned surfaces. The parent still allocates and publishes shared images. |

Build the four services before calling `RasterEngine::new`. This standalone
example supplies its own replay cache budget and command-buffer ID.

```rust
use raster::{DisplayListEngine, DragReplayEngine, ImageDragEngine, ImageScalerEngine, IRasterEngine,
             LinkDragEngine, OpaqueRasterEngine, PaintReplayEngine, RasterComponents,
             RasterEngine, RasterRequest, RasterSourceEngine, RecordDragEngine, ReplayFonts,
             UiSurfaceEngine};
use std::sync::Arc;

let fonts = ReplayFonts::new(Default::default());
let source = RasterSourceEngine::new(Box::new(OpaqueRasterEngine));
let replay = Arc::new(PaintReplayEngine::new(
    8 * 1024 * 1024,
    fonts.clone(),
    Box::new(source),
    Box::new(DisplayListEngine),
));
let components = RasterComponents {
    playback: replay,
    drag: Arc::new(DragReplayEngine::new(
        Box::new(LinkDragEngine::new(fonts.clone())),
        Box::new(RecordDragEngine::new(fonts)),
        Arc::new(ImageDragEngine),
    )),
    scaler: Arc::new(ImageScalerEngine),
    surfaces: Box::new(UiSurfaceEngine),
};
let engine: Arc<dyn IRasterEngine> =
    Arc::new(RasterEngine::new(7, Default::default(), components));
let image = engine.Raster(RasterRequest::LinkDrag {
    size: (12, 8),
    scale: 1.,
    text: &[],
}).unwrap().IntoBitmap().unwrap().unwrap();
assert_eq!((image.width, image.height), (12, 8));
engine.Raster(RasterRequest::Shutdown).unwrap().Finish().unwrap();
```

For a [Page](../../browser/README.md), start with
`browser::default_raster_components(context.options.fonts.render)`, replace
the desired fields and call `browser::NewPageRasterEngine(components, allocator)`.
The browser assigns a unique command-buffer identity. The widget shares
that instance with the tile and UI clients. `RasterComponents::default()`
uses the standalone font defaults.

## Source drag images

For a link or frame record, the frame calls the Page's raster service.
[DragReplayEngine](drag/drag_replay/src/lib.rs) computes the device dimensions,
allocates transparent premultiplied RGBA8 and lends a `DragTarget` for one
draw. It checks opacity before calling the receiver. A failed draw discards
all unpublished pixels. The parent applies opacity after painting and
exports straight RGBA8 to the native drag packet.

- [ILinkDragEngine](drag/link_drag/src/lib.rs) draws the rounded background
  and the already shaped label and URL. The Interaction and Font engines
  own text layout, truncation and direction. The receiver shares the glyph
  run drawing code with Canvas2D. See [DragImage::Create](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/page/drag_image.cc#L143-L270).
- [IRecordDragEngine](drag/record_drag/src/lib.rs) applies the scaled negative
  paint offset, then the viewport scale, and replays the converted cc
  record with the frame's borrowed canvas snapshots. See
  [DataTransfer::CreateDragImageForFrame](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/clipboard/data_transfer.cc#L455-L491).
- [IImageDragEngine](drag/image_drag/src/lib.rs) handles a separate resource
  path. The frame selects the current image, orientation policy, sampling
  and clamped scale. The receiver draws a bitmap or replays the matching SVG
  container record directly at the output size, applying opacity once. See
  [DragImage::Create](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/page/drag_image.cc#L100-L126)
  and [Image::ResizeAndOrientImage](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/platform/graphics/image.cc#L125-L186).

The Window gives [DataTransfer](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/clipboard/data_transfer.cc#L499-L515)
the current resource and an `Arc<dyn IImageDragEngine>`. The resource
resolves the current frame on demand, including document image frames.
The receiver can scale that bitmap even after Page shutdown. The
[resource test](../../browser/browser/src/page/local_frame_window/image_drag_tests.rs)
checks SVG pixels, orientation, a frame change and the two lifetimes.

To replace all three receivers together, set `RasterComponents::drag` to the
selected `IDragReplayEngine`. To keep the defaults while sharing typefaces,
pass a clone of the tile receiver's `ReplayFonts` to `default_drag_replay`.

## Tile playback

[PaintReplayEngine](replay/paint_replay/src/lib.rs) calls its two children
on a [TileSurface](replay/paint_canvas/src/surface.rs). The surface wraps
unpublished pixels using the format, color space and LCD settings supplied
by cc, then unwinds the target even on failure.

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

[SoftwareRenderer::DrawPictureQuad](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/components/viz/service/display/software_renderer.cc#L393-L430)
owns the pass geometry, opacity and clip. The display supplies a separate
`IDisplayListEngine` to `PicturePlaybackEngine::new`. Picture playback lends that
instance to `ReplayDisplayItemListIntoTranslatedTarget` for both the outer
list and scrolling children. The [display test](../../browser/browser/src/display_engines/picture_tests.rs)
renders an aggregate without creating a Page. Standalone `RasterizePaintOps*`,
document bitmaps and Canvas2D play records on their own targets. Canvas2D
child records have snapshots and no raster-inducing scroll offsets.

The [component tests](raster/tests/components.rs) exercise partial replay,
failure after mutation, retry, independent drag and surface selection and
scaler lifetime through `dyn IRasterEngine`. They also change the selected
source and edge band, inject link and record painters and check exported
pixels after a failed draw and retry. The
[Page presenter test](../../browser/browser/src/page/synchronous_presenter/present.rs)
checks the selected display-list instance on two documents and a retained repaint.
It requests both link and node drag images through the frame, checks which
receiver ran and verifies the pixels and the receivers' release on teardown.
`crate_ladder` checks the package edges separately.
