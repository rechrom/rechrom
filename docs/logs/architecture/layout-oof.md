# Absolute and fixed positioning in LayoutEngine

A host can now supply a positioning service, choose the default or omit it.
The [host example](../../../crates/layout/README.md#absolute-and-fixed-positioning)
shows the public API. The comparison revision is `537c51077`.

## Ownership

| Responsibility | Earlier | Current location under `crates/layout/` |
|---|---|---|
| Select the default | The facade always installed the concrete package when Inline was enabled | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) defaults `LayoutOptions.out_of_flow` to `Some(Arc::new(OutOfFlowLayoutEngine::default()))` with `inline_layout` and to `None` otherwise |
| Install a service | `layout_algo_out_of_flow/src/registration.rs` constructed the only instance | `layout::registry::RegisterOutOfFlow(&mut registry, service)` accepts a live instance with either feature selection |
| Retain and validate | `LayoutAlgorithmSet::out_of_flow` | [layout_object_factory_set.rs](../../../crates/layout/layout_base/src/internal/layout_object_factory_set.rs) defines `IOutOfFlowLayoutEngine` and holds the instance in `registry.objects.out_of_flow` |
| Run after sizing | The builder queried `LayoutPassScope::Algorithms()` | [box_fragment_builder.rs](../../../crates/layout/layout_base/src/layout_fragment_package/box_fragment_builder.rs) borrows the container's frozen set, including on incremental layout |
| Process candidates | Public modules in `layout_algo_out_of_flow/src/` | [positioning/out_of_flow/src/lib.rs](../../../crates/layout/positioning/out_of_flow/src/lib.rs) exports the service and contract. [positioning.rs](../../../crates/layout/positioning/out_of_flow/src/positioning.rs) owns one invocation's state |
| Resolve offsets | `absolute_utils.rs`, `oof_dimensions.rs`, `inline_containing_block_utils.rs` | Private `absolute.rs`, `dimensions.rs` and `inline_geometry.rs` |
| Extend a fragmentainer | `out_of_flow/src/fragmentainer.rs` constructed directly at three call sites | [positioning/simplified_oof/src/lib.rs](../../../crates/layout/positioning/simplified_oof/src/lib.rs) owns the selected algorithm and a temporary builder per call |
| Resolve anchors | Public evaluation, query and scroll helpers | Private `anchor_evaluator.rs`, `anchor_evaluator_impl.rs`, `queries.rs` and `scroll.rs` |

The branch is `layout → out_of_flow → simplified_oof`. Both positioning
packages use `layout_base` for the common contracts and fragment state. The facade chooses the bundled implementation. The tree holds
the selected instance through the frozen registry. Block, simplified
layout and multicol reach the same builder hook. Each call borrows the
instance without cloning an Arc. Offset attempts, anchor evaluation,
delayed descendants and nested multicol traversal share run-local
positioning state. Nested work can borrow the outer fragment storage and
balancing data. It creates no additional service instance.

## Migration

- Replace the old unit value with `OutOfFlowLayoutEngine::default()`.
  `OutOfFlowLayoutEngine::new(Some(Box::new(child)))` selects a host child.
  `new(None)` keeps ordinary positioning. Fragmented positioning requests
  the child only when it needs an empty continuation or a result to merge.
- The facade re-exports the child through the parent. The registry has
  one positioning entry. The optional trace report attributes
  `simplified_oof.Layout` to the child package.
- Column hosts now return a layout result from their synchronous callback.
  See [positioned column continuations](layout-column-continuation.md).

- Move a manual assignment from `registry.algorithms.out_of_flow` to
  `registry.objects.out_of_flow` or call `RegisterOutOfFlow` with the service.
  The facade still exports `layout::registry::IOutOfFlowLayoutEngine`.
- Add `out_of_flow` to exhaustive `LayoutOptions` literals. Hosts that use
  `..Default::default()` retain the bundled behavior.
- Trace consumers should use `out_of_flow.Run` and the `out_of_flow.`
  prefix in place of `layout_algo_out_of_flow.Layout` and its old prefix.
  The registry validator, DevTools and package ownership guards use the
  new owner.

## Execution in Blink and Rechrom

References are relative to
[Chromium core/layout at the pinned revision](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/).

1. `block_layout_algorithm.cc:1546` and `simplified_layout_algorithm.cc:300`
   both call the builder. In `box_fragment_builder.cc:660–671`, the
   container has its final size. Propagation makes anchor data available,
   then positioning runs before scroll-marker handling.
2. `out_of_flow_layout_part.cc:542–688` initializes a per-call part,
   handles fragmentation, observes display locking, consumes candidates
   and visits top-layer children last. An empty ordinary list alone cannot
   tell a host that there is no work. An absent service also checks
   propagated descendants, fragmentainers, pending multicols, page areas
   and positioned top-layer children. Pending work raises the existing
   typed `UnsupportedLayout`.
3. `out_of_flow_layout_part.cc:689–705,3187–3197` reads each page's content
   area through its border box. The installed and absent paths both call
   `FragmentationContextChild`. On omission the check looks for positioned
   descendants or fragmented work. Anchor metadata alone does not require
   positioning.
4. The service uses `Run` for final sizing and
   [`HandleFragmentation`](layout-spanners.md) during column layout.
   The child's formatting algorithm owns
   the `Measure` and `Layout` pair. `absolute_utils.cc:650,829` and
   `out_of_flow_layout_part.cc:2819–2820` correspond to
   [absolute.rs](../../../crates/layout/positioning/out_of_flow/src/absolute.rs) and
   `positioning.rs` calling the child node for intrinsic widths, layout
   and repeated roots.
5. The selected `SimplifiedOofAlgorithm` receives `Measure` and `Layout`
   through the same interface as other algorithms. An already sized
   fragmentainer never needs intrinsic widths. Blink marks that operation
   unreachable in `simplified_oof_layout_algorithm.h:32–35`.
6. For an empty continuation the page or column parent resolves geometry
   and supplies the preceding break. Only a new column resumes a spanner
   break and carries forward its in-flow children
   (`simplified_oof_layout_algorithm.cc:14–54`).
7. To extend an existing fragmentainer, positioning passes the incoming
   break to `FragmentainerPass::Positioned`. On `Append` the child sets
   the subsequent-content flag and lends its builder's append operation
   once. Positioning lays out continuations first and streams each result
   into that builder. The pass checks the result status and fragment kind
   before positioning merges it. A balancing trial reports shortage and
   break quality and exits before the merge
   (`out_of_flow_layout_part.cc:2904–2944,2990–3055`). Nested multicol
   work borrows the same selected child.

## Substitution and omission

The [fragmentainer tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/positioning.rs)
install one child and change its output by 3 CSS pixels. It creates two
empty columns and shifts a descendant from x = 224 to 227. In a second
document it creates two empty page areas and shifts the descendant on
the third page from x = 4 to 7. A clean update leaves the call count
unchanged. Dropping the page releases the child. With the child omitted,
ordinary absolute positioning and in-flow printing still run. Printing
the positioned descendant raises the typed missing-child error.

The existing [Page test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages.rs)
now supplies a host service through `LayoutOptions`. It moves only newly
appended children by 3 px. The outer absolute box starts at x = 13 when
its inset is 10. Its nested child with inset 4 reaches x = 20, including
both shifts. The fixed box reaches x = 63 and the in-flow parent stays at
zero. The test mutates each inset, starts a second document with a
different outer inset and checks the published geometry again. The
temporary registry is dropped before parsing. The engine retains one
reference until the page is dropped. A clean update makes no calls.

An independent registry host verified default choice, omission, manual
registration, Arc identity and release both with and without default
features. A separate Page host used two navigations and a clean update
per successful case. Each cell ran in its own process. Negative cases
checked the exact `UnsupportedLayout` payload.

| Document | Service absent | Host service forwarding to the default |
|---|---|---|
| In-flow block | Passed | Passed |
| Relative container and absolute child | Rejected on demand | Passed |
| Fixed child | Rejected on demand | Passed |
| Two columns without positioning | Passed | Passed |
| Absolute child in a relative box spanning columns | Rejected on demand | Passed, two calls with pending fragmentainer data per document |

### Synchronous layout from a script callback

Opening a modal can require layout before the script call returns. In
Chromium at `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`,
`core/html/html_dialog_element.cc:552–617` enters the dialog focusing
steps. The legacy path checks focusability at lines 58–111. In Rechrom,
`SetFocusForDialogLegacy` calls `IsFocusable`, which requests
`UpdateStyleAndLayoutForNode`. If the host omitted positioning,
`BoxFragmentBuilder::HandleOofsAndSpecialDescendants` reports
`UnsupportedLayout` when the top-layer candidates appear. Omission is
a Rechrom host configuration. Chromium provides the focus sequence only.

In a Rust build with stack unwinding, letting this failure escape a
native callback skipped frame and argument cleanup. Even after the host
caught the expected failure, dropping the page hit a second assertion in
`quickjs_gc.rs`. The [script adapter](../../../crates/script/javascript/src/quickjs_javascript_runtime/adapter.rs)
keeps the original panic payload on the agent shared by the calling and
function realms. The callback returns a QuickJS exception marked
uncatchable after `JS_Throw`, which resets that flag. The VM can then
restore its frames (`quickjs_vm_dispatch_short.rs:145–191`) or finish
releasing the running job (`quickjs_runtime_init_jobs_gc.rs:43–83`).
The adapter resumes the Rust panic on return, including when an async
function returned a promise. Ordinary JavaScript exceptions retain their
existing catch behavior.

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
lays out an in-flow document with a closed dialog in a 160 × 96 print
area, opens it from script, checks the error type and drops the page.
The adapter regression also checks cross-realm calls and native jobs.

An async function can turn the QuickJS exception into a rejected promise.
For example, a script can call `showModal()` in the async function, then
call `close()` after the function returns. Reentering the failed document
at that point produced a second error while rewinding the document
lifecycle. While the first failure is pending, the adapter blocks further
host function calls and skips rejection notifications that could reenter
script. The adapter test verifies that only one call reached the host.

An external Linux dev host exercised 12 entries on screen and in print.
These included event dispatch, a synchronous geometry read, promise
reactions, property access, queued microtasks and the reentry above.
All 24 missing-service cases delivered the original typed failure and
released the page's reference to the supplied pagination engine. Each was
followed by a new page in the same browser context with positioning
enabled. All 24 control pages caught an ordinary script exception and
opened and closed a modal. These checks do not establish that the failed
page itself can resume layout.

With default services, a separate headless screen comparison used
Chromium 156.0.8078.79 and the Linux dev application at 320 × 200.
Each of two Rechrom navigations matched all ten Chromium states for
the open flag, a script counter and the dialog rectangle. The open
dialog occupied (7, 11) at 30 × 19 CSS pixels. This comparison checked
geometry and script behavior only.

## Browser comparison

Headless Chromium 156.0.8078.79 and the iteration application used the
same loopback fixture at 320 × 200, device scale 1, scroll origin (0, 0).
Each of the first two documents had seven states. Initial layout preceded
absolute width, right inset, nested bottom inset, fixed right inset and
container width changes, then restoration of the fixed inset. Five
`getBoundingClientRect()` values and every pixel were compared per state.

Two more documents put a relative box across two balanced columns. After
the initial frame the absolutely positioned child moved horizontally,
then into the second column and back. Changing the top inset from 5 px
to 50 px moved its origin from (18, 5) to (128, 14). Setting a 12 px
top inset moved it to (18, 12). The child widths were 48 and 70 px.

- The earlier build recorded 299 `layout_algo_out_of_flow.Layout` calls and 121 each for offset calculation, node layout and result insertion.
- The current build recorded 299 `out_of_flow.Run` calls and 121 each for offset calculation, node layout and result insertion.

Each version matched all 110 reference rectangles across 22 frames
and differed by zero pixels. The reference images and the Rechrom
images also matched across revisions. Trace counts describe how often these paths ran.

## Focused checks

The iteration build and 74 selected repository tests passed. The native
hosts, pixel comparison and Wasm runs are separate checks.

| Selection | Passed | Coverage |
|---|---:|---|
| Browser library | 52 | Layout output, substitution, document replacement and package owners |
| out_of_flow | 1 | Standalone public example |
| layout | 3 | External dependencies, local modules and link-time pairing |
| layout_base | 3 | Package contracts and trace ownership |
| crate_ladder | 5 | Package edges, directory structure, tiers and constraint ownership |
| Hit testing | 3 | Fixed boxes, stacking and absolute children of inline containers |
| Stacking and multicol | 6 | Outlines, z-index changes, column geometry and changes to content and width |
| DevTools | 1 | Package attribution and self time |

A temporary copy also rejected four deliberately invalid dependencies.
Block and Inline cannot name the concrete positioning package. That
package cannot name the concrete Block or float placement packages.

```sh
cargo check --locked -p browser --lib
cargo build --locked --profile iteration -p rechrom_app
cargo build --locked -p layout
cargo build --locked -p layout --no-default-features
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_packages_keep_their_performance_owner --test-threads=1
cargo test --locked -p out_of_flow --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser --test hit_test_matrix -- absolute_child_of_inline_inside_opacity_is_hit fixed_position_box_is_hit_in_viewport_space z_index_picks_the_topmost_positioned_box --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
cargo test --locked -p browser --test positioned_stacking_order --test multicol_layout -- anchor_auto_outline_includes_its_out_of_flow_descendant_only_for_anchor changing_position_z_index_and_auto_recomputes_flags_without_changing_old_frame positioned_z_index_applies_to_all_position_schemes_but_not_static_blocks balanced_columns_publish_real_column_geometry fixed_height_fragments_one_block_and_allows_overflow_columns column_layout_survives_style_content_and_width_mutations --test-threads=1
```

## Wasm size

Each row covers one stripped Wasm module. Both builds used Rust 1.98.0,
`wasm32-wasip1-threads`, tail calls, opt-level 1, 16 codegen units, LTO
off and panic abort. Binaryen 125 ran
`wasm-opt --all-features -Oz --strip-debug --strip-producers`. Brotli
quality 11 compressed that optimized module. The same source selected
float placement and shape support explicitly in both versions.

| Host | Stripped bytes | Optimized bytes | Brotli bytes |
|---|---:|---:|---:|
| Earlier base | 1,330,701 | 1,044,102 | 339,570 |
| Current base | 1,331,487 | 1,044,066 | 339,340 |
| Earlier minimal | 2,787,392 | 2,317,433 | 685,456 |
| Current minimal | 2,789,431 | 2,319,774 | 686,306 |
| Earlier full | 5,455,224 | 4,510,724 | 1,333,139 |
| Current full | 5,456,994 | 4,512,371 | 1,333,234 |
| Current full except positioning | 5,369,800 | 4,439,301 | 1,309,999 |

The full build changed by **+1,770 stripped bytes**, **+1,647
optimized bytes** and **+95 Brotli bytes**. In the current build,
omitting positioning removes **87,194 stripped bytes**, **73,070
optimized bytes** and **23,235 Brotli bytes**. That comparison includes
transitive code retained by the selected implementation. It measures a
configuration choice in a Layout host. The shipped browser and native
Release performance were outside this measurement.

All seven maps retained 14 distinct `ILayoutEngine` entries. The base
takes an external registry and was only linked. Minimal supplies Block,
Inline and PrePaint. Full includes the supported service set, SVG and
geometry. Node 24 created and destroyed each of the five self-contained
hosts twice. The registry type still mentions `IOutOfFlowLayoutEngine`
in the omitted module. Its map contains no `libout_of_flow` object,
`OutOfFlowLayoutPart`, candidate processing, concrete anchor evaluator
or simplified fragmentainer algorithm. The native Page tests above
supply separate execution evidence.

## Limits and next boundary

The Chromium comparison above covers screen layout, including columns.
The separate host checks cover modal focus and teardown in screen and
print layout. They do not compare printed pixels or display locks. The private
modules also expose existing unused anchor and pagination paths to
Rust's dead-code warnings.
The [multicol engine](layout-multicol.md) now owns spanner invalidation
and [additional columns for positioned content](layout-column-continuation.md).
Repeated roots and extra pages still have a separate optional contract.
