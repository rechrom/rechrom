# Spanners in nested multicolumn layout

At `d82bf02a7`, an inner multicol could resume one anonymous column
in the next outer fragment. It rejected a spanner or multiple incoming
tokens. A break inside a spanner can leave three things to do in order.
Finish that spanner, lay out any adjacent spanning siblings, then resume
the anonymous column at its saved token.

## Ownership

Paths in this table are relative to `crates/layout/`. The grouping
directory `multicol/` still has two engine packages. There are no new
registration slots, public interfaces or Cargo edges.

| Owner | File | Responsibility |
|---|---|---|
| Host and document | `layout/src/lib.rs`, `layout_base/src/layout_registry.rs` | Select and retain the multicol service through `LayoutOptions.multicol` |
| Multicol parent | `multicol/multicol_layout/src/lib.rs`, `algorithm.rs` | Own the injected column algorithm, balance lines, place spanners and choose breaks |
| Private iterator | `multicol/multicol_layout/src/parts.rs` | Borrow incoming child tokens, enumerate new sibling spanners and defer unvisited parts |
| Column content | `multicol/column_content/src/lib.rs` | Measure anonymous content and return column fragments with spanner paths and continuations |
| Shared layout | `layout_base/src/internal/fragmentation_utils/`, `layout_base/src/layout_fragment_package/` | Supply the outer constraints, evaluate breaks and retain child tokens |
| Positioning | `positioning/out_of_flow/src/positioning.rs` | Resolve pending positioned descendants and report any extra column before a spanner |

Both levels use the document's selected parent and its injected child.
The parent and child keep their `Measure` and `Layout` contracts. A
spanner goes through its own `BlockNode`. The iterator owns no service,
creates no fragments and expires after the current pass.

## Control flow

References use the [pinned Blink layout sources](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/)
in `column_layout_algorithm.cc` unless stated otherwise.

1. Start a new container with a column, even before a leading spanner.
   When resuming, use the saved child tokens in order. A token for the
   container itself resumes column content. A descendant token resumes
   that spanner. A box that has finished all its children can still have
   an empty continuation (lines 37–222 and 550–612).
2. When a column reports a spanner, save its continuation and follow
   the spanner path to the leaf. Visit adjacent spanning siblings before
   using the saved column token. If positioning appends a column before
   the spanner, read the token back from that column (lines 145–155,
   588–605 and 638–646).
3. Adjust the spanner's margins for fragmentation and pass its block
   offset to the outer constraint builder. If a row change alters the
   available space, lay it out with the new constraints. If a full row
   cannot fit there, break before the spanner (lines 1333–1412 and
   1864–1894).
4. A split spanner contributes its own token through `AddResult`.
   A break before a child also records a token. Append only unvisited
   parts to that list. This keeps each continuation unique and preserves
   the order when the same spanner breaks again (lines 648–697).
5. A better earlier breakpoint requires a fresh fragment builder. The
   parent repeats the pass with the same input token, geometry, space
   and injected column service. It enters the early break in the child
   or defers the target itself. Accepted lines propagate their minimum
   break appeal (lines 335–342, 630–637, 1327–1329, 1348–1359 and
   `layout_algorithm.h` lines 203–281).

## Execution checks

The [integration tests](../../../crates/browser/browser/tests/multicol_layout.rs)
place a 105 px spanner after a 30 px line in 60 px outer columns. It
occupies 30, 60 and 15 px in successive fragments. A 14 px sibling
starts at (440, 15), then normal content resumes at (440, 29). Other
cases cover a split spanner's start and end margins and a wrapped row
that must move into the next outer column.

The [injection test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs)
adds 3 px to each measured column width at both levels. Each inner
fragment is 113 px wide. Preventing a break before or inside the second
spanner moves the first from (0, 30) to (133, 0). The second starts at
(133, 14) and the following item occupies three fragments. A clean
update adds no column layout calls. Removing the restrictions restores
the two original fragments of the second spanner. Dropping the page
releases the injected service.

These checks cover screen columns. The default assembly still lacks a
paginated root algorithm. Positioned descendants use the existing
positioning service. The alternative parallel child-token path requires
`FragmentedOofInCbEnabled()`, which is disabled in the current feature
set. Gap decorations and column pseudo-elements remain unsupported.

### Native comparisons

The focused run passed 31 layout package tests, 25 multicol integration
tests, 11 architecture checks and one documentation example. Both the
browser test targets and desktop application passed `cargo check`, as
did `layout` with default features disabled.

Chromium 156.0.8078.79 and the iteration build rendered 81 states at
480 × 300 with device scale 1. All bounding rectangles, client-rect
lists, viewport dimensions and scroll extents matched. Each screenshot
pair had zero changed pixels under `tools/pixel_diff.py`.

| Page | States | Coverage |
|---|---:|---|
| Nested spanners | 21 | Split and adjacent spanners, early and forced breaks, margins, borders, wrapping, balancing, writing modes and positioning |
| Nested columns | 18 | Two-level continuations and empty fragments |
| Three levels | 7 | Repeated row progress and balancing |
| Wrapped rows | 15 | Writing modes, fractional geometry and spanners |
| Positioned columns | 8 | Appended columns and split descendants |
| Spanners | 12 | Intrinsic sizes, spanner groups and resumption |

## Linked size

The [standalone hosts and build options](layout-column-continuation.md#linked-size)
are unchanged. The earlier modules come from `d82bf02a7`. All eight
maps retain the same 13 `ILayoutEngine` methods. The external registry
checks linkage only. Each other host created and destroyed the engine
twice in Node at both revisions. The table gives bytes per module.

| Host | Earlier raw | Current raw | Earlier -Oz | Current -Oz | Earlier Brotli | Current Brotli |
|---|---:|---:|---:|---:|---:|---:|
| External registry | 1,343,333 | 1,343,333 | 1,056,384 | 1,056,384 | 342,515 | 342,515 |
| Block, Inline, prepaint and positioning | 2,901,692 | 2,901,692 | 2,417,078 | 2,417,078 | 716,286 | 716,286 |
| Same with multicol | 2,921,463 | 2,924,057 | 2,433,045 | 2,435,457 | 721,745 | 722,429 |
| Full defaults with SVG | 5,513,458 | 5,515,776 | 4,562,153 | 4,564,211 | 1,344,655 | 1,345,705 |

The two hosts without multicol kept their sizes. The full host changed
by +2,058 optimized bytes and +1,050 compressed bytes.
