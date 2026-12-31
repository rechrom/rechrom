# Form controls and fieldsets in LayoutEngine

The host can supply a form control service and a fieldset engine independently.
See the [host example](../../../crates/layout/README.md#form-controls-and-fieldsets)
and the [Page test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/forms.rs).
The reference revision is `a714df0b9`.

## Ownership

| Responsibility | Earlier | Current implementation under `crates/layout/` |
|---|---|---|
| Host selection | One fixed call to `RegisterForms` | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) accepts `LayoutOptions.forms` and `LayoutOptions.fieldset` |
| Group related products | One `layout_algo_forms` package | `forms/` groups two sibling packages and has no manifest |
| Supply control boxes and intrinsic dimensions | `registration.rs`, `control_intrinsic_size.rs` | [form_controls/src/engine.rs](../../../crates/layout/forms/form_controls/src/engine.rs), `sizing.rs`, `theme.rs`, `file_upload.rs` |
| Maintain the editor | Four text control files and inner editor tree helpers | Private `editor.rs`, `editor_tree.rs`, `metrics.rs`, `single_line.rs` and `multi_line.rs` in `form_controls/src/` |
| Own a fieldset and its anonymous content box | Part of the generic form factory | [fieldset_layout/src/engine.rs](../../../crates/layout/forms/fieldset_layout/src/engine.rs) and private `object.rs` |
| Measure and lay out the fieldset | A separately allocated algorithm entry | The same instance supplies both entries through [algorithm.rs](../../../crates/layout/forms/fieldset_layout/src/algorithm.rs) and private `break_token.rs` |
| Keep the registry consistent | The two parts could be installed independently | [layout_base/src/layout_registry.rs](../../../crates/layout/layout_base/src/layout_registry.rs) checks allocation identity before building the tree |

The default dependency edges are `layout → form_controls → layout_base`
and `layout → fieldset_layout → layout_base`. Neither leaf requires the
other. The shared base defines the contracts, owns the object tree and
dispatches through the registry selected by the host. It retains the
existing shared form classification and sizing types.

The crate ladder classifies `form_controls` as an object service and
`fieldset_layout` as an algorithm. A temporary copy of the Layout tree
passed `layout_three_doors` unchanged. Adding a dependency from either
package to its sibling, one direction at a time, failed the same guard
with the expected edge in its diagnostic.

`RegisterForms` installs the service used to create text controls and inner
editors, query intrinsic sizes and handle editor mutations. Anonymous block
and inline layout still use their own algorithms. Form metrics and editor
operations have no independent pair of measure and layout passes.

`RegisterFieldset` places references to one `IFieldsetLayoutEngine` in
`objects.fieldset` and `algorithms.fieldset`. This engine implements
`ILayoutAlgorithmEngine<BlockLayoutParams, BlockMeasureParams>`. Its
`Measure` and `Layout` construct per-call state. The object tree retains
the concrete box, its children and the construction registry. The engine
uses the same box type for insertion, child style updates and scroll
queries. Looking up the content box only needs a shared borrow.

## Source paths

References use [Chromium 6c1d401f](https://github.com/chromium/chromium/tree/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core).

1. `html/forms/html_field_set_element.cc:223` creates a fieldset directly.
   Rechrom's tree builder routes `NodeKind::kFieldset` to the fieldset
   factory. The control service creates text input and textarea boxes
   (`html/forms/html_input_element.cc:1078` and
   `html/forms/html_text_area_element.cc:355`). The inner editor check
   retains its precedence. Select and range controls keep their existing
   fallback rules.
2. `layout/forms/layout_fieldset.cc:32–106` keeps the rendered legend
   separate from the anonymous content box. Rechrom's virtual dispatch
   borrows the installed fieldset object engine for these operations and
   for scroll dimensions (`layout_fieldset.cc:226–237`).
3. `layout/block_node.cc:177` selects the fieldset algorithm.
   `layout/forms/fieldset_layout_algorithm.cc:445–503` combines the legend
   and content contributions during measurement. Lines 71, 162, 240 and
   316 cover fragment creation, child dispatch, legend layout and the
   content box. The break token remains private to the same algorithm.
4. `layout/layout_box.cc:1260,1308` supplies default control sizes. The
   owning object's control engine implements the corresponding methods.
   It also handles editor insertion and style changes from
   `layout/forms/layout_text_control_inner_editor.cc:16,96`.
5. DOM correctly identifies a fieldset as an HTML form control. The
   earlier cached layout check therefore required the control service
   even when the only form element was a fieldset. The tree walk now
   excludes the fieldset itself from that requirement. It still visits
   every descendant. A real input inside the group needs its own service.
   The DOM classification is unchanged.

## What a host needs to change

A host using `LayoutOptions::default()` continues to get both engines.
An exhaustive initializer now needs `forms` and `fieldset`. To assemble
a registry manually, pass the chosen control service to `RegisterForms`,
and use `RegisterFieldset` for the fieldset instance. Implementors of
the former `IFieldsetLayout` move the object operations to
`IFieldsetLayoutEngine` and supply the factory and both algorithm methods.
An absent service remains absent. A fieldset with ordinary children can
run without control metrics, and an input can run without fieldsets.

## Execution evidence

The Page test passes instances through `LayoutOptions` and drops the
construction registry. It runs all four combinations of the two options,
with two consecutive documents per Page. The supplied control service
returns a distinctive 67 px intrinsic width for the text input. The test
observes object creation and insertion into the inner editor. The fieldset
without controls uses a 67 px ordinary block as its child.

With 16 px of horizontal padding and two 2 px borders, the resulting
fieldset is 87 px wide. A DOM mutation widens the legend from 32 or 44 px
to 96 px. The same fieldset box is measured and laid out again. The
outer width reaches 116 px and the retained box reports a scroll width
of 112 px. A clean update invokes neither pass and leaves the count of
control inline-size calls unchanged. Replacing the document exercises the
same engines with new boxes. After dropping the Page, only the original
test references remain.

A separate host exercises the public registry API. Manually registering
controls leaves the fieldset instance intact. Supplying just the fieldset
factory, just its algorithm or two different instances triggers the
expected validation error in `LayoutEngine::new`. This happens before any
box can be allocated. All four valid configurations release their engines.

## Browser comparison

The earlier iteration binary was built at `3bd5fa5a5`, before the loader
merge. The structural and Wasm comparison uses the post-merge reference
`a714df0b9`. The browser comparison uses a local HTML fixture in headless
Rechrom and Chromium with a 320 × 200 viewport at device scale factor 1.
In each of two documents an input starts at 46 or 78 px wide. A style
change widens the legend to 74 or 106 px, then widens the input to 94 or
126 px. The last step increases the following child's height from 13 to
25 px. Each frame checks the rectangles of the fieldset, legend, control,
ordinary child and following sibling, plus the full RGBA image.

Both binaries matched Chromium in all eight states, including all five
rectangles and zero changed pixels. The new control factory receives four
calls for the two inputs and their inner editors. The two fieldsets go to
their own factory. The performance checks use the observed service event
`form_controls.IntrinsicInlineSize`.

| Operation | Earlier count | Current count |
|---|---:|---:|
| Fieldset Measure | 8 | 8 |
| Fieldset Layout | 8 | 8 |
| Control package CreateObject | 6 | 4 |
| IntrinsicInlineSize | 25 | 25 |
| IntrinsicBlockSize | 139 | 139 |

The fixture covers horizontal writing and unfragmented layout. Pagination,
vertical writing and release-mode timings were outside this measurement.

## Native checks

All 75 selected tests passed. These comprise 50 browser output and package
checks, two crate examples, three source and dependency checks, three base
package checks, seven algorithm and trace checks, five dependency ladder
checks, four editor and shadow tree checks, and one DevTools attribution
check. The source run selected the Layout module, dependency and symbol
checks. See the [Grid and Flex report](layout-grid-flex.md) for the
separate repository-wide path attribute check and its existing exceptions.

```sh
cargo check --locked -p browser --lib
cargo build --locked -p layout
cargo build --locked --profile iteration -p rechrom_app
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_packages_keep_their_performance_owner --test-threads=1
cargo test --locked -p fieldset_layout -p form_controls --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p layout_base --features translation_in_progress --lib -- algorithm_entry::tests layout_algorithm_set::tests --test-threads=1
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser --test text_controls --test shadow_layout_publication -- text_control_empty_and_placeholder_caret_match_populated_baseline flexed_toolbar_text_control_value_reaches_raster text_control_multiline_hit_test_and_trailing_newline_caret ua_control_attachment_owners_remain_single_and_stable_with_author_shadow --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
```

## Wasm footprint

The probe exports creation and destruction through a boxed
`ILayoutEngine`. Each of nine link maps retains all 14 methods.
The two base variants accept an externally supplied registry and were
measured for size only. Node 24 created and destroyed the engine twice for
each of the seven self-contained modules. Minimal installs Block, Inline
and PrePaint. Full includes Grid, Flex, Table with both children, Replaced,
SVG with Skia paths, geometry, queries and the three paint services.
The last three variants change only the two form options in that host.

Values are bytes for one `wasm32-wasip1-threads` module with Rust 1.98.0,
tail calls, opt-level 1, LTO off, 16 codegen units, panic abort and
stripped symbols. Binaryen 125 applied
`wasm-opt --all-features -Oz --strip-debug --strip-producers`.
Brotli quality 11 compressed the optimized module.

| Composition | Linked | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,332,655 | 1,044,597 | 339,354 |
| Current base | 1,330,258 | 1,042,998 | 338,348 |
| Earlier minimal | 2,790,390 | 2,318,988 | 685,456 |
| Current minimal | 2,787,994 | 2,317,554 | 684,855 |
| Earlier full | 5,452,423 | 4,507,465 | 1,331,886 |
| Current full | 5,451,293 | 4,507,011 | 1,332,094 |
| Current full without fieldsets | 5,416,033 | 4,479,386 | 1,327,116 |
| Current full without controls | 5,396,446 | 4,465,469 | 1,317,895 |
| Current full without either | 5,361,415 | 4,437,834 | 1,312,652 |

The current full probe is 1,130 bytes smaller after linking,
454 bytes smaller after optimization and 208 bytes larger after
compression. Omitting both services from the current full host saves
89,878 linked bytes and 19,442 compressed bytes. These differences
include shared code and apply only to the measured host.

With only controls selected, the fieldset algorithm and box disappear
from the link map. With only fieldsets selected, control sizing and the
concrete inner editor disappear. Both trait names remain reachable through
the registry when neither package is selected.

## Next boundary

`layout_algo_list/src/registration.rs` allocates `ListLayoutEngine`
inside `Register`. The parent cannot select a replacement or omit it.
Trace object creation, `InlineNode` symbol widths, Block's outside-marker
offset and the resident editing query for `ListItemValue` through one
instance. Marker geometry and ordinal operations form an object service.
The parent formatting contexts own measurement and layout.
