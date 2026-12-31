# LayoutEngine table algorithms

The embedding can choose how a table lays out rows and sections without
replacing table sizing, the native table tree or its cell cache.
[The assembly example](../../../crates/layout/README.md#table-algorithms)
uses only the Layout facade. The comparison starts at `7a43b32aa`.

## Package design

Paths below are relative to `crates/layout/`. The old parent was
`layout_algo_table`. The new `table/` directory groups three Cargo packages.

| Caller and capability | Preferred responsibility | Previous path | Implemented path |
|---|---|---|---|
| Host selects a complete table | Facade passes the supplied instance | `layout/src/lib.rs` called a fixed registration | `layout/src/lib.rs` accepts `LayoutOptions.table` |
| Layout obtains a factory, sizing and layout | One parent engine | `layout_algo_table/src/registration.rs` installed three top-level algorithms | [table_layout/src/engine.rs](../../../crates/layout/table/table_layout/src/engine.rs) owns the two children |
| A row lays out cells | One leaf algorithm | `layout_algo_table/src/table_row_layout_algorithm.rs` | [table_row/src/algorithm.rs](../../../crates/layout/table/table_row/src/algorithm.rs) and private `token.rs` |
| A section dispatches rows | One leaf algorithm | `layout_algo_table/src/table_section_layout_algorithm.rs` | [table_section/src/algorithm.rs](../../../crates/layout/table/table_section/src/algorithm.rs) |
| Table measurement and row layout set up cells | Shared constraint operations | `layout_algo_table/src/table_layout_utils.rs` | [layout_base/src/internal/table_constraint_space_data/cell.rs](../../../crates/layout/layout_base/src/internal/table_constraint_space_data/cell.rs) |

`layout` depends on `table_layout`. Only `table_layout` selects the default
`table_row` and `table_section` instances. Both children use
`layout_algo_block` for `BlockChildIterator`. Neither needs a reference to
its parent or sibling. All three use `layout_base` for borrowed algorithm
inputs and resident results. Private modules in the parent cover object
types, borders, sizing, distribution, cell measurement and fragment
generation. Row and section **objects** stay with the table factory.

`TableLayoutEngine::new(row, section)` accepts two built `Box<BlockAlgorithm>`
values. The default calls that constructor. `RegisterTable` stores one
`Arc` as both the table algorithm and the object factory. Hand-built
registries must omit both or supply the same allocation. The construction
check protects concrete object casts during sizing. A document borrows these
services from its frozen registry. Native objects, break tokens and column
constraints retain their existing lifetimes.

## Dispatch and measurement

Chromium references use
[`6c1d401f`](https://github.com/chromium/chromium/tree/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout).

* `block_node.cc:161-166,200-206` selects the concrete algorithm for either
  callback. Rechrom's `SelectAlgorithm` keeps the table, row, section order.
  A row or section borrows `Row()` or `Section()` from the installed table.
  Each invocation constructs fresh algorithm state.
* All three implement
  `ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>`.
  `Layout` enters `RunAlgorithm` and `Measure` enters `MeasureAlgorithm`.
  `table/table_layout_algorithm.cc:701` measures the table. Blink marks
  both child `ComputeMinMaxSizes` methods unreachable in their respective
  headers at lines 25–27. Direct intrinsic sizing of rows or sections
  continues to fail.
* `table/table_layout_algorithm.cc:1251,1341` dispatches sections,
  `table/table_section_layout_algorithm.cc:87,96` dispatches rows and
  `table/table_row_layout_algorithm.cc:157` dispatches cells. Every call
  goes back through normal node layout with cache and fragmentation logic.
* Blink's `table/table_layout_utils.cc:1363-1424,1680-1741` supplies the shared
  constraint and baseline operations. The builder asks the cell's installed
  table object service for its column span. It uses the same column
  locations and cache slot as before.

## Verification

The browser's existing
[`published_grid_tracks_and_table_geometry_survive_layout_heap_collection`](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages.rs)
installs two observing algorithms through the public constructor. It drops
the registry before using the Page. A spanning cell sets an intrinsic width
of 60 px and then 90 px on a replacement document. Each section calls two
rows and returns the same width as both row fragments. A clean second
update invokes neither child. The original collapsed border and grid checks
still run after collecting the layout heap. Closing the page releases both
registry references. A separate host check covers omission and rejection of
a factory borrowed from a different table.

Run the focused checks from the repository root.

```sh
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_algorithms_keep_their_performance_owner --test-threads=1
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder
cargo test --locked -p table_layout -p table_row -p table_section --doc
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p layout_base --features translation_in_progress --lib -- layout_algorithm_set::tests
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
cargo test --locked -p layout --test dependency_boundary --test source_layout --no-fail-fast
```

`cargo test --locked -p table_layout --lib` also needs nine generated
Chromium files in `artifacts/cpp-reference/`. This checkout lacks the
border grid, size distribution, column constraint and source tree fixtures.
Those four comparisons load the files at run time and fail explicitly when
they are absent. No expected data was regenerated from the Rust output.

## Linked Wasm

The isolated probe uses Rust 1.98.0 and `wasm32-wasip1-threads` with tail
calls enabled, release `opt-level=1`, panic abort, 16 codegen units and LTO
off. Each row links the same `create` and `destroy` exports and a boxed
`dyn ILayoutEngine`. The stripped raw module is optimized by Binaryen 125
with `-Oz` and then compressed with Brotli quality 11. The reference and
table revision use the same SVG trace labels. These figures isolate the
table change before the separate SVG trace correction.

| Composition | Raw bytes | -Oz | Brotli 11 |
|---|---:|---:|---:|
| Reference, supplied registry | 1,329,480 | 1,041,706 | 338,988 |
| Table change, supplied registry | 1,330,437 | 1,042,628 | 339,447 |
| Reference, Block + Inline + PrePaint | 2,786,340 | 2,315,349 | 685,192 |
| Table change, Block + Inline + PrePaint | 2,787,581 | 2,317,172 | 685,160 |
| Reference, full | 5,447,662 | 4,503,333 | 1,331,590 |
| Table change, full | 5,450,482 | 4,505,749 | 1,332,061 |
| Table omitted | 5,327,192 | 4,412,886 | 1,299,803 |
| External row, built-in section | 5,444,979 | 4,502,047 | 1,330,713 |
| Built-in row, external section | 5,445,906 | 4,502,894 | 1,331,654 |
| External row and section | 5,440,410 | 4,499,090 | 1,330,100 |

All ten maps retain 14 `ILayoutEngine` methods. The supplied-registry and
minimal maps contain no concrete table algorithms. The table-omitted map
retains a 138-byte registration function. It drops all three concrete
algorithms, the table cell type, baseline tabulator and constraint setup.
Supplying a row or section removes the corresponding built-in algorithm
independently. Both external children still leave the shared cell machinery
in place for table measurement.

Compared with the reference, the full composition adds 2,820 raw bytes,
2,416 optimized bytes and 471 compressed bytes. Within the new revision,
omitting tables saves 123,290 raw bytes, 92,863 optimized bytes and
32,258 compressed bytes. Replacing both children saves 1,961 compressed
bytes before the cost of their replacements. Shared code and compression
make individual differences non-additive. The measurements cover only
the probe. Browser download size remains unmeasured.

Node created and destroyed two successive engines for each self-contained
minimal and full configuration and for the table-omitted configuration.
The external registry and external child variants measure linkage only.
The native Page checks exercise the replacement algorithms.

## Headless execution

The iteration build used one headless Rechrom process with a local HTTP
fixture and DevTools navigation, runtime evaluation, tracing and screenshot
capture. Chromium and Rechrom used the same 320 × 200 CSS viewport at
device scale 1. A flex item contained a max-content table with a two-column
header and two body cells. Each navigation changed the document, then
script widened the header content by 20 px and changed its colspan to 1.

| Document | Initial table width | After content change | After span change | Changed pixels per capture |
|---|---:|---:|---:|---|
| First | 46 | 66 | 78 | 0, 0, 0 |
| Second | 78 | 98 | 110 | 0, 0, 0 |

All six samples matched Chromium for the table, spanning cell, body, row
and right cell rectangles. `tools/pixel_diff.py` compared all RGBA channels.
The trace contained six `table_layout.Measure` spans and twelve each for
`table_layout.Layout`, `table_section.Layout` and `table_row.Layout`. There
were no row or section measurement spans. This check covers horizontal,
unfragmented tables. It does not measure release performance or test
pagination.

The targeted run passed 46 browser tests, four ladder checks, three
package contracts, three algorithm ownership tests, three package
examples, one DevTools statistics test and three Layout boundary and
source checks. The four fixture failures and the pre-existing source
failure are separate from those 63 passes.

The three packages explicitly select the same `layout_base` feature
`translation_in_progress` as the Layout facade so that standalone builds
include its pointer and inline APIs. A build of the base with no features
still lacks those APIs. The family boundary, module and link checks pass.
The workspace-wide source check reports the same five pre-existing
`#[path]` attributes in Browser, Document, Viz and the ladder tests.

## Trace ownership

The package check now resolves a source file's nearest Cargo manifest and
walks the grouping directories when comparing package names and dependency
keys. This exposed two SVG child spans still attributed to the parent.
The follow-up changes their names to
`layout_algo_svg_text.TextLayout` and
`layout_algo_svg_text_attributes.BuildTextAttributes`.
The table size comparison above ends at `47cadffc2`, before these labels
changed.
