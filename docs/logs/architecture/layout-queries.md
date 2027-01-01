# LayoutEngine query services

`ILayoutAlgorithmEngine<L, M>` couples `Layout` with `Measure`. A query
consumes the resident objects of a document. The services below have
their own slots in `LayoutRegistry` outside `LayoutAlgorithmSet`. They
neither run a lifecycle update nor construct another fragment tree.

## Assembly and ownership

The browser builds [LayoutOptions](../../../crates/layout/layout/src/lib.rs).
Its default installs the four services. `CreateLayoutRegistry` takes each
supplied `Option<Arc<dyn …>>` unchanged. `LayoutEngine::new(&registry)`
freezes the selection. `ForDocument` shares that registry across successive
documents and gives each document its own resident state. For selective
linking, specify all fields explicitly. A Rust struct update with
`..Default::default()` can still construct discarded services.

| Responsibility | Preferred ownership | At `488f8a246` under `crates/layout/` | Current target and status |
|---|---|---|---|
| Assembly | One entry in the facade | `layout/src/lib.rs` constructed four concrete services in `CreateLayoutRegistry` | Complete in the same file. Only `LayoutOptions::default()` selects the built-ins |
| Document borrows and observer dispatch | Shared contracts in the base | `layout_base/src/layout_engine/layout_query_engines.rs` | Complete in `layout_base/src/layout_engine/queries.rs` |
| `ILayoutPointerEngine` | Pointer leaf with borrowed targets | Contract and built-in shared `layout_query_engines.rs` | [pointer_queries/src/pointer.rs](../../../crates/layout/pointer_queries/src/pointer.rs) transforms points, finds the layer origin and resolves drag, scrollbar and resize geometry |
| `ILayoutSelectionEngine` | Selection leaf with a document transaction | Contract and built-in shared `layout_query_engines.rs` | [selection_queries/src/selection.rs](../../../crates/layout/selection_queries/src/selection.rs) handles selection mutations, bounds and focus. [wrap.rs](../../../crates/layout/selection_queries/src/wrap.rs) reads committed line breaks |
| `ILayoutScrollEngine` | Exclusive scroll source | Contract and built-in shared `layout_query_engines.rs` | `layout_base/src/layout_engine/engine/scroll/queries.rs` still selects and lends sources from private document state |
| `ILayoutIntersectionEngine` | One independent leaf | `layout_base/src/layout_engine/engine/observers/intersection_observer_geometry.rs` and a forwarding implementation | Moved to `intersection_geometry/src/observer.rs`. The public name remains `layout::registry::LayoutIntersectionEngine` |

The facade exports `LayoutPointerEngine` and `LayoutSelectionEngine` from
`layout::registry`. Each depends on `layout_base` and `gfx`. The pointer
package also uses `foundation`. The three contracts remain in
`layout_base/src/layout_engine/engine/{pointer,selection,scroll}/queries.rs`.
The document owns the registry, native handles and editing state. Each
`pass.WithLayoutTables` visit installs the document's dispatch tables for
the duration of the operation and restores the caller's tables on return.

The [intersection package entry](../../../crates/layout/intersection_geometry/src/lib.rs)
exports a single implementation. Each file owns part of the same synchronous
operation.

```text
intersection_geometry/
├── Cargo.toml
└── src/
    ├── lib.rs        public export and module map
    ├── observer.rs   root selection, cache admission, ratios and zoom
    ├── bounds.rs     root and target relationship, local bounds, transforms
    ├── clip.rs       clipping through intermediate scrollers and the root
    └── scroll.rs     minimum scroll delta for the next observation
```

The facade selects the default intersection implementation. The query
package depends on `layout_base`, `layout_geometry`, `foundation`, `gfx` and
`intersection_observer`. The [ladder](../../../tools/crate_ladder/tests/ladder.rs)
rejects a production edge from another engine, the base, a shared root or
a concrete algorithm to a query package. Queries cannot import the facade,
another query implementation or a concrete algorithm.

## Call paths

Source citations below refer to Chromium
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core/`.

- `events/mouse_event.cc:453-526` maps a point into the target padding box
  and computes a separate origin on the enclosing self-painting layer.
  The published result calls `pointer.MouseCoordinateLayout`,
  `pointer.MouseLocalPoint` and `pointer.MouseLayerOrigin` on the instance
  supplied to the document. The latter two are required trait methods.
  Both published reads return `None` when pointer access is omitted.
  The target roots the object and lends it to these queries. Neither
  the query engine nor the event caches a layout tree.
- `selection_controller.cc:145-160` and `selection_editor.cc:196-212` under
  `editing/` distinguish endpoint repaint from deferred text overflow
  invalidation. `selection.Apply` chooses the operation. The document's
  `pass.CommitLayoutSelection` updates selection state and refreshes the
  changed paint objects under one exclusive borrow.
  `selection.TextControlValueWithHardLineBreaks` follows
  `html/forms/text_control_element.cc:82-129,1215-1251` over the current
  line boxes, break tokens and UTF-16 offset mapping. It returns no
  override if the editor lacks a usable inline formatting context.
- `html/forms/select_type.cc:1720-1754` scrolls just the list box. In
  Rechrom the select task reaches `FormControl().ScrollSelectOptionIntoView`.
  That operation and `ScrollMut()` now enter the same
  [scroll source dispatch](../../../crates/layout/layout_base/src/layout_engine/engine/scroll/scroll_source.rs).
  A missing source ends the operation. A returned source keeps the
  exclusive layout borrow for its own lifetime.
- `intersection_observer/intersection_observation.cc:27-104,126-147`
  retains the observation's rectangle cache and disconnects the target.
  [FrameIntersectionTarget](../../../crates/browser/browser/src/page/local_frame_intersection.rs)
  checks connection and root identity and invokes the document's query
  through `FrameTree::WithLayout`. The base looks up the selected instance
  and scopes layout tables and SVG resources to this call. The leaf
  resolves the target and root, checks cache eligibility, applies clips
  and scroll offsets and returns geometry. See
  `intersection_observer/intersection_geometry.cc:276-309,507-544,690-696,763-792`.
  An absent service returns `RequiredIntersectionMechanism::LayoutGeometry`.
  The frame converts unsupported mechanisms to an uncomputed observation
  and invalidates the cache. Neither tree nor cache is stored in the service.

## Execution

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/queries.rs)
uses a live document, a published result and a real frame observer target.
The injected pointer service adds seven pixels to descendant bounds,
(11, 13) to the local point and (17, 19) to the layer origin. The two
offsets make a bypass of either coordinate operation visible. The
scroll service returns a distinguishable document width and delegates
both a mutable scroll borrow and the list-box request to the resident
source. The observer service halves the native ratio. After a ten-pixel
scroll, the same observation cache produces ten visible pixels out of
twenty. The reported ratio changes from 0.5 to 0.25. The test repeats with
a different document width and checks reference release when the Page
closes. A separate configuration replaces selection alone and checks
empty pointer and scroll results and the missing-intersection error.

## Historical linked size before the pointer and selection split

The same constructor probe was linked against `488f8a246` and the initial
query assembly revision. It exports creation and destruction of a boxed
`ILayoutEngine`. The base reads a caller-supplied registry. The minimal
composition adds Block, Inline and publication. The full probe includes
the browser's shape, SVG and paint services. The host-provided queries
case clones the four supplied slots into explicit `LayoutOptions` fields.

All values are bytes of one linked `wasm32-wasip1-threads` module.
Rust 1.98.0 used opt-level 1, 16 codegen units, panic abort, tail calls
and LTO off. The raw module has compressed relocations and stripped
symbols. Binaryen 125 applied `-Oz --strip-debug --strip-producers`.
Brotli quality 11 used that optimized module. These are controlled Layout
measurements independent of the web application's build profile.

| Composition | Revision | Raw | Optimized | Brotli |
|---|---|---:|---:|---:|
| External registry | Before | 1,328,384 | 1,041,150 | 338,654 |
| External registry | After | 1,329,480 | 1,041,706 | 338,988 |
| Block, Inline, publication | Before | 2,786,857 | 2,315,753 | 685,095 |
| Block, Inline, publication | After | 2,786,340 | 2,315,349 | 685,192 |
| Full | Before | 5,447,892 | 4,503,764 | 1,332,131 |
| Full | After | 5,447,662 | 4,503,333 | 1,331,590 |

The full configuration shrank by 230 raw bytes and 541 Brotli bytes.
The base grew by 1,096 raw bytes and 334 Brotli bytes. Its link map
retains the dispatch and all 14 callable `ILayoutEngine` methods without
any of the four default query implementations.

The following variants keep every other service from the full configuration.
The last column compares each raw module with all four slots empty.
Shared dependencies make individual costs overlap.

| Query selection | Raw | Optimized | Brotli | Added raw |
|---|---:|---:|---:|---:|
| None | 5,384,371 | 4,466,209 | 1,320,146 | 0 |
| All four supplied by host | 5,384,626 | 4,466,444 | 1,320,648 | 255 |
| Pointer alone | 5,394,620 | 4,474,652 | 1,323,026 | 10,249 |
| Selection alone | 5,412,958 | 4,487,876 | 1,327,607 | 28,587 |
| Scroll alone | 5,400,139 | 4,472,452 | 1,321,819 | 15,768 |
| Intersection alone | 5,393,724 | 4,467,226 | 1,321,250 | 9,353 |
| All four built-ins | 5,447,662 | 4,503,333 | 1,331,590 | 63,291 |

When the host supplies all four services, the probe omits 63,036 raw
bytes relative to the full link. This excludes the host's implementations.
All nine maps retain the 14 callable methods. Each single-service map
retains exactly the selected default of the four. Neither external
configuration nor the empty selection retains a default.

Node 24 created and destroyed the engine twice for each self-contained
composition. The two external-input configurations were link checks only.
The native Page tests above exercise the selected implementations.

## Historical verification of the initial Page assembly

The browser library checked successfully. Under the normal renderer
settings 46 browser unit tests and 35 integration tests passed. The
integration suites covered scroll anchoring, frame lifecycle, hit testing
and SVG clip resources.

The headless desktop iteration
build drove two local documents through one browser process. The smoke
check discovered the page via `/json/list`, attached over WebSocket and
navigated to targets 37 and 58 CSS pixels wide. In both documents
`Input.dispatchMouseEvent` with `mouseMoved` at (12, 7) returned an empty
object and the target reported matching local coordinates.
`Runtime.evaluate` set `scrollTop` to 10 and returned the number 10.
The JavaScript observer reported visible heights of 20 and 10 pixels and
ratios of 1 and 0.5. A `Page.captureScreenshot` sample at (8, 15) changed
from red to green. This checks command behavior on one page target.
Multi-session routing, protocol event ordering, release performance and the
shipped browser size were outside this probe.

The root sticky pixel test failed intermittently when Skia and the two
renderer packages were built at opt-level 0. The pre-refactor test binary
also reproduced this mismatch. All seven scroll lifecycle tests passed
with the repository's ordinary renderer optimizations. The affected test
also passed in isolation. The low-optimization failure remains unresolved.

The two Layout module and symbol checks, the facade dependency check and
six ladder checks passed. The workspace source guard also reports five
existing `#[path]` attributes in `crates/viz/viz/src/adapter.rs`,
`crates/browser/document/src/lib.rs`, `crates/browser/browser/tests/native_script.rs`
and `tools/crate_ladder/tests/ladder.rs` (two). Running the guard on the
unmodified `488f8a246` tree identified the same five attributes.
