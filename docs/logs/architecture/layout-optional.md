# Supplying MathML and Grid Lanes to Layout

A host can select either block family independently and have the same
engine construct its objects, measure their intrinsic widths and lay
them out. Both default to absent. See the
[host example](../../../crates/layout/README.md#host-supplied-grid-lanes-and-mathml)
and the [page test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/optional.rs).

## What the registry was missing

At `d57a37c4c`, each family had an algorithm slot and an unrelated
factory slot. Even a host that filled both slots could not select the
algorithm through a real block. The virtual predicates for both classes
always returned false. The MathML root query led to an untranslated symbol.

Blink at `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` creates the concrete
blocks in `core/layout/layout_object.cc:444-450` and their anonymous
counterparts in `layout_block.cc:581-612`. Both inherit LayoutBlock
(`grid_lanes/layout_grid_lanes.h`, `mathml/layout_mathml_block.h`).
The shared selector in `block_node.cc:112-175` identifies the family
for measurement and layout. Blink's MathML selector also distinguishes
specialized math algorithms within that family.

## Ownership and dispatch

Paths below are relative to `crates/layout`. The table distinguishes
the assembly change from physical package ownership.

| Design | Current Cargo package and source | Destination |
|---|---|---|
| Host-facing assembly | `layout/src/lib.rs` | Keep both independent options and registration helpers here |
| Shared contracts and lifetime | `layout_base/src/layout_registry.rs`, `src/internal/layout_algorithm_set.rs`, `src/internal/layout_object_factory_set.rs` | Keep the typed interfaces and paired views in the base |
| Shared tree and virtual calls | `layout_base/src/block_virtual_dispatch.rs`, `src/internal/layout_object.rs`, `src/internal/layout_box.rs` | Preserve block inheritance and distinct runtime identities |
| Private creation paths in `layout_base/src/internal` | `boundary/layout_boundary/layout_invalidation_layout_object_factory.rs`, `layout_block/layout_algo_block_layout_block.rs` | Check factory results at both entry points |
| Private selector in `layout_base/src/internal` | `block_node/layout_algo_block_block_node.rs` | Keep one selector for the two algorithm calls |
| Replaceable implementations | The host supplies the concrete engines. The browser fixture lives outside production Layout. | Add leaf crates when the implementations exist. No source packages moved here. |

`LayoutOptions.mathml` and `LayoutOptions.grid_lanes` take an optional
`Arc` each. Manual hosts use `RegisterMathML` and `RegisterGridLanes`.
The two interfaces require both constructors through
`IAnonymousLayoutObjectFactory`. A manually assembled registry must
provide both views of the same instance or omit both. `LayoutEngine::new`
checks this before layout. The view retains the selected instances
after the host drops its temporary registry.

The element factory borrows the DOM node and style during attachment.
An anonymous block uses its parent's document registry. Each result must
carry the expected class. This also applies to Flex and ordinary Grid.
A selected but missing family reports `UnsupportedLayout`. A factory
returning a different class violates the host contract.

`BlockNode` borrows the engine through the block's owning view. Its
`Measure` returns a `MinMaxSizesResult` and its `Layout` returns a
`LayoutResult` for the supplied constraints. Grid Lanes is distinct
from ordinary Grid even for anonymous wrappers. Math roots require a
MathML namespace and a math tag. The MathML block also follows Blink's
child checks, mspace rule and monolithic fragmentation behavior.

The fragment's math metrics come from its document after layout.
Grid's recursive calls in `grid_layout/src/builder.rs` still pass the
opaque subtree and item requests defined in `grid_layout/src/lanes.rs`.
There is no process-wide callback or reverse dependency on a concrete
host implementation.

## Checks and limits

* With the experimental CSS gate closed, an author declaration of
  `display:grid-lanes` yielded zero factory, measure and layout calls.
  This agrees with `core/css/properties/longhands/longhands_custom.cc:3624-3643`.
  The fixture supplies the computed display at the document style
  boundary after style resolution. MathML uses a real math element.
* On a page with both families the injected engines set the max-content
  widths to 43 px for Grid Lanes and 61 px for MathML. Both received
  all three calls. The test uses ordinary block flow to produce the
  empty fragments. A clean update reused the results. The published math
  fragment returned the host's 20 px axis height after the pass.
* Anonymous inline Grid Lanes normalized to Grid Lanes. Anonymous block
  math was not a math root. Both used the original document's factories.
  The test destroys its unattached blocks before collection. Dropping
  the page released both engine instances.
* The negative tests cover a missing algorithm, two different instances
  and typed failures when requesting either uninstalled family. Ordinary
  Grid still works with both omitted.

These checks exercise the registration and dispatch boundary. The
repository still has no built-in MathML or Grid Lanes algorithm package.
Specialized math layout, under/over invalidation, Grid Lanes placement
and its invalidation, reversed overflow and recursive subgrid operations
need separate implementation and execution checks.

## Author CSS at the layout boundary

A follow-up against `6aaac3ee5` found a second route into optional
layout. The legacy display range included `inline-grid-lanes` between
`inline-grid` and `-webkit-box`. A default host could receive a request
for an engine it had never installed. Blink checks the experimental
feature for this keyword in `IsDisplayLegacy` before accepting that
range. The [display parser](../../../crates/style/style_parser/src/property_parser.rs)
now excludes the keyword with the gate closed.

The original [Style test](../../../crates/style/style/tests/grid_lanes.rs)
expected a property diagnostic during the document update. On the
unmodified upstream checkout the diagnostics list was empty. The
parser had already rejected the experimental property. The test now
checks the property and typed error at the parser, then checks the
resulting display and ordinary track values after the document update.
Before the fix, the additional legacy declaration changed an inline
grid's computed display to `kInlineGridLanes`. The valid fallback must
remain `kInlineGrid`. Both other Grid Lanes spellings must likewise
leave their preceding block display intact.

## Linked hosts

The baseline is `d57a37c4c`. The second build includes this change on
that baseline. The comparison uses rustc 1.98.0, `wasm32-wasip1-threads`,
tail calls, release opt-level 1, 16 codegen units, LTO off and abort
on panic. The standalone owner exposes all 13 `ILayoutEngine` entries
in each map. The last two columns use Binaryen 125 `-Oz` and Node
24.22.3 Brotli quality 11. All counts are bytes.

| Selection | Stripped before → after | Optimized before → after | Brotli before → after |
|---|---:|---:|---:|
| Supplied registry | 1,335,778 → 1,338,234 | 1,047,835 → 1,051,818 | 339,773 → 341,014 |
| Block, Inline and PrePaint | 2,802,740 → 2,805,264 | 2,332,917 → 2,334,395 | 688,841 → 689,317 |
| Full including SVG | 5,468,580 → 5,472,035 | 4,524,393 → 4,526,980 | 1,338,053 → 1,338,099 |
| Supplied Inline | 4,882,113 → 4,885,950 | 4,032,417 → 4,034,931 | 1,209,498 → 1,211,019 |
| Full with two supplied block engines | 5,472,083 | 4,527,028 | 1,337,567 |

The full default host grew by 2,587 optimized bytes and 46 compressed
bytes. Both new registration helpers are retained by the full registry
builder. The minimal and supplied-registry maps omit those helpers and
the ordinary Grid archive. Both trait types remain visible in shared
code. Supplying the two external engines adds 48 optimized bytes over
the new full host. Compression happens to yield a smaller stream. The
external engines' code is outside that measurement. Only the minimal
and full default modules were constructed and destroyed twice in Node.
The other selections measure linkage only.

## Native control

Two `iteration` builds of `rechrom_app` (baseline and this change)
used the same HTTP fixture as headless Chromium 156.0.8078.79 at
320 × 200 and device scale factor 1. The control uses ordinary Grid
and Flex parents with max-content widths. Each child starts at 43 px,
grows to 61 px, switches parents' displays between Grid and Flex,
then uses Block before restoration. In each of the five states all
four client rectangles matched Chromium. `tools/pixel_diff.py` found
zero changed pixels in each comparison. These screenshots cover
regression risk to existing display types. They make no claim about
Grid Lanes or MathML rendering.
