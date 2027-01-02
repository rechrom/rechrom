# Block layout and ordinary block flow

The embedding chooses the Block engine once. The default can keep its
simplified-layout behavior while the embedding replaces ordinary flow.
Both levels use the same typed `Measure` and `Layout` protocol.

See the [host example](../../../crates/layout/README.md#block-layout-and-reuse)
and the [Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/block.rs).
The source and linked host comparison starts at `fe6e77213`, which includes
the [assembly guide](engine-refactoring.md) at `39f8e78c9`.

## Construction and lifetime

| Owner | Earlier | Current position under `crates/layout/` | Who selects and calls it |
|---|---|---|---|
| Host | `RegisterBlock` created a unit value | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) | The embedding passes the required `Arc<dyn IBlockLayoutEngine>` through `LayoutOptions.block` or manual registration |
| Block | `layout_algo_block/src/registration.rs` | [block/block_layout/src/lib.rs](../../../crates/layout/block/block_layout/src/lib.rs) | BlockNode borrows the selected instance for measurement, full layout and simplified layout |
| Reuse | Public `simplified_layout_algorithm.rs` | Private [simplified.rs](../../../crates/layout/block/block_layout/src/simplified.rs) | The parent attempts to reuse the previous result and returns a fragment or null to BlockNode |
| Ordinary flow | Concrete algorithm fixed in registration | [block/block_flow/src/lib.rs](../../../crates/layout/block/block_flow/src/lib.rs) | `BlockLayoutEngine::new` receives one `Box<BlockAlgorithm>` and calls it for intrinsic sizes and full passes |
| Per-node work | Public algorithm and helper modules | Private [algorithm.rs](../../../crates/layout/block/block_flow/src/algorithm.rs), `inline.rs` and `positioning.rs`. The [list service](layout-lists.md#outside-marker-placement) places outside markers | The leaf creates one stack algorithm per call. Its concrete type is also exported for the anonymous column box |
| Child traversal | Tables depended on the Block implementation | [layout_base/src/internal/block_child_iterator.rs](../../../crates/layout/layout_base/src/internal/block_child_iterator.rs) | Flow, table row and table section borrow node and break-token handles through the same iterator |

`block/` groups two packages. The facade reaches ordinary flow through
`layout → block_layout → block_flow`. The default assembly calls
`BlockLayoutEngine::new(Box::new(BlockFlowEngine))`. The facade re-exports
the leaf through its parent. The algorithm registry holds a single Block
slot. [LayoutEngine construction](../../../crates/layout/layout_base/src/layout_engine.rs)
validates and freezes the registry. A successor document gets its own tree
and cache, sharing the selected instances. Recursive layout borrows the
same engines for each call.

The independent edge `multicol_layout → column_content → block_flow`
lets the default [column algorithm](../../../crates/layout/multicol/column_content/src/lib.rs)
set `kColumnBox` before formatting a fragmentainer. Replacing ordinary flow
leaves that behavior intact. The table branch now needs only the shared
iterator. The `block_only_host` feature still forwards the existing
fail-fast declarations in `block_flow/src/excluded.rs`.

### Host migration

- Include `block` in exhaustive `LayoutOptions` literals. Default literals
  already select both levels. A bare registry remains a manual assembly
  surface and may start empty.
- Pass the chosen instance to `RegisterBlock(&mut registry, block)`.
  Registration moves it into `algorithms.block`.
- Supply `IBlockLayoutEngine` to replace the whole branch including
  reuse. Supply the flow child alone for ordinary `Measure` and `Layout`
  with the default reuse behavior. The parent validates the child's
  package owner and optional trace name before storing it.
- Update trace consumers to `block_layout` for root and branch calls and
  `block_flow` for ordinary computation. Parent durations are inclusive.

## Source alignment

All Chromium references use
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core/layout/`.

1. `block_node.cc:156–210,1072` selects the algorithm by node kind for
   both intrinsic sizing and layout. Rechrom's
   [BlockNode](../../../crates/layout/layout_base/src/internal/block_node/layout_algo_block_block_node.rs)
   selects the block slot for ordinary nodes. Its measure input includes
   the current float input. `block_layout_algorithm.cc:305,409,611`
   constructs an algorithm and computes widths or a fragment.
2. `block_node.cc:527–560,1491–1500` tries simplified layout from a
   cached result when eligible. Reuse has no independent intrinsic
   measurement request. The parent keeps this operation private to
   its `LayoutSimplified` implementation. Replacing the whole engine can
   change this choice. A flow child can return algorithm data that
   requires a full pass.
3. `simplified_layout_algorithm.cc:218–300` walks existing fragments,
   checks child results and handles positioned descendants. Rechrom
   retains its early decline for fragments with inline items and
   algorithm data that requires full layout. On failure BlockNode
   dispatches again by node kind. The full algorithm may belong to a
   different engine. Scrollbar changes use the same selection path in
   `block_node.cc:625–639`.
4. `block_layout_algorithm.cc:1001–1012`,
   `table/table_row_layout_algorithm.cc:139` and
   `table/table_section_layout_algorithm.cc:50` use BlockChildIterator.
   The shared iterator holds traversal state for just that call.

## Substitution through the Page

Two tests vary one level at a time. They use the public constructors
and let the real Page perform layout.

- A supplied flow adds 7 px to the maximum intrinsic size. A
  `width:max-content` box measures 55 px for a 48 px child and 77 px
  for a 70 px child on the next document. Each child retains its
  specified width. Widening it by 10 px produces 65 and 87 px
  respectively. The clean frame makes no further flow calls. Dropping
  the Page releases the last engine-owned reference to the probe.
- A supplied parent wraps the default flow. On the first frame the
  same owner sees intrinsic and full layout. A viewport change from
  320 to 310 px leaves the CSS layout width at 320 px. Simplified
  layout succeeds without a full Block call. The right-aligned fixed
  box moves from x=280 to x=270, following
  [InitialContainingBlockFixedSize](../../../crates/layout/positioning/out_of_flow/src/positioning.rs).
  Restoring the viewport makes the supplied parent decline reuse.
  BlockNode runs the full algorithm on the same owner and the box
  returns to x=280. Dropping the Page releases the parent.

The independent host checks default and manual registration, identity,
release and invalid performance owners. Each configuration rejects
both an unknown package and a foreign root trace at the parent and
child levels. The dependency probe rejects five forbidden edges in
an isolated copy, covering a facade bypass, reverse ownership,
both table children and the anonymous column path.

## Headless comparison

The earlier browser was the available iteration build at `8733bbb58`.
The changed build includes the upstream merge at `fe6e77213`. Both
runs used the same two local documents and Chromium 156.0.8078.79 at
320 × 200, DPR 1. The targets were the parent, three ordinary children
and a fixed box. The initial child widths were 48 and 70 px. Each
document tested the initial frame, a collapsed margin change, widening
one child, changing padding and height, restoring the child's width
and moving the fixed box.

All 70 DOM rectangles and 14 screenshot pairs matched Chromium on
each run. The Rechrom screenshots also matched across revisions.
This measures the complete browser change over those documents.
The Wasm comparison below isolates the Block refactor.

| Layout trace name | Calls |
|---|---:|
| `layout_algo_block.RootLayout` | 22 |
| `layout_algo_block.Measure` | 29 |
| `layout_algo_block.Layout` | 116 |
| `block_layout.RootLayout` | 22 |
| `block_layout.Measure` | 29 |
| `block_flow.Measure` | 29 |
| `block_layout.Layout` | 116 |
| `block_flow.Layout` | 116 |
| `block_layout.LayoutSimplified` | 2 |

One headless Rechrom process per revision used `/json/list` discovery
and a page WebSocket. `Page.navigate` received each local URL.
`Runtime.evaluate` applied changes and returned rectangle arrays as
JSON strings. `Page.captureScreenshot` returned base64 PNG data.
`Tracing.start` included the layout category. The client waited for
`Tracing.tracingComplete` after `Tracing.end` and read the spans from
`Performance.snapshot` using the active recording ID. The local
channel, multi-target routing and general event ordering were outside
the comparison.

## Focused validation

The browser library check and iteration build succeeded. In total
92 selected tests passed. A pre-existing C++ table comparison was
ignored because it requires untracked table reference files. The
Page snapshot test exercises a real table, scroll refresh and
replacement document with the new registration signatures.

| Cargo selection | Passed |
|---|---:|
| Browser Page layout output and installed package attribution | 56 |
| Block, column content, table row and section doctests | 4 |
| Layout source and manifest boundaries | 3 |
| Layout performance contracts | 3 |
| Workspace dependency ladder and Layout boundaries | 5 |
| Multicol integration | 13 |
| DevTools package attribution | 1 |
| Algorithm entry and registry tests | 7 |

The independent hosts, link maps, forbidden edges, Wasm execution
and page comparisons are separate from the Cargo test count.

## Linked Wasm hosts

The same `wasm32-wasip1-threads` probe used Rust 1.98.0 with tail
calls, panic abort, opt-level 1, 16 codegen units and LTO off. Binaryen
125 applied `wasm-opt --all-features -Oz --strip-debug --strip-producers`.
Brotli 11 compressed the optimized module. All sizes are bytes.

| Host | Stripped | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,336,300 | 1,049,490 | 339,991 |
| Current base | 1,336,571 | 1,049,283 | 339,654 |
| Earlier minimal | 2,790,532 | 2,322,240 | 687,471 |
| Current minimal | 2,791,317 | 2,321,994 | 687,470 |
| Minimal with external Block | 2,669,102 | 2,215,883 | 649,639 |
| Minimal with external flow | 2,682,703 | 2,226,383 | 653,622 |
| Earlier full | 5,453,265 | 4,511,649 | 1,335,408 |
| Current full | 5,455,824 | 4,511,958 | 1,335,699 |
| Full with external Block | 5,449,445 | 4,507,776 | 1,333,938 |
| Full with external flow | 5,454,710 | 4,511,849 | 1,334,886 |

| Comparison | Stripped delta | Optimized delta | Brotli delta |
|---|---:|---:|---:|
| Base versus earlier base | +271 | −207 | −337 |
| Minimal versus earlier minimal | +785 | −246 | −1 |
| Full versus earlier full | +2,559 | +309 | +291 |
| External Block versus current minimal | −122,215 | −106,111 | −37,831 |
| External flow versus current minimal | −108,614 | −95,611 | −33,848 |
| External Block versus current full | −6,379 | −4,182 | −1,761 |
| External flow versus current full | −1,114 | −109 | −813 |

All ten maps retain 14 distinct `ILayoutEngine` entries. The base
takes an external registry. Minimal has Block, Inline and publication.
Full adds the bundled packages, SVG and geometry. Node 24 created and
destroyed each of the four self-contained hosts twice. The bases and
external substitutions are link-only probes. They exclude the code
of any supplied implementation. Native Release performance and shipped
browser sizes remain unmeasured.

- Neither base includes the concrete Block algorithm. In both maps ten
  functions for excluded operations remain, totaling 200 bytes of raw
  function bodies. They fail explicitly on unsupported calls.
- External Block drops the parent's simplified layout implementation.
  The registration function remains at 60 raw bytes. External flow
  keeps the parent's simplified implementation and drops the default
  `BlockFlowEngine`. In the minimal host this also removes
  `BlockLayoutAlgorithm`. Twelve other functions emitted in the leaf
  archive still contribute 591 bytes alongside the excluded operations.
- Both substitutions in the full host keep `BlockLayoutAlgorithm`
  through anonymous column layout. This accounts for the large
  difference in retained code between the two configurations.
  Their savings overlap and cannot be added.

## Remaining work

The default leaf still contains an assignment to
`child_margin_got_separated` after its last read, matching
`block_layout_algorithm.cc:2021`. The compiler reports it as unused.
Line-clamp and margin-trim reruns stay within a single algorithm invocation
because they transfer its private state. Those paths and paginated roots
have no separate coverage here.

[Inline registration](../../../crates/layout/layout_algo_inline/src/registration.rs)
still constructs a fixed instance when the feature is enabled. The
existing Page tests replace both registry entries manually after
assembly. The next check is whether the facade can receive one
implementation for object construction, measurement, editing and
layout, and reject mismatched manual choices.
