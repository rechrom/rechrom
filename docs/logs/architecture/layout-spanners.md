# Column spanners and resumption

At `7d48956c9` the injected column algorithm could discover a spanner
and return its path. Its parent rejected `column-span:all` in a separate
descendant walk before either sizing or layout could use that result.
The parent now consumes the path, lays out the spanner across the content
box and resumes column flow at the saved break token.

## Owners and calls

Paths are relative to `crates/layout/`. The source references use the
[pinned Chromium core/layout](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/)
revision, specifically `column_layout_algorithm.cc`.

| Owner | Rust location | Responsibility |
|---|---|---|
| Document and shared contracts | `layout_base/src/internal/layout_object_factory_set.rs`, `layout_base/src/layout_fragment_package/box_fragment_builder.rs` | Preserve the host's positioning selection during retries and final publication |
| Multicol container | `multicol/multicol_layout/src/algorithm.rs` | Size the container, retry a line, lay out sibling spanners and resume |
| Anonymous column content | `multicol/column_content/src/lib.rs` | Run the supplied block algorithm's measurement and layout pair |
| Block flow | `block/block_flow/src/algorithm.rs` | Discover the spanner and return its path and a token for subsequent content |
| Positioning | `positioning/out_of_flow/src/lib.rs`, `positioning/out_of_flow/src/positioning.rs` | Isolate a trial from the actual children, then handle real fragmented descendants before a spanner |

The host selects the parent through `LayoutOptions.multicol`. The parent
owns its column algorithm. A spanner uses its own `BlockNode`, which
selects the algorithm appropriate to that child's formatting context.
The positioning instance comes from `LayoutOptions.out_of_flow`.
The document owns these selections. The two packages communicate via
`layout_base`. The directories and Cargo dependencies are unchanged.

### Measurement

The parent's `Measure` multiplies ordinary column contributions and adds
the gaps. It then encompasses each spanner's contribution exactly once,
before adding the container's own border and padding. The search stays
inside the current formatting context and respects inline-size containment
(lines 432–497 and 522–548). For two columns, a 20 px gap, two 40 px
items and a leading 170 px spanner, the max-content width is 170 px.

### Layout

1. Start each line at the previous line's continuation token, including
   the first empty column needed for a leading spanner. Stop the initial
   balancing pass at the path. If forced breaks preceded discovery,
   repeat with the known path to account for parallel flows (lines
   550–604 and 1628–1699).
2. Give each retry the same starting token and path. Balance the line
   before a spanner even under `column-fill:auto`. Subtract earlier
   lines and spanners when limiting available height. Only an accepted
   set of columns becomes part of the container (lines 798–818,
   930–992, 1070–1189, 1225–1275 and 1794–1815).
3. Follow the path to its leaf, then advance over adjacent spanning
   siblings. Collapse adjacent block margins, resolve inline auto margins,
   propagate baselines and use the full content box for percentage
   resolution. After the group, resume normal flow if a token remains
   (lines 206–229, 638–646, 1333–1445 and 1864–1894).

### Positioning and host migration

Custom `IOutOfFlowLayoutEngine` implementations must add
`HandleFragmentation(&self, builder, balancing)`. The optional argument
is a synchronous borrow of `layout::registry::ColumnBalancing`. No new
registry entry is required. A decorator can forward both arguments to
`OutOfFlowLayoutEngine`.

- With `Some(trial)`, the service reads a provisional line and puts
  tentative fragments in its local column list. The containing block
  offset excludes the capacity of earlier lines. The parent uses the
  additional column count, minimum space shortage and break quality to
  decide whether to stretch the line. The builder keeps its published
  children throughout (lines 1086–1131 and 1905–1917).
- With `None`, handle pending fragmented descendants before laying out
  a spanner. If a positioned child added a column, read the updated
  continuation token from the new last column (lines 143–156, 638–644).
- `Run` still processes ordinary candidates after container sizing.
  Missing positioning support is reported when positioning is needed.
  The child formatting algorithms retain their `Measure` and `Layout`
  contract.

## Verification

The [multicol integration suite](../../../crates/browser/browser/tests/multicol_layout.rs)
covers a leading spanner at max-content width, a fixed-height container
with consecutive spanners and collapsed margins, and a nested child
whose parent switches from flow-root to block and back. In the last
case the child fills a 100 px column, then the 220 px container, then
a 100 px column again. The container heights are 20, 40 and 20 px.

The [browser package test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs)
installs a positioning decorator and drops the registry. The same
instance observes trial and committed work. A positioned 8 × 6 px box
at top 45 px stretches the preceding line to 25.5 px. The spanner starts
at y = 25.5 and the following column starts at y = 35.5. Dropping the
page releases the service. The focused batch passed 27 browser package
tests, 15 multicol tests, 11 contract and dependency checks and two
documentation examples. The app with browser tests and the layout
facade without default features passed `cargo check`.

A headless comparison used Chromium 156.0.8078.79 and the Rechrom
iteration build at 480 × 300 CSS px with device scale 1. One page
changed between 12 states. The fixture checks balanced and fixed
height, single and disabled spanning, narrower columns, right-to-left
and vertical writing, leading and trailing spanners, forced breaks,
positioned descendants and restoration. All element bounds, client
rectangle lists and root scroll dimensions matched. The full viewport
screenshots from `Page.captureScreenshot` had zero changed pixels
under `tools/pixel_diff.py` for all 12 pairs.

This comparison covers screen columns with no outer fragmentation.
Nested fragmentation, wrapped column rows, gap rules, column
pseudo-elements and printing remain outside this change.

## Linked size

These standalone hosts use the same build and link options as the
[column continuation measurement](layout-column-continuation.md#linked-size).
The earlier modules are from that run at `7d48956c9`. All eight maps
retained the same 13 `ILayoutEngine` methods. The external registry
probe is link-only. Each of the other three hosts created and destroyed
its engine twice in Node at each revision.

| Host | Earlier raw | Current raw | Earlier -Oz | Current -Oz | Earlier Brotli | Current Brotli |
|---|---:|---:|---:|---:|---:|---:|
| External registry | 1,344,371 | 1,343,333 | 1,056,896 | 1,056,384 | 342,464 | 342,515 |
| Block, Inline, prepaint and positioning | 2,901,188 | 2,901,692 | 2,416,072 | 2,417,078 | 715,938 | 716,286 |
| Same with multicol | 2,913,091 | 2,917,160 | 2,425,798 | 2,429,950 | 719,710 | 721,011 |
| Full defaults with SVG | 5,504,991 | 5,509,216 | 4,554,971 | 4,559,093 | 1,343,025 | 1,343,988 |

Values are bytes per module. The full host grew by 4,122 optimized
bytes and 963 compressed bytes. Adding multicol to the current
positioning host costs 12,872 optimized bytes and 4,725 compressed
bytes, including transitive dependencies. The positioning host retains
the service's fragmentation entry and omits both column libraries.
Only hosts with multicol retain `ComputeSpannersMinMaxSizes`.
