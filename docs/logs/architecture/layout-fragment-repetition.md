# Repeated fragments in Layout

A table in columns can repeat its header or footer without ever laying
out a printed page. At `de1f8531f`, asking for one of these sections
required the entire optional fragmentation service. The standard browser
had no such service. The separate Rust declaration of FragmentRepeater
in the base package had no implementation.

## Construction and ownership

| Responsibility | Earlier location | Current owner and entry point |
|---|---|---|
| Select the document's capabilities | Manual `LayoutAlgorithmSet.fragmentation` and `paged` slots | `layout/src/lib.rs` moves `LayoutOptions.repeater` and `paged` into the registry |
| Keep the contracts available to both callers | `layout_base/src/internal/layout_algorithm_set.rs` | Same shared file, separate `IFragmentRepeaterEngine` and `IPagedLayoutEngine` |
| Decide which table sections repeat | `table/table_layout/src/fragments.rs` | Table retains this decision and its retry for the last table box |
| Copy a subtree and update break tokens | External symbols in `layout_base/src/internal/fragment_repeater.rs` | `fragment_repeater/src/lib.rs`, with a private `Repetition` per copy |
| Finish fixed-position repeats and request extra pages | `positioning/out_of_flow/src/positioning.rs` | The positioning pass calls BlockNode for repeats and borrows the paged algorithm for extra pages |
| Read DOM rectangles | Two independent projections in `layout_base/src/layout_engine/layout_output.rs` | Both DOM queries read the same element quads. The internal fragment query keeps the physical positions |

The directory `table/` groups packages. `fragment_repeater` is a sibling
service package under `crates/layout`. It depends on `layout_base`,
`browser_tracing` and `foundation`. Table and positioning each call
through the shared contract. Neither imports the concrete service.
The host can replace the service or leave it out. A bare registry has no
repeater. The normal browser assembly in
`crates/browser/document_engines/src/registry.rs` uses the default service.

`LayoutEngine::new` retains the selected instances. Each synchronous
`BlockNode` call borrows the current pass's instance. Call-local copy
state never crosses a pass. The layout heap owns the returned results and
break tokens. Layout boxes keep the results in fragment order. The
service owns no document references after a call.

## Execution and source alignment

References use Chromium `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`
under `third_party/blink/renderer/core`.

1. `layout/table/table_layout_algorithm.cc:1070-1149,1273-1353,1460-1512,1701-1717`
   checks available space, break avoidance and the height limit. The
   table decides whether the section may repeat again. It can retry the
   final table box after discovering the end of the content.
2. `layout/block_node.cc:722-797` lays out the original through the node's
   selected algorithm. A subsequent occurrence takes a shallow copy of
   result zero. Each outgoing repeated token identifies the result for
   the next pass. A copy clears first-for-node and out-of-flow data
   propagated to an ancestor. The last occurrence removes its outgoing token.
3. `layout/fragment_repeater.cc:19-240` finalizes descendants after the
   count is known. It discards obsolete copies, preserves original
   fragmentation breaks and assigns distinct sequence numbers to cloned
   boxes and nested fragmentainers. Atomic inline boxes are reached from
   the item list. Line boxes and anonymous columns have no separate
   LayoutBox result vector.
4. `dom/element.cc:3337-3386,3424-3467` uses the same quads for both DOM
   rectangle queries. `layout/layout_box.cc:1108-1128` projects the offsets
   relative to the first fragment. A repeated header can have three DOM
   rectangles with the same coordinates and still paint once in each
   column. Reading the paint path directly for the DOM list lost this
   distinction.

## Host migration and limits

A host constructing `LayoutOptions` exhaustively supplies both new fields.
For ordinary browser defaults it can use `..Default::default()`.
Manual registries set `algorithms.repeater` to their shared instance and
move extra page creation to the same `IPagedLayoutEngine` that implements
`Measure` and `Layout`. Repetition receives the node and its borrowed incoming
token in `RepeatableRootParams`. The caller controls the constraints.
The request exposes `LayoutOriginal()` and `ShouldRepeat()` to the
selected service. `EmptyPageParams` borrows the paginated builder and
previous fragment, carries the index and returns the page-count
requirement to positioning. Omission of the service raises `UnsupportedLayout` only if a
caller requests repetition.

The shared paged slot has no built-in algorithm. The normal browser does
not currently supply a print page height. The fixed-position print path,
anonymous page objects, extra pages and page counters still require a
real paged host. Only table sections in columns exercise repetition here.

## Retained layout and DOM boundary

The initial header and a header restyled from ordinary flow use the
same column eligibility check. The retained style path marks geometry
dirty before calling the style hooks. Its projected paint difference
omits the full-layout bit used by Blink's style change hook.
`layout_base/src/internal/layout_block_flow/layout_algo_block_layout_block_flow/layout_invalidation_layout_block_flow_style_change.rs`
therefore checks transitions of `SpecifiesColumns()` explicitly.
`UpdateForMulticol` still owns the object-class checks and updates
descendant flags, following `layout/layout_block_flow.cc:650-707`.

The JavaScript geometry binding also consumes the client-rectangle list.
`dom/element.cc:3443-3454` and `ui/gfx/geometry/rect_f.cc:134-143`
replace an empty accumulator even with another empty rectangle.
`dom/range.cc:1821-1832` explicitly falls back to the first quad.
The binding in `crates/script/webapi/webapi_dom/src/geometry.rs` now
keeps these two cases separate.

## Validation

- Browser package tests in `layout_packages/repeater.rs` observe the
  caller-supplied service. They check incoming and outgoing sequence
  numbers, row identity after finalization, the absence of a final
  outgoing break, clean reuse, a second document and release. A table
  with no repeating section also runs with no service. A repeating
  section then raises the typed capability error.
- A 300 px container has three 92 px columns with 12 px gaps. The
  physical header positions are 0, 104 and 208 px. DOM rectangles for
  the three header fragments use the first position. Changing the
  available height reduces and restores the number of copies. Toggling
  the inner block between normal flow, two columns and three columns
  changes each child's width from 92 to 44 to 28 px and back to 92.
- 76 targeted tests passed. The browser test targets and desktop
  application passed `cargo check`, as did `layout` without default
  features. The repository's ignored C++ fixture test requires
  untracked inputs and was not included.
- Chromium and the native iteration build agreed on complete client
  rectangle lists, bounds, viewport metrics and all pixels in 104
  states at 480 × 300, scale 1. The 15 table states cover header and
  footer repetition, height and width changes, nested columns, an atomic
  inline, RTL and oversized sections. Eight other states exercise
  ordinary DOM geometry under scrolling, transforms, zoom and hiding.
  The remaining 81 repeat earlier multicol comparisons.

## Linked Wasm bytes

The standalone [host settings](layout-column-continuation.md#linked-size)
match the previous comparison. All nine maps retain the same 13
`ILayoutEngine` methods. The external registry host tests linkage.
The others created and destroyed the engine twice in Node. The concrete
repeater appears only in the complete current host. The first four rows
compare `de1f8531f` and this change. The last row holds the current
sources and the rest of the full host fixed and varies only `repeater`.

| Host | Earlier -Oz | Current -Oz | Change | Earlier Brotli | Current Brotli | Change |
|---|---:|---:|---:|---:|---:|---:|
| External registry | 1,056,384 | 1,055,653 | -731 | 342,515 | 341,668 | -847 |
| Block, Inline, prepaint and positioning | 2,417,078 | 2,417,716 | +638 | 716,286 | 716,240 | -46 |
| Same with multicol | 2,435,457 | 2,436,239 | +782 | 722,429 | 723,119 | +690 |
| Full defaults with SVG | 4,564,211 | 4,566,981 | +2,770 | 1,345,705 | 1,348,096 | +2,391 |
| Full host, omitted vs enabled | 4,564,280 | 4,566,981 | +2,701 | 1,346,095 | 1,348,096 | +2,001 |

The full host changed by +2,770 optimized bytes and
+2,391 compressed bytes. Enabling the repeater in the current
host costs +2,701 optimized bytes and +2,001
compressed bytes. These numbers cover the linked Layout host, excluding
the script binding and the rest of the browser.
