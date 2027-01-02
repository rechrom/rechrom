# Supplying MathML and Grid Lanes to Layout

A host can select either block family independently and have the same
engine construct its objects, measure their intrinsic widths and lay
them out. Both default to absent. The layout facade also offers an
opt-in Grid Lanes engine for single-axis placement and a MathML engine for
rows, spaces, padded content, fractions, radicals, scripts, text tokens and operators. See the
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
| MathML implementation | [mathml_layout](../../../crates/layout/mathml_layout/src/lib.rs) | The facade exposes `registry::MathMLLayoutEngine`. The leaf depends on layout_base, layout_geometry, layout_style, style_values, foundation and font_engine. |
| Grid Lanes implementation | [grid_lanes_layout](../../../crates/layout/grid_lanes_layout/src/lib.rs) | The facade exposes `registry::GridLanesLayoutEngine`. The host can omit Grid independently. |
| Shared track operations | [grid_tracks](../../../crates/layout/grid_tracks/src/lib.rs) | The two grid algorithms share this package and own separate placement state. |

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
Grid owns recursive placement and sizing in `grid_layout/src/builder.rs`.
For a child inheriting a Grid Lanes axis, the selected Grid engine visits
descendants through `IGridLayoutEngine::VisitSubgridItems`. The visitor
receives the node, parent style, projected span and edge adjustments.
After placement resolves the span, the same instance receives
`grid.FinalizeSubgridConstraints(request)`. The Grid implementation can
supply its private layout subtree for the upcoming cache comparison.
The caller then uses the usual block layout entry.

## MathML algorithms

The host selects `LayoutOptions { mathml: Some(Arc::new(MathMLLayoutEngine)),
..Default::default() }` or passes the instance to `RegisterMathML`. The
stateless engine owns its named and anonymous constructors, both algorithm
entries, and the metrics that Table and Paint read from the fragment's
own view. The existing style resolver handles presentation attributes.
Each call borrows that style and creates one temporary algorithm. The
normal block cache and fragment tree retain the result.

| Selection | Measure | Layout |
|---|---|---|
| Ordinary text-only token | Use the selected Inline engine's intrinsic contributions, plus inline edges. | Place one line with its baseline at the ink ascent. Use ink ascent, descent and edges for the intrinsic height. |
| Stretchy or display-size operator | Reserve the widest variant or part for vertical stretch. Use the shaped advance for other operators. | Keep one Inline line at the origin. Align the chosen glyphs and publish their metrics and shape for Paint. |
| Empty or mixed token | Use the selected Block engine and original float input. | Delegate the same node, geometry and constraints to Block. |
| Space | Empty content and edges. The caller resolves CSS width. | Resolve the block size and baseline from the space style, including depth. |
| Padded content | Use the anonymous row's intrinsic width plus edges. CSS sizing handles the width hint. | Resolve ascent and descent independently. Apply the horizontal and vertical offsets only to the row. |
| Row | Sum in-flow contributions, margins and operator spaces. Clamp negative widths to zero. | Apply operator spaces in logical order and align children on the highest baseline. Center the display math root if space permits. |
| Fraction | Take the larger contribution from two in-flow children. | Center numerator and denominator independently. Use fraction shifts for a visible bar and stack shifts for a zero bar. Publish the fraction flag, baseline and child results. |
| Radical | Add the radicand, the widest possible root glyph and the degree with its kerning. | Stretch the glyph over the radicand, align the degree and publish the glyph and bar geometry. |
| Side scripts | Add the base width and the running maximum width of each pair with script spacing. | Align prescripts to the end of each column. Place the base, delimiter and postscripts. Shift lower postscripts by the base's italic correction. |
| Stacked limits | Take the widest in-flow contribution. | Stretch horizontal operators and center each margin box. Position the limits around the base baseline. |

The [selector](../../../crates/layout/mathml_layout/src/algorithm.rs) and
[child constraints](../../../crates/layout/mathml_layout/src/child.rs)
follow Blink `core/layout/block_node.cc:110-152` and
`core/layout/mathml/math_layout_utils.cc:20-94` at the revision above.
A fraction or indexed root with a different in-flow child count follows the row path.
Positioned children go to the fragment builder.
The geometry follows `math_space_layout_algorithm.cc:18-40`,
`math_row_layout_algorithm.cc:116-271` and
`math_fraction_layout_algorithm.cc:120-298`.

[Font metrics](../../../crates/layout/mathml_layout/src/metrics.rs)
come from the primary font's OpenType MATH table. Missing values use
the fallback from `math_layout_utils.h:48-71`,
`math_layout_utils.cc:161-192,268-299` and
`math_fraction_layout_algorithm.cc:16-116`. The layout pass and the
fraction painter use the same rule thickness and axis height.
Root layout and painting share the vertical gap and rule thickness.

### Padded content

Blink's `core/mathml/mathml_padded_element.cc:15-93` uses the same
anonymous row construction as a square root. The document's installed
MathML engine handles insertion. The row owns the children, including
positioned descendants. An empty element needs no row. The
[padded algorithm](../../../crates/layout/mathml_layout/src/padded.rs)
follows `core/layout/mathml/math_padded_layout_algorithm.cc:20-127`.
The outer baseline defaults to the row's first baseline or its block
size if absent. Height and depth can independently override the row
metrics. The signed vertical offset moves the content up for positive
values. The logical start offset is nonnegative.

The [DOM](../../../crates/dom/dom_node/src/persistent_document.rs)
records changed attribute keys on both writes and removals. It leaves
the height and depth of `mpadded` out of direct geometry updates.
Style owns length parsing and the width presentation hint. A change
to `lspace` or `voffset` triggers style resolution. The element reads
`height` and `depth` during resolution. Changing either attribute
alone does not request a local recalc in Blink. The
[style invalidator](../../../crates/style/invalidation/invalidator/src/relations.rs)
checks the retained selector dependencies and keeps normal invalidation
for attribute selectors, `attr()`, pseudo-element styles and batches
that include other attributes. Child layout continues to use the
previously resolved metrics until the next style resolution.

### Side scripts and stacked limits

The [script parser](../../../crates/layout/mathml_layout/src/scripts.rs)
groups the in-flow children once per algorithm call. `msub`, `msup`,
`munder` and `mover` take one script. `msubsup` and `munderover` take
two. An `mmultiscripts` base accepts complete pairs on either side
of at most one `mprescripts` delimiter. An explicit `none` occupies
a slot. Invalid input uses row layout. The parser and selector follow
`math_layout_utils.cc:96-140,226-235`.

The [stack algorithm](../../../crates/layout/mathml_layout/src/under_over.rs)
uses `math_under_over_layout_algorithm.cc:18-429`. A horizontal
stretch target comes from the widest non-stretching child. If all
children stretch, it measures them with a zero target, skipping a
base that inherits its constraint. Large operators, stretch stacks
and ordinary bars use different MATH constants. Accent attributes
affect the ordinary bar gaps.

In compact math, the embellished operator's `movablelimits` property
selects side placement. Category J supplies the default. The shared
block asks the document's installed engine
`NeedsLayoutOnMathStyleChange` after the base block style update.
The default trait method returns false. The bundled implementation
requests layout, intrinsic width recalculation and paint invalidation
for under/over elements (`layout_mathml_block.cc:32-45`).

Side placement follows `math_scripts_layout_algorithm.cc:24-501`.
The intrinsic pass carries the widest pair across columns. Placement
advances by each actual pair width. The layout pass reads italic
correction from the base result. All pairs share the largest shifts.
Each pair first raises the superscript within its limit and then
lowers the subscript if the gap is still too small.

### Square roots and indexed roots

The [block dispatch](../../../crates/layout/layout_base/src/block_virtual_dispatch.rs)
calls `IMathMLLayoutEngine::AddChild` through the parent's construction
table. A host that uses the default method keeps ordinary block insertion.
The [bundled engine](../../../crates/layout/mathml_layout/src/lib.rs)
creates one anonymous `block math` row for the first child of an
`msqrt`. Later insertions use that row and preserve the insertion point.
The row inherits its style and factory from the parent. The DOM stays
unchanged. See `core/mathml/mathml_radical_element.cc:15-27` and
`core/layout/mathml/layout_mathml_block_with_anonymous_mrow.cc:15-24`.

An `mroot` accepts the radicand and degree directly. Selection counts
in-flow children in both entries. Positioned children are registered
with the fragment builder during layout only. The
[radical algorithm](../../../crates/layout/mathml_layout/src/radical.rs)
uses the same child measurement, logical margins and baseline calculation
as fractions. The degree's trailing kern can reduce its contribution to
zero. Measure clamps the two intrinsic widths independently. Layout
applies that limit to the actual width and positions the degree relative
to the bottom of the radical.

The stretch target includes the radicand's outer height, the vertical
gap and the rule thickness. A tall degree may enlarge the fragment
without stretching the symbol. When the primary font has a square root
glyph, the fragment publishes its shape, the radicand's margins and the
symbol offset. MathMLPainter reads the first child for the bar and draws
the glyph while the children retain their own paint. See
`math_layout_utils.cc:142-223`, `math_radical_layout_algorithm.cc:18-238`
and `core/paint/mathml_painter.cc:102-161`.

### Token ownership

`mi`, `mn`, `mo`, `ms` and `mtext` are math block flows. Like
`core/mathml/mathml_token_element.cc:59-94` and
`core/layout/mathml/layout_mathml_block_flow.h:15-40`, they accept
inline children, create a formatting context and stay monolithic.
Anonymous math blocks keep their original class. The runtime tags
preserve the correct base prefix for insertion, removal, style changes
and destruction.

The [token selection](../../../crates/layout/mathml_layout/src/token.rs)
follows `core/layout/block_node.cc:133-142` and
`math_layout_utils.cc:237-243`. A text-only token needs an inline
child and character data only. Comments contribute no text. Both
entries fall back to the document's Block engine for an empty token
or an element child. The MathML package depends only on the algorithm
interfaces for this choice.

For an ordinary text-only token, `math_token_layout_algorithm.cc:23-109` measures
the actual inline items and queries the ink of the original text.
These can differ when `math-auto` transforms an identifier.
[PlainTextPainter](../../../crates/text/font_engine/src/plain_text_painter.rs)
accumulates the shaped runs' bounds with spacing and direction as in
`platform/fonts/plain_text_node.cc:417-488`. The primary font's
alphabetic baseline adjusts both ink extents. The Inline engine owns
the paragraph context, its selected line algorithm and the item
builder. The token adds one line and finalizes its fragment before
returning that context. This keeps the borrowed items alive through
fragment construction.

### Operator form, spacing and shaping

The [dictionary](../../../crates/layout/mathml_layout/src/dictionary.rs)
uses the MathML Core ranges and the two-character and special cases from
`platform/text/mathml_operator_dictionary.cc:14-226`. The
[operator resolver](../../../crates/layout/mathml_layout/src/operator.rs)
borrows the current token text and DOM element siblings. It uses an
explicit `form` if recognized. An inferred form can fall back to the
other forms in Blink's order. An explicit dictionary default stops the
search. See `core/mathml/mathml_operator_element.cc:23-52,136-224,291-309`.

The row uses **in-flow layout children** to locate the core operator.
An `mrow` can wrap the operator in space-like siblings. An `mfrac` can
inherit its numerator's operator. The outermost embellished operator
receives the space once. The math root always applies child spacing.
Both entries use the core operator's font size in units of 1/18 em and
resolve `lspace` and `rspace` against the dictionary values, clamping
negative results to zero. An ordinary token's own width remains the selected
Inline engine's result. See `core/layout/mathml/math_layout_utils.cc:301-425`
and `math_row_layout_algorithm.cc:31-54,149-181,233-271`.

The special shaping check follows `math_layout_utils.cc:245-266`. A
single code point with a primary glyph requires dedicated shaping if
stretchy or if it is a large operator in display style. The dictionary
supplies both flags and explicit Boolean attributes can override them.
Other text-only operators use the same token algorithm as identifiers.
The engine retains no extra dictionary state between layout passes.

### Stretch targets and operator glyphs

The row passes an inherited block or inline target to children with
the corresponding stretch direction. Without a target, a row containing
vertical stretch measures its other in-flow children in the measure cache
slot. Their greatest ascent and descent exclude margins. If every child
stretches vertically, the row measures them with a zero target. The
final pass uses the layout slot. See `math_row_layout_algorithm.cc:49-183`.

The [operator algorithm](../../../crates/layout/mathml_layout/src/stretch.rs)
follows `math_operator_layout_algorithm.cc:24-247` and
`math_layout_utils.cc:194-223`. Vertical stretch reserves enough width
for every candidate before the row knows its height. Layout applies
symmetry around the math axis and resolves percentage limits against
the base glyph's ink. A large operator in display style uses the font's
minimum display height. The fragment carries the adjusted baseline,
italic correction and `MathMLPaintInfo`. Paint skips the ordinary line
when it draws the operator, as in `core/paint/box_fragment_painter.cc:1014-1018`.

The [FontEngine shaper](../../../crates/text/font_engine/src/fonts/shaping/stretchy_operator_shaper.rs)
uses the primary font's directional glyph, then tries MATH variants in
order of the font's records. If none reaches the target it can assemble
parts, repeating each extender equally and respecting connector overlap.
If assembly is unavailable it keeps the last variant. See
`platform/fonts/simple_font_data.cc:264-285`,
`platform/fonts/opentype/open_type_math_support.cc:30,137-255` and
`platform/fonts/shaping/stretchy_operator_shaper.cc:24-208`.

The first stretch direction belongs to the DOM element. Editing its text
changes the dictionary properties but preserves that direction, even
across layout tree reconstruction. A clone computes its own direction.
`ElementRareData` stores the result and the MathML package classifies
the character. See `core/mathml/mathml_operator_element.cc:76-82,227-233`
and `platform/text/character.cc:365-386`.

### Math depth and font binding

[Style](../../../crates/style/resolve/style_builder/src/style_builder/font_core_application.rs)
resolves `font-size: math` from the parent's specified font size and the
two math depths. The winning declaration records a glyph-relative
dependency. The [font selector](../../../crates/style/style/src/css_font_selector.rs)
asks the selected `IFontMetricsEngine` for the parent font's two script
scales and queues pending queries on the same path as other font metrics.
The default [metrics engine](../../../crates/text/font_engine/src/engine/style.rs)
reads the primary font's OpenType MATH table. Absent scale data uses the
CSS factor of 0.71 per level. Decreasing depth inverts the scale. See
Blink `core/css/resolver/style_builder_converter.cc:844-898,960-975`.

Layout binds the resolved description. Reapplying the parent size at this
point used to overwrite author sizes and left computed style and geometry
out of sync after a `displaystyle` change.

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
* The opt-in engine has a separate page regression. It changes the
  fraction rule and the denominator width, hides and restores the
  denominator, checks the published fraction flag and thickness,
  checks compact and normal sizes with an explicit denominator font
  size, and confirms release after a clean update.

The host fixture measured dispatch only. The following checks exercise
the bundled implementation.

### Grid Lanes track sizing and placement

Blink at the pinned revision uses a single grid axis. The other axis
stacks children. The [engine](../../../crates/layout/grid_lanes_layout/src/lib.rs)
is an opt-in implementation of `IGridLanesLayoutEngine`. It creates named
and anonymous `LayoutBlock` objects with the Grid Lanes class. Each
`Measure` or `Layout` call creates a fresh algorithm. Running positions
and openings stay local to the pass. The completed result retains
the final tracks, repetition count and implicit start offset for
positioned descendants. Simplified layout retains the same heap edge.

| Operation | Owner and data flow |
|---|---|
| Choose the family | `layout/src/lib.rs` registers the host's Arc for the two factories and the algorithm. Both default slots for Grid Lanes stay empty. |
| Resolve lines and size tracks | `grid_tracks/src/{lines,names,ranges,sets,track_style,track_sizing,tracks}.rs` supplies shared line and sizing operations. |
| Collect and align items | `grid_tracks/src/{item,items,alignment,baselines}.rs` owns per-item geometry, stable order, alignment and track baselines. |
| Place a two-dimensional grid | `grid_layout/src/{algorithm,placement,positioned,builder,tree}.rs` retains the ordinary grid's placement, sizing tree and recursive calls. |
| Inherit parent tracks | `grid_tracks/src/subgrid.rs` maps geometry and baseline pairs into child order. |
| Map descendant spans back to the parent | `grid_layout/src/positions.rs` supplies the projection. `node.rs` applies it to placed Grid items. `lanes.rs` composes it while visiting nested subgrids for Grid Lanes. |
| Size a single track axis | `grid_lanes_layout/src/sizing.rs` resolves the repeat count, builds the track sets and decides when to repeat row sizing. Definite tracks need only the range boundaries of the virtual items. |
| Measure grouped children | `grid_lanes_layout/src/groups.rs` resolves the implicit start and groups the direct items and projected descendants. Each group owns one set of measurements from `grid_lanes_layout/src/contributions.rs` for all its candidate positions. |
| Apply minimums | `grid_tracks/src/contributions.rs` supplies child measurement, intrinsic minimum and clamping rules for both algorithms. The callback receives the original item index, the borrowed item and current track geometry. |
| Choose and place a span | `grid_lanes_layout/src/placement.rs` maintains an open end per track. `algorithm.rs` supplies child constraints and builds the fragment. `baselines.rs` uses each child's position in the stack for the first and last baselines of a column. |
| Reuse skipped space | `grid_lanes_layout/src/openings.rs` intersects available intervals across a span. It checks the expanded line positions from `grid_tracks/src/tracks.rs` before moving an item. |
| Align on the stacking axis | `grid_lanes_layout/src/alignment.rs` translates the stack and applies item alignment in the space that remains after placement. |
| Place gap rules | `grid_tracks/src/gaps.rs` computes track centers for both engines. `grid_lanes_layout/src/gaps.rs` uses the final lane occupants to locate cross gaps and block segments under spanning items. |
| Align on a track baseline | `grid_tracks/src/baselines.rs` stores group baselines and computes offsets for both engines. Grid Lanes collects a fresh table in `algorithm.rs` once the track sizes are known. |
| Determine scrollable bounds | The installed Flex and Grid Lanes engines return logical overflow sides. `grid_lanes_layout/src/geometry.rs` supplies the track area to the shared builder. |
| Read resolved track sizes | The selected engine borrows the final `LayoutResult`. `grid_tracks/src/tracks.rs` reads the requested size from the range and set geometry. |
| Position absolute and fixed children | `grid_lanes_layout/src/geometry.rs` selects the containing area and static edge. `grid_tracks/src/positioned.rs` resolves the lines for each participating axis. |
| Continue across columns or pages | `grid_lanes_layout/src/fragmentation.rs` retains placement, interrupted children and either the next row or a position per column group. `iteration.rs` orders the children in one attempt. The parent chooses the next fragmentainer. |

In `core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:91-179`, columns
get their intrinsic widths from the tracks. For rows both widths equal
the max-content inline stack. In `grid_lanes_running_positions.cc:124-236`,
a span starts at the maximum occupied position across its tracks. The
minimum of these maxima plus the resolved flow tolerance determines
the eligible starts. Search from the cursor in track order and wrap once.
Only ordinary automatic placement advances the cursor. The implementation reads
single-track ends directly and maintains a decreasing queue of maxima
for wider spans.

In `grid_lanes_running_positions.cc:167-228,362-712` and
`grid_lanes_layout_algorithm.cc:1379-1435,1530-1566`, dense placement
uses the child's outer size plus the stacking gap, clamped to zero.
The span must have the same used track size as the original. Explicit
items keep their original tracks. The search intersects the openings
across the span, including the unbounded end of a track when at least
one other opening is bounded. The Rust walk advances its lower bound
whenever an opening starts later. Earlier positions cannot satisfy that
track, so this yields the first common interval without recursion on
the span width. The flow tolerance applies to the earliest candidates.
The chosen path must precede the original placement in stacking position
or break a tie in track order. It preserves any free space above and below
the inserted item. The placement cursor stays put.

The ordinary path stores only running ends. Dense packing and explicit
stacking alignment also retain bounded openings and their preceding
items. Lines 238-319 of the running positions implementation and lines
1014-1209 of the layout algorithm use the smallest space immediately
following an item across all its tracks. A missing opening on one track
prevents the move. Explicit stretch lays out an auto-sized child again
with both dimensions fixed, preserving the grid-axis extent. Content
alignment moves the entire stack as one subject after baseline collection.

In `grid_lanes_node.cc:33-126` and `grid_lanes_layout_algorithm.cc:1830-1966`,
an explicit group contributes at one placement. An automatic group
contributes at all eligible starts. The sum of the automatic spans
limits coverage in an auto-fit repeat. A collapsed track carries the
maximum running position and contributes nothing to the stack size.
See `grid_lanes_running_positions.h:108-112` and
`grid_lanes_running_positions.cc:324-359`.

The pass borrows the direct collection so that measurements update the
original block-size dependency flags. It stores each projected descendant
beside its intrinsic and baseline margins, in the order supplied by Grid.
Only direct spans count toward the auto-fit limit. A group can include
both kinds of item. The group key combines the translated span and the
baseline-sharing group. First occurrence determines group order.

The shared algorithm in `grid/grid_track_sizing_algorithm.cc:801-1024`
visits non-flexible spans in increasing size, then the flexible spans.
Rechrom stably sorts the original indices. Both those visits and the
flexible expansion in lines 1113-1302 pass the original index back to
the caller. Grid Lanes uses it to look up a candidate's group within
this pass. The single-track probes in an intrinsic repeat have no group
and contribute zero. Ordinary Grid items carry no virtual contribution
pointer. The shared collection lends items without exposing heap handles.

Lines 1968-2307 and 2336-2431 of the layout algorithm separate the
measurements of the original children from per-span sizing. A child
contributes either its intrinsic inline sizes or a measured block size,
depending on writing mode and track direction. If the latter measurement
has no definite inline size, use the child's max-content size to constrain
the measurement. Preserve the percentage basis. The group keeps both
intrinsic minimums so that each span can use its own auto minimum, flex
and definite maximum rules. For rows, lines 2466-2556 preserve the first
intrinsic height and reuse the same repeat count when resolving the final
block size requires a second pass. The second pass retains the candidate
positions and recomputes group measurements against the new constraints.

Lines 2560-2579 and 2917-2977 collect final track baselines when any
item requests them. Measure and Layout both reach this step. The
placement loop at lines 1209-1392 and 1465-1594 lays out every in-flow
item because even a start-aligned child can affect the next assignment.
Dense packing finishes before the item contributes its baseline. The
second placement uses those spans with fresh running positions and
openings. Only this pass publishes children. The container's own first
and last baselines are accumulated separately.

In `core/layout/grid/grid_layout_utils.cc:102-237`, major and minor
groups use the first and last sets of a span respectively. The item's
baseline writing direction determines its margin and baseline, while
the container's writing direction determines its extent. The track
table used to measure virtual items has no role in the final offset.

For intrinsic auto-repeat, `grid_lanes_node.cc:318-342` estimates the
largest child span with a single repetition. The trial grid uses the
repeat count from `grid_lanes_layout_algorithm.cc:3070-3134`. All groups
slide across every possible start, including explicitly placed items.
Single-track virtual items with zero contributions make each growth
limit individually accessible. Lines 3020-3068 accumulate maxima by
track definition. The final pass computes the actual count from those
sizes, resolves placement again and enables auto-fit collapse.

Lines 1701-1776 and 3381-3426 of `grid_lanes_layout_algorithm.cc`
select the grid area only when the container establishes the relevant
absolute or fixed containing block. Otherwise the content box supplies
the static position. Fill reversal selects the far content edge on the
stacking axis. An automatic or out-of-range line preserves the padding
edge on that side. Positioned items never create implicit tracks.

The anchor evaluator (`anchor_evaluator_impl.cc:658-683`) applies the
same grid area before reducing the rectangle for `position-area`.
The installed engine reads its typed payload from the builder or the
last completed result. The layout base only dispatches to the selected
engine. Changes to positioned lines require layout of the containing
grid. Changes to self-alignment invalidate the parent, which supplied
the static position (`layout_box.cc:837-892`).

For visible rules, `grid_lanes_layout_algorithm.cc:382-419,604-642`
uses the final content box or the overflowing stack, whichever is
larger. Explicit content alignment limits the rule to the aligned
stack when there are children. The first item in forward order has
no preceding gutter. Each later item contributes one center per
occupied lane at its forward start minus half the stacking gap.
Fill reversal reflects those centers before applying content alignment.

In `grid_lanes_gap_accumulator.cc:19-314`, adjacent lanes can have
different item counts. The final layout pass records the span and
forward start once per item in placement order. Dense items use
forward position order with placement sequence breaking ties. The fragment's segment walker
merges both runs of centers and advances both occupants at a shared
intersection. Equal sequence numbers on both sides identify a spanner.
This also interrupts a rule under a transparent spanning child.

Three details follow the Chromium 156.0.8078.79 comparison browser.
Its `grid_lanes_gap_accumulator.cc:53-63,175-230,261-273` records
which neighboring lanes are empty, including in a container with no
children. `core/layout/gap/gap_geometry.cc:164-275` and
`core/paint/gap_decorations_painter.cc:318-422` restart width, color
and style lists for each lane. Automatic repetition uses that lane's
gap count. Track reversal mirrors the main sequence and fill reversal
mirrors the sequence inside each lane. Flex uses a single sequence
across its lines. In `core/paint/box_fragment_painter.cc:1589-1606`,
the rules use the scrolling contents clip even when the background
of an `overflow: hidden` box paints in border-box space.

The rule declarations follow Blink
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.
The [parser](../../../crates/style/style_parser/src/property_parser/column_rule_parser.rs)
uses the same count for each longhand in a repeated shorthand segment
(`core/css/properties/css_parsing_utils.cc:5870-5985,7901-8069,8209-8266`).
At most one segment in a list may use `auto`. The
[style builder](../../../crates/style/resolve/style_builder/src/style_builder/column_rule_application.rs)
resolves each pattern once and stores a count or `auto` in a
`ValueRepeater` (`core/css/resolver/style_builder_converter.cc:2585-2692`).
The list iterator and indexed accessor reserve space for fixed patterns
on both sides before assigning any remaining gaps to `auto`.
Neither allocates an entry per repetition.

Computed shorthand readback follows
`core/css/properties/computed_style_utils.cc:4245-4354,4671-4694`.
Within a single axis, the three lists must have matching segments,
counts and pattern lengths. Across axes, `CSSRepeatValue::Equals`
compares count identity (`core/css/css_repeat_value.cc:48-50`).
The numeric cache shares integers through 255
(`core/css/css_value_pool.h:61`). The
[row rule tests](../../../crates/style/style/tests/row_rule.rs)
cover both sides of this boundary.

The current scope includes definite, intrinsic and flexible tracks,
integer repetition, auto-fill and auto-fit, order, named and negative
lines, spans, margins, dense packing, stacking-axis alignment,
track baseline alignment, reversed directions, gap decorations and
block fragmentation. An unresolved intrinsic track outside an automatic
repeat still reports `UnsupportedLayout`.

#### Direct items and projected descendants

Blink's `core/layout/grid/grid_node.cc:72-136` separates positioned children
and stably sorts the direct items by CSS order before resolving placement.
Each direct item receives one entry from the placement cache. In
`grid_item.h:487-533` and `grid_item.cc:465-478` the collection keeps that
prefix intact when it appends projected descendants.

The shared [collection](../../../crates/layout/grid_tracks/src/items.rs)
allocates each item on the layout heap. The Grid tree builder projects a
fresh child collection into the parent's axes and transfers its traced
members to the end of the parent collection. A scan by index visits newly
appended subgrids too. Each later pass borrows the range it needs.

| Pass in `grid_layout_algorithm.cc` | Borrowed range | Reason |
|---|---|---|
| Track coverage and baseline collection (823, 964) | Direct items and projections | Descendants contribute to an inherited axis. |
| Placement, fragmentation and row adjustment (1772, 2033, 2263) | Direct items | Keep positions and break tokens paired with the originating boxes. |
| Reading flow (2628–2684) | Direct items | Sort a separate list of references without changing placement order. |

Intrinsic measurement borrows one item across the minimum, maximum and
subgrid callbacks. The measurement records whether the block constraint
affected the result. The caller merges this flag into the item after the
callbacks return, preserving any dependency found on an earlier pass.

The ordering comparison used 4, 20, 21 and 33 direct items in each
engine, covering both paths of the shared stable sort. It changed CSS
order, moved a DOM sibling, hid and restored an item, then reset the
original order. Four additional cases changed order and width inside one
or two levels of subgrid. All twelve returned to their initial rectangles
and pixels.

Reading flow also has a non-visual result. On three ordinary Grid pages
(plain, nested subgrid and RTL), a Page probe read `ReadingFlowNodes()`
under a document lease, released the lease and dispatched Tab key pairs.
All 21 focus sequences matched Chromium 156. Each visit started just
before the grid, traversed five items and reached the following element.
The 18 custom lists agreed with the visited items. The three `normal`
states cleared the list and restored DOM order.

#### Grid children inheriting a Grid Lanes axis

At the pinned revision, `grid_lanes_node.cc:247-309` and
`grid_lanes_layout_algorithm.cc:1265-1321,1994-2051,2836-2875` distinguish
the direct items in placement order from descendants that participate in
track sizing. The latter contribute their intrinsic sizes and accumulated
edge margins, including differences in gutter size. For an automatic
subgrid, the parent considers all possible starts. An explicit subgrid
contributes at its resolved position and can inherit line names.

Grid Lanes sends the inherited axis through the child constraint space.
The selected Grid engine builds its own sizing tree, including nested
Grid children. During whole-container placement, Grid Lanes supplies
the resolved span and retained track geometry for child layout. The
[Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes/subgrid.rs)
change track sizes at constant container width, move a nested grid,
collect the layout heap, change the gutter and switch placement modes.

Grid owns the subgrid size cache. A standalone Grid root validates it
in both sizing directions. When Grid Lanes owns the root, Grid maps the
parent track axis to the child's writing mode and validates that axis.
Sizing the standalone axis continues the same tree traversal. If an
automatically placed subgrid moves from its provisional start, the
inherited tracks change throughout its subtree. Grid invalidates the
cached intrinsic sizes at every level before completing those tracks.
See `grid_lanes_layout_algorithm.cc:523-560,2792-2875` and
`grid/grid_layout_utils.cc:1173-1213`.

The Page regression `nested_subgrid_keeps_its_standalone_size_across_column_resizes`
places two items of heights 17px and 29px on separate inherited columns.
The next item starts at 33px including the 4px gap. The fragmented pass
lays out the nested items on separate rows, using 46px. On resizing the
multicolumn container, the next item starts at 50px. An edit to the first
item after leaving multicolumn layout invalidates the intrinsic size and
restores the 33px offset. Chromium 156 reproduces all four steps.

The opposite direction has a separate boundary. At the pin,
`grid/grid_item.cc:189-209` checks `IsGrid()` when identifying subgrids.
A Grid Lanes box with no inherited span uses implicit tracks even when
its own track list says `subgrid`. The two reverse callbacks and their
opaque pointer types have been removed from the registry. The Grid
tree stores real items and track data. Only Grid Lanes expands a group
into virtual items, with one measurement shared by its candidate spans.

Two Page tests place Grid Lanes inside Grid, switch between implicit
and explicit tracks on both axes, and verify that the child follows
the parent area. The column case also checks clean reuse, layout heap
collection and release of both injected engines.

#### Finalizing a subgrid before looking up a layout result

At the pin, `grid_lanes_layout_algorithm.cc:1318-1378` finalizes a
subtree after resolving the child's span. `grid_layout_algorithm.cc:386-414`
uses that subtree for placement. Grid Lanes and ordinary Grid remain
independently selectable. A document that uses Grid children installs
both. The host registers the Grid instance once, and
`grid_lanes_layout/src/space.rs` borrows it for both descendant queries
and whole-child layout inputs.

| Caller | Data passed to the selected Grid | Result |
|---|---|---|
| Track contribution or baseline collection | Inherited axis, initial span and visitor | Leaf spans and edge adjustments |
| Whole-child layout, including stretch and initial placement before fragmentation | Resolved span, inherited tracks and group baselines | A constraint holding the finalized Grid subtree |
| Fragment placement or continuation | Resolved area and the child offset in this fragment | A layout result from the ordinary child layout entry |

`GridSubgridLayoutRequest` exposes the sizing input for one call. Consuming
the request publishes one traced subtree. The base copies the shared
rare data before replacing the constraint so earlier measurements keep
their original inputs. An embedding whose Grid consumes the single axis
directly can keep it. A decorator around the built-in Grid should forward
the request together with `VisitSubgridItems`.

`grid_layout/src/algorithm.rs` sizes both axes with `SizeGridTracks`.
The builder borrows the initial fragment geometry throughout this call.
A cache lookup compares all resolved track and baseline data in the
subtree. On a miss Grid collects the children, including out-of-flow
descendants, using the line resolver selected during sizing. The
fragment pass still omits the child subtree as in Chromium 156
(`grid_lanes_layout_algorithm.cc:951-954`).

The Page test `subgrid_reuses_equal_track_geometry_after_a_lane_line_rename`
swaps line names on two rows while both track collections and the shared
baselines stay equal. Chromium reuses the first placement at 14px. A
subsequent edit to the first child uses the updated resolver and places
it at 55px. The test installs the experimental display during style
resolution so the same layout objects participate in all three updates.

#### Projecting descendant spans into the parent grid

At the pin, `grid/grid_item.cc:189-265` separates inheritance from
participation in track sizing. An item can inherit an axis that its
parent ignores in this pass. For an included axis the item contributes
its own size on a standalone track and its descendants' sizes on
inherited tracks. `GridItemData` derives both decisions from the same
axis state. Virtual candidates take only alignment and baseline groups
from the first member of a Grid Lanes group.

Ordinary Grid visits the growing list of items in order. It reuses each
child's cached placement and transposes the area for an orthogonal child
before mapping the included axes (`grid/grid_layout_utils.h:350-402`,
`grid/grid_node.cc:139-171`). The inverse operation gives the child's
line resolver a definite span only on the axes it inherits
(`grid/grid_layout_utils.cc:761-781`).

For Grid Lanes, the selected Grid engine walks its sizing tree and
combines the owner's span and direction with the parent's projection.
Two reversals cancel. An automatic ancestor leaves the start unresolved
while preserving the number of tracks (`grid_lanes/grid_lanes_node.cc:247-281`).
Each leaf goes directly to the visitor with the immediate parent's
writing mode, its available stacking size and both margin adjustments.
The projection belongs to the current walk. A later sizing pass uses the new placement.

The comparison used three nested subgrids spanning five, four and
three tracks of a six-track parent. In one column case, changing only
the middle grid from `vertical-rl` to `vertical-lr` moved the innermost
item from track 3 to track 4, counting from zero. The two Rust builds
and Chromium 156 measured x = 74px before the change and x = 100px
afterwards. On horizontal grids, reversing text direction alone left
row positions unchanged.

An instrumented Grid engine recorded the arguments to
`IGridLayoutEngine::VisitSubgridItems` on 12 Grid Lanes pages over six
states each. Counting physical tracks in each writing mode independently
reproduced the starts and widths of all 288 projected items. Ten more
pages contributed 20 records covering margins, gaps and automatic
placement. The two Rust builds agreed on order, span, parent writing
mode and both adjustments for all 308 records. The screenshots used
the ordinary builds without instrumentation.

#### Shared track ranges, sizing and geometry

Grid and Grid Lanes each call their own Measure and Layout implementations.
The shared `grid_tracks` package supplies the following operations for one
axis. The host selects the two engines independently through `LayoutOptions`.

| Step | Owner under `grid_tracks/src` | Input and result |
|---|---|---|
| Split ranges | `ranges.rs`, `track_style.rs` | Borrow the explicit and implicit track lists. Include named areas, repeaters and covered spans. Finalization consumes the builder and returns the ranges. |
| Size sets | `sets.rs`, `track_sizing.rs` | Store the sets in track order. Distribute each item's contribution through indices into this collection. |
| Read geometry | `tracks.rs` | Map lines to ranges and read the final offsets. |
| Inherit an axis | `subgrid.rs`, `baselines.rs` | Read the selected sets in child order. Project geometry and the two baseline groups for each set. |

In Blink's `core/layout/grid/grid_track_collection.cc:74-399` the starts
and ends of spans are sorted separately. Ordinary Grid lends both fields
of the item's range indices until finalization writes them back. A Grid
Lanes sizing pass can cover multiple candidate positions for one group.
These candidates have no placement indices to update.

In `grid_track_sizing_algorithm.cc:537-774,870-893,1038-1043,1099-1105`
the first distribution can change the order of the selected sets. A second
distribution across all selected sets reuses that order. A restricted
distribution keeps its own span order. Weighted distribution and track
maximization stop after the first pass. Flexible sizing reads the entire
collection or the item's span as a slice (`1124-1251`).

`SubgridAxis` borrows the parent's collection and converts inclusive
range endpoints to a half-open interval of sets. The first offset marks
the start of the child. Each later boundary carries the preceding set's
track count. Reversing a set takes its offset from the parent's start
boundary and its count from the end boundary. The same walk records
which sets still have indefinite sizes
(`grid_track_collection.cc:626-861`).

Each set has one pair of baselines. On a reversed axis the child
exchanges the two values before subtracting its own edge adjustments
and half the gutter difference. Blink exchanges the adjustments first
and the values last (`grid_track_collection.cc:863-927`). Both the
reader and the writer select the first set of the span for the major
group and the last set for the minor group (`grid_layout_utils.cc:102-143`).

#### Sharing track baselines with a Grid child

At the pin, `grid_lanes_layout_algorithm.cc:1265-1276,1567-1596,1662-1701`
collects direct item baselines in placement order. Ordinary items affect
running positions even when they do not contribute a baseline. A subgrid
container is skipped in this pass. Grid supplies its descendants' projected
spans, including on fixed tracks that bypass intrinsic sizing. Grid Lanes
measures the aligned descendants separately with the sizing pass's inline
fallback. The contribution to a shared baseline includes the margin at
the alignment edge (`grid_layout_utils.cc:144-181`).

The finalized track collection and baseline table travel together in
the whole-container constraint space. Grid borrows this single axis
during sizing. An ordinary Grid parent supplies both axes through its
sizing tree. Both paths map the inherited table to the child's span,
accounting for direction, gutters and outer edges
(`grid_layout_utils.cc:1077-1140`). A change in a peer's baseline
invalidates the child's cached constraint even if track offsets and
sizes stay the same.

For an auto-placed child, `grid_lanes_node.cc:283-309` starts baseline
collection at the beginning of the explicit grid. When placement moves
the child, `grid_lanes_layout_algorithm.cc:1284-1317,2836-2881` rebuilds
the inherited geometry and resizes the standalone axis. The baseline
slice still comes from the initial position. With 46px and 60px rows,
a 4px gap and an initial baseline of 31px, a 14px item moved to the
second row starts at 67px.

The Chromium 156 comparison covered 73 pages, 96 frames and 496 element
rectangles, including line boxes, nested grids and live style changes.
All coordinates and pixels matched. In 13 frames on 11 pages, both
implementations placed two descendants far outside the viewport. A
column subgrid with text direction opposite to its parent reproduces
the issue for first and last baselines with either Grid or Grid Lanes
as the parent. Matching the directions again restores both descendants
without replacing the document. The comparison records this behavior
separately from the check for equal rendering.

Eight additional pages reverse the child, then keep it reversed while
a peer switches to the other baseline group. In every case both
descendants return to the viewport. Removing the peer's contribution
moves them out again. Each page has two out-of-view frames, one after
reversing the child and one after removing the contribution.

For example, a 60px column with last-baseline alignment has a parent
minor baseline of 27px and no major baseline. The reversed child
inherits 27px in its major group. Its first item still reads the minor
group. A trace of the Rust implementation shows `LayoutUnit::Min()`
for that group and zero for the item's own baseline. In units of 1/64px,
subtracting the difference from 3,840 saturates at 2,147,483,647.
Subtracting the item's width of 896 leaves 2,147,482,751
(`grid_layout_utils.cc:210-237`). Both browsers report an x coordinate
of −33,554,372px. Giving the peer first-baseline alignment supplies the
missing zero baseline and moves the item to x = 0. The trace describes
the Rust calculation. The Chromium comparison observes rectangles and
pixels.

##### Projecting a baseline across orthogonal subgrids

The [projection](../../../crates/layout/grid_layout/src/positions.rs)
keeps the requesting axis while translating the local axis at each
level. When a vertical subgrid inherits a horizontal parent's columns,
its local rows supply the set indices. The original Grid item selects
the baseline group and the margin edge on the requesting (column)
axis. The projected item supplies the writing direction used to resolve
the margins. These two items can have different preferred baselines.
See `grid_layout_utils.cc:144-163,183-208` and
`grid_lanes_layout_algorithm.cc:1662-1701`.

The [Grid visitor](../../../crates/layout/grid_layout/src/lanes.rs)
now passes `GridSubgridItemMetrics` in place of `GridSubgridItemMargins`.
Custom implementations of `IGridLayoutEngine::VisitSubgridItems` supply
three values for each leaf.

| Field | Supplied by Grid | Used by Grid Lanes |
|---|---|---|
| `contribution` | Total edge adjustment along the inherited axis | Intrinsic track contributions |
| `baseline` | `GridBaselineMargin` with the track adjustment and the local item's first or last selection | Add the resolved block-start or block-end margin once |
| `stacking_size` | Available size of the leaf's span in the other track collection | Available size and percentage basis during measurement |

At the pin, `grid_lanes_layout_algorithm.cc:2763-2835` sizes standalone
columns before measuring row contributions. In this path
`LaneTracks::ForMeasure` also takes the current `SizingConstraint`.
The selected Grid instance sizes the standalone tracks. For each leaf
it reads the span including internal gaps. The
[measurement](../../../crates/layout/grid_lanes_layout/src/contributions.rs)
uses this value on the stacking axis, including during a max-content
fallback. Direct children continue to use the outer container. See
`grid_lanes_layout_algorithm.cc:2336-2379,3267-3344`.

Two [Page regressions](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes/subgrid.rs)
exercise the handoff. In the first, reversing an orthogonal child's
inline direction switches between a 5px and a 15px adjustment. Two
children move from x = 40 and 35 to x = 50 and 45. Changing the
local preferred baseline with asymmetric margins selects x = 31 and
26. In the second, a 24px child with a 10% top margin shares its
baseline with a 10px peer. The outer width changes from 226 to 190px
while the child's 40px track stays fixed. The peer remains at
y = 18px. On 60, 90 and 30px tracks the peer moves to 20, 23 and
17px respectively.

A separate Linux Page host compared 110 inputs across 474 states
with Chromium 156.0.8078.79. All 4,804 rectangles and 474 RGBA
images matched. Relative to `8cb34f286`, 98 frames changed, covering
592 rectangles and 162,370 pixels. The 19 inputs with missing
baselines still put descendants outside the viewport in 29 states
in both browsers. The reference browser did not complete the first
case in a separate group with two nested vertical grids. All eight
inputs in that group ran in both Rust builds. Seven of their 32
states changed geometry. They are excluded from the browser totals.

#### Container baselines during reverse fill

The track baseline table determines alignment *inside* a track. The
first and last baselines reported to a parent Flex or Grid come from
placed children. In
[`PlacementPhase::Place`](../../../crates/layout/grid_lanes_layout/src/algorithm.rs),
each pass resolves a span, measures the item and checks dense openings.
The recipient of the result depends on the pass.

| Pass | Result | Lifetime |
|---|---|---|
| Track baseline collection | Update the shared track table and resolved spans. | Measure and Layout can both request this pass. |
| Ordinary final placement | Append directly to the fragment builder and accumulate the container baselines. Record spans and starts if gap rules need them. | The builder owns the links and the accumulator publishes once. |
| Placement before fragmentation | Save each span and logical offset. | The break token keeps the completed placement. A continuation lays out only its current children. |

This removes the intermediate vector that held a raw layout result
pointer and placement data for every item. The baseline and fragment
collection variants borrow the base immutably. Only ordinary final
placement has a mutable borrow of the builder during this loop.

In the pinned Blink `grid_lanes_layout_algorithm.cc`, lines 441–446
and 1442–1486 determine when the stacking extent is definite.
[`StackingAxis`](../../../crates/layout/grid_lanes_layout/src/alignment.rs)
reflects rows and definite columns immediately. For an indefinite
column stack, lines 692–710 and 742–825 publish the baselines first.
The builder reflects individual child links, including relative
positioning, while only the common content translation moves the
baselines. The translation can be nonzero even when free space is zero.
The unfragmented builder receives its resolved block size before this
move. See `box_fragment_builder.cc` lines 396–448.

Reversal converts from border to content coordinates and preserves
the physical margins (`logical_fragment_link.cc` lines 12–35 and
`length_utils.cc` lines 1984–2002). In fragment collection the item
contributes its part with a zero container extent. Once placement ends,
the shared extent is added to the saved offsets before the first
fragment. See `grid_lanes_layout_algorithm.cc` lines 1599–1662.
Resumption uses those final offsets without reflecting a second time.

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
uses a 9 px first baseline and a 19 px peer baseline. With automatic
height the stack starts 10 px below the peer. With a definite 98 px
height the 21 px first item starts at 77 px and the peer at 67 px.
Returning to automatic height with `align-content: baseline` moves the
whole stack by 9 px. The parent then places the container at 1 px.

The Linux Page host at `71e921a82` aborted on three baseline translations
and differed from Chromium 156.0.8078.79 in 73 of the other 171 frames
(324 rectangles and 243,143 pixels). With the change all 174 frames and
1,118 rectangles matched. The first three groups used new external
captures. The last two used the previous Chromium reference images.
Both native builds used the same Page inputs at 320 by 200, scale 1,
with hidden scrollbars. Each frame compares all four color channels.

| Group | Pages | Frames | Rectangles | Matching images before | Matching images after |
|---|---:|---:|---:|---:|---:|
| Flex and Grid, first and last baseline | 12 | 24 | 120 | 8 | 24 |
| Writing modes, sizing, relative positioning, packing and subgrid | 50 | 66 | 332 | 6 | 66 |
| Change the column height and restore it | 8 | 24 | 120 | 24 | 24 |
| Content alignment and stretch controls | 16 | 24 | 90 | 24 | 24 |
| Gap rules across column changes | 8 | 36 | 456 | 36 | 36 |

The five Linux clients retained six Layout methods. Stripped library
sizes in bytes were 10,348,744 for the external registry, 15,910,056
for the minimal host and 18,870,952 for the default host, all unchanged.
Adding Grid Lanes yielded 16,528,520 and 19,194,136 bytes respectively,
down 2,624 and 2,656. The minimal client with Grid Lanes omitted
ordinary Grid. These measurements cover test dependencies. The earlier
missing baseline on a reversed inherited axis remains open.

#### Resolved track lists

Blink's `computed_style_utils.cc:2121-2259` asks the layout container
for its used track sizes. `layout_grid_lanes.cc:181-189` returns an
empty list on the stacking axis. In Rechrom, Page supplies the same
`ReadGridTracks` callback to the CSS binding and inspector. After one
lifecycle update, it asks the output node for one axis. LayoutBox lends
the last completed fragment result to its selected engine's
`TrackMetricsForComputedStyle`. The engine checks the retained data
type. The shared track collection expands its ranges in order. A
collapsed range contributes zero for each track. Grid takes the start
offset, auto-repeat count and subgrid validity from the placement cache.
Grid Lanes uses the offsets and repetitions on its own retained tracks.

Layout output divides sizes by effective zoom. No fragment or document
borrow crosses back to Style. At `590f87978`, the script binding asked
Page to update layout for the count and then once per track. The
whole-axis query replaces those scalar callbacks. It leaves the
computed value intact when a host supplies no geometry.

Style's ordered line collector follows `computed_style_utils.cc:1672-1940`.
A leading implicit track shifts the first explicit line. Where two
repetitions meet, the closing names precede the next opening names in
one bracketed list. Subgrids list every line within the resolved span,
including empty brackets, and skip a collapsed auto-fill group. An
invalid subgrid axis on a grid container resolves to `none`. The
`grid-template` shorthand retains computed repeat syntax and uses the
resolved longhand when the computed list contains only implicit tracks.

#### Overflow sides and scrollable tracks

Blink uses two virtual queries on `LayoutBox` in
`core/layout/layout_box.cc:3138-3171`. The [box](../../../crates/layout/layout_base/src/internal/layout_box.rs)
now asks the instance that created it for both axes at once.
`IFlexLayoutEngine::OverflowSides` selects main and cross directions
from direction and wrapping (`flex/layout_flexible_box.cc:20-47,76-82`).
`IGridLanesLayoutEngine::OverflowSides` selects track and stacking
directions independently (`grid_lanes/layout_grid_lanes.cc:14-50,100-108`).
Each returns one side per logical axis in `registry::LogicalBoxSides`.
A host implementing either interface supplies this method. Other boxes
overflow toward inline-end and block-end.

The box converts to physical sides once per query. The scrollable
overflow calculator uses the resulting top and left flags. The fragment
builder and the positioning service read the same sides in the writing
direction of their constraint space. The two engines keep their own
placement rules. No additional registry slot or per-box state is needed.

In `grid_lanes_layout_algorithm.cc:181-218,263-266` track reversal
shifts the whole overflowing collection. [Sizing](../../../crates/layout/grid_lanes_layout/src/sizing.rs)
applies the shift to the final owned geometry before publishing it to
children. Measure leaves offsets alone. Previously only the direct child
offset changed, so positioned items used different lines. Following
lines 341-376 and 712-725, the [geometry](../../../crates/layout/grid_lanes_layout/src/geometry.rs)
now publishes explicit inflow bounds on scroll containers. The grid
axis uses the first set offset and the span of all sets. The stacking
axis uses the content start and the occupied extent without a trailing
gap. Child overflow still contributes independently. The geometry
handle keeps the same tracks alive through the fragment result and
any saved placement.

A Linux Page host wrapped each installed engine and recorded object
creation, layout and overflow calls. Forwarding every call reproduced
all 48 states on four Flex and four Grid Lanes pages. Substituting
ordinary inline-end and block-end overflow alone changed every state.
For instance a track-reversed column scrolled to −90 px, and a reversed
Flex row to −91 px. Both stopped at zero with the replacement. Each
wrapper received calls after an edit. Dropping the Page left only the
host's reference to each engine.

#### Scroll properties inherited by child layers

At the pinned revision, `core/paint/paint_property_tree_builder.cc:499-530`
asks the scrollable area whether it scrolls overflow. A hidden scroller
can still need a node because its position or offset is nonzero.
Rechrom samples the box and its area together in Layout. PrePaint uses
that sample for the clip, Scroll and ScrollTranslation. Retained Paint
reads the position alone and rejects a missing or newly required node.

Blink compares the local border box's transform, clip and effect nodes
at lines 2955-2996. A change of identity forces a subtree update and
marks the painting layer for repaint at lines 4736-4751 and 4916-4920.
An absolutely positioned Grid child can fit inside both cull rectangles
while its parent gains a scroll translation. Its old cached subsequence
still names the previous transform. Comparing the inherited nodes during
the fragment visit catches this case without invalidating every cached
child on each scroll.

A clip path edit can also change a value in place. The retained style
update propagates the clip path invalidation to the painting layer and
paint property builder per `core/layout/layout_object.cc:3163-3170`.
A box paint property change follows `core/layout/layout_box.cc:770-772`.

In `core/paint/box_painter.cc:58-122`, scroll hit testing uses the
fragment's own scroll translation. The resizer has a separate touch
target even when a box has no scroll range. The empty 100 by 60 px box
in `scroll_hit_test` has no local scroll hit test and keeps its 30 px
touch target. At twice the device scale the target measures 60 px.

#### Continuing Grid Lanes across columns and pages

At the pinned revision, `grid_lanes_layout_algorithm.cc:225-256,310-377`
and `grid_lanes_break_token_data.h:11-42` separate whole-container
placement from the layout of each column fragment. The first pass
records resolved spans and offsets. Each fragment builds child constraint
spaces with the current fragmentainer offset and publishes only those
child results. The result and the saved placement share the final track
geometry. The break token retains the placement through a traced heap
reference. Retrying layout copies the cursors and leaves the input
token unchanged.

The pin handles columns only. Rows and shared column spans follow
Chromium 156.0.8078.79, `grid_lanes_layout_algorithm.cc:566-589,858-1143`
and `grid_lanes_item_iterator.cc:60-290`. Interrupted children resume
first. A spanning item waits for preceding items on every occupied
column and resumes from one child token. Siblings in a row may break
independently. When a row continues, later rows can still start if
their track begins in this fragment. The row container's intrinsic
height comes from remaining track geometry. An empty container does
not acquire height from unoccupied row tracks.

The [item walk](../../../crates/layout/grid_lanes_layout/src/iteration.rs)
uses [LaneItems](../../../crates/layout/grid_lanes_layout/src/lane_data.rs)
to store one sequence for each occupied interval between consecutive item
boundaries. Every column in that interval has the same items in the same
order. The first pass sorts the boundaries, counts active items and
assigns each occupied interval a slice of one flat list. It fills that
list in placement order or in reverse fill order. A row item belongs to
its starting row. Items packed into earlier openings keep an offset for
alignment and do not add starts to this walk.

The [fragment algorithm](../../../crates/layout/grid_lanes_layout/src/fragmentation.rs)
computes child spaces, places results and reports whether each child
finished, reached its block end with a token, or broke inside.
`LaneOrder::WalkFragment` pairs the incoming in-flow tokens with their
item indices, then visits new starts. Positioned children resume
separately. `LaneProgress` keeps the outgoing indices in builder order
together with the next row or the independent column cursors. Each
attempt reads the same immutable placement and input progress.

For each occupied column group the iterator records two decisions
in one byte for this attempt. A child token advances every wrapper in
its span. A break inside also prevents further starts in that span.
Recording both decisions during the visit avoids a second traversal
of the outgoing children and their spans.

| Column state | Can start another item | Has an outgoing token |
|---|---|---|
| Open | Yes | No |
| AtBlockEnd | Yes | Yes |
| Deferred | No | No |
| Interrupted | No | Yes |

At the end of the walk, an unfinished group without a token restarts
at its incoming cursor. This applies even to an open group. The walk
can leave it to visit an earlier item in another column and stop
there before reaching the shared item. For example, in reverse fill
order with zero-based half-open spans `[0,2) [1,3) [2,3) [0,1)`,
the last item completes and the third breaks inside. The next
positions are `[0,0,1]`. Looking only at deferred groups would save
`[1,0,1]` and skip the first group's rewind. See Chromium 156
`grid_lanes_item_iterator.cc:61-116,136-176,200-289` and
`grid_lanes_layout_algorithm.cc:914-947,1055-1090`.

A standalone comparison with `1fd1ba24a` supplied the same synthetic
child outcomes to both walks. It enumerated one to four items across
four tracks with both column fill orders and one row order. It also
interleaved positioned tokens on resumption. All 1,675,860 column
cases and 22,620 row cases agreed on visits, pending indices and next
positions across 6,620,758 attempts. Repeating each new walk from
the same input produced the same result. These checks compare the
two Rust implementations. The browser comparison below exercises
real child layout.

At the earlier column and row grouping milestone on Linux x86-64,
a temporary observer measured the following storage
for 4,096 tracks. Order bytes count the capacities of the old per-track
lists or the new spans, slice ends and item indices. Progress counts
only the next-item positions in one attempt. These figures exclude
geometry, children, pending tokens, blocked flags and sorting scratch.

| Occupied tracks | Order bytes at `0ebbe3eba` | Grouped order bytes | Group cursors | Progress bytes before → grouped |
|---|---:|---:|---:|---:|
| First and last columns | 98,336 | 80 | 2 | 32,768 → 8 |
| Ends plus a full-width item | 163,840 | 88 | 3 | 32,768 → 12 |
| Three full-width items | 163,840 | 68 | 1 | 32,768 → 4 |
| First and last rows | 98,336 | 68 | 2 | 32,768 → 8 |

An interval can still contain many overlapping items. For a small dense
grid, the extra spans and sorting can outweigh the savings. These are
storage observations only. The column walk also matched the prior
implementation on 12,792 ordered span lists with up to four columns
and four items, in both fill directions. The comparison exercised
385,256 initial break choices and 918,656 resumption choices, checking
visit order and cursor positions across retries.

A separate instrumented Page run covered 104 states on 38 pages.
Across 307 fragment attempts the two versions agreed on 675 child
visits, their offsets and continuation flags, the outgoing pending
lists and the number of deferred positioned items. The first capture
had one additional empty attempt before the initial state of a
128-row page. A second capture matched the baseline including attempt
counts. Neither capture added a child visit.

##### One cursor for starting rows

Chromium 156 `grid_lanes_item_iterator.cc:86-105` advances to the
next row after the final child token. Every sibling in a row starts in
the same fragment. The started rows therefore form a prefix, even if
some siblings still need several fragments. `NextStart::Rows`
stores its length as a single `u32`. The token still retains the exact
pending children. A retry can restore this position without copying a
vector or revisiting earlier rows.

`RowCursor` records a break only when the resumed child's starting
group ends at that prefix. A child that spans several rows belongs to
its starting row. A break in an earlier row must not block later
siblings. The test for available space uses the track start in the
current fragment, including the adjustment for consumed block size.
This follows `grid_lanes_layout_algorithm.cc:1000-1032,1055-1066`.
The pinned implementation and Chromium 156 still leave early breaks
inside children and the general break-before policy open.

The [Page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
places two siblings in row one and two in row four. The fourth row
starts at 140 px including three gaps. With 60 px columns both items
start at y = 20 in the third column. After resizing to 47 px they
each fit one pixel at y = 46 and continue with 25 and 39 px. Restoring
the height restores the original fragments.

The following measurements compare against `1d38d830d`. A separate
Rust client compiled the two cursor implementations with identical
track starts and child break outcomes. With 1,365 item assignments
it checked 4,019,499 row attempts and repeated each from the same
input, including 1,014,360 deferrals. It also checked 919,600 column
attempts. Visit order and progress agreed.

The allocator counted the copy of the row positions and the temporary
blocked flags during one resumption with all rows started. The new
cursor stores its progress and flag inline. These numbers exclude
the immutable order, child tokens, placement, fragment construction
and rendering.

| Occupied row groups | Earlier heap bytes per attempt | Current heap bytes per attempt |
|---|---:|---:|
| 1 | 5 | 0 |
| 64 | 320 | 0 |
| 512 | 2,560 | 0 |
| 4,096 | 20,480 | 0 |

On 26 native pages the observer recorded 101 states, 341 matching
fragment attempts and 1,144 matching child visits including offsets,
resume flags and outgoing pending lists. One earlier run began with
two extra attempts on a partially loaded 4,096-row example. Three
separate runs per version agreed on all 32 visits for that example.

The 31 new row cases covered 155 frames and 3,603 rectangles. Together
with the existing controls, all 7,305 rectangles on 188 pages agreed
with Chromium 156.0.8078.79. The two native versions rendered the same
408 frames. Of those, 396 matched Chromium. The other 12 kept the
existing 44 by 26 px difference on three spanning column cases. The
first capture of one break-after control returned the preceding native
image twice. A separate replay on that same binary matched Chromium.
The print check compared 108 item rectangles on 47 pages, including
the fourth-row case at three page heights and a return to the first.

Chromium 156 `box_fragment_builder.h:486-517` combines a break in the
box itself with a continuation required by its content. The
[fragment builder](../../../crates/layout/layout_base/src/layout_fragment_package/box_fragment_builder.rs)
provides this decision through `ShouldBreak()` after `FinishFragmentation`.
Flex, Grid and Grid Lanes use it when placing positioned children.

The pinned `grid_lanes_layout_algorithm.cc:1770-1772` leaves fragmented
positioning open. The [positioning code](../../../crates/layout/grid_lanes_layout/src/geometry.rs)
follows Chromium 156 lines 1840-1937 and `grid_lanes_break_token_data.h:14-43`.
First compute the static position in the whole container, including
alignment and fill reversal. Subtract the previously consumed block
size. A position exactly at capacity belongs to this fragment. Later
positions travel in the outgoing token as traced nodes. The last
fragment accepts any remaining nodes. A retry copies the pending list
from the incoming token, preserving its order and the original placement.

For example, a 153 px tall container spans three 60 px columns whose
origins are 92 px apart. With an ancestor as the containing block,
a 10 px tall absolutely positioned child aligned to the end starts at
(184, 23). The center alignment starts at (92, 11.5). Registering both
children in column one had placed them below that column.

The [child constraint builder](../../../crates/layout/grid_lanes_layout/src/space.rs)
keeps the resolved area common to placement and fragmentation. The
pinned `grid_lanes_layout_algorithm.cc:898-901,939-945` and Chromium 156
lines 951-954,993-999 both pass a null child layout subtree for every
fragment. Grid Lanes still uses the subgrid contributions when sizing
the whole container. Each individual fragment receives its offset and
the child Grid resolves its tracks independently. For example, a
36 px and a 40 px track with a 4 px gap yield an 80 px child area.
The two children use separate tracks in unfragmented layout. In a
multi-column container the child Grid stacks them in an implicit
80 px track. Blink leaves carrying a child subtree across fragments
as future work.

The [Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
exercise both axes, a spanning item, empty rows, static positions across
columns and changes to print page height. Early break selection, stretch
relayout, fragment baselines and cloned decorations need further coverage.

##### Sharing occupant sequences with gap decorations

Chromium 156 `grid_lanes_layout_algorithm.cc:267-291,1735-1784` builds
lane data for fragmentation or for gap decorations. The same algorithm
owns both uses. The caller still selects a single Grid Lanes engine
for Measure and Layout. No new document state or registry entry is
needed.

For [gap decorations](../../../crates/layout/grid_lanes_layout/src/gaps.rs),
the item index identifies a spanner across multiple tracks. An item
contributes its final span and forward start, including a start nested
above a spanner. The accumulator requests the physical range of each
occupied group and releases the item spans before constructing geometry.
Dense placement sorts each group's indices once by forward start and
placement order. Fill reversal reverses ties as well. Geometry still
needs a boundary for each noncollapsed track. A visible empty track
has no occupants and can suppress a rule on its neighbor.

For fragmentation, `LaneOrder` keeps the remapped item spans for the
next attempt. It does not keep the physical group ranges. The iterator
skips starts nested in a filled opening, as in Chromium 156
`grid_lanes_item_iterator.cc:136-146`. Neither implementation builds
gap decorations in this context. The new Page test enters three-column
layout at 155 px, reduces the height to 48 px and returns to normal
flow. The rules and the nested item disappear even when one fragment
suffices and return when the column count is cleared.

A Rust comparison against `4302237bc` enumerated lists of zero to four
items over the ten nonempty spans of four tracks. Both orders, dense
and ordinary packing and all 16 collapsed-track masks gave 711,104
comparisons. The visible track sequence, item indices and forward
starts agreed. The inputs include coincident starts and masks
that skip entire occupied groups.

The same isolated test on Linux counted allocator requests during
recording, grouping and iteration. Peak bytes include overlapping
buffers during growth. Live bytes are measured while emitting the
occupant lists. The measurements exclude inputs, final gap geometry,
layout of children, painting and allocator overhead.

| Tracks and items | Allocation calls, old → new | Cumulative bytes, old → new | Peak bytes, old → new | Live bytes at emission, old → new |
|---|---:|---:|---:|---:|
| 1 track, 128 items | 7 → 6 | 2,040 → 5,184 | 1,560 → 4,672 | 1,048 → 1,088 |
| 4,096 tracks, 128 full spans | 24,577 → 6 | 8,355,840 → 5,184 | 4,293,120 → 4,672 | 4,292,608 → 1,088 |
| 4,096 tracks, one item each | 4,097 → 26 | 229,376 → 294,848 | 229,376 → 229,376 | 229,376 → 98,304 |
| 4,096 empty tracks | 1 → 0 | 98,304 → 0 | 98,304 → 0 | 98,304 → 0 |

The temporary boundary array increases peak storage for a single
track. The largest saving occurs when many tracks share the same
sequence. Emitting the geometry still scales with the number of
physical gaps. These measurements do not establish a speedup.

The same Linux Rust Page host ran 40 new rule cases at 320 by 200
with a device scale factor of one. An external Playwright script
drove Chromium 156 with Grid Lanes enabled. All 168 states and
2,196 rectangles agreed, including fill and track reversal, dense
packing, empty and collapsed tracks, moving spans and transitions
into and out of columns. With the 188 earlier cases, 9,501 rectangles
and 576 native frames agreed with the previous implementation.
564 frames matched Chromium. The remaining 12 kept the same 44 by
26 px discrepancy on the three spanning column cases.

A separate diagnostic extended those three cases with changes to
background color, visibility and display. On all 30 samples the
two engines agreed on the target of `elementFromPoint(50, 10)` and
on that child's bounding box. Initially both showed the container
background there. After resizing, Chromium showed the child's new
color on repaint. The Rechrom display list contained no 44 by 26 px
drawing for the child in `4f99779bf`.

##### Painting a completed child linked by several columns

A tall item can keep the first track open while the second track has
already finished its child. The cursor returns to the earlier group
before the spanning item can start. In the two-track Page regression,
two columns link the same completed 44 by 26 px box. Its links have
different offsets, while its LayoutBox has one physical fragment and
one FragmentData. The CSSOM projection uses the final layout position.
The paint offset depends on which links required a PrePaint visit.

* Blink 156 `pre_paint_tree_walk.cc:1340-1357,1499-1512,1588-1589`
  checks the break token to identify the last piece and clears its
  object's flags on exit. Rechrom defers the clears until the walk
  finishes. The walk record stores the consuming walk number in place
  of its visited bit. When the same completed physical owner recurs in
  another column, the second link sees the flags as consumed. A
  paint-only update preserves the previous link. A changed ancestor
  context can still move both links. Separate fragments of a continuing
  child retain their own records.
* `box_fragment_painter.cc:396-403,1209-1216` opens a display-item
  scope for each fragmentainer. Paint now takes this value from the
  current cursor. A non-self-painting layer inherits that scope. A
  self-painting layer uses the index in its LayoutBox, as in
  `paint_layer_painter.cc:355-361,758-778`. Layout, PrePaint and Paint
  use the same calculation for boxes. The walk needs no extra pass over
  the fragment tree or map of occurrences.
* For hit testing, `box_fragment_painter.cc:2322-2334` reads
  `IsScrollContainer()` from the physical fragment. A column inside
  an overflow-hidden multicol container has no LayoutObject of its
  own. Inheriting the owner's scroll bit used to make hit testing
  request an overscroll offset from the anonymous column.

On the first full walk the background is visible at (50, 10). After
changing the column height from 60 to 47 px the orange child paints at
(36, 0), its CSSOM box starts at (128, -47), and the hit still targets
the child. The regression also changes the tall sibling, hides and
shows the painted item and restores the column height.

The same-page Chromium 156 comparison on Linux now matches all 9,501
rectangles and 576 frames on the previous 228 pages. All 30 steps in
the extended three-page check agree on pixels, hit target and CSSOM
geometry. The separate overflow-hidden case completed all five steps.
In a further 38 cases, 2,973 rectangles and 186 hit targets agree.
Exact images increased from 72 to 181 of 186. The remaining five are
three changes under `overflow:clip`, one size change with both children
fragmented, and one initial load with a 135 px first item. Three
independent reruns matched that initial load. The first capture is
included in the five differences. Four additional cases with a tall
second item triggered the existing PostLayout assertion. Two Chromium
reference sequences stopped before completion, one overlapping those
four cases. These five inputs are outside the comparison counts.

##### Keeping the start position of a resumed column

The column iterator records the position after a child when it consumes
that child's token, then searches for unstarted siblings. See the pinned
`grid_lanes_item_iterator.cc:55-101` and Chromium 156
`grid_lanes_item_iterator.cc:61-116,136-176` for the spanner walk.
A shared item can keep a column open after a resumed child in that
column has finished. In `49f050328`, the end-of-attempt scan could move
back past the resumed child. Restarting it without a token replaced
its earlier layout results. During ink overflow recalculation,
`PhysicalBoxFragment::PostLayout` then found stale child links.

Each attempt now borrows its starting positions from the input token.
Only items started during the attempt are eligible for reconsideration.
The attempt still owns its one mutable set of positions. Row progress
is unchanged. The Page regression switches which track needs four
fragments while its sibling needs two. The common spanner waits until
the fourth fragment, including after garbage collection and relayout.

The five failing inputs above now run all 25 states with debug assertions.
Only four complete original Chromium frames were available. All four
match on geometry and pixels. Separate Chromium controls remove the
dependent spanner and following item. In these controls 40 genuinely
fragmented children produced 94 rectangles, identical to the unreduced
native cases. The reduced controls cannot establish full-page pixel
equivalence for the remaining 21 states.

A separate cursor exercise used every nonempty span over four tracks
for one to four items, both fill orders and all interruption masks.
Across 336,840 sequences and 1,086,012 attempts, retrying the same
input gave the same item order and output cursors. In 3,640 attempts
the old rewind crossed the starting position. For 1, 32 and 4,096
occupied groups, constructing the cursor still requested two allocations
totalling 5, 160 and 20,480 bytes respectively, including blocked flags.

All 576 original frames and 9,501 rectangles still match Chromium.
The extended 216-frame comparison matched 212 images on this run.
The initial frame with a 135 px item matched again. The earlier
intermittent difference remains unclassified. Three clipped frames
and one frame with two fragmented children still differ.

##### Bounded openings and unfinished columns

Two different pieces of information determine whether a child starts
in a column. The opening selected by dense packing determines whether
the entry is direct. Among the direct entries for a shared item, only
its starting column owns the start.

In the pinned `grid_lanes_running_positions.cc` lines 374–435 and
572–617, Blink chooses the first usable opening and reads the index of
the item below it. `grid_lane_data.cc` lines 34–77 use this index to
distinguish direct and nested entries. For instance, adjacent tracks
can have openings [0, 20] and [20, 40]. A child with 7 px height and
a −7 px bottom margin fits in both at 20 px. The first track's open
end is also at 20 px. Comparing the offset with that end used to
classify this child as direct.

[`Track::Fill`](../../../crates/layout/grid_lanes_layout/src/openings.rs)
now reports `LaneEntry::Nested` when it consumes a bounded opening,
including exact fits. Extending the open end returns `Direct`. The
starting track's result follows the item to `FragmentPlacement::Record`.
Both paths keep the placement index for alignment. Only the direct
path adds a start to the fragment walk. This matches the limitation
in Chromium 156 `grid_lanes_item_iterator.cc` lines 136–146. A child
skipped here can still have CSSOM geometry.

A direct start may also have a nested entry on another track. Only
a direct wrapper can stop the iterator at that item. In a column
with a nested entry, later starts can be visited before the spanner.
This matters when items overlap in reverse fill order. The column
plan stores these exceptions as contiguous ranges in
[`NestedLanes`](../../../crates/layout/grid_lanes_layout/src/lane_data.rs).
A range boundary separates groups without changing track coverage.
Measuring a grid and laying it out outside fragmentation need no such
record. The row walk still needs just the starting track.

A different problem arises when the start of a spanner has completed
but a neighboring column still has a later start. Chromium 156
`grid_lanes_layout_algorithm.cc` lines 914–926 and 1076–1090 check
for a later **start** in the column. The wrapper in another column
cannot finish it. The iterator at lines 61–116 and 136–176 advances
past child tokens, then traverses the remaining unfinished columns.

[`ColumnCursor::RewindUnfinished`](../../../crates/layout/grid_lanes_layout/src/iteration.rs)
uses the saved position of each unfinished group with no pending
token. It no longer needs a physical span width from `GridItems`.
`LaneOrder` retains the fill direction so the cursor can compare two
heads in placement order. Earlier items go first. Each group at the
shared item advances once. A wrapper whose owner has advanced can be
skipped locally. No group goes back past its incoming position or
restarts a completed continuation.

The [Page regressions](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
exercise the touching openings above and two overlapping spanners.
The first spans columns 1 and 2, and the other spans columns 2 and 3.
At a fragmentainer height of 35 px a 44 px child in column 3 breaks.
Column 1 has finished its spanner. Column 2 still has a start for
the second spanner. Its earlier child is visited again and the final
CSSOM rectangle starts at (131, −35), while the first spanner stays
at (0, 18). Raising the height to 72 px restores a single fragment.

A standalone Rust host exercised 336,840 combinations of one to four
items, all nonempty spans of four tracks, both fill orders and every
interruption mask. First-attempt item order agreed with `3ce4f24fe`.
The first outgoing cursors changed in 19,240 combinations. Replaying
each of 1,086,012 attempts from the same input reproduced its order
and cursors. No item started twice in one attempt. No interrupted item
restarted without its token. Cursor construction still allocated 5,
160 and 20,480 bytes for 1, 32 and 4,096 occupied groups. The saved
order now also stores a direction flag outside the cursor.

Another 445,580 combinations on three tracks varied the secondary
entries independently. All 1,553,860 attempts reproduced the same
progress and order on retry. These checks exercise cursor invariants.
The visible reference is Chromium 156.0.8078.79 with Grid Lanes
enabled, a 320 × 200 viewport, device scale 1 and hidden scrollbars.
The Rust Page host received the whole input at once. On 108 pages
and 366 frames, all 6,000 bounding and client rectangles agreed,
up from 5,608. Image differences fell from 48,830 pixels in 138
frames to 50 in two frames at this layout change. Both involved
a half-pixel background starting at a half-pixel coordinate.

Compared with `3ce4f24fe`, the stripped Linux test clients with Grid
Lanes grew by 4,512 bytes in the smallest composition and 4,688
bytes with all defaults. The base and both clients without Grid
Lanes were unchanged. The six LayoutEngine methods are unchanged.

##### Comparing the first paint of a streamed grid

A later run on `f8dbd02cb` still matched all 9,501 rectangles. One of
576 frames differed by the 20 × 13 px background of the first item in a
seven-item grid. That run recorded only the final paint. A comparison
that controls when the first paint happens can reproduce both images.

The native host used `Page::Open` to deliver a prefix ending after
each of the first six children, then the remainder. It read the
committed artifact after each task. A Chromium 156 control received
the same bytes in two HTTP writes. The server held the second write
until a screenshot of the first batch completed. Match frames by the
children present, since the first task can precede body content.

| Children in the first batch | Final paint offset of the first item in Rechrom | Pixel difference from Chromium with the same delivery |
|---|---|---|
| 1 | (92, −60) | 0 |
| 2 through 6 | (0, 0) | 0 |
| 7 in one batch | (92, −60) | 0 |

All six intermediate images and seven final images matched. All seven
final CSSOM reads agreed. In the four-child split, two PrePaint walks
visited the same physical fragment. Its paint offset moved from
(92, −60) to (0, 0) as the remaining children arrived. The two links
shared the resulting offset. The final DOM alone cannot identify the
image to expect. The original run had no intermediate capture, so its
exact delivery sequence is unknown.

##### Fragmented clips and incremental repaint

A box keeps one set of paint properties per FragmentData entry.
`FragmentPaintData::ViewPaintPropertyFragment` uses the index from
`LayoutBox::FragmentDataFromPhysicalFragment`. A column with a successor
opens the display item scope of its outgoing break token plus one.
The last column opens scope zero. When a fourth column appears, the
third grid fragment keeps index 2 even as its drawing scope changes
from 0 to 3. The same index now identifies a slot during creation,
removal, direct updates and scroll updates.

For a fragmented box with an overflow clip, the property builder
compares the stitched border box with the previous size before the
invalidator saves it. A change marks the object through the remaining
fragments. A visit with unchanged size, paint offset and property
ancestry can advance through the existing clip and inner radius.
Scroll containers and replaced content keep their own geometry paths.
This follows `SetNeedsPaintPropertyUpdateIfNeeded` and
`UpdateOverflowClip` in `paint_property_tree_builder.cc`.

| Change in one document | Stitched height | Physical heights | Clip heights with scrollbars hidden |
|---|---:|---|---|
| Start with 60 px columns | 139 | 60, 60, 19 | 60, 60, 19 |
| Reduce column height to 47 px | 139 | 47, 47, 45 | 60, 60, 19 |
| Grow first item from 84 to 103 px | 158 | 47, 47, 47, 17 | 47, 47, 47, 17 |
| Increase column height to 77 px | 158 | 77, 77, 4 | 47, 47, 47 |
| Restore both heights | 139 | 60, 60, 19 | 60, 60, 19 |

The fourth column extends to x = 356 in a 320 px viewport. With
overlay scrollbars, removing the horizontal scrollbar effect forces
a property update through the subtree. The clips then become 77, 77
and 4 px. `PagePreferences::hide_scrollbars` passes the embedder's
choice to the layout viewport, following `WebPreferences` and
`WebView::ApplyWebPreferences`. The default is false. Embedders
using exhaustive struct literals must supply the new field.

A second case shrinks the last fragment of a blue item from 21 to
9 px. A layout-only field change now leaves paint invalidation to the
visual diff and the geometry comparisons. Chromium's trace reports
incremental invalidation. The Rust paint artifact contains three
incrementally invalidated drawings with heights 47, 47 and 9 px.
Their union still covers the same rectangle. The retained layer in
both engines shows the previous 21 px drawing until another change
damages that area. Repainting the enclosing background exposes the
9 px drawing. A fresh page at the final size cannot test this sequence.

An external Playwright client collected Chromium 156 screenshots,
layout rectangles, hit targets and layer commands. A Rust host
exercised the native Page. In 19 sequences the original native
configuration matched 55 of 93 screenshots. The revised code matched
83 with the platform overlay theme. All 93 matched with scrollbars
hidden in both hosts, including 1,432 rectangles and 93 hit targets.
The 10 differences between settings all followed removal of the
fourth column. These sequences include the two original cases and
are separate from the broader comparison totals.

For the wider comparison the Rust host delivered each input in one
batch and hid scrollbars. All 576 images and 9,501 rectangles on the
228-page set matched. The 41-page extension matched all 216 frames,
3,003 rectangles and 216 hits. In a separate run with unpinned load
timing and the overlay theme, 575 and 214 images matched respectively.
The initial frames of `balanced` and `bridge_8` differed in that run.
Both matched on a separate retry with both load modes. That retry
cannot recover the timing of the initial mismatch.

##### Replaying the delivery boundaries and scrollbar settings

A later control captured the partial document before releasing the
second write. The native Page supplied the same prefix through its byte
budget. The comparison used the committed children to identify the
matching native frame. It queried CSSOM only after delivery completed
and after subsequent edits. Reading geometry during partial delivery
could itself force layout.

| Scrollbars | Delivery schedules | Full-frame matches | Of which partial frames | Matching CSSOM rectangles |
|---|---:|---:|---:|---:|
| Both hidden, four original examples | 19 | 86 / 86 | 15 | 1,209 |
| Both hidden, row and positioned controls | 10 | 39 / 39 | 5 | 668 |
| Native overlay, Chromium classic | 12 | 61 / 73 | 9 | 1,048 |
| Both classic, same 12 schedules | 12 | 65 / 73 | 9 | 1,048 |

The archived `balanced` native image matches the Chromium frame after
a split following child two. It differs from single-batch Chromium
by 2,352 pixels. In `bridge_8` each split after one, two or three
children reproduces the archived image and the 1,144-pixel difference
from single-batch Chromium. Multiple schedules can produce identical
images. The original timing remains unknown.

In `clip`, after the fourth column disappears, the native overlay
theme reproduces the archived 2,940-pixel difference under all four
schedules. Selecting non-overlay scrollbars on the native Page makes
that frame match. The Linux Chromium build reserved 15 px for a
visible horizontal scrollbar even when launched with the overlay
feature flag. The native classic bar occupies 16 px. The remaining
eight frames differ only within the bottom 16 rows, by 2,379 pixels
each. The table counts those as full-frame differences. Across all
198 original comparisons, the two Rust versions matched one another
on every image and all 2,925 rectangles. The extra classic control
uses the new version only.

#### Browser comparisons

For the Linux dev comparison, a separate Python Playwright script drove
Chromium 156.0.8078.79 with `CSSGridLanesLayout` enabled. The Rust Page
host supplied the experimental values on the resolved root style.
For the subgrid cases it selected both packages where needed and
reapplied Style's display adjustment to the direct children after
setting the parent display. The default host keeps the author CSS gate
closed. Both sides ran the same DOM edits and read
`getBoundingClientRect()` for the container and the items under test.
The comparison checked every RGBA byte of Chromium's screenshots
against the output of `Page.PaintInto`.

At `5276548cd`, all 161 rectangles across 22 gap-decoration pages
already matched. Every one of their 30 frames differed, with 18,319
changed pixels in total. These cases include transparent spanning
items so a painted-through rule stays visible to the comparison.

The comparison at 320 × 200 and DPR 1 now reads every rule declaration
from author CSS. Only the experimental Grid Lanes properties require
values supplied by the host.

| Input | Pages | Matching rectangles | Matching RGBA frames |
|---|---:|---:|---:|
| Grid Lanes | 225 | 1,875 / 1,875 | 361 / 361 |
| Grid Lanes with changing group membership | 13 | 546 / 546 | 78 / 78 |
| Grid Lanes in multi-column containers | 59 | 1,013 / 1,013 | 65 / 65 |
| Fragmented Grid Lanes with sparse and spanning items | 15 | 1,181 / 1,181 | 63 / 75 |
| Positioned Grid Lanes children across columns and controls | 46 | 729 / 729 | 62 / 62 |
| Grid Lanes with subgrids and controls | 73 | 533 / 535 | 110 / 111 |
| Grid Lanes with subgrids and controls in multi-column containers | 37 | 779 / 779 | 51 / 51 |
| Grid and Grid Lanes with subgrid baselines and controls | 73 | 496 / 496 | 96 / 96 |
| Subgrid peer alignment and asymmetric track spans in Grid and Grid Lanes | 16 | 480 / 480 | 96 / 96 |
| Three nested subgrids with placement, direction and writing mode changes | 24 | 1,296 / 1,296 | 144 / 144 |
| Grid Lanes as a child of Grid and controls | 40 | 216 / 216 | 54 / 54 |
| Ordinary Grid | 32 | 408 / 408 | 65 / 65 |
| Ordinary Grid with changing widths and overlapping track spans | 12 | 432 / 432 | 72 / 72 |
| Grid and Grid Lanes with order changes and subgrid projections | 12 | 2,836 / 2,836 | 84 / 84 |
| Flex including reversed lines and reversed items | 8 | 84 / 84 | 8 / 8 |

For the interval walk, the 15 new cases and the existing 59 flow,
46 positioned and 37 fragmented subgrid cases matched `0ebbe3eba`
in all 3,702 rectangles and all 253 RGBA frames. Against Chromium
156.0.8078.79 the same rectangles and 241 frames matched. In the
three cases with one item bridging 8, 128 or 4,096 columns, Chromium
showed an extra 44 × 26 orange rectangle at (36, 0) in all four frames
after the first edit. This also occurred against the earlier Rust
build. Loading the restored markup in a new Chromium page matched
the restored Rust frame in these three cases. The live-page comparison
keeps all 12 differences. In six sparse row and column cases both
engines agreed with each other after restoring the initial geometry,
but both differed from their own initial pixels. One additional
overlap case could not produce a Chromium reference because the
renderer exited. It is excluded from these counts.

The three print sequences covered the same flow, positioned and
subgrid paths at page heights of 60, 80, 180 and 60 CSS pixels. Both
Rust revisions matched all 76 item rectangles on 34 Chromium PDF
pages. This compares geometry only.

The scroll comparison sampled six states per page at the same viewport
and scale. Dimensions are the `scrollWidth` and `scrollHeight` pair,
and offsets are `scrollLeft` and `scrollTop`. For instance a 92 px
content box with 14 px of inline padding and empty columns of 56, 68
and 46 px separated by two 7 px gaps now scrolls 92 px. Its scroll
width was 106 px and is now 198 px, matching Chromium 156.0.8078.79.

| Scroll cases | States | Matching dimensions | Matching offsets | Matching rectangles | Matching RGBA frames |
|---|---:|---:|---:|---:|---:|
| Grid Lanes at `00fa9972a` | 300 | 36 | 150 | 1,038 / 1,464 | 162 |
| Grid Lanes after the change | 300 | 300 | 298 | 1,458 / 1,464 | 296 |
| Ordinary Grid, both builds | 12 | 12 | 12 | 48 / 48 | 12 |
| Flex, both builds | 48 | 48 | 48 | 384 / 384 | 45 |
| Ordinary blocks, both builds | 30 | 30 | 30 | 120 / 120 | 30 |

Two edits to the row template changed scroll anchoring. In both cases
the experimental style host created a second Grid Lanes box. After
the edit the Rust scroll offset stayed at 110 px, while Chromium kept
the last visible item in place at 139 px. With `overflow-anchor: none`
both stayed at 110 px. Growing a child on an automatic track retained
the original box and both engines adjusted to 139 px. The comparison
counts the template edits as differences. It does not exercise the
experimental CSS exposure gate.

Switching to RTL also left five frames with the same geometry but
different pixels, two with absolutely positioned Grid Lanes children
and three with Flex. All five matched separate Chromium pages loaded
directly in RTL. The live comparison retains these differences. The
four Grid Lanes frames that still differed had more differing pixels
than before. Across all 390 states the total fell from 284,048 to
26,300. The 157 separate multi-column cases retained every rectangle
and pixel from `00fa9972a`. The three print sequences retained all
76 item rectangles.

The next comparison moved the experimental value into the host's
style adjuster, before Style compares the old and new displays.
Replaying the same 390 states with the unchanged `cc603aa81` library
then matched every offset and all 2,016 rectangles. On both row
template edits the original box survived and the offset reached 139 px.
The five live RTL pixel differences remained. This isolates the
anchoring discrepancy to the timing of the host's style adjustment.

The track query comparison used the adjusted host on both builds.
It read `grid-template-columns` and `grid-template-rows` through
`getComputedStyle` on 28 pages. Each page changed size, replaced the
template and restored its initial state. Four pages at `cc603aa81`
required an explicit heap scope in the host after a first read of the
default track list failed. The old values below include that workaround.
The current build ran all pages through the same unmodified script
entry point.

| Chromium 156.0.8078.79 comparison | Matching longhands | Matching rectangles | Matching RGBA frames |
|---|---:|---:|---:|
| `cc603aa81` | 35 / 224 | 284 / 284 | 112 / 112 |
| Indexed queries | 224 / 224 | 284 / 284 | 112 / 112 |

A wrapper added 7 px to each reported Grid Lanes track size. The
resolved property changed in all eight row and column states. The
rectangles did not change. Neither the ordinary Grid nor the block
control invoked the wrapper. These probes use a host-supplied
experimental display. Author CSS exposure stays disabled.

A separate set of 60 pages used named lines, leading and trailing
implicit tracks, repeated groups and valid and invalid subgrids.
Each page ran through four states, including a template replacement
or a change in subgrid span. The two longhands expose used values.
The `grid-template` shorthand retains the computed repeat syntax.
When a Grid Lanes stacking axis serializes to empty text,
`core/css/css_value_list.cc:156-181` inserts a separator only if the
output already contains text. An empty first axis contributes no
leading slash. An empty second axis keeps the trailing separator.

| Chromium 156.0.8078.79 comparison | Matching longhands | Matching shorthands | Matching rectangles | Matching RGBA frames |
|---|---:|---:|---:|---:|
| Indexed queries at `590f87978` | 168 / 480 | 8 / 240 | 800 / 800 | 240 / 240 |
| Whole-axis queries | 480 / 480 | 240 / 240 | 800 / 800 | 240 / 240 |

The 28 earlier pages retained all 224 longhands, 284 rectangles and
112 frames. Reading both longhands over four states of each flexible
track case reduced calls to the selected Grid Lanes engine from 18
to 8 per case. A wrapper that added 7 px only to the reported sizes
changed the requested longhand in all 20 Grid Lanes states without
moving any boxes. The three named cases also read the shorthand
through named script properties. Their shorthands stayed unchanged.
Ordinary Grid and block controls never called the Grid Lanes wrapper.

The scroll property checks compared the same operations on a native
Rust Page and Chromium 156.0.8078.79. The first two sets use `f7865f863`
as the earlier client. The last two replay the `590f87978` controls.
All 733 states agreed on scroll metrics and all 4,076 rectangles.
The final two columns count frames with at least one different RGBA
pixel against Chromium at 320 by 200 and device scale 1.

| Scroll check | Pages | States | Rectangles | Earlier differences | Current differences |
|---|---:|---:|---:|---:|---:|
| Descendant layers, scrolling and clipping | 24 | 156 | 836 | 20 | 0 |
| Direction changes and direct RTL loads | 22 | 187 | 1,224 | 39 | 37 |
| Earlier overflow controls | 40 | 240 | 1,080 | 0 | 0 |
| Earlier reversed track and Flex controls | 25 | 150 | 936 | 5 | 5 |

A positioned Grid child at x = 61 moved to 60 on the first scroll.
The next update reused its recorded subsequence and the same transform
node at x = 54. Scrolling back to zero removed the translation.
The 20 repaired frames include 16 scroll updates and four clip edits.
Two further frames involved a 117 px wide reversed Grid Lanes container
with a positioned child at offsets 1 and 69.

In nine reversed cases, the first Chromium frame after switching to
RTL reported zero offset but matched the later screenshot at maximum
offset. The mismatch persisted across three animation frames, a color
change and its reversal. A 1 px scroll followed by a return to zero
matched a fresh RTL load in both engines. This accounts for 36 of the
37 differences in the direction set. The other occurs when returning
to LTR in a normal Flex row. Chromium again reported zero while its
pixels matched the opposite end. The table records these earlier results.
[The scroll origin comparison](#changing-a-scroll-origin-without-moving-the-offset)
replays both sets after the change to property updates.

The 13 group cases cover both axes with intrinsic, flexible, capped,
auto-fill, auto-fit and baseline-aligned tracks, plus a percentage row
case. Each page first changes the order of two items, then moves one
automatic item into a two-track group, enlarges its former peer and
turns an explicitly placed item into another automatic two-track item.
Each edit changed at least one rectangle. Restoring the styles restored
the original geometry and image on all 13 pages. At 40% row height the
container height went from 111 to 102 to 129 CSS pixels and back to 111.

The 41 column and 18 row cases also read `getClientRects()` for
individual fragments, including the multi-column wrapper. At
`10a93a1f3` the first six attempted pages reached the unsupported
fragmentation path. The screenshot comparison covers only the cases
in the table.

At `d2554602f`, 19 of the 46 positioning pages differed, with 52
rectangle mismatches and 8,568 changed pixels across 24 frames. The
cases include a change of containing block, center alignment exactly at
column capacity, reverse fill and changes to the column height. A separate
print comparison changed page height from 60 to 80 to 180 and back to 60.
It matched 22 item rectangles on nine pages against Chromium's PDF fills.
At 80 px the centered child split into 9 px on one page and 1 px on the
next. The print comparison covers geometry only.

At `47033bbba`, the first 16 fragmented subgrid pages differed from
Chromium. The ordinary Grid control matched. The expanded set of
37 pages checks both axes, nested grids, changing the column height,
and switching into and out of fragmentation without replacing the
document. Each page compares both bounding and per-fragment rectangles.

In one subgrid page the parent moved a named line from the second
to the third grid line without changing track sizes. Chromium reported
`x=40, width=28` after the edit, while its screenshot still showed
`x=40, width=52`. Rechrom reported and painted `x=96, width=28`,
matching a fresh load and a recreated Chromium layout tree. The
dynamic frame had 1,280 different pixels. Restoring the name produced
identical screenshots, but Chromium still reported a width of 28
instead of 52. Both rectangle differences count in the table.
An additional automatic line-name repetition case lacked a Chromium
reference and is outside these totals.

Five further runs isolate the named-line change. Fresh loads and
recreating the child layout tree at each edit agree in all five frames.
Reading before recreation reproduces stale geometry and paint. In
Chromium 156, `grid_line_resolver.cc:412-420` compares repetition counts
and inherited spans. Its cache key omits named-line positions in the
parent. `grid_lanes_node.cc:153-161` separately propagates placement
invalidation. The comparison retains both readings and screenshots so
that the difference stays visible. These runs are outside the table.

A separate print check used four colored children of heights 133,
88, 47 and 22 CSS pixels in 36 and 40 px tracks with a 4 px gap.
With an 80 px page width and heights of 60, 80, 180 and 60 px in
sequence, both engines produced 3, 2, 1 and 3 pages. All 26 filled
rectangles in Chromium's PDFs agreed with the corresponding item
fragments in the Rust Page after converting PDF points to CSS pixels.
Wrapping the same four children in a Grid with inherited columns gave
5, 4, 2 and 5 pages. All 28 item rectangles in this second comparison
matched. These print checks cover geometry only.

At `a68cbd287` the parser rejected
`row-rule: repeat(auto, 2px solid blue), 4px solid black`.
The earlier solid rule remained in effect. All 11 rectangles matched
but 812 pixels differed. The same HTML now matches in every pixel.
Each lane ends with a black rule. Earlier gaps in that lane use blue.

The parser agreed with Chromium's `CSS.supports` for 34 inputs across
12 properties. Computed style readback matched the reference strings
for all 111 accepted declarations. These checks cover the rule
shorthands and their width, style and color properties.
Playwright is only used to drive the external reference browser.
The Rust tests use the Page and its compositor directly.

At `f60e2595d`, 49 of the 51 then-new Grid Lanes frames and two of
the 21 then-new ordinary Grid frames differed in geometry.

For example, an absolutely positioned child with zero insets spanning
the second column of a 32 px, 48 px, 22 px grid used to fill the 164 px
padding box from x = 3. It now starts at x = 48 with a width of 48 px.
Changing to the first two columns gives a width of 84 px, including
the 4 px gap. Changing the tracks to 18 px, 35 px and 66 px gives 57 px.

The updates included changing templates, spans and order, removing a
child, resizing an auto-fill grid and changing the widest item in an
intrinsic auto-fit repeat. In the 174 px container with a 4 px gap,
growing the widest child from 40 to 64 px moved the third item from
(118.65625, 0) to (0, 24). Shrinking it to 12 px restored the first row.

The [Page regressions](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
cover a two-track opening that no longer fits after an edit, the
intrinsic inline extent of densely packed rows and stretch inside a
bounded opening. In the row example, changing one child from 22 px to
47 px and then to 8 px produced widths of 74 px, 106 px and 55 px.
Baseline cases switch between the first and last lines of a child
and move a child out of a packed span after a resize.
Gap cases sample the painted output of transparent items. They check
the break under a spanning item, a cross rule inside a dense opening,
the first color in a new lane, an empty neighbor and the overflow clip.
An independent recursive reference search also agreed with the
iterative search on 100,000 generated intersections. For 46,700
placements, the check verified that remaining intervals stayed ordered
and that filling the opening accounted for the exact occupied size.

The inline-content case exposed a missing explicit word break through
`LayoutText`. The same failure reproduced in a block and an ordinary
grid. After `1ba123f63`, both default headless browsers returned 34 px
for the min-content width of two 34 px and 23 px inline boxes separated
by `<wbr>`, including under `white-space: nowrap`. Without the explicit
break the width was 57 px. All six control frames matched in geometry
and pixels using `Page.captureScreenshot`.

##### Changing a scroll origin without moving the offset

The scroll origin is the position corresponding to offset zero. In a
100 px wide reversed Flex row with three 60 px children, the left
overflow is 80 px. Changing direction moves the origin from 80 to 0.
Both before and after, the CSS scroll offset is zero.

1. `PaintLayerScrollableArea::UpdateScrollOrigin` requests a subtree
   invalidation check. At clamping, the scrollbar thumbs follow the
   position relative to the new minimum. The offset owner updates
   paint properties and queues scroll notifications only for a change
   to the actual offset. See `paint_layer_scrollable_area.cc` lines
   427–453, 935–961, 1001–1007 and 1217–1254, and
   `scrollable_area.cc` lines 617–646.
2. `PrePaintTreeWalk::WalkCleanObject` can run the invalidator, then
   pass that check to the children with their new paint offset. The
   box invalidator compares content geometry only for users of the
   saved content box (`box_paint_invalidator.cc` lines 429–445).
   The size of the scrollable overflow matters for the scroll node.
   Background invalidation still compares the whole rectangle.
3. `UpdateScrollAndScrollTranslation` in
   `paint_property_tree_builder.cc` lines 3516–3561 checks whether
   paint properties need an update before deciding whether to create or
   remove the pair. The builder adds the current origin to the child
   offset when advancing past an existing translation.

Two independent decisions affect this path. When the layer scrolls
overflow, a style difference can change whether the scroller is
composited. `PaintLayer::StyleDidChange` marks the ancestor chain
for a flag update (`paint_layer.cc` lines 2455–2461 and 359–377).
This check uses the visual difference after updating the area. For
a non-composited transform, the cull updater can use an infinite
rectangle if the layer was fully painted last time
(`cull_rect_updater.cc` lines 164–178). A clean visit reads the
previous layer result and applies that cull decision independently
of the property builder.

The earlier comparison above used native Page and external Chromium
156.0.8078.79 screenshots. Replaying the same inputs with scrollbars
hidden, a 320 by 200 viewport, scale 1 and a single input batch gave
the following results. The first Rust build was `ad0642543`. The new
build includes upstream changes through `4706d4369`. The final two
columns count exact RGBA matches.

| Cases | Pages | Frames | Matching rectangles | Before | After |
|---|---:|---:|---:|---:|---:|
| Direction changes and fresh RTL loads | 22 | 187 | 1,224 | 150 | 187 |
| Reversed tracks and Flex | 25 | 150 | 936 | 145 | 150 |
| Overflow controls | 40 | 240 | 1,080 | 240 | 240 |
| Descendant layers, scrolling and clipping | 24 | 156 | 836 | 156 | 156 |
| New origin changes and controls | 14 | 114 | 912 | 95 | 113 |

For the direction set, each step sampled `elementFromPoint` across
the client width at y = 41.5 px. All 20,223 points matched, including
1,220 earlier mismatches in positioned descendants. The new controls
sampled eight points per state and matched all 912. The tests compare
hit targets and rendered pixels separately. In the Flex example the
first child can be hit at x = 10 even while the retained translation
puts the second child's pixels there.

In the single differing frame, a 1 px scroll in an `overflow: auto`
Flex row yielded `scrollLeft == 1` and first-child x = −1 in both
engines. The first Chromium screenshot matched the previous frame
exactly. Rust painted a 59 px wide visible portion of the child
instead of 60 px, a difference of 50 pixels. On four immediate
replays and four after two animation frames, Chromium also painted
59 px. The same two schedules matched on `scroll` and `hidden`.
The first capture remains in the table. Its timing is unknown.

#### Cost of the Grid sizing boundary

The native Layout client exported the same 13 methods in five builds.
The following sizes are stripped Linux shared libraries in bytes with
dev dependencies. The external registry and minimal clients link neither
grid algorithm. Adding Grid Lanes to the minimal client links only Grid
Lanes. The default client includes ordinary Grid.

| Client | `6f4c48285` | Private Grid Lanes groups | Change |
|---|---:|---:|---:|
| External registry | 9,953,128 | 9,953,192 | +64 |
| Block, Inline and painting | 14,704,952 | 14,705,032 | +80 |
| Block, Inline, painting and Grid Lanes | 15,323,848 | 15,309,752 | −14,096 |
| Default | 17,656,808 | 17,653,192 | −3,616 |
| Default and Grid Lanes | 17,978,440 | 17,964,216 | −14,224 |

On this target `rustc -Zprint-type-sizes` reports 24 bytes per
`grid_layout::tree::GridTreeNode`, down from 32. The sizing tree itself
remains 128 bytes. Holding the virtual item list directly in the
Grid Lanes sizing pass increases `TrackPass` from 408 to 424 bytes.
The list and each group previously needed separate heap objects.
These figures describe type layout and library size. They do not
measure peak memory, browser size or throughput.

The shared track changes replace the collection forwarders and raw set
iterators. A later comparison against `71c6ce15d` used the same five
clients and checked all 13 Layout methods in each. Factory and algorithm
symbols followed the selected grid engines. The four clients with built-in
registries each created and released the engine twice.

| Linux client, stripped bytes | `71c6ce15d` | Shared track methods | Change |
|---|---:|---:|---:|
| External registry | 9,955,800 | 9,955,896 | +96 |
| Block, Inline and painting | 14,707,864 | 14,707,960 | +96 |
| Block, Inline, painting and Grid Lanes | 15,315,656 | 15,307,864 | −7,792 |
| Default | 17,676,232 | 17,668,600 | −7,632 |
| Default and Grid Lanes | 17,990,072 | 17,982,728 | −7,344 |

After moving item operations into the shared types, the same clients
still had 13 Layout methods each. The following comparison also includes
the intervening DOM change for `display: contents` pseudo-elements. It
measures the two builds as a whole.

| Linux client, stripped bytes | `d0c700010` | Shared item methods | Change |
|---|---:|---:|---:|
| External registry | 9,955,896 | 9,956,392 | +496 |
| Block, Inline and painting | 14,707,960 | 14,708,456 | +496 |
| Block, Inline, painting and Grid Lanes | 15,307,864 | 15,306,440 | −1,424 |
| Default | 17,668,600 | 17,672,040 | +3,440 |
| Default and Grid Lanes | 17,982,728 | 17,986,392 | +3,664 |

The next comparison moves virtual measurements into Grid Lanes and
also includes the upstream change from `GetLayoutResult` to `Fragments`.
All five clients retained 13 Layout methods. The factory and algorithm
symbols for ordinary Grid stayed absent from the minimal Grid Lanes
client. On Linux x86-64, `size_of::<GridItemData>()` decreased from
128 to 120 bytes. `GridItems` stayed at 32 bytes. These sizes exclude
the allocations owned by each container.

| Linux client, stripped bytes | `e05da68ab` | Group-owned measurements | Change |
|---|---:|---:|---:|
| External registry | 9,956,392 | 9,976,616 | +20,224 |
| Block, Inline and painting | 14,708,456 | 14,731,448 | +22,992 |
| Block, Inline, painting and Grid Lanes | 15,306,440 | 15,320,888 | +14,448 |
| Default | 17,672,040 | 17,692,552 | +20,512 |
| Default and Grid Lanes | 17,986,392 | 17,995,720 | +9,328 |

Adding Grid Lanes to the minimal client cost 589,440 bytes in this
build, compared with 597,984 previously. The default client grew by
20,512 bytes overall. This comparison does not isolate the contribution
of the upstream changes.

After the subgrid projection change, the two baseline groups share one
vector. On Linux x86-64, the baseline table itself decreased from 48 to
24 bytes, excluding heap storage. The item and collection stayed at 120
and 32 bytes. All five clients still exported 13 Layout methods. The
minimal client with Grid Lanes still omitted the ordinary Grid factory
and algorithm. The build also includes the upstream change to reuse
resolved fonts during animation.

| Linux client, stripped bytes | `3fdc7dfa9` | Child-order projection | Change |
|---|---:|---:|---:|
| External registry | 9,976,616 | 9,976,824 | +208 |
| Block, Inline and painting | 14,731,448 | 14,731,608 | +160 |
| Block, Inline, painting and Grid Lanes | 15,320,888 | 15,323,752 | +2,864 |
| Default | 17,692,552 | 17,698,376 | +5,824 |
| Default and Grid Lanes | 17,995,720 | 18,002,152 | +6,432 |

On Linux x86-64 the new axis state left the sizes of `GridItemData`,
`GridItems` and `GridTrackBaselines` at 120, 32 and 24 bytes. All five
clients retained 13 Layout methods. Adding Grid Lanes to the minimal
client still omitted the ordinary Grid implementation. The comparison
also includes upstream changes to animated paint inputs and compositor
sequences, so it cannot isolate the cost of span projection.

| Linux client, stripped bytes | `6e038858b` | Descendant projection | Change |
|---|---:|---:|---:|
| External registry | 9,976,824 | 9,976,696 | -128 |
| Block, Inline and painting | 14,731,608 | 14,728,568 | -3,040 |
| Block, Inline, painting and Grid Lanes | 15,323,752 | 15,320,952 | -2,800 |
| Default | 17,698,376 | 17,695,832 | -2,544 |
| Default and Grid Lanes | 18,002,152 | 17,999,608 | -2,544 |

Only the two clients selecting Grid Lanes grew with the interval
walk. These are stripped test builds on Linux x86-64. Each client
still exported 13 Layout methods. The minimal Grid Lanes client linked
without the ordinary Grid engine or its algorithm. The sizes of
`GridItemData`, `GridItems` and `GridTrackBaselines` stayed at 120, 32
and 24 bytes respectively.

| Linux client, stripped bytes | `0ebbe3eba` | Interval walk | Change |
|---|---:|---:|---:|
| External registry | 9,976,696 | 9,976,696 | 0 |
| Block, Inline and painting | 14,728,568 | 14,728,568 | 0 |
| Block, Inline, painting and Grid Lanes | 15,320,952 | 15,342,120 | +21,168 |
| Default | 17,695,832 | 17,695,832 | 0 |
| Default and Grid Lanes | 17,999,608 | 18,020,040 | +20,432 |

The overflow changes kept the same 13 exported Layout methods on each
Linux x86-64 test client. The minimal Grid Lanes client still omitted
the ordinary Grid algorithm. The sizes below are for the native test
libraries. Each cell gives the previous and current byte counts. Gzip
uses level 1 on the stripped library with no timestamp.

| Client | Raw bytes | Stripped bytes | Gzip bytes |
|---|---:|---:|---:|
| External registry | 21,064,976 → 21,063,744 | 9,976,696 → 9,975,992 | 4,624,931 → 4,624,951 |
| Block, Inline and painting | 28,978,168 → 28,975,816 | 14,728,568 → 14,727,096 | 6,278,926 → 6,277,959 |
| Block, Inline, painting and Grid Lanes | 30,051,840 → 30,052,552 | 15,342,120 → 15,342,248 | 6,505,420 → 6,505,825 |
| Default | 33,978,392 → 33,977,696 | 17,695,832 → 17,695,352 | 7,370,913 → 7,372,367 |
| Default and Grid Lanes | 34,575,688 → 34,576,712 | 18,020,040 → 18,020,376 | 7,492,112 → 7,493,361 |

The same five native clients with indexed track queries linked as
follows. The build also includes upstream SVG and geometry changes
through `e9c8a2017`, so the difference from the preceding table
includes both changes. The minimal Grid Lanes client still omitted
ordinary Grid. All five exposed 13 Layout methods.

| Linux test client | Raw bytes | Stripped bytes | gzip bytes |
|---|---:|---:|---:|
| External registry | 21,066,496 | 9,977,176 | 4,625,368 |
| Block, Inline and painting | 28,978,584 | 14,728,296 | 6,278,491 |
| Block, Inline, painting and Grid Lanes | 30,069,224 | 15,347,368 | 6,507,335 |
| Default | 33,989,808 | 17,697,256 | 7,368,681 |
| Default and Grid Lanes | 34,590,568 | 18,023,032 | 7,490,834 |

The five native clients with whole-axis reads and ordered line names
retained 13 Layout methods each. Each client with an installed layout
ran two creation and teardown cycles. The minimal client with Grid
Lanes linked its factory and algorithm without the ordinary Grid
implementation. These are Linux test libraries compressed with
`gzip -1`.

| Linux test client | Raw bytes | Stripped bytes | gzip bytes |
|---|---:|---:|---:|
| External registry | 21,066,336 | 9,976,824 | 4,626,850 |
| Block, Inline and painting | 28,978,112 | 14,727,624 | 6,279,220 |
| Block, Inline, painting and Grid Lanes | 30,076,184 | 15,350,024 | 6,509,698 |
| Default | 34,000,168 | 17,701,000 | 7,371,376 |
| Default and Grid Lanes | 34,600,864 | 18,027,224 | 7,493,727 |

After the scroll property change the same Linux test clients kept all
13 Layout methods. The minimal Grid Lanes client still excluded ordinary
Grid. Each composed client ran two creation and teardown cycles. The
build also includes the independent SVG update in `80cba1e14`, so the
size changes include both revisions. Compression uses `gzip -1`.

| Linux test client | Raw bytes | Stripped bytes | gzip bytes |
|---|---:|---:|---:|
| External registry | 21,151,048 | 10,023,704 | 4,640,852 |
| Block, Inline and painting | 29,057,040 | 14,771,336 | 6,291,308 |
| Block, Inline, painting and Grid Lanes | 30,154,832 | 15,393,624 | 6,521,742 |
| Default | 34,073,896 | 17,741,912 | 7,382,334 |
| Default and Grid Lanes | 34,674,584 | 18,068,120 | 7,504,505 |

After splitting row and column progress and registering the root
viewport event in the fragment trace table, the five Linux test
clients still exported 13 Layout methods. All four composed clients
ran two construction and teardown cycles. The minimal client with
Grid Lanes included its algorithm and excluded ordinary Grid. These
measurements also include the root viewport update in `0334695ab`.
The compression command uses `gzip -1`.

| Linux test client | Raw bytes | Stripped bytes | gzip bytes |
|---|---:|---:|---:|
| External registry | 21,151,424 | 10,023,928 | 4,640,573 |
| Block, Inline and painting | 29,064,360 | 14,774,744 | 6,292,263 |
| Block, Inline, painting and Grid Lanes | 30,186,224 | 15,403,480 | 6,524,320 |
| Default | 34,081,216 | 17,745,320 | 7,382,784 |
| Default and Grid Lanes | 34,705,976 | 18,077,976 | 7,507,873 |

With a common item sequence for gap rules and fragmentation,
the three clients without Grid Lanes retained the byte counts
above. The two that installed it each lost 5,648 stripped bytes.
The four composed clients created and destroyed two engines each.
All five exported 13 Layout methods. The minimal client opting into
Grid Lanes retained its factory and algorithm without ordinary Grid.
Compression used `gzip -1` on the stripped file.

| Linux test client | Raw bytes | Stripped bytes | gzip bytes |
|---|---:|---:|---:|
| External registry | 21,151,424 | 10,023,928 | 4,640,573 |
| Block, Inline and painting | 29,064,360 | 14,774,744 | 6,292,263 |
| Block, Inline, painting and Grid Lanes | 30,174,352 | 15,397,832 | 6,523,940 |
| Default | 34,081,216 | 17,745,320 | 7,382,784 |
| Default and Grid Lanes | 34,694,096 | 18,072,328 | 7,506,791 |

### Text drawings and partial raster

Blink at the revision above computes text geometry once in
`core/paint/text_fragment_painter.cc:69-100`. Lines 422-439 move the
item's ink rectangle by the physical paint offset before enclosing
it in pixels. Lines 490-496 pass it to the drawing recorder, and
lines 721-733 allow the selection to extend that rectangle.
`platform/graphics/paint/display_item_raster_invalidator.cc:11-99`
uses the old and new drawing rectangles to compute damage.

| Owner | Input and result |
|---|---|
| [Layout](../../../crates/layout/layout_base/src/internal/boundary/layout_boundary/layout_fragment_text_paint_export.rs) | Read the containing line height and relative top from the resident inline items. |
| [Text painter](../../../crates/paint/paint_painter_text/src/text_fragment_painter.rs) | Add the accumulated paint offset. Snap the line top once and share the adjustment with glyphs, drawing bounds and selection clipping. |
| [Layerize](../../../crates/layerize/paint_artifact_compositor/layerize_compositing/src/third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.rs) | Map and clip damage from the display items. No special math invalidation rule is needed. |
| [Raster](../../../crates/graphics/raster/replay/paint_canvas/src/replay.rs) | Use the stroke width recorded by Paint. The CSS and SVG painters resolve the thickness before playback. |

In the first arrow example the text started at x = 8 with width 60 px.
Adding a device pixel on each side made the drawing start at x = 7 with
width 62 px. That moved the damage edge on the next edit. At `d7671e47d`
the 25 arrow states matched Chromium during successive paints. Previously
13 of those states had differed. All 428 states from the other 27 pages
still matched.

The control pages exposed a separate width override on glyph replay.
Paint supplied the resolved stroke width but the canvas replaced it with
three percent of the font size, with a 0.5 px minimum. After `0656ceedf`
all ten stroke states matched, including fractional widths, a transparent
fill and a font-size change. Only two had matched before. The
[canvas regression](../../../crates/graphics/raster/replay/paint_canvas/src/convert.rs)
checks pixel coverage for the same shaped text at two stroke widths.

The independent root-color sequence exposed a second source of damage
outside the item. The text range started at y = 11.453125 and was 24 px
high in both browsers. The line top was 9.453125. Layout's container-based
adjustment was zero, while the painter applied −0.453125 px to the glyphs.
This left the drawing one row taller than the snapped item. The painter
now uses its own placement for both. The
[browser regression](../../../crates/browser/browser/src/viewport_font_tests.rs)
checks the enclosing bounds at two device scales.

The six targeted pages used Chromium 156.0.8078.79 with its default
partial raster settings. The Linux dev host opted into MathML and
kept one page per edit sequence. At 320 × 200 and device scale 1,
the restored 24 px text height reduced the root-color damage from
28 px to 27 px. The DOM ranges stayed identical for all 14 steps.
These counts compare the entire page surface after each edit.

| Page | Matching bounding rectangles | Matching frames |
|---|---:|---:|
| Arrows above and below a base | 65/65 | 13/13 |
| Stacked and nested arrows | 60/60 | 12/12 |
| Root color, text edits and math style | 70/70 | 14/14 |
| Ordinary text, shadows and direction | 70/70 | 14/14 |
| Isolated layer, clipping, italic and movement | 70/70 | 14/14 |
| Stroke widths and fill changes | 50/50 | 10/10 |
| Other 27 pages from the earlier suite | 2,140/2,140 | 428/428 |
| Total | 2,525/2,525 | 505/505 |

| Linux dev shared library | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,912,424 | — | — |
| Block, Inline and Paint | 14,663,672 | 14,935,304 | +271,632 |
| Default | 17,589,240 | 17,859,288 | +270,048 |

The stripped clients retained the same 13 Layout methods. The small
and default clients with MathML shrank by 144 and 160 bytes respectively
relative to `8d4b4abdd`. These figures cover linked Layout clients only.

### Native checks for padded content

A Linux dev host changed the anonymous row's intrinsic contribution
by 11 px through `LayoutOptions.mathml`. At automatic width the padded
element and outer formula both grew by 11 px. At a fixed width they
retained their original sizes. The children kept their widths throughout.
The host observed one anonymous construction and two insertions. A clean
update and two offset changes reused the row's measurement and layout.
Hiding and restoring a child produced a third insertion in the same
row. Dropping the page released the engine.

The reference was Chromium 156.0.8078.79 at 320 × 200 and device scale 1.
The host applied successive edits to each page and compared five
bounding rectangles and the entire `Page::PaintInto` output at each step.

| Content | Matching rectangles | Matching frames |
|---|---:|---:|
| Box metrics, offsets, direction and CSS sizing | 115/115 | 23/23 |
| Empty content, insertion, reordering and positioning | 90/90 | 18/18 |
| Text, fractions, scripts and nesting | 80/80 | 16/16 |
| Embellished operators and stretching | 75/75 | 15/15 |
| Attribute selectors, removals and batched changes | 50/50 | 10/10 |
| CSS `attr()` and depth selectors | 45/45 | 9/9 |

Two sequences exposed premature geometry changes. First, changing
both metrics to `auto` and then hiding a child reduced the box to 9 px
instead of preserving its 19 px height. Deferring style resolution for
unobserved metric changes corrected four frames. Second, removing
`height` and then `depth` reduced a 28 px box to 18 px. Keeping these
changes on the style path preserved 28 px until a `voffset` change
resolved the new height of 11 px. The browser regressions exercise both
sequences through the page's DOM mutations.

| Linux dev shared library | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,912,472 | — | — |
| Block, Inline and Paint | 14,663,800 | 14,935,448 | +271,648 |
| Default | 17,589,400 | 17,859,448 | +270,048 |

These stripped clients retained the same 13 Layout methods. Compared
with `7b6018878`, opting in added a further 5,552 bytes in the small
client and 5,536 in the default client. The other three sizes were
unchanged. A request without a registered engine still reported
`UnsupportedLayout`.

### Native checks for scripts and limits

The host supplied a decorator through `LayoutOptions.mathml`. On
math-style changes it requested remeasurement for a named `mrow`.
On the first change the decorator increased that row's intrinsic
contribution by 13 px. The row and outer formula both grew by 13 px,
and the three measured siblings and children kept their widths.
The next change restored the original widths. Both changes reached
Measure and Layout. Clean updates repeated neither call. Dropping
the page released the instance.

The Linux dev comparison used Chromium 156.0.8078.79 at 320 × 200,
device scale 1. With Latin Modern Math at 24 px, switching a wrapped
sum to compact math changed the formula width from 54.640625 px to
89.5625 px. The upper and lower limits moved to the same inline start.

| Content | Matching rectangles | Matching frames with successive edits |
|---|---:|---:|
| Subscript and superscript pairs | 95/95 | 19/19 |
| Single scripts and integral italic correction | 65/65 | 13/13 |
| Multiscripts, missing slots and delimiters | 95/95 | 19/19 |
| Movable limits, explicit values and style changes | 90/90 | 18/18 |
| Accents and margins | 80/80 | 16/16 |
| Arrows above and below a base | 65/65 | 3/13 |
| Stacked and nested stretch constraints | 60/60 | 9/12 |
| Earlier pages | 1,260/1,260 | 252/252 |

Blink centers operator ink using division in LayoutUnit
(`core/paint/mathml_painter.cc:72-99`). Converting to floating point
before halving an odd raw width changed the subpixel phase. Keeping
the division in LayoutUnit fixed seven frames, including two with
98 different pixels each.

The remaining 13 frames differed by 1 to 10 pixels each. Repeating
Chromium with its default settings reproduced every reference frame.
For the 25 arrow states the host also replayed the edits in a new
page per state, running layout after each edit and painting only
the target state. All 25 matched Chromium with partial raster disabled.
The later text drawing change above resolved the successive-paint difference.

The padded-content run narrowed those 13 differences to 32 pixel
samples in two columns. At x = 7 on the first page and x = 13 on the
second, each differing Chromium sample matched its value two steps
earlier. At those positions the host matched Chromium with partial
raster disabled. Other pixels in the stacked example still differed
when compared with that mode. As a control, both browsers painted a
temporary document background after each edit and painted again after
removing it. All 25 restored frames matched, with unchanged rectangles.
That control isolated a dependence on the paint sequence. The
[text drawing fix](#text-drawings-and-partial-raster) was verified
with the original sequence, without the extra background changes.

| Linux dev shared library | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,912,472 | — | — |
| Block, Inline and Paint | 14,663,800 | 14,929,896 | +266,096 |
| Default | 17,589,400 | 17,853,912 | +264,512 |

These are stripped bytes from the same five clients used below.
Only the two opted-in clients retained the MathML implementation.

### Native checks for radicals

A Linux dev host installed a decorator through `LayoutOptions.mathml`.
It changed only the anonymous row's intrinsic contribution by 11 px.
Both the square root and the outer formula grew by 11 px. The two
children kept their original widths. The host observed one anonymous
construction and two insertions. A clean update repeated neither
Measure nor Layout. Editing the contents called both again, and
dropping the page released the instance.

The page comparison used Chromium 156.0.8078.79, a 320 × 200 viewport
and device scale 1. At 24 px in Latin Modern Math, the square root
changed from a single glyph to a six-part assembly. Decreasing the
degree width from 8 px to 2 px left the indexed root at 60.015625 px.
Increasing it to 28 px made the root 74.671875 px wide.

| Content | Matching rectangles | Matching frames from `Page::PaintInto` |
|---|---:|---:|
| Square roots, edits and empty rows | 105/105 | 21/21 |
| Indexed roots and degree placement | 100/100 | 20/20 |
| Indexed roots changing in-flow child count | 80/80 | 16/16 |
| Nested roots, fractions and stretchy parentheses | 70/70 | 14/14 |
| Earlier pages | 905/905 | 181/181 |

The separate artifact inspection path uses default font settings and
matched 52 of these 252 frames. The checks cover the page surface only.

| Linux dev shared library | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,910,984 | — | — |
| Block, Inline and Paint | 14,662,424 | 14,884,808 | +222,384 |
| Default | 17,588,040 | 17,808,808 | +220,768 |

These are stripped bytes for five clients retaining the same 13 Layout
methods. Each opted-in client grew by 9,904 bytes relative to `6e256c684`.

### Drawing reuse after a math style change

Changing `displaystyle` alone used to move a cached root symbol and
its bar by two or three pixels while leaving the box geometry unchanged.
`math-style` is inherited and has no invalidation group in Blink
`core/css/css_properties.json5:4511-4519`. The
[style update](../../../crates/layout/layout_base/src/internal/layout_object_core_services/layout_invalidation_layout_object_style_update.rs)
used to request full paint invalidation for every unequal style with
an empty field diff. It now checks the visual difference, including
stacking context and paint worklet checks, before invalidating the
drawing. Color changes still cause repaint. See
`core/style/computed_style.cc:749-781` and
`core/layout/layout_object.cc:3020,3074,3107-3118,3150-3160`.

A separate 14-step comparison alternated style, color and content
edits. All 70 rectangles matched. With Chromium's default partial
rasterization, 10 frames matched exactly. The other four differed by
three pixels each at x 34–36 and y 35, below the box. A second default
run reproduced these differences. With `--disable-partial-raster` all
14 frames matched. The later [line-top correction](#text-drawings-and-partial-raster)
also matched all 14 frames with default Chromium settings.

### Earlier native checks for stretchy operators

The [page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/optional.rs)
checks the published glyphs across a clean update, display style changes
and edits to `largeop` and `stretchy`. Changing only `displaystyle` can
reuse an existing operator fragment. The next change to the operator
uses the current style. The page releases the selected instance.

At 24 px in Latin Modern Math, increasing the row height changed the
parentheses from single variants to three-part and seven-part assemblies.
A separate FontEngine probe compared 40 shapes with the font's MATH
tables at five target sizes. It checked 26 single glyphs and 14 assemblies,
including horizontal arrows and overbraces, mirrored parentheses,
extender order and italic corrections. This check exercises horizontal
shaping directly. The later stacked limit checks above exercise the
same shaper through layout.

The Linux dev host repeated the earlier Chromium comparison with 61
additional states, including nested rows, edits and cloned elements.
All 181 frames from `Page::PaintInto` and all 905 rectangles matched.
The 830 spacing pairs still matched. The separate artifact inspection
path uses default font settings. Only 34 of its 181 frames matched.
These checks cover page rendering in a 320 × 200 viewport at device
scale 1. They do not cover desktop window presentation.

| Linux dev shared library | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,910,232 | — | — |
| Block, Inline and Paint | 14,661,560 | 14,874,904 | +213,344 |
| Default | 17,587,112 | 17,798,904 | +211,792 |

These stripped byte counts cover the same five clients as the earlier
checks. Each retained 13 Layout methods. Both opt-in clients retained
the MathML metrics and algorithms. The three others omitted them.

### Earlier native checks for operator spacing

The [page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/optional.rs)
change the form of a plus sign, replace it with a comma, set percentage
and negative spacing and edit a nested operator. At 18 px the leading
and trailing spaces of + were each 4 px for infix, 0 for prefix and
5 px for explicit postfix. The [Inline and Line probes](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
changed the token width by 4 px and 11 px respectively. The row kept
its own 8 px of spacing in both cases.

A Linux dev host compared Chromium 156.0.8078.79 at device scale 1
against `Page::PaintInto` in a 320 × 200 viewport. All 275 rectangles
and 55 frames for operators matched exactly. The 65 earlier frames and
325 rectangles below also matched. A separate spacing comparison
disabled stretching and large glyphs. It covered all 716 compact keys
plus 114 explicit form cases, including ASCII pairs, combining overlays
and unknown characters. All 830 leading and trailing space pairs
matched. The data URL supplied an explicit UTF-8 charset.

The same five Linux dev clients retained 13 Layout methods each.
Adding operator support increased each of the two opted-in stripped
shared libraries by 22,464 bytes relative to `3eb84ea4b`. The other
three sizes were unchanged. Only the opt-in clients retained the MathML
metric and algorithm implementations.

| Configuration | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,909,320 | — | — |
| Block, Inline and Paint | 14,660,936 | 14,800,488 | +139,552 |
| Default | 17,586,504 | 17,724,728 | +138,224 |

### Earlier native checks for text tokens

The [Inline and Line probes](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
added 4 px and 11 px respectively to max-content measurements. Each
change reached the token and the enclosing math row. Editing the text
reran both entries. A clean update reused them. The
[shaper](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/shaping.rs)
supplied 13 px and 19 px advances for Latin glyphs. The
[Block probe](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/block.rs)
observed empty tokens and tokens with an element child. A comment
between two text nodes kept the token on the inline path.

A Linux dev host installed the package and used the platform fonts at
device scale 1. It compared the same edits against Chromium 156.0.8078.79
in a 320 × 200 viewport. Each state checked five bounding rectangles
and all pixels returned by `Page::PaintInto`.

| Sample | Exact rectangles | Exact frames |
|---|---:|---:|
| Text fractions, font and rule changes | 95/95 | 19/19 |
| Identifiers, mixed children, empty and bidirectional text | 60/60 | 12/12 |
| Spacing and fraction regressions | 155/155 | 31/31 |
| Ordinary HTML control | 15/15 | 3/3 |

The standalone `RasterizePaintArtifact` inspection path uses default
font settings. All 31 text samples differed on that path, including
494 pixels in the first fraction. The HTML control also differed.
The table uses the page's configured renderer for every frame. It
does not cover native window capture, other platforms or release builds.

Five clients linked one dev Layout library. Only the two clients
selecting MathML retained its metric and algorithm implementations.
Each client retained all 13 `ILayoutEngine` methods. The stripped
Linux shared library sizes below include the text token implementation
in the last two entries of the MathML column.

| Configuration | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,909,320 | — | — |
| Block, Inline and Paint | 14,660,936 | 14,778,024 | +117,088 |
| Default | 17,586,504 | 17,702,264 | +115,760 |

## Earlier native checks for rows, spaces and fractions

A Linux dev host installed the standard math engine and used DejaVu Sans
and Liberation Sans. The reference was Chromium 156.0.8078.79 at 320 × 200
CSS pixels and device scale factor 1. The fixtures use colored spaces
so the fraction line, margins and child positions remain visible.

| Fixture | Checks | Result |
|---|---|---|
| Row and fraction | 19 states including zero and percentage rule thickness, a font switch, RTL and nested rows | 95 of 95 rectangles matched |
| Changing the in-flow pair | 12 states with zero to three children, absolute positioning, a new containing block and negative margins | 60 of 60 rectangles matched |
| Computed style | 21 states starting in normal or compact math, changing depth in both directions and switching fonts | All 84 samples matched on math style, depth, font size and height |

Before moving font sizing into Style, changing `displaystyle` left the
fraction at 23.25 px high instead of 19.75 px. There were 290 different
pixels. After the move, rasterizing the page's paint artifact matched
Chromium screenshots in all 31 geometry states, pixel for pixel. This
comparison ends before Rechrom window compositing. In the style fixtures
the number of matching samples rose from 44 to 84.

At `02190568a` the same host replaced the font metrics engine with one supplying scale
factors of 0.5 and 0.25. Starting at 20 px, the first two levels used
10 px and 5 px. Omitting the service yielded 14.2 px and 10.082 px.
The author size of 11 px survived in both configurations. The host also
checked typed refusal and release on six paths covering an absent engine,
text, operators, scripts, radicals and padding.

Five native clients linked the same dev Layout library. Each retained
all 13 `ILayoutEngine` methods. The client taking an external registry
was link-only. The other four constructed and dropped two engines each.
Only the two opt-in builds retained the math implementation's metric and
algorithm symbols. These are stripped Linux shared library sizes in bytes.

| Configuration | Without MathML | With MathML | Difference |
|---|---:|---:|---:|
| External registry | 9,908,984 | — | — |
| Block, Inline and Paint | 14,660,312 | 14,703,256 | +42,944 |
| Default | 17,585,928 | 17,627,832 | +41,904 |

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

## Earlier Wasm measurements of the host interfaces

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

## Earlier native Grid and Flex control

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
