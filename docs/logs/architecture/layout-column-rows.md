# Wrapped column rows

At `836887615`, both entry points rejected an explicit `column-height`
or `column-wrap:wrap`. Screen columns now retain the outgoing break token
when they reach the last column of a row. The following row starts at
the inline origin of the content box.

## Ownership

Paths are relative to `crates/layout/`. The grouping directory
`multicol/` contains the same two packages as before.

| Owner | Location | Work |
|---|---|---|
| Host and document | `layout/src/lib.rs`, `layout_base/src/layout_registry.rs` | Select the parent through `LayoutOptions.multicol` and retain it for both tree updates and layout |
| Container engine | `multicol/multicol_layout/src/lib.rs`, `algorithm.rs` | Own the supplied column algorithm, measure intrinsic widths, balance lines, place spanners and resume flow |
| Private geometry | `multicol/multicol_layout/src/geometry.rs` | Resolve logical dimensions once per layout call and calculate offsets from the current position |
| Column engine | `multicol/column_content/src/lib.rs` | Measure and lay out the anonymous block in a single column |

The parent and its child keep the same `Measure` and `Layout` contract.
The parent borrows its child for all lines and retries. The child returns
intrinsic sizes or a layout result with the fragment, continuation token,
break information and possible spanner path. A row has no independently
selected formatting context. Its geometry lives only for the parent's
`Layout` call. No registry, public interface or Cargo dependency changed.

## Row placement

Line numbers refer to the [pinned Chromium core/layout](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/)
version of `column_layout_algorithm.cc` unless indicated.

1. Resolve the used column count, width and inline stride. Under
   `column-wrap:auto`, a specified column height enables wrapping.
   A percentage row gap uses the container's available block size.
   The normal gap is one em (lines 229–286 and 318–331,
   `column_layout_algorithm.h` lines 171–199 and 227–243,
   `length_utils.cc` lines 1362–1374).
2. While balancing, only include runs that belong to the current row
   in the estimate. Continue to look for a spanning descendant. Preserve
   the incoming token across retries. An outgoing token at the column
   limit can mean the line still needs to stretch (lines 1007–1024,
   1133–1189, 1646–1699 and 1795–1817).
3. Finish a wrapped row by consuming its remaining capacity and the
   row gap. Restart the inline offset and distribute fractional widths
   afresh. A forced break can reach the next row even without a definite
   height. Reserve the unused part of the final row when the column
   height is specified (lines 346–365, 709–777, 803–818 and 1919–1961).
4. When a spanner will overflow a partially occupied row, move its
   start to the next row once. Its constraint space is independent of
   that offset in the supported screen context, so the same result
   supplies the fragment and baseline there (lines 1364–1393 and
   1864–1894). An oversized spanner may overflow a full row.

Nested or paged fragmentation, gap decorations and column pseudo-elements
remain outside the supported branch.

## Verification

The [browser package test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs)
adds 3 px to each 48 px measured width. Two columns and a 12 px gap
produce a 114 px container. Its fourth child moves from (63, 29) to
(189, 0) under `nowrap`, then back under `wrap`. An unchanged update
adds no layout calls. Dropping the page releases the child.
The [integration tests](../../../crates/browser/browser/tests/multicol_layout.rs)
check a 25% gap against a 20 px container and an 18 px spanner that
moves to y = 48 px before the next column starts at y = 66 px.

The positioning regression changes the containing block height from
20 to 170 px. With 60 px columns and an 8 px row gap, an absolutely
positioned descendant at top 145 px moves from (224, 25) in an overflow
column to (4, 93) in the second row. At top 255 px, the descendant
requires another column. That column extends the last row inline and
the descendant starts at (224, 83). Only normal flow establishes a new
row here (`out_of_flow_layout_part.cc` lines 3086–3092).

The focused batch covers 28 browser layout package tests, 18 multicol
integration tests, 11 architecture checks and the package example.
The browser test targets, desktop application and layout without default
features passed `cargo check`.

Chromium 156.0.8078.79 and the native iteration build rendered the
same mutations at 480 × 300 with device scale 1. The first 15 states
cover short and fractional rows, wrapping overrides, percentage and
normal gaps, RTL, vertical writing, padding, spanners, forced breaks,
balancing and reset. Eight additional states cover positioned elements
in existing and appended columns, including a split across two rows.
Bounding rectangles, complete client rectangles, viewport metrics
and scroll extents matched. All 23 screenshot pairs had zero changed
pixels under `tools/pixel_diff.py`.

## Linked size

These byte counts use the same [standalone hosts and build options](layout-column-continuation.md#linked-size)
as the previous measurement. The earlier modules are from `836887615`.

| Host | Earlier raw | Current raw | Earlier -Oz | Current -Oz | Earlier Brotli | Current Brotli |
|---|---:|---:|---:|---:|---:|---:|
| External registry | 1,343,333 | 1,343,333 | 1,056,384 | 1,056,384 | 342,515 | 342,515 |
| Block, Inline, prepaint and positioning | 2,901,692 | 2,901,692 | 2,417,078 | 2,417,078 | 716,286 | 716,286 |
| Same with multicol | 2,917,160 | 2,918,562 | 2,429,950 | 2,431,110 | 721,011 | 721,354 |
| Full defaults with SVG | 5,509,216 | 5,510,530 | 4,559,093 | 4,560,262 | 1,343,988 | 1,344,260 |

The two hosts without multicol kept their sizes. The full host grew
by 1,169 optimized bytes and 272 compressed bytes. All eight maps retain
the same 13 `ILayoutEngine` methods. The external registry probe checks
linkage only. Each remaining host created and destroyed its engine
twice in Node at both revisions.
