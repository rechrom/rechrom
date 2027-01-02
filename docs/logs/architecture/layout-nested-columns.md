# Nested multicolumn layout

At `8fd60e009` a multicolumn container rejected any outer fragmentation
context, including the initial pass in an enclosing multicol. The same
document can now use its selected engine for both containers. Its inner
column algorithm can resume in a subsequent outer column.

## Owners and lifetime

The grouping directory `crates/layout/multicol/` still has two packages.
No package, registry entry, dependency or public method changed.

| Owner | File relative to `crates/layout/` | Responsibility |
|---|---|---|
| Host and document | `layout/src/lib.rs`, `layout_base/src/layout_registry.rs` | Select the engine through `LayoutOptions.multicol` and retain it for tree updates and algorithms |
| Multicol parent | `multicol/multicol_layout/src/lib.rs` | Accept the column algorithm in `MulticolLayoutEngine::new` and borrow it for both `Measure` and `Layout` |
| Container geometry | `multicol/multicol_layout/src/geometry.rs` | Resolve available outer space, previously consumed size and progress through the current row for one call |
| Line retries | `multicol/multicol_layout/src/algorithm.rs` | Keep the incoming column token, offset, capacity, spanner path and tallest unbreakable size in a private `LineConstraints` for one line |
| Column content | `multicol/column_content/src/lib.rs` | Measure anonymous content or return a real column with its break quality, shortage and continuation |
| Row progress | `multicol/multicol_layout/src/token.rs` | Store the consumed portion of an unfinished row in the container token on the layout heap |
| Shared fragmentation | `layout_base/src/internal/fragmentation_utils/`, `layout_base/src/layout_fragment_package/` | Choose breaks, finish the fragment and preserve the child tokens |
| Positioning | `positioning/out_of_flow/src/positioning.rs` | Place pending positioned descendants from the outermost context |

The inner content algorithm still receives ordinary block layout parameters.
The existing block dispatcher reaches the same multicol service when it
encounters a nested container. Returning the fragment through the shared
builder also returns break information to the enclosing layout. The line
data expires with the call. The break token retains no service reference.

## Breaking and resuming

Line references use [Chromium's pinned layout sources](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/)
in `column_layout_algorithm.cc` unless stated otherwise.

1. During the outer container's first balancing pass, balance the inner
   columns even under `column-fill:auto`. Propagate the tallest
   unbreakable content. In later passes constrain the line to the space
   left in the outer column and propagate a shortage when stretching
   cannot help (lines 820–878, 1133–1192 and 1631–1747).
2. A definite inner height that fits in the current outer column permits
   overflow in the inline direction unless the columns wrap. Otherwise,
   after the specified number of columns, keep the outgoing token.
   For a single auto-filled column, its contents can contribute less
   than the full available height while the column itself keeps its
   capacity for positioning (lines 948–970, 1007–1067 and 1822–1841).
3. Before publishing a line that has preceding space, test whether a
   break before it is preferable. If a break is needed, consume the
   remainder of the outer column. Store the unhandled column token as
   a child of the enclosing box's break token. A fixed-height box can
   continue after its children are complete. `HasSeenAllChildren` keeps
   those later fragments empty (lines 63–77, 157–177, 660–696 and
   1194–1215).
4. Only the first row in a fragment can split across the outer boundary.
   A later row must fit in full. Store the first row's progress in
   `MulticolBreakTokenData` and include it in the next fragment's row
   offset. The aggregate size consumed by the whole box has a separate
   role in sizing and finalization (lines 307–331, 346–405, 738–773,
   1795–1817 and 1919–1941).
5. Queue any pending positioned descendants with the outermost context
   after `FinishFragmentation`. The existing positioning service walks
   the nested fragments (`out_of_flow_layout_part.cc` lines 1232–1417).

## Verification

The [browser package test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs)
provides a column decorator that increases the measured width by 3 px.
With 48 px children, the inner max-content width becomes 110 px. The
outer width is 2 × (110 + 3) + 20 = 246 px. Each inner fragment is
113 px wide. The last item starts at (133, 20) in the second outer
column. An unchanged update reuses the result, and dropping the page
releases the injected child. This runs without a pagination service.

The [integration tests](../../../crates/browser/browser/tests/multicol_layout.rs)
cover auto and definite inner heights, balancing at both levels, a
50 px row split across 40 px outer columns, and a 95 px box with only
20 px of content. The last case produces fragments of 40, 40 and 15 px.
Only the first has a child column.

A spanner inside the nested multicol still needs ordered traversal of
spanner and column tokens. The unsupported case fails explicitly.
These checks exercise screen columns. They do not establish printing,
page decoration handling or support for parallel descendant tokens.
A paginated root requires a host-supplied `fragmentainer_block_size`
and a separate `algorithms.paged` selection in `layout_base`. The
default registry has no paginated root algorithm.

### Screen comparisons

Chromium 156.0.8078.79 and Rechrom's native iteration build rendered
the same style mutations at 480 × 300 with device scale 1. All element
bounds, complete client-rect lists, viewport and scroll dimensions
matched. All 48 screenshot pairs had zero changed pixels under
`tools/pixel_diff.py`.

| Fixture | States | Coverage |
|---|---:|---|
| Two multicol levels | 18 | Height limits, balancing at either level, preceding content, empty continuations, forced and avoided breaks, padding, row wrapping, RTL, vertical writing, positioning and reset |
| Three multicol levels | 7 | Successive break tokens, 90 px inner rows, balancing, RTL and reset |
| Earlier wrapping cases | 15 | Short rows, fractional and percentage gaps, spanners and writing modes |
| Earlier positioning cases | 8 | Existing and appended columns and positioned fragments across rows |

In the three-level test, four 22 px fragments consume 88 px of a 90 px
row. The last 4 px of the final item split into two 2 px fragments. The
browser package test restores the auto height and checks the original
three rectangles again.

### Linked size

The [standalone Wasm hosts and build settings](layout-column-continuation.md#linked-size)
are unchanged. The earlier modules are from `8fd60e009`. Each column
reports bytes per module. All eight maps retain the same 13
`ILayoutEngine` methods. The external registry only checks linkage.
The other hosts created and destroyed the engine twice in Node at both
revisions.

| Host | Earlier raw | Current raw | Earlier -Oz | Current -Oz | Earlier Brotli | Current Brotli |
|---|---:|---:|---:|---:|---:|---:|
| External registry | 1,343,333 | 1,343,333 | 1,056,384 | 1,056,384 | 342,515 | 342,515 |
| Block, Inline, prepaint and positioning | 2,901,692 | 2,901,692 | 2,417,078 | 2,417,078 | 716,286 | 716,286 |
| Same with multicol | 2,918,562 | 2,921,463 | 2,431,110 | 2,433,045 | 721,354 | 721,745 |
| Full defaults with SVG | 5,510,530 | 5,513,458 | 4,560,262 | 4,562,153 | 1,344,260 | 1,344,655 |

The two hosts without multicol kept their sizes. The multicol host
grew by 1,935 optimized bytes and 391 compressed bytes. The full host
grew by 1,891 optimized bytes and 395 compressed bytes.
