# List items, marker geometry and ordinals in LayoutEngine

The host selects one list object service through [LayoutOptions.list](../../../crates/layout/README.md#list-items-and-markers).
The earlier revision is `134cdd57e`. It always built the default implementation
inside `layout_algo_list::registration::Register`. An embedder can now pass
an `Arc<dyn IListLayoutEngine>`, accept the default, or supply `None` when
the document will have no list items. Manual assembly uses
`layout::registry::RegisterList(&mut registry, service)`.

## Assembly and ownership

| Role | Previous location | Current location under `crates/layout/` |
|---|---|---|
| Choose the default | Fixed call in the facade | [layout/src/lib.rs](../../../crates/layout/layout/src/lib.rs) selects `ListLayoutEngine` in the options default |
| Retain the supplied instance | The factory created its own service | [list_markers/src/engine.rs](../../../crates/layout/list_markers/src/engine.rs) installs that instance in `registry.objects.list` |
| Create block and inline items | `layout_algo_list/src/layout_{inline_,}list_item.rs` | Private `list_markers/src/item.rs` and `inline_item.rs` |
| Own the two marker objects | `layout_inside_list_marker.rs`, `layout_outside_list_marker.rs` | Private `inside.rs`, `outside.rs` |
| Align and place an outside marker | Private functions in `block_flow/src/marker.rs` | [placement.rs](../../../crates/layout/list_markers/src/placement.rs) through the marker object's list service |
| Generate text and measure symbols | DOM and the old list package | Private [marker.rs](../../../crates/layout/list_markers/src/marker.rs) and [ordinal.rs](../../../crates/layout/list_markers/src/ordinal.rs) |
| Set logical margins during style resolution | Default and author marker styles had separate paths | Shared [layout_style/src/style/list_marker.rs](../../../crates/layout/layout_style/src/style/list_marker.rs) |
| Invalidate ordinals | Missed by base insertion and removal | [layout_base/src/block_virtual_dispatch.rs](../../../crates/layout/layout_base/src/block_virtual_dispatch.rs) calls the service while the item still belongs to the tree |
| Expose a symbol to Paint | The painter inferred a rectangle from a glyph run | [fragment_tree.rs](../../../crates/layout/layout_base/src/layout_fragment_package/fragment_tree.rs) borrows the resident item and returns the service's rectangle |

The default dependency edge is `layout → list_markers → layout_base`.
The host passes the assembled registry to `LayoutEngine::new`. The base
retains one list service for its objects. The optional service has no
algorithm slot. Block and Inline still own Measure and Layout. They ask
for symbol width, marker text and outside placement through the object's
factory set. The same object service answers editing queries. Access to
a missing service reports `UnsupportedLayout` on demand.

## Updating a host

* A complete `LayoutOptions` literal needs the new `list` field.
  A literal using `..Default::default()` already selects the standard service.
* Implement `IListLayoutEngine::StyleDidChange` for both list item classes.
  A wrapper using the default constructors can delegate to
  `ListLayoutEngine.StyleDidChange(item, difference, old_style, new_style, context)`.
  This call includes the base object's style update. The engine receives
  the item while the old and new computed styles are available.
* Handle `UpdateFromElement(node)` on a retained HTML list item or
  ordered list and when attaching an item with an explicit value.
  An attribute edit can leave the computed style,
  marker fragment and all layout object identities unchanged.
* Add `OutsideMarkerBaseline` and `PositionOutsideMarker` to host services.
  The [test decorator](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/list.rs)
  changes the baseline before delegating placement. The facade exposes
  the two cases of `OutsideMarkerPlacement` through `layout::registry`.
* Implement `MarkerText` for an attached item. The default engine requests it
  through the selected service when resolving a pending text fragment.
  The facade exports `LiveNode` through `layout::registry` for the borrowed
  node argument. Only the duration of the call is covered by that borrow.
* `ComputedStyle::MarkerShouldBeInside()` now reads its own display and
  list style position. The element and marker style arguments were unused
  by the referenced Chromium implementation.
* Tracing uses the `list_markers.` prefix. DevTools attributes each
  event to the package, including the query that Paint makes during
  symbol drawing.

## Chromium call paths

References below use `third_party/blink/renderer/core/` at
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

1. `layout/layout_object.cc:390–414,466–474` selects the list item's
   object class. `style/computed_style.cc:2794–2804` checks whether
   the marker belongs inside. Both DOM's default marker and Style's
   cascaded pseudo-element now call the same adjustment from
   `css/resolver/style_adjuster.cc:489–525`. The two logical margins
   follow the marker's writing direction.
2. `layout/list/list_marker.cc:147–215,267–335` describes text generation
   and the single text child. DOM attaches an empty generated fragment.
   The supplied service fills it during layout. An extra anonymous suffix box used to repeat the
   marker margins when the style correction was applied. With an injected
   13 px disc and a 16 px font the doubled margins gave 43 px. The single
   child produces the expected −1 + 13 + 16 = 28 px. Author content and
   marker images still use their own attachment paths.
3. `layout/block_node.cc:825,946`, `layout/inline/inline_node.cc:1621`
   and `layout/list/unpositioned_list_marker.cc:33` call into list code
   during block and inline work. The width, margins and symbol rectangle
   follow `layout/list/list_marker.cc:345–460`. The rectangle uses the
   primary font ascent and the line writing mode. Paint translates it
   to the fragment origin and snaps its edges once, following
   `paint/text_fragment_painter.cc:288–330`.
4. `layout/list/layout_list_item.cc:14–38,79–104` and
   `layout/list/layout_inline_list_item.cc:33–41` notify insertion and
   removal after the base action. Each item keeps its own ordinal. The
   invalidation walk skips nested lists and follows ordinal order,
   including reversed lists. The next editing query reads the live item
   under a document lease. See `html/list_item_ordinal.cc:117–145,207–321,440–477`
   and `editing/commands/break_blockquote_command.cc:51–62`.
5. `layout/list/layout_list_item.cc:40–62` and
   `layout/list/layout_inline_list_item.cc:55–80` update marker content
   after the respective base class handles a style change. For an inline
   item, a change in list style also schedules inline collection.

## Outside marker placement

A list item can establish a multicol formatting context. Its marker belongs
to the item across anonymous column boxes. The pending record lives on
the current fragment builder. The next fragment can claim the marker only
if its incoming break token carries `HasUnpositionedListMarker`. Whole-line
markers use the normal child path.

1. Block and Multicol both prepare an
   [UnpositionedListMarker](../../../crates/layout/layout_base/src/internal/unpositioned_list_marker.rs).
   The record borrows the list service from its own marker object. That
   service chooses the first usable baseline. See Blink
   `layout/list/unpositioned_list_marker.cc:55–79`.
2. The marker's block node uses `LayoutAtomicInline` to get the first-line
   baseline. Block can resolve a pending BFC offset and retry the parent
   before inserting the result. The list service accounts for intruding
   floats and writes to either the line items or the container builder.
3. Multicol asks only the first column of a nonempty accepted line. A
   spanner gets a chance after its baseline propagates. The adjustment
   for a tall marker stays local because the columns have been positioned.
   If all attempts fail, attach the marker at the top after sizing and
   before finishing outer fragmentation. This follows
   `layout/column_layout_algorithm.cc:254–259,387,1233–1242,1433,1448–1493`.
4. `list_markers.PositionOutsideMarker` measures placement. The narrower
   `list_markers.OutsideMarkerInlineOffset` span measures the logical margin.

The supplied service returns UTF-8 marker text. The text fragment decodes
that string before Inline splits directional runs. Reading the same bytes
as Latin-1 turned U+2022 into three characters and gave an RTL disc twice
the requested width. The continuation test checks one 13 px symbol across
the outer columns with both single-column and multicol list items.

## Live marker text and display

The desktop application at `e03be21de` exposed two paths that skipped
part of the list service. First, the parser preserved a list of identifiers
for `display: inline list-item` but the style builder only applied the
single-identifier case. The [parser](../../../crates/style/style_parser/src/property_parser.rs)
and [style builder](../../../crates/style/resolve/style_builder/src/style_builder.rs)
now share the keyword validator from
`css/properties/longhands/longhands_custom.cc:3663–3683,3745–3780,3910–3974`.
The resulting display reaches the existing object factory. The two
flow-root list displays select block flows, while an inline list item
participates directly in its parent's inline context.

Second, the old attachment helper counted direct HTML children before
later items had layout objects. It counted hidden items and missed
changes to preceding siblings when a retained marker kept its text.
[DOM attachment](../../../crates/dom/dom/src/layout_mapping/persistent_tree_builder.rs)
now gives a default marker one anonymous text child. Inside and outside
markers both use the [inline object factory](../../../crates/layout/inline/inline_layout/src/objects.rs)
to create a `LayoutTextFragment`. Images and author-supplied content
retain their own attachment rules.

The first request from Block or from inline collection resolves the
marker through the item's installed `IListLayoutEngine::MarkerText`.
Block and inline items both own a lazy `ListItemOrdinal`. The default
marker and the editing query read the same resident ordinal for a block
item. A retained attribute update reaches the selected list service
from [UpdateFromElement](../../../crates/layout/layout_base/src/internal/layout_object_builder/layout_invalidation_node_input.rs).
The element borrows the current document for the duration of that call.
Changing an ordered list's start or direction invalidates its own items.
Changes to an explicit value affect following items in DOM order.
An item inserted with an explicit value also propagates that value
in DOM order. Insertion and removal themselves follow ordinal order.
In a reversed list the structural walk visits earlier items, even when
the list has a start attribute. See `html/html_li_element.cc:118–148`
and `html/list_item_ordinal.cc:281–357,440–477`. Updating the text
fragment resets its source range as in
`layout/layout_text_fragment.cc:99–118`. A clean query reuses the
resolved marker. No new algorithm slot or crate is involved.

### Author counter styles

The [descriptor parser](../../../crates/style/style_parser/src/property_parser/counter_style.rs)
consumes the stylesheet token stream. It shares name validation and case
folding with `list-style-type`. The
[typed rule](../../../crates/style/style_sheets/src/style_rule_counter_style.rs)
owns the descriptor property set. The sheet's existing `RuleSet` traversal
selects active rules, including media conditions and cascade layers.

The resolver's [CounterStyleMap](../../../crates/style/resolve/resolver/src/style_resolver/match_rules/counter_style_map.rs)
belongs to one active author collection. It admits definitions with valid
symbols and compares layer order before replacing an earlier definition.
A direct declaration looks in the [declaring tree](layout-document-counters.md#which-tree-defines-the-style)
and then its ancestor scopes. Inheritance retains the parent's binding.
The map roots the selected
`CounterStyle` and `ListStyleTypeData` traces the same value. Overridable
names stay out of the matched properties cache.

Each active scope builds its map after resolving the nearest ancestor
that contains counter definitions. The map is reused while both its local
collection and the ancestor map remain current. A sheet in a shadow root can
keep its own rules while a replacement document sheet changes their targets.

| Operation | Owner | Behavior |
|---|---|---|
| Choose a definition | `CounterStyleMap::Build` | Apply layer and source order. Reject an `extends` definition with its own symbols. |
| Resolve `extends` | `ResolveExtendsFor` | Walk pending names until reaching a known system. Each cycle member extends decimal separately. Walk the remaining chain backward. |
| Apply explicit descriptors | `StyleRuleCounterStyle::Extend` | Share the base alphabet. An omitted range is inherited. Explicit `range: auto` restores the system default. |
| Bind `fallback` | `ResolveFallbacks` | Resolve the inherited name in the extending rule's scope. Trace the target from the computed style, including cycles. |
| Format an ordinal | `CounterStyle::GenerateRepresentation` | Try each style until the ordinal is representable. Missing targets and cycles use decimal. Keep the original marker's prefix and suffix. |

Replacing just a rule can change the marker's advance. The
[rule change pass](../../../crates/style/invalidation/rule_changes/src/engine.rs)
starts with the changed names and follows reverse `extends` and `fallback`
edges from both sheet generations. This reaches consumers of a removed rule
and of a previously unknown name. Replacing a binding changes the computed list type even if its name
is unchanged. The selected list service regenerates the marker from the
attached item's ordinal. A cyclic author style also needs that ordinal.
The inline engine measures the resulting text with its ordinary font and
line breaking path.

[CounterStyle](../../../crates/layout/layout_style/src/style/counter_style.rs)
handles string and identifier symbols for cyclic, fixed, symbolic, numeric,
alphabetic and additive numbering. Padding counts grapheme clusters.
[Page margin counters](layout-page-counters.md#author-counter-styles)
and [document pseudo-elements](layout-document-counters.md) use the same
computed maps and omit marker affixes. Markers retain their declaration's
tree even when the item belongs to a different tree.

The relevant Blink sources are `core/css/parser/at_rule_counter_style_descriptor_parser.cc`
lines 19–357, `core/css/counter_style_map.cc` lines 70–195 and 254–348,
`core/css/counter_style.cc` lines 124–225 and 751–1086, and
`core/layout/list/list_marker.cc` lines 159–215.

The Linux dev comparison used the repository Roboto Regular and Chromium
156 at device scale 1. The baseline executable came from `30db6411d`,
before the integration merge `ad9a800f3`. Each page retained the same DOM
during edits. Both Chromium runs produced identical reference frames.

| Author rule cases | States | Matching rectangles before | Matching rectangles after | Differing RGB pixels before | Differing RGB pixels after |
|---|---:|---:|---:|---:|---:|
| Four systems, media, case and replacement | 9 | 0/108 | 108/108 | 27,675 | 0 |
| Additive, symbolic, ranges, padding, layer order and invalid rules | 9 | 12/108 | 108/108 | 27,698 | 0 |
| Sibling shadow scopes, inherited types and ancestor lookup | 4 | 0/48 | 48/48 | 17,481 | 0 |

The resolver regression `list_marker_uses_the_active_counter_style_and_retains_its_affixes_on_fallback`
checks a multi-character symbol, the out-of-range representation, and a
negative value. Wasm size and release performance were not measured.

### Counter style reference comparison

The reference tests used the same Linux settings as above. The baseline
was the first author-style build, `c83e9e011`, before its rebase to
`c2e496b81`. Chromium produced the same geometry and pixels in both runs.
Each of the 28 states had a pixel difference before the change. All 28
matched afterward.

| Definitions and mutations | States | Rectangles before | Rectangles after | Differing RGB pixels before | Differing RGB pixels after |
|---|---:|---:|---:|---:|---:|
| Forward references, inherited fallback, range reset, replacement | 8 | 9/96 | 96/96 | 35,281 | 0 |
| Missing targets, cyclic inheritance and conditional fallback | 8 | 21/96 | 96/96 | 24,569 | 0 |
| Predefined alphabets, decimal padding and Roman fallback | 8 | 0/96 | 96/96 | 27,047 | 0 |
| Shadow-local fallback and document ancestor replacement | 4 | 0/48 | 48/48 | 25,939 | 0 |

The resolver regression
`list_marker_counter_references_survive_collection_and_stop_at_cycles`
drops the heap scope and forces collection. The computed list type still
reaches both fallback targets. Ordinals 2 and 3 select different targets.
Ordinal 4 exhausts the cycle and uses decimal.

### Dynamic list comparison

Linux dev builds using the same toolchain and repository Roboto Regular
compared three pages against Chromium 156 at device scale 1. Each
mutation ran in the existing document. The reference geometry and RGB
screenshots were identical between the two runs. A sample includes the
child rectangle, or the computed display and child geometry on the
display page. Each screenshot covers the whole viewport.

| Page | Samples matching at `e03be21de` | Matching now | Matching frames before → after | Differing pixels before → after |
|---|---:|---:|---:|---:|
| Start, value, direction, marker style and visibility | 112/216 | 216/216 | 1 → 18 of 18 | 22,240 → 0 |
| Compound and invalid displays, switching block and inline | 37/68 | 68/68 | 1 → 4 of 4 | 7,714 → 0 |
| Nested lists, hidden items, reversed starts and author content | 118/144 | 144/144 | 1 → 12 of 12 | 5,753 → 0 |

A separate 11-state page changed explicit values while items were hidden
and then showed the items again. This isolated the direction of the
invalidation walk. Invalidating both directions on a structural change
matched 119 of 132 rectangles and six screenshots. Following ordinal
order for structural changes and DOM order for explicit values matched
all 132 rectangles and all eleven screenshots.

The two Page tests for the supplied list service and four existing page
quote tests passed. The list test changes a middle item to 8 on both
block and inline lists and observes the selected service produce
`8. ` and `9. `. These checks cover the Linux dev profile. The linked
sizes below are historical. This change has no new Wasm or release
measurements.

## Replacement through Page

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/list.rs)
drops the registry before parsing. The supplied service returns a 13 px
symbol and adds 40 to the editing value. The test checks geometry, creation,
text generation, updates, symbol measurement and outside placement.
An unchanged frame makes no new calls to those operations. With a middle
item toggled between hidden and visible the editing values change from
49 to 50 and back for a list starting at 8, then from 42 to 43 and back
on a replacement document with reversed numbering. An ordinary span has
no ordinal. The service stays alive across both documents and releases
the engine's reference on Page destruction.

A separate native host checked default selection, explicit omission,
injection and manual registration. Registering the service by itself
left control, Block and Inline slots empty. A host with list support
disabled still retained the default algorithms. The release checks use
the allocation identity and reference count of the supplied instance.

## Chromium comparison

The reference browser was Debian Chromium 156.0.8078.79. The comparison
used a 320 × 200 CSS pixel viewport at device scale 1 and scroll origin
(0, 0). A loopback server served the same HTML to Chromium and Rechrom.
The two documents at each font setting use 46 px and 78 px children.
The wider document also sets the second item's `::marker` color.
The four states are initial attachment, increasing the width of the first
child by 24 px, moving its marker inside and moving the second marker
outside. Each frame records the two items, two children and a sibling
rectangle plus a full PNG via CDP. Both documents run with system
sans-serif and again with the repository's Roboto Regular embedded in CSS.

All 80 current rectangles match Chromium. The earlier inside child
started at x = 43 instead of 58. Each comparison with two inside markers
exposed the same 15 px error twice. Both revisions used identical reference
images for all 16 states.

| Font in CSS | States | Earlier differing pixels per frame | Current differing pixels per frame |
|---|---:|---|---|
| sans-serif | 8 | 414 with one inside marker, 768 with two | 54 with one, 48 with two |
| Embedded Roboto | 8 | 360 with one inside marker, 720 with two | 0 for all eight |

Across the 16 images the difference fell from 7,620 pixels to 420.
The remaining pixels are confined to the discs in the sans-serif cases.
In the initial system-font frame the first nonwhite pixels of the outside
and inside discs start at (19, 17) and (36, 41) in both Rechrom binaries.
Chromium starts at (20, 18) and (36, 42). With the same embedded font
the raster output agrees. The underlying font selection and ascent for
generic sans-serif still need independent verification. This comparison
does not cover vertical text, disclosure triangles or inline list-item
display.

The Layout trace recorded 32 `list_markers.CreateObject` calls,
16 `MarkerText`, 24 `UpdateMarkerText`, 20 `MeasureSymbol`,
14 `PositionOutsideMarker` and 20 `RelativeSymbolMarkerRect`.
The rectangle calls come from Paint through the resident fragment.

## Focused checks

`cargo check --locked -p browser --lib` and
`cargo build --locked --profile iteration -p rechrom_app` passed.
The following checks passed 69 tests in total. The counts include the
list package's documentation example. They exclude the temporary
dependency experiments and probe programs.

| Target | Passed | Coverage |
|---|---:|---|
| `browser --lib` | 51 | `layout_output_tests::` and installed performance owners |
| `list_markers` | 1 | Manual registration and release example |
| `layout` | 3 | External dependency boundary, package module trees and link-time pairing |
| `layout_base` | 3 | Package contracts with `translation_in_progress` |
| `crate_ladder` | 5 | Layout doors, folder structure, dependencies, tiers and constraint space |
| `browser --test text_controls` | 1 | Backspace in a contenteditable list item |
| `style --lib` | 4 | Image load, list style and position, author marker and nested generated marker |
| `browser_app --features cdp-diagnostics --lib` | 1 | Attribution of Layout package events and self time |

In a temporary copy of Layout the ladder accepted the ordinary tree.
Adding a direct dependency between `list_markers` and `layout_algo_inline`
failed in both directions. Both packages depend on shared contracts in
`layout_base`. The test selections and build commands can be reproduced
with a stable Rust toolchain at 1.98.0 and `RUSTC_BOOTSTRAP=1`.

```sh
cargo test --locked -p browser --lib -- layout_output_tests:: installed_layout_packages_keep_their_performance_owner --test-threads=1
cargo test --locked -p list_markers --no-fail-fast
cargo test --locked -p layout --test dependency_boundary --test source_layout -- layout_module_trees_stay_inside_their_package layout_packages_do_not_pair_symbols_at_link_time only_the_facade_depends_on_layout_internals
cargo test --locked -p layout_base --features translation_in_progress --test package_contracts
cargo test --locked -p crate_ladder --test ladder -- layout_three_doors folders_are_groups_or_leaf_crates every_crate_has_a_tier_and_the_table_is_a_ladder dependencies_follow_the_ladder constraint_space_is_layout_internal
cargo test --locked -p browser --test text_controls -- backspace_in_contenteditable_list_item_reads_list_marker_offsets --test-threads=1
cargo test --locked -p style --lib -- list_marker_image_projects_selected_intrinsic_size_and_rebuilds_after_load list_style_none_and_position_cross_the_layout_boundary production_marker_pseudo_owns_cascade_cache_and_content nested_generated_marker_owns_originating_pseudo_cascade_and_invalidation --test-threads=1
cargo test --locked -p browser_app --features cdp-diagnostics --lib -- layout_package_prefix_owns_stage_and_self_time_statistics
```

## Wasm footprint

Each row measures one linked module, in bytes. Both revisions use
Rust 1.98.0, `wasm32-wasip1-threads`, tail calls, opt-level 1, 16 codegen
units, LTO off and panic abort. Binaryen 125 ran `wasm-opt --all-features
-Oz --strip-debug --strip-producers`. The last column is Brotli quality
11 applied to that optimized module.

| Host | Stripped | Optimized | Brotli |
|---|---:|---:|---:|
| Earlier base | 1,330,258 | 1,042,998 | 338,348 |
| Current base | 1,331,954 | 1,043,990 | 338,872 |
| Earlier minimal | 2,787,994 | 2,317,554 | 684,855 |
| Current minimal | 2,789,189 | 2,318,753 | 685,652 |
| Earlier full | 5,451,293 | 4,507,011 | 1,332,094 |
| Current full | 5,456,662 | 4,512,132 | 1,333,709 |
| Current full without lists | 5,439,429 | 4,498,501 | 1,330,972 |

The base takes a caller-supplied registry and is measured for size only.
The minimal host selects Block, Inline and PrePaint. Full hosts include
SVG text and path services, geometry, grid, flex, table, replaced content,
controls, fieldsets, publication and queries. Node 24 created and destroyed
each of the five self-contained variants twice. All seven link maps retain
14 distinct `ILayoutEngine` entries. Only the full hosts with lists retain
the concrete list item, inside marker and ordinal implementations. The
omitted build keeps a single registration entry from the list package.

The full configuration grew by 5,369 stripped bytes, 5,121 optimized
bytes and 1,615 compressed bytes relative to the earlier full build.
Omitting lists from the new full configuration saves 17,233 stripped
bytes, 13,631 optimized bytes and 2,737 compressed bytes. These figures
include transitive dependencies and measure the linked Layout probe.
They do not establish browser download size or release performance.

## Next boundary

The float registration in [layout_algo_float/src/registration.rs](../../../crates/layout/layout_algo_float/src/registration.rs)
still creates its own implementation. Trace float width, placement and
shape updates together before deciding where the object service belongs.
Keep Block and Inline responsible for their formatting passes.
