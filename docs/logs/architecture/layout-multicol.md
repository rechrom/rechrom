# Multicol containers and column content in LayoutEngine

The host can replace a container's multicol engine or supply the
algorithm that measures and lays out each column. A change to spanner
eligibility reaches the same multicol instance that computed the
container's widths and fragments. See the
[host example](../../../crates/layout/README.md#multicol-containers)
and the [Page test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/multicol.rs).
The comparison revision is `ad7ac9b1e`.

## Ownership and migration

| Responsibility | Earlier | Current location under `crates/layout/` |
|---|---|---|
| Select the engine | The facade always called `RegisterMulticol(&mut registry)` | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) accepts `LayoutOptions.multicol` and passes the chosen instance to `RegisterMulticol` |
| Maintain one identity | An algorithm entry and an independent `ColumnSpannerEngine` | [layout_registry.rs](../../../crates/layout/layout_base/src/layout_registry.rs) checks the shared `Arc<dyn IMulticolLayoutEngine>` in the algorithm and object tables |
| Coordinate the container | Public modules in `layout_algo_multicol/src/` | [multicol/multicol_layout/src/lib.rs](../../../crates/layout/multicol/multicol_layout/src/lib.rs) owns one required `Box<BlockAlgorithm>` |
| Size and distribute columns | `column_layout_algorithm.rs` created three concrete Block algorithms | Private [algorithm.rs](../../../crates/layout/multicol/multicol_layout/src/algorithm.rs) borrows the child for width, balancing and final passes |
| Resume or retry | Both column loops installed break tokens independently | LayoutEngine's [FragmentainerPass](../../../crates/layout/layout_base/src/layout_engine/fragmentation.rs) validates each child result and advances within one trial. Both balancing and final distribution restart at the line input. |
| Format one column | Local concrete calls during distribution | [multicol/column_content/src/lib.rs](../../../crates/layout/multicol/column_content/src/lib.rs) measures the anonymous block and sets the fragment type for layout |
| Recheck span eligibility | Separate hard-coded object | [spanners.rs](../../../crates/layout/multicol/multicol_layout/src/spanners.rs) uses the changed box and live descendants |
| Retain break data | `multicol_break_token_data.rs` | Private `multicol_layout/src/token.rs` retains the translated data definition for row continuation |
| Place an outside marker | An item that established a multicol context raised `UnsupportedLayout` | The first column of an accepted line or a spanner can supply the baseline. The [selected list service](layout-lists.md#outside-marker-placement) attaches the marker. |
| Align completed content | Block's `block_layout_utils.rs` | [layout_alignment_utils.rs](../../../crates/layout/layout_base/src/internal/layout_alignment_utils.rs) supplies the shared calculation to Block and multicol |

`multicol/` is a grouping directory. The package chain is
`layout → multicol_layout → column_content → block_flow`.
Both new packages use `layout_base`. The facade re-exports the default
column implementation through its parent. The parent validates the
child's trace owner and optional root name at construction. The
former generic `LayoutAlgorithmEntryFor` constructor lost its last caller
and was removed. Other concrete algorithms still share `RunAlgorithm`
and `MeasureAlgorithm`.

- Add `multicol` to exhaustive `LayoutOptions` literals. The default
  supplies `MulticolLayoutEngine::new(Box::new(ColumnContentEngine))`.
- Manual hosts call `RegisterMulticol(&mut registry, instance)`.
  Implement `IMulticolLayoutEngine` with the usual block measurement
  and layout contract plus `InvalidateColumnSpanners` and
  [`CreateEmptyColumn`](layout-column-continuation.md). This replaces
  the separate `IColumnSpannerEngine` contract.
- A default or manually assembled host can omit both slots. Ordinary
  block layout remains available. A multicol request reports the typed
  `UnsupportedLayout` error. Partial installation and mismatched
  instances fail when the host constructs `LayoutEngine`.
- Traces now use `multicol_layout.Measure`, `multicol_layout.Layout`,
  `multicol_layout.InvalidateColumnSpanners`,
  `multicol_layout.CreateEmptyColumn`, `column_content.Measure`
  and `column_content.Layout`. DevTools attributes each span to its package.

## Execution

Source references are relative to
[Chromium core/layout at the pinned revision](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/).

1. `block_node.cc:181,206` selects the multicol algorithm for both sizing
   and layout. The registry is frozen once. The parent creates per-call
   state for the container and lends it the same child for every pass.
2. `column_layout_algorithm.cc:432–497` measures a single anonymous block
   when intrinsic sizing needs content. The parent sets up the anonymous
   column space. The child receives a fresh float input. The parent
   applies column width constraints, count, gap and container edges.
3. `column_layout_algorithm.cc:1531–1730` balances real fragments. The
   child runs `Layout` with an indefinite fragmentainer block size,
   returning height, unbreakable content and any break token.
   `column_layout_algorithm.cc:930–948` runs the same child for final
   fragments. The parent handles continuations, space shortages and
   retries. The child sets `kColumnBox` before Block layout. The
   parent checks for a live successful result and the correct box type
   before reading the fragment.
4. `column_layout_algorithm.cc:416` and
   `block_layout_algorithm_utils.cc:169–236` align children before the
   fragment builder processes positioned descendants. Alignment is
   shared with ordinary blocks.
5. `layout_box.cc:737–745,2868–2929` rechecks descendant eligibility when
   the formatting context changes. The box borrows the multicol service
   from its construction table. The traversal skips intervening
   formatting contexts and descendants of a valid spanner.

## Substitution and failure handling

An independent host reproduced three bad registrations on `ad7ac9b1e`.
The engine accepted a missing object slot, a missing algorithm slot and
two registrations mixed together. On the new revision both default
and no-default-feature builds reject all three. The host also verifies
manual registration, pointer identity, omission and release.

The Page regression injects a column algorithm that adds 3 px to the
maximum intrinsic width. In a two-column box with 48 px children and a
12 px gap, the box width becomes 114 px and the second column starts at
x = 63 px. A 20 px gap moves the second column to x = 71 px. The test
checks both parent operations, the child's width calculation, initial
balancing, final layout and a non-null continuation token. The same
selection processes a second document with 70 px children. Clean
updates reuse layout. Dropping the page and the last external owner
releases the parent and child references.

The test changes `overflow` to alter the formatting context on the
resident box. A change from `display:flow-root` to `display:block`
reattaches the box at `ComputedStyle::NeedsReattachLayoutTree`, so it
cannot by itself establish delivery of the old box's style callback.
The multicol integration suite now checks reattachment in both
directions and verifies the [spanner geometry](layout-spanners.md).
The historical omission matrix below predates that change.

A separate Page host tested each cell below in a fresh process. It
navigated twice and repeated the clean update on each successful path.
Failure cases matched the exact `UnsupportedLayout` payload.

| Document | Multicol omitted | Default multicol |
|---|---|---|
| Ordinary block | Passed | Passed |
| Intrinsic column width | Missing module | Passed |
| Balanced columns | Missing module | Passed |
| Fixed height with overflow columns | Missing module | Passed |
| Admitted `column-span:all` | Missing module | Unsupported spanner layout |

## Browser comparison

A loopback fixture served two documents with four children each at
widths 48 and 70 px. Headless Chromium 156.0.8078.79 and the iteration
application used 320 × 200 viewports at device scale 1 with scroll
origin (0, 0). The seven frames per document covered initial layout,
changing overflow, widening the gap, widening one child, increasing
the column count from two to three, changing a child's height and
restoring overflow.

Both revisions matched all 70 `getBoundingClientRect()` results and
all pixels in the 14 frames. The reference images matched across runs
and so did the two sets of Rechrom screenshots. For the 48 px fixture,
the container progressed through widths 108, 116, 136 and 214 px. On
switching from two columns to three its height fell from 36 to 24 px.
Increasing the third child's height raised the container to 28 px.

| Recorded span | Calls |
|---|---:|
| Earlier `layout_algo_multicol.Measure` | 14 |
| Earlier `layout_algo_multicol.Layout` | 14 |
| `multicol_layout.Measure` | 14 |
| `multicol_layout.Layout` | 14 |
| `column_content.Measure` | 14 |
| `column_content.Layout` | 48 |
| `multicol_layout.InvalidateColumnSpanners` | 4 |

The 48 calls include initial balancing and final column fragments.
Changing and restoring overflow triggered the four spanner checks.

## Focused checks

The browser library check, iteration build and 85 selected tests passed.
The separate Page hosts, Wasm runs and image comparisons are excluded
from the test count.

| Selection | Passed | Coverage |
|---|---:|---|
| Browser library | 54 | Layout output, substitution, mismatched registration and package ownership |
| multicol_layout and column_content | 2 | Standalone examples |
| layout | 3 | Dependency and source boundaries |
| layout_base | 3 | Package identity and trace ownership |
| Algorithm entry tests | 4 | Layout, measurement and optional root trace names |
| crate_ladder | 5 | Directory structure, tiers, dependency edges and constraint ownership |
| Browser multicol integration | 13 | Sizing, column breaks, content, subpixels, direction, overflow, mutation and unsupported branches |
| DevTools | 1 | Performance owner and self time |

The negative dependency probe used a temporary Layout copy. The
guard rejected direct edges from the facade to `column_content`, from
`column_content` to its parent, from `multicol_layout` to Block and from
Block to `column_content`.

```sh
cargo check --locked -p browser --lib
cargo build --locked --profile iteration -p rechrom_app
cargo build --locked -p layout
cargo build --locked -p layout --no-default-features
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_packages_keep_their_performance_owner --test-threads=1
cargo test --locked -p multicol_layout -p column_content --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser --test multicol_layout -- --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
cargo test --locked -p layout_base --features translation_in_progress --lib -- internal::algorithm_entry::tests:: --test-threads=1
```

## Wasm size

The probe used Rust 1.98.0, `wasm32-wasip1-threads`, tail calls,
opt-level 1, 16 codegen units, LTO off and panic abort. Binaryen 125
used `wasm-opt --all-features -Oz --strip-debug --strip-producers`.
Brotli quality 11 compressed the optimized module. Each row measures
a single linked host in bytes.

| Host | Stripped | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,331,487 | 1,044,066 | 339,340 |
| Current base | 1,336,770 | 1,049,640 | 340,193 |
| Earlier minimal | 2,789,431 | 2,319,774 | 686,306 |
| Current minimal | 2,791,548 | 2,322,300 | 687,370 |
| Earlier full | 5,456,994 | 4,512,371 | 1,333,234 |
| Current full | 5,458,807 | 4,512,769 | 1,335,121 |
| Current full with external column algorithm | 5,457,604 | 4,512,410 | 1,334,755 |
| Current full without multicol | 5,446,792 | 4,504,428 | 1,331,996 |

The comparable full host grew by 1,813 stripped bytes, 398 optimized
bytes and 1,887 Brotli bytes. Omitting multicol in the current build
removes 12,015 stripped bytes, 8,341 optimized bytes and 3,125 Brotli
bytes. Supplying just the column child externally removes 1,203 stripped
bytes, 359 optimized bytes and 366 Brotli bytes. The external child's own
code is excluded. These comparisons measure selected Layout hosts.
Shipped browser size and native Release performance remain unmeasured.

All eight maps retain 14 distinct `ILayoutEngine` entries. Base requires
an external registry. The external-child probe needs a caller-owned
column algorithm. Both are link-only measurements. Minimal includes
Block, Inline and PrePaint. Full includes the supported packages, SVG
and geometry. Node 24 created and destroyed each of the five
self-contained configurations twice.

The base grew by 5,283 stripped bytes. Neither base map contains a
concrete multicol implementation. The raw link maps attribute 1,919
additional bytes to `apply_mutation`, 652 to
`MaySkipLayoutWithinBlockFormattingContext` and 376 to
`DispatchLayoutObjectStyleDidChange`. Code generation and inlining
can change attribution even when source statements stay the same.
The omitted host retains one `multicol_layout` function, `Register`,
and the shared Block implementation. Its map drops both column engines
and the spanner walk. The external-child map retains the parent and
spanner work but drops the entire `column_content` library.

## Remaining work

[Wrapped rows](layout-column-rows.md) now resume the same column algorithm.
[Nested columns](layout-nested-columns.md) use the private multicol
break-token data for rows split across outer columns. [Nested spanners](layout-column-parts.md)
resume in order with the column content that follows them. Parallel
positioned tokens, gap decorations and column pseudo-elements remain
outside this branch. The [Block package](layout-block.md) shares one selection
for ordinary layout, sizing and simplified layout.
