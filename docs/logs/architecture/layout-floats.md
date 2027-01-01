# Float placement and CSS shape exclusions in LayoutEngine

The host can install float placement, add a contour engine for
`shape-outside`, or leave both out. A rectangular float needs only
placement. See the [host example](../../../crates/layout/README.md#float-placement-and-contours)
and the [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/floats.rs).
The comparison revision is `b21d3a5fe`.

## Package and instance ownership

| Caller | Earlier | Current package or module under `crates/layout/` |
|---|---|---|
| Host | `RegisterFloat` unconditionally created a concrete implementation | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) accepts `LayoutOptions.floats` and passes that instance to `RegisterFloat` |
| LayoutEngine | Float operations shared the formatting algorithm table | [layout_base/src/internal/floats.rs](../../../crates/layout/layout_base/src/internal/floats.rs) defines the two service contracts. The tree retains the selected branch in `registry.objects.floats` |
| Float owner | `layout_algo_float/src/registration.rs` combined placement and shape work | [floats/float_placement/src/engine.rs](../../../crates/layout/floats/float_placement/src/engine.rs) takes one optional `Box<dyn IShapeOutsideEngine>` |
| Block and Inline | `float_layout_algorithm.rs` and thread-local `LayoutPassScope::WithFloat` | [placement.rs](../../../crates/layout/floats/float_placement/src/placement.rs) borrows the float and exclusion space. Dispatch uses the box's own construction table |
| Shape cache | `shape_outside_algorithm.rs` in the same package | [floats/shape_outside/src/engine.rs](../../../crates/layout/floats/shape_outside/src/engine.rs) updates reference geometry and constructs contours |
| Contour implementation | Public modules for each kind | Private `geometry.rs`, `ellipse.rs`, `inset.rs`, `raster.rs` and `image.rs` in `shape_outside/src/` |
| Invalidation | Style-only contour changes could leave the previous shape in use | [LayoutBox style change](../../../crates/layout/layout_base/src/internal/layout_box_lifecycle/layout_invalidation_layout_box_style_change.rs) clears or dirties the shape and schedules the containing block |

`floats/` is a grouping directory. The production dependency chain is
`layout → float_placement → shape_outside`. Both services depend on
`layout_base` for the live inputs, the shape interface and cache.
The facade uses the placement package's exports for its child. The
base retains one immutable registry shared by successive documents.
Each document owns its boxes, cached shapes and exclusion spaces.

The child reads the frame's decoded shape images through the existing
scoped resolver. That scope still provides image inputs. It no longer
takes a thread-local algorithm table lookup to select the placement or
shape engine. A plain block can be laid out without either service.

## Updating a host

* A complete `LayoutOptions` literal needs `floats`. The options default
  installs `FloatPlacementEngine::default()` with `ShapeOutsideEngine`.
  For rectangular floats alone use `FloatPlacementEngine::new(None)`.
* Manual registration takes an `Arc<dyn IFloatPlacementEngine>`.
  Read the instance through `objects.floats`. The old
  `algorithms.float` field and `IFloatLayoutEngine` contract are removed.
* Placement borrows `&mut UnpositionedFloat` and `&mut ExclusionSpace`.
  The caller keeps ownership of both. `UpdateShape` receives the borrowed
  `FloatShapeUpdate` even on a cached layout with a new percentage basis.
  `CreateShape` returns an owned contour on a cache miss. Placement resolves
  its optional child for both operations. `ShapePerformanceOwner` reports
  its package name without exposing the child or computing a contour.
* The old trace `layout_algo_float.Measure` measured a margin-box
  width query. That query can actually lay out the child. The new traces
  are `float_placement.MarginBoxInlineSize`, `float_placement.Position`,
  `shape_outside.Update` and `shape_outside.Create`.

## Layout and cache behavior

The references use Chromium `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`
under `third_party/blink/renderer/core/layout/`.

1. `inline/line_breaker.cc:3690,3825` asks whether the float fits and
   then positions it. `floats_utils.cc:173–210` calls the child
   `BlockNode::Layout` and saves its result and margins on the
   unpositioned float. Both Block and Inline keep their paired
   `Measure` and `Layout` algorithms.
2. `block_layout_algorithm.cc:1819` and
   `inline/inline_layout_algorithm.cc:1788–1813` also place floats.
   `floats_utils.cc:212–287` reuses an unfragmented child result or
   derives new constraints for fragmentation. The caller supplies the
   exclusion space that subsequent content will consult.
3. `block_node.cc:468,663,1536–1554` updates reference geometry for a
   successful result, including a cache hit. `shapes/shape_outside_info.cc:194–236`
   looks up a cached contour. The installed child constructs the missing
   shape using the box dimensions and percentage basis. The cache owns
   that shape. See `shapes/shape.cc:148` for primitive shape creation.
4. `layout_box.cc:691,794–833` compares the shape identity, shape margin
   and image threshold. The previous port updated for size and resource
   changes but missed this style hook. A float of unchanged width could
   keep excluding the old interval after a contour change. Clearing the
   style removes the cache entry. A new shape marks the entry dirty.
   The containing block of a floating box gets a child layout request so
   adjacent line positions can change even when the box size is stable.
5. `layout_box.cc:590` removes the shape on box destruction. The existing
   teardown remains in charge. No per-document shape state moves into
   the shared placement instance.

## Substitution

The Page regression supplies an engine that shifts placement by 2 px
and a child built through `FloatPlacementEngine::new` that reduces the
reference width by 3 px. It drops the registry before parsing. For a
48 px float with a 12 px right inset the box starts at x = 2 and the
inline child starts at x = 33. Increasing the inset to 20 moves that
child to x = 25. Clearing the shape moves it to x = 48, and restoring
it moves it back to x = 33. The test repeats with a 70 px float in a new
document. The clean frame invokes none of the four operations. The owner
and child reference counts return to their expected values on release.

## Browser comparison

A loopback fixture served identical HTML to Debian Chromium
156.0.8078.79 and the headless iteration browser. The comparison used
a 320 × 200 CSS pixel viewport, device scale 1 and scroll origin (0, 0).
Two documents use initial widths of 48 and 70 px. A leading left float
has an inset shape and a later right float exercises the line breaker's
fit check. A separate right float precedes a clearing block. Five
rectangles and the complete RGBA image were compared in each state.
The Chromium reference images were identical across the two runs.

| Change | Chromium inline x, first / second document | Earlier inline x | Current inline x |
|---|---|---|---|
| Initial, right inset 12 px | 36 / 58 | 36 / 58 | 36 / 58 |
| Widen by 16 px | 52 / 74 | 52 / 74 | 52 / 74 |
| Increase inset to 20 px | 44 / 66 | 52 / 74 | 44 / 66 |
| Add 4 px shape margin | 48 / 70 | 52 / 74 | 48 / 70 |
| Restore zero shape margin | 44 / 66 | 52 / 74 | 44 / 66 |
| Remove the shape | 64 / 86 | 52 / 74 | 64 / 86 |
| Resize the separate right float | 64 / 86 | 52 / 74 | 64 / 86 |

The earlier run matched four of 14 frames. Its remaining ten frames
differed by 1,760 pixels in total. The current run matched all 70
rectangles and all 14 images.

The earlier Layout recording contained 28 positioning calls, 16 width
queries, eight reference geometry updates and four contour creations.
The corrected run recorded 38 positions, 22 width queries, ten updates
and ten contour creations. The new placement and shape events are
attributed to their respective packages. The additional work includes
layout of the lines affected by the contour changes.

## Omission and errors

The standalone registry probe checked default selection, manual
registration, allocation identity and release with and without contours.
A second native caller loaded data URLs through `Page::Navigate`. It
tested all nine combinations in separate processes. Successful cases
navigated to a new document and performed an unchanged layout on each
document. Negative cases checked the exact `UnsupportedLayout` payload
caught at the caller.

| Selected engines | Ordinary block | Rectangular float | Float with inset |
|---|---|---|---|
| Neither | Passed | Missing float service | Missing float service |
| Placement only | Passed | Passed | Missing shape service |
| Placement and contours | Passed | Passed | Passed |

Missing float support was detected by the existing layout tree facts
check. Missing shape support was detected when the floating box requested
a shape update. Neither failure silently selected a default service.

## Focused checks

The browser library check and iteration application build passed.
The following selections passed 67 tests, including two documentation
examples. The independent host, dependency and Wasm experiments are
reported separately.

| Target | Passed | Coverage |
|---|---:|---|
| `browser --lib` | 52 | Layout output, document replacement, compiled-path coverage, out-of-flow processing and installed package owners |
| `float_placement`, `shape_outside` | 2 | Public examples with the layout_base features required by standalone clients |
| `layout` | 3 | External dependencies, local module trees and link-time pairing |
| `layout_base` | 3 | Package contracts and trace ownership |
| `crate_ladder` | 5 | Package edges, directory structure, tiers and constraint ownership |
| `browser --test hit_test_matrix` | 1 | Hit testing over a following block background |
| `browser_app` | 1 | DevTools package and self-time attribution |

In a temporary copy the dependency guard rejected each of four edges.
The facade cannot import the shape implementation directly. The shape
package cannot import its parent. Neither Inline nor Block can import
the concrete services.

```sh
export RUSTC_BOOTSTRAP=1
cargo check --locked -p browser --lib
cargo build --locked --profile iteration -p rechrom_app
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_packages_keep_their_performance_owner --test-threads=1
cargo test --locked -p float_placement -p shape_outside --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser --test hit_test_matrix -- float_is_above_the_following_block_background --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
```

## Wasm footprint

Each row measures one linked module, in bytes. Both revisions used
Rust 1.98.0, `wasm32-wasip1-threads`, tail calls, opt-level 1,
16 codegen units, LTO off and panic abort. The optimized column used
Binaryen 125 with `wasm-opt --all-features -Oz --strip-debug --strip-producers`.
The last column is Brotli quality 11 applied to that module.

| Host | Stripped | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,331,954 | 1,043,990 | 338,872 |
| Current base | 1,330,701 | 1,044,102 | 339,570 |
| Earlier minimal | 2,789,189 | 2,318,753 | 685,652 |
| Current minimal | 2,787,392 | 2,317,433 | 685,456 |
| Earlier full | 5,456,662 | 4,512,132 | 1,333,709 |
| Current full | 5,455,266 | 4,510,711 | 1,333,416 |
| Current full with rectangular floats only | 5,420,958 | 4,481,267 | 1,323,474 |
| Current full without floats | 5,414,830 | 4,476,644 | 1,322,075 |

The base takes a caller-supplied registry and is measured for size
only. Minimal selects Block, Inline and PrePaint. Both full variants
include table, flex, grid, SVG, replaced content, lists, controls,
fieldsets, geometry services, PrePaint and queries. Node 24 created
and destroyed each of the six self-contained hosts twice.

All eight link maps retained 14 distinct `ILayoutEngine` entries.
The rectangular-only host retains positioning and margin-box width
computation. The contour factory, inset, ellipse and raster shapes are
absent. The omitted host retains a single registration entry from
`float_placement`. A similarly named method on Inline still appears
in the map, so the check identifies the owning package as well.

The full host shrank by 1,396 stripped bytes, 1,421 optimized bytes and
293 compressed bytes. The compressed base grew by 698 bytes. Within
the new revision, rectangular float support adds 6,128 stripped bytes
and 1,399 compressed bytes to the omitted host. Contours add another
34,308 stripped bytes and 9,942 compressed bytes. These figures include
transitive dependencies and describe the linked Layout module. They
do not establish shipped browser size or release speed.

## Remaining work

The browser comparison covers horizontal, unfragmented floats with
inset contours. The existing compiled-path coverage test exercises the
host geometry service. Image thresholds, image resource replacement,
vertical writing and fragmented floats need their own comparisons.

The [out-of-flow registration](../../../crates/layout/layout_algo_out_of_flow/src/registration.rs)
still creates its own engine. Follow the fragment builder's candidate
list through initial positioning, incremental changes and fragmentation
before moving that service out of the formatting algorithm table.
