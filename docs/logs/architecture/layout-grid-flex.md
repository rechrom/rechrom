# Grid and Flex in LayoutEngine

An embedding can supply a Grid engine and a Flex engine independently.
Each engine creates its own boxes, measures them, lays them out and
answers queries on the resulting objects. The [host example](../../../crates/layout/README.md#grid-and-flex)
uses the `layout` facade.

## Ownership and packages

The comparison starts at `a09cfdaf4`. Paths are relative to `crates/layout/`.
The grouping directory contains the following sibling packages.

| Caller and capability | Preferred responsibility | At the reference | Implemented |
|---|---|---|---|
| Host selects engines | One optional instance per family | `layout/src/lib.rs` called fixed registration functions | `LayoutOptions.grid` and `LayoutOptions.flex` in the same facade |
| Layout measures and lays out a grid | One leaf owning the Grid implementation | `layout_algo_grid/src/registration.rs` created two owners | [grid_layout/src/engine.rs](../../../crates/layout/grid_layout/src/engine.rs) implements `IGridLayoutEngine` |
| Grid retains placements and tracks | Private sibling files | `grid_item/data.rs` and `grid_track_collection/types.rs` | `grid_layout/src/placement.rs` uses `grid_tracks/src/{items,item_data,tracks,track_data,track_sizing}.rs` |
| Layout measures and lays out a flex container | One leaf owning the Flex implementation | `layout_algo_flex/src/registration.rs` created two owners | [flex_layout/src/engine.rs](../../../crates/layout/flex_layout/src/engine.rs) implements `IFlexLayoutEngine` |
| Flex breaks lines and distributes space | Private sibling files | `flex_line_breaker.rs` and `line_flexer.rs` | `flex_layout/src/{wrapping,distribution}.rs` next to `algorithm.rs` |
| Layout freezes the registration | Shared base | Only Table checked instance identity | [layout_base/src/layout_registry.rs](../../../crates/layout/layout_base/src/layout_registry.rs) checks Grid, Flex and Table |

The direct package edges are `layout → grid_layout → layout_base` and
`layout → flex_layout → layout_base`. Both leaves use shared Layout roots
and foundational types. The facade's defaults choose `GridLayoutEngine` and
`FlexLayoutEngine`. An embedding may replace either instance, omit the
capability or use `RegisterGrid` and `RegisterFlex` for selective assembly.
Grid Lanes stays independently optional. Both `grid_layout` and
`grid_lanes_layout` now depend on [grid_tracks](../../../crates/layout/grid_tracks/src/lib.rs).
The [single-axis algorithm](layout-optional.md#grid-lanes-track-sizing-and-placement)
shares the line resolver, item and group data, intrinsic minimum rules
and track machinery with Grid. Each sizing callback borrows the current
track geometry to apply the limits of the candidate span. Both engines
expand repeated sets through `GridLayoutTrackCollection` and share the
[gap centers](../../../crates/layout/grid_tracks/src/gaps.rs) between
non-collapsed tracks. Grid Lanes also uses expanded positions to check
the size of a candidate span during dense packing.
Flex and Grid Lanes both map painted gap indices to placement order.
Flex uses one sequence across all lines. Grid Lanes restarts the
stacking-axis sequence in each lane.

Both algorithms use [track baselines](../../../crates/layout/grid_tracks/src/baselines.rs)
for the sharing group, margins, synthesized baseline fallback and final
offset. Grid owns the row and column tables in its sizing tree. Grid Lanes
collects one table on the final track geometry, after resolving each
item's position in the stack. A group's intrinsic contribution can affect
track size without determining which items ultimately share a track.

The [shared positioned-edge calculation](../../../crates/layout/grid_tracks/src/positioned.rs)
resolves one axis at a time. Grid applies it to columns and rows. Grid
Lanes applies it to its track axis. A line inside a repeated range uses
the quotient and remainder of the set's raw layout units. The start and
end of an area use opposite sides of an interior gutter. The shared
calculation visits each relevant set once without expanding the grid.

The ordinary Grid check for fixed positioning follows Chromium
`156.0.8078.79`, `grid_layout_algorithm.cc:2385-2386`. The pinned revision
calls `IsAbsoluteContainer()` for both checks at lines 2566-2567. The
later fix uses `IsFixedContainer()` for fixed children, as Grid Lanes
already does at the pinned revision. This keeps viewport-fixed children
of a relatively positioned grid outside its grid area.

Both contracts require `ILayoutAlgorithmEngine<BlockLayoutParams<'a>,
BlockMeasureParams<'a>>`, named and anonymous creation, and the family
operations that depend on the physical box type. One allocation is held by
the object view and the algorithm view. The registry rejects an incomplete
pair or two different allocations before creating a tree. If both slots
are absent, attempting to construct the corresponding object still reports
the missing module. Selection is frozen across document replacement.
Each pass constructs fresh per-node state. The owning tree keeps the box
and its caches alive for post-layout queries.

## Source paths

Chromium references use
[`6c1d401f`](https://github.com/chromium/chromium/tree/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout).

* `block_node.cc:159–174,200–206,966–972` chooses the family for both entry
  points. Rechrom's `SelectAlgorithm` borrows the installed engine as a
  block algorithm. `RunAlgorithm` and `MeasureAlgorithm` still construct
  the native invocation and trace it under the selected package name.
* `grid/grid_layout_algorithm.cc:57,256,405–424,1789` handles layout, intrinsic
  measurement, sizing-tree construction and item dispatch. In
  `grid/grid_node.cc:46–124,187–215` the placement cache and the subgrid
  intrinsic-size cache belong to the grid object. The direct subgrid
  constructions inside `node.rs` and `builder.rs` work on a borrowed sizing
  subtree. They stay inside the selected Grid implementation. An ordinary
  nested grid box re-enters through BlockNode.
* `grid/layout_grid.cc:20–34,117–141,256` covers child mutation, style
  invalidation, placement storage and the used track sizes. The retained
  object's factory supplies the latter through `GridTrackSizesForComputedStyle`
  after the pass has ended.
* `flex/flex_layout_algorithm.cc:1220,1893,2998,3231` covers layout, child
  dispatch, measurement and the row cross-size retry. The retry reuses
  Flex state within a single algorithm. `flex/layout_flexible_box.cc:117`
  handles row-gap queries.
* Auto-placement, track sizing, line breaking and free-space distribution
  are internal operations on algorithm-owned records. Each package exposes
  one paired Measure and Layout implementation. An embedding never needs
  to assemble those operations separately.

## Retained frames and the measure cache

Blink's `layout_box.cc:2522–2560` installs a successful measurement
in both cache slots. A layout hit can therefore put a measured fragment
into a published frame. Later, `measure_cache.cc:63–69` invalidates
child links while keeping the old box's measured sizes available.

Rechrom also lets an embedding keep an earlier `LayoutResultHandle`.
The [cache lookup](../../../crates/layout/layout_base/src/layout_reuse_package.rs)
marks the original measurement on a layout hit, before adjusting any
offsets. On invalidation the [measure cache](../../../crates/layout/layout_base/src/internal/measure_cache/layout_reuse_measure_cache.rs)
shallow-clones just that result in its existing slot and clears the
clone's children. The retained frame keeps its links. Measurements with
invalidated children can still supply sizes. A full layout requires valid
child links.

The [responsive Grid regression](../../../crates/browser/browser/tests/responsive_grid_tracks.rs)
changes a fit-content limit from 120 px to 80 px, then 50% of a 300 px
grid and back to 120 px. It reads all three earlier frames after the
final update. Each must preserve both the second column's start and the
10% margin on the first column's nested child.

## Checks

The [browser package test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages.rs)
installs two observing implementations through `LayoutOptions` and drops the
original registry. A max-content Flex contains a Grid with an auto track,
a 4 px gap and a 13 px track. The first column measures 40 px, then 75 px
after replacing the document. The Flex box measures 57 px, then 92 px.
Each engine sees creation, measurement and layout in both documents. A
clean second update leaves all three counts unchanged. Reading the tracks
after layout goes through the selected Grid twice. Closing the page
releases the two references to each engine.

An independent host exercised all four combinations of Grid and Flex,
a missing Grid factory, a missing Flex algorithm and distinct allocations
for the two views of each family. All four intentionally
inconsistent registries failed at construction. The host checked release
on the successful and rejected paths.

### Native checks

The targeted runs passed 80 tests. One repository-wide check failed.
The independent Grid, Flex and Browser library checks and the iteration
build of `rechrom_app` succeeded.

| Selection | Passed | Failed |
|---|---:|---:|
| Browser layout output and installed algorithm owners | 47 | 0 |
| DevTools stage and self-time owners | 1 | 0 |
| Grid and Flex unit and documentation tests | 14 | 0 |
| Base package contracts, algorithm entry and algorithm set | 10 | 0 |
| Package ladder, public facade and constraint-space rules | 5 | 0 |
| Layout dependency boundary and source layout | 3 | 1 |

`no_module_path_attributes_or_source_includes` reports five `#[path]`
attributes already present at `a09cfdaf4`. They occur in
`crates/browser/browser/tests/native_script.rs`,
`crates/browser/document/src/lib.rs`, `crates/viz/viz/src/adapter.rs` and
twice in `tools/crate_ladder/tests/ladder.rs`. All five declarations are
unchanged. The dependency boundary and the two other source checks passed.

Run the following from the repository root with the project toolchain.

```sh
cargo check --locked -p grid_layout
cargo check --locked -p flex_layout
cargo check --locked -p browser --lib
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_algorithms_keep_their_performance_owner --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
cargo test --locked -p grid_layout -p flex_layout --no-fail-fast
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p layout_base --features translation_in_progress --lib -- algorithm_entry::tests layout_algorithm_set::tests --test-threads=1
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p layout --test dependency_boundary --test source_layout --no-fail-fast
cargo build --locked --profile iteration -p rechrom_app
```

### Browser comparison

A local fixture used a two-column Grid with a subgrid in a max-content
Flex container. The first column started at 46 px in one document and
78 px in the next. In each document the probe captured the initial frame,
widened the first item by 20 px, changed the second track from 18 to
30 px, then moved a Flex sibling ahead of the Grid using CSS order.

The probe used headless DevTools navigation, evaluation, screenshots and
tracing at 320 × 200 and DPR 1. For each state it compared computed grid
columns and seven DOM rectangles against Chromium and ran
`tools/pixel_diff.py` on the full RGBA frames. All eight states matched
with zero differing pixels in four runs of the earlier iteration binary
and four of the new binary. The new spans used `grid_layout` and
`flex_layout`. Each run contained 6 Grid measurements, 18 Grid layouts
and 10 Flex measurements. Both binaries produced 34 or 39 Flex layouts
across the runs. The clean-update assertion is in the Page test.
These checks cover correctness on the fixture. Release performance,
fragmentation, printing and Grid Lanes remain unmeasured here.

## Wasm footprint

The probe links a boxed `ILayoutEngine` with 14 retained methods.
The base accepts an externally supplied registry. Minimal installs Block,
Inline and PrePaint. Full supplies the built-in families, the Table
children, SVG with Skia paths, geometry and the four query engines.
The last three rows change only the two new selections in that full host.

Each value is in bytes for a single linked module. The target was
`wasm32-wasip1-threads` on Rust 1.98.0 with tail calls, opt-level 1, 16
codegen units, panic abort, LTO off and stripped symbols. Binaryen 125
applied `wasm-opt --all-features -Oz --strip-debug --strip-producers`.
The last column uses Brotli quality 11 on the optimized output.

| Composition | Linked | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,330,437 | 1,042,628 | 339,447 |
| Current base | 1,334,333 | 1,046,843 | 340,191 |
| Earlier minimal | 2,787,581 | 2,317,172 | 685,160 |
| Current minimal | 2,792,846 | 2,322,278 | 686,699 |
| Earlier full | 5,450,482 | 4,505,749 | 1,331,588 |
| Current full | 5,454,972 | 4,510,920 | 1,333,009 |
| Full without Grid | 5,264,242 | 4,368,127 | 1,289,882 |
| Full without Flex | 5,375,910 | 4,451,120 | 1,311,171 |
| Full without either | 5,181,960 | 4,306,259 | 1,267,496 |

The full host grew by 4,490 linked bytes and 1,421 compressed bytes.
Against that current host, omitting Grid saved 43,127 compressed bytes,
omitting Flex saved 21,838 and omitting both saved 65,513. These are
whole-module differences. The link maps for the two single-family hosts
retain only the selected family's concrete algorithm. With both omitted,
both small registration functions remain, while the concrete algorithm,
placement, track-sizing, flex box and line-breaking symbols disappear.

Node 24 created and destroyed the engine twice for each of the seven
self-contained builds. The two external-registry modules were measured
only for size. The browser checks above exercised native layout.

## Next boundary

`layout_algo_replaced/src/registration.rs` already uses one instance for
object creation, natural sizing, measurement and layout. Its registration
function still chooses the implementation itself. Trace an image resource
update through the same object, intrinsic size invalidation and the next
layout before exposing the choice to the host.
