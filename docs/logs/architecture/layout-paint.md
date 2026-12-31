# LayoutEngine PrePaint publication

The [public constructor](../../../crates/layout/README.md#prepaint-publication)
takes three children. Previously the registry called concrete publication
and scroll functions. The retained path repeated the scroll fallback for
cull updates. The browser now gives `CreateLayoutRegistry` one assembled
producer or omits publication. A successor document shares the chosen
instances and starts with empty caches.

| Module under `layout_base/src/layout_engine` | Owner | Inputs and lifetime |
|---|---|---|
| `paint.rs` | `LayoutPaintEngine` | Checks the resident result, opens heap and pass scopes, selects and orders updates, clears pending IDs after success |
| `paint/publication.rs` | `ILayoutPublicationEngine` | Projects document resources and updates layer flags within the live commit. Layout owns result identity, lease adoption and sidecar lifetime |
| `paint/retained.rs` | `IRetainedPaintEngine` | Binds a restyle, validates all changed occurrences before mutating them, updates animation styles on the resident result |
| `paint/scroll.rs` and `paint/scroll/index.rs` | `IScrollPaintPropertyEngine` | Refreshes properties and cull origins. A document holds the directory and can reuse its storage after invalidation |

These modules share the private `LayoutPaintState`, object storage and
boundary cache. Exposing those through separate packages would also expose
raw fragment pointers or the frame state. The public contracts borrow the
current inputs instead. A deferred transform read remains a local operation
on the cursor's bound object. Selection, image invalidation and resource
changes still belong to the producer.

## Execution

The [Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_paint.rs)
use a custom backdrop and observe resource construction before the layer
walk. They verify object release after two documents, including the
geometry-only configuration. For the targeted path they resolve a DOM
style change, call `EmitPaintInputs` and drive `Until::Settled`. An admitted
update retains the physical result. Rejecting the next one reaches full
publication. `UpdateAnimatedPaintInputs` retains the same result.

`Until::Scroll` covers an indexed miss, a subsequent hit, a coverage-only
cull pass with no remaining IDs, and a cull pass after a miss. Mixed input
exercises both a reused root and a replacement. The replacement now arms
the same lazy directory build as a regular publication. The following
scroll reaches the index without an intervening full walk.

Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` supplies
the per-object dirty checks in `core/paint/pre_paint_tree_walk.cc:418-436`,
the scroll update in `core/paint/paint_layer_scrollable_area.cc:427-453`
and the cull origin in `core/paint/cull_rect_updater.cc:193-206`.

## Isolated Wasm link probes

The baseline is `c072fb234`. The [same harness and flags](layout-svg.md#isolated-wasm-link-probes)
retain all 14 object-safe Layout methods and the same 56 Wasm exports in
each configuration. Node WASI creates and destroys two owners for each
self-contained configuration. Native tests exercise rendering. All sizes
are bytes. Brotli quality 11 compresses the Binaryen 125 `-Oz` output.

| Composition | Revision | Raw | Optimized | Brotli |
|---|---|---:|---:|---:|
| Caller supplies the registry | Before | 1,330,405 | 1,043,361 | 338,779 |
| Caller supplies the registry | After | 1,327,601 | 1,040,565 | 338,390 |
| Block, Inline and publication | Before | 2,788,902 | 2,319,408 | 686,081 |
| Block, Inline and publication | After | 2,787,658 | 2,317,494 | 685,273 |
| Browser defaults without SVG | Before | 3,696,373 | 3,035,082 | 916,252 |
| Browser defaults without SVG | After | 3,697,967 | 3,034,673 | 915,753 |
| Browser defaults | Before | 5,450,186 | 4,507,902 | 1,332,120 |
| Browser defaults | After | 5,451,874 | 4,507,385 | 1,332,188 |

The default raw link grew by 1,688 bytes. The optimized link shrank by
517 bytes and its compressed size grew by 68 bytes. The minimal link
shrank by 1,244 raw bytes.

The following probes keep the same SVG and geometry services. For an
external child the harness takes an already constructed box through
`LayoutPaintEngine::new`. The cost of that implementation is outside the
link. The geometry-only configuration omits the entire producer.

| External PrePaint children | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| None | 5,451,874 | 4,507,385 | 1,332,188 |
| Publication | 5,417,278 | 4,476,578 | 1,322,410 |
| Retained style | 5,429,925 | 4,488,889 | 1,328,101 |
| Scroll properties | 5,432,862 | 4,492,971 | 1,328,855 |
| All three | 5,374,872 | 4,442,069 | 1,312,425 |
| Geometry only | 5,279,018 | 4,363,527 | 1,288,554 |

The link maps drop each corresponding implementation independently.
External retained style removes `RefreshObjectPaintStyle`. External scroll
removes the directory's construction and refresh code. Its storage can
still be dropped with a document. Supplying all three children externally
reduces the raw link by 77,002 bytes before counting their replacements.

## Lifecycle regressions found during verification

The [SVG filter tests](../../../crates/browser/browser/tests/svg_clip_resource_lifecycle.rs)
repeatedly attach an engine to the same DOM. On `c072fb234` two filter
cases notified a destroyed client. A tree dropped outside a document
lease cannot clear the DOM slot. Its object now clears the reverse node
binding at the end of destruction, so the next lookup rejects that
address even if the heap still holds it. This preserves the ordering in
`core/dom/node.cc:1981-1984`.

The [scroll frame test](../../../crates/browser/browser/tests/scroll_frame_lifecycle.rs)
also failed on that baseline after a height change and a 500 px scroll.
The root had moved 500 px while its sticky descendant still had a zero
offset. The scrollable area now updates the consumed axes directly on
a clean box. A dirty box or an area queued by `UpdateAfterLayout` waits
for its constraints. This follows `paint_layer_scrollable_area.cc:491,569-570,2417-2440`
and `local_frame_view.cc:5557-5578`. The injected scroll test reads the
sticky offset after `Apply`, before any PrePaint traversal.

The tables above isolate the constructor change at `ccaa4d061`. With both
lifecycle fixes, the same default probe measures 5,447,956 raw bytes,
4,503,828 optimized bytes and 1,332,122 Brotli bytes. Compared with
`c072fb234`, those sizes changed by −2,230, −4,074 and +2 bytes.
