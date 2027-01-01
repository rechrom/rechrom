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
| `ILayoutScrollEngine` | Scroll queries and two geometry providers | Contract and built-in shared `layout_query_engines.rs` | [scroll_queries/src/engine.rs](../../../crates/layout/scroll/scroll_queries/src/engine.rs) selects scrollers and owns the timeline and marker providers. The document lends native sources |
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
a concrete algorithm to a query package. Query packages cannot import the
facade or a concrete algorithm. The two edges from `scroll_queries` to its
children are the only dependencies between query packages.

### Scroll construction

The facade exports the parent, its two children and their contracts from
`layout::registry`. Existing callers that used the unit value
`LayoutScrollEngine` now construct `LayoutScrollEngine::default()`. A host
can replace either child by passing live instances to the constructor.

```rust
use layout::registry::{LayoutScrollEngine, ScrollMarkerEngine, ScrollTimelineEngine};
use std::sync::Arc;

let scroll = LayoutScrollEngine::new(
    Box::new(ScrollTimelineEngine),
    Box::new(ScrollMarkerEngine),
);
let options = layout::LayoutOptions {
    scroll: Some(Arc::new(scroll)),
    ..Default::default()
};
```

`ILayoutScrollEngine` implementors now supply `IsScrollContainer` and
`ScrollMarkerTargetAlignment`. With `scroll: None`, marker ancestor lookup
returns false and no native scroll source is available. The document
still owns CSSOM scroll offsets, viewport size, anchoring, activity queues
and pending paint updates. `pass.CommitScrollOffset` marks a scroller for
paint only when the resident area's offset changes. Neither child retains
the tree or an area between calls.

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
- `animation/scroll_timeline.cc:95-166` and `animation/view_timeline.cc:303-378`
  describe the source and the subject's range. The parent scopes the layout
  tables and calls [timelines.Offsets](../../../crates/layout/scroll/scroll_timelines/src/timeline.rs).
  For the nearest scroller the first ancestor supplies the writing mode,
  then the physical axis selects the scrollable ancestor. A view timeline
  uses [subject geometry](../../../crates/layout/scroll/scroll_timelines/src/view.rs)
  before transforms, with a separate sticky adjustment.
- `dom/scroll_marker_group_data.cc:81-125` and
  `dom/scroll_marker_pseudo_element.cc:166-217` distinguish the originating
  target from the selected marker inside its group. The chooser and the
  native activation source both call `scroll.ScrollMarkerTargetAlignment`.
  [markers.TargetAlignment](../../../crates/layout/scroll/scroll_markers/src/marker.rs)
  treats missing alignment as start. `markers.SelectedMarkerParams` chooses
  the nearest edge by default and applies snapping on the group's axes.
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

The [event regression](../../../crates/browser/browser/tests/event_composed_path.rs)
dispatches each script-created MouseEvent, PointerEvent, WheelEvent and
DragEvent to two targets. The second target has a translated ancestor
and a scale of two. With client coordinates (72, 54), the two padding-box
points are (32, 26) and (21, 15). The layer points are (36, 30) and
(50, 38). This catches both a missing frame binding and the former
offset-only walk for layer origins.

The script host obtains the current document's coordinate context through
`frame.Query().MouseCoordinateContext`. Native dispatch and script share
`units.MouseFrameGeometry()`, which can be absent in a document-only
preview. On a target change `event.ReceivedTarget()` clears the cached
coordinates. The next read updates style and layout before asking the
pointer service. `object.LocalToAncestorPoint` uses the same transform walk
as the quad conversion (`layout/layout_object.cc:3677-3749,3873-3884`).

An independent client supplied optional pointer and selection services
through the public registry. It navigated one Page twice for each of
four combinations. On each document the four constructors triggered
four target lookups when pointer was present and zero when omitted.
`new FormData(form)` returned the supplied hard wrap string when selection
was present and the original value when omitted. Dropping each Page
released the host. A fifth configuration omitted `InteractionModule`.
The script events dispatched with page coordinates and no pointer reads.
There was no form data service, so form construction returned
`InvalidStateError` before reaching Layout.

The Linux dev client at `4de6360f2` matched Chromium 156 across 11
states including nested scrolling, translations, scale and border changes.
In the same 480 × 320 viewport the baseline `cc526ede5` matched 0 of
88 script event coordinate tuples and 2 of 11 native mouse moves.
The updated client matched all 99. Submitted textarea values, element
rectangles and all 11 RGB frames matched in both builds. A separate
32-event run matched at all four reads around listener changes,
cached reads and redispatch. A ten-state `view()` timeline probe kept
the same progress as Chromium when its subject and ancestor transformed,
exercising the coordinate caller that requests `kIgnoreTransforms`.

### Scroll providers and marker activation

The [query test](../../../crates/browser/browser/src/page/layout_output_tests/queries.rs)
installs a marker provider with a distinct container decision. The
chooser and the borrowed activation source each consult that same
provider once. With scrolling omitted, a container in the live tree
does not make the marker query return true.

The [native click regression](../../../crates/browser/browser/tests/event_composed_path.rs)
dispatches a mouse move, press and release over a painted scroll marker.
During default handling the target can still be the pseudo-element.
Following `dom/node.cc:3420-3426`, the document compares the raw target
with the node. The three events observed by script target the originating
element. Activation moves the scroller from 100 to 0.

The same test changes the origin's left margin twice. Unlike Blink's
`layout/block_node.cc:1407-1449`, the Rechrom document builder has already
populated the group. Its second layout can return the same physical
fragment. In this case `ReplaceChildren` must leave the children intact.
Clearing the destination would also clear the source, keeping the old
paint visible while hit testing returned the group owner.

An independent Page client visited two documents under three provider
configurations. A half-speed sampler reduced left margins from 25 and 50
pixels to 12.5 and 25 pixels. A marker provider changed the reported
scrollport height from 100 to 107 pixels and chose bottom alignment.
Both native clicks then scrolled to 400 instead of 0. The Page released
both providers on destruction. In a separate comparison against Chromium
156, all 10 view timeline states, five marker states and five combined
states matched in the observed values and all 480 × 320 RGB pixels.

### Native linkage after the scroll split

The same Linux client described below linked all 13 Layout entry points
in 12 configurations at `d88c85639`. The last three rows supply minimal
host implementations, so the size differences include their code.
Symbol checks on the unstripped libraries found each default provider
only when selected.

| Selected queries | Default scroll providers | Stripped bytes | Gzip |
|---|---|---:|---:|
| None | None | 17,299,080 | 7,209,628 |
| All four | Both | 17,564,952 | 7,312,426 |
| Scroll only | Both | 17,374,744 | 7,237,103 |
| Scroll only | Marker | 17,363,352 | 7,232,050 |
| Scroll only | Timeline | 17,369,352 | 7,235,519 |
| Scroll only | None | 17,359,208 | 7,230,206 |

## Native linkage after the pointer and selection split

The Linux x86-64 probe links one shared library per row with Rust 1.98.0.
It uses the browser test build's unoptimized Layout dependencies, links
the constructor client at opt-level 1 and exports creation and destruction
of a boxed `ILayoutEngine`. The last two sizes use `strip --strip-all` and
then `gzip -n -1`. These numbers describe this native client. The earlier
Wasm experiment below uses another target and a different assembly.

| Composition | Raw bytes | Stripped | Gzip |
|---|---:|---:|---:|
| External registry | 20,926,424 | 9,909,064 | 4,601,942 |
| Block, Inline, publication | 28,838,064 | 14,659,192 | 6,251,560 |
| All queries supplied by host | 33,231,496 | 17,298,872 | 7,209,117 |
| No query services | 33,231,368 | 17,298,744 | 7,208,418 |
| Pointer only | 33,339,024 | 17,349,368 | 7,229,955 |
| Selection only | 33,413,096 | 17,414,072 | 7,254,639 |
| Scroll only | 33,342,904 | 17,365,608 | 7,233,640 |
| Intersection only | 33,305,432 | 17,345,864 | 7,229,829 |
| All four defaults | 33,672,736 | 17,555,976 | 7,306,764 |

The last seven configurations have the same explicit defaults as
`LayoutOptions` with Inline enabled. They vary only the four query slots.
The host-supplied SVG and shape services are absent. All nine links retain
the 13 callable methods on the trait object. Symbol inspection found
only the selected default queries in each link. Each of the seven
self-contained clients created and dropped the engine twice. Both
external-input clients were link checks only.

Against the empty query slots, pointer adds 50,624 stripped bytes and
selection adds 115,328. All four add 257,232 stripped bytes in this build.
Shared code makes these differences non-additive.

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
