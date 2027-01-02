# Fixed page areas in Layout

The first missing link was at the frame. The page environment carried a
print-media bit, but no writer supplied a page size. The optional root slot
had no default algorithm. The view's traced list of detached page objects
and its teardown path existed, but the allocation and result-storage calls
ended at unresolved symbols.

## Frame and root

`Page::SetPrintPageArea` supplies a fully printable sheet in CSS pixels.
`Page::SetPrintParams` also accepts a printable rectangle, a paper fitting
mode and the number of pages per sheet. Both send `FrameUpdate::SetPrintParams`.
A host that supplies only the paper size can use
`FrameUpdate::SetPrintParams(area.map(PrintParams::new))`, using
`layout::values::PrintParams`.

Direct Layout callers use `layout::mutation::FrameUpdate` for
`SetLayoutSize`, `SetPrintParams` and `PageStyleChanged`. Pass each variant
directly to `ILayoutEngine::UpdateFrame`. These three operations used to
go through `LayoutMutation`. They only update resident geometry and need
no document lease. A change to the paper settings invalidates the
published layout even when leaving print mode. Page style updates affect
only a paginated frame. Both follow the root invalidation in
`LocalFrameView::ForceLayoutForPagination` (local_frame_view.cc:3586-3606).

The main view retains the screen size separately and gives a replacement
document both current inputs. Each frame receives the media change.
Layout requires print media and print parameters before it selects the
paged root. This keeps an iframe at its own viewport. Repeating the same
parameters is a no-op. Changing the printable rectangle alone invalidates
page geometry and the initial viewport. The viewport and fragmentation
area use whole CSS pixels. The page container reads the original sheet
dimensions to preserve fractional printer sizes when
[fitting pages to paper](layout-page-boxes.md#fitting-pages-to-paper).

The viewport's writing mode can change font orientation before Layout
starts. The document's Style engine lends its active FontEngine as the
selector during viewport resolution. The previous selector is restored
when that call returns.

## Ownership and dependencies

| Owner | Location under crates/layout | Capability and lifetime |
|---|---|---|
| Host selection | layout/src/lib.rs | LayoutOptions.paged supplies one IPagedLayoutEngine shared through the registry. The default host installs PagedLayoutEngine. A bare registry omits it. |
| Shared contracts | layout_base/src/internal/layout_algorithm_set.rs | BlockLayoutParams and BlockMeasureParams are borrowed for one call. EmptyPageParams lends the positioning algorithm and receives page-count requests. |
| Breaks and retries | layout_base/src/layout_engine/fragmentation.rs | FragmentainerPass borrows one child for a sequence and keeps each trial separate from its incoming break. Multicol uses the same mechanism. |
| Algorithm retries | layout_base/src/internal/layout_algorithm.rs | RelayoutAlgorithm borrows the current algorithm and creates a fresh attempt at the same incoming token. |
| Root dispatch | layout_base/src/internal/block_node/layout_algo_block_block_node.rs | Selects the registered root and attributes root tracing. An absent paged algorithm reports UnsupportedLayout on paginated layout. |
| Scheduler | paged/paged_layout/src/lib.rs and algorithm.rs | Owns both boxed algorithms. Coordinates style retries, continuation tokens, positioning and the total-count pass. |
| Page container | paged/page_container/src/lib.rs and algorithm.rs | Measures a window on each attempt. Wraps accepted content with its border and margin boxes. |
| Document flow | paged/page_area/src/lib.rs | Measures anonymous block content and uses block_flow to lay out one page area. |
| Detached objects | layout_base/src/internal/layout_view | LayoutView traces anonymous page objects, destroys the previous sequence on full root layout and drains the remaining objects when detached. A cache hit retains the active sequence. |
| Positioning | positioning/out_of_flow/src/positioning.rs | Lends its simplified algorithm for an empty page. Fixed descendants use the separately installed repeater. |

The paged directory is a group. The scheduler depends on page_container,
page_area, layout_base, layout_geometry, foundation and browser_tracing.
The container uses layout_base, layout_geometry, foundation, browser_tracing,
layout_style and style_values. The area uses block_flow, layout_base and
browser_tracing. Neither child imports the other. All three use the
positioning contract through Layout. The view owns the detached blocks and each
block caches the result of its single page box. Content resumes from the
area's own break token. Positions within a printed page start at the page
container. Offsets of additional containers created by positioning are
used for the stitched document.

## One page at a time

The embedding passes `Box<PageContainerAlgorithm>` and `Box<BlockAlgorithm>`
to `PagedLayoutEngine::new(container, area)`. Use
`Box::new(PageContainerEngine)` as the first argument to keep the standard
paper rules with a custom area. The scheduler retains both instances
across document replacements. Each call borrows the inputs for that
attempt. The root still delegates intrinsic measurement to the area.

The [container](../../../crates/layout/paged/page_container/src/lib.rs)
selects `PageGeometry` as the fourth type argument of
`ILayoutAlgorithmEngine`. The default measurement result for existing
algorithms remains `MinMaxSizesResult`. Measuring a page resolves its
physical margins, paper fit, decoration, border and usable area together.
The area follows the document axes. The container and border follow the
page axes. If the area would be smaller than one CSS pixel on either
axis, the result requests the default sheet and discards the page style.

The scheduler tries the resulting size with the current incoming token.
A name change reuses the anonymous node and repeats measurement and flow.
Only an accepted area advances counters. The container receives
`PageContent::Area` from ordinary flow or the positioning callback.
It builds the border and attaches the margin boxes. When the total
becomes known the scheduler measures each container again, passing
`PageContent::ExistingBorder` to its layout call. This preserves placed
descendants without invoking block flow. Both children stay out of the
clean update path.

## Fragmentation and positioning

The document LayoutEngine owns the algorithm set. A
[FragmentainerPass](../../../crates/layout/layout_base/src/layout_engine/fragmentation.rs)
lives on the stack for one sequence. It borrows the selected child, supplies
its incoming block break token and validates the status and box type before
recording the next break. A second call to `Layout` replaces that candidate.
Only `Advance` moves to the next fragmentainer. A column can break before a
spanner without consuming height. The page progress check applies only to
accepted pages.

Within one call to `Layout`, the selected algorithm can discover a better
breakpoint. The shared
[relayout code](../../../crates/layout/layout_base/src/internal/layout_algorithm.rs)
starts a new builder with the same input token and initial geometry. The
current algorithm supplies the constructor and transfers its local state.
For example, a [multicol parent](layout-column-parts.md) borrows the same
column content engine again and starts with an empty gap accumulator.
Block preserves its line clamp state. The caller stays on the same
fragmentainer throughout these attempts.

A second retry can disable fragmentation when the box clips overflow.
The chosen breakpoint still determines where block layout stops. The
final attempt keeps the page name and skips creation of a child
continuation. The outer container still needs the original space
shortage to reconsider the break when its available height changes. This follows the two
decisions in Blink's `layout_algorithm.h` lines 199–291 and
`fragmentation_utils.cc` lines 748–760. The
[multicol regression](../../../crates/browser/browser/tests/multicol_layout.rs)
exercises both block and flex containers while toggling break avoidance.

`PagedLayoutEngine` implements `Measure`, `Layout` and `EmptyPage`. The parent
matches page styles and gives the area an anonymous page constraint space
in the document's writing direction. The area lays out the next fragment.
A changed page name permits one retry at the same break. Counters advance
after that decision. An extra page takes its template and token from the
preceding area and borrows positioning's simplified algorithm for the call.
The count pass reuses completed border boxes and skips the area algorithm.

The root uses the first accepted area's physical size for the initial
containing block. It converts the physical origin (0, 0) of each in-flow
sheet into the corresponding logical offset using that size. The default
sheet stays available to page style resolution. This distinction matters
for right and bottom insets, percentages, backdrops and reversed axes.
The positioning service drains ordinary candidates first. The builder
finds each top-layer child after its predecessor has completed layout.
When positioning is omitted the same traversal detects pending work.

## Page backgrounds

The sheet and border objects are detached from the document tree. Their
parent chains cannot identify the document that owns the printed canvas.
Within the current paint lease, follow the border box to its page area.
The area fragments the document's `LayoutView`. This also works for pages
added by positioning and wrappers rebuilt for the total page count.

| Paint query | Source |
|---|---|
| `PageCanvasStyle` on the page border | The live `LayoutView` style after checking that the document element has a box. This includes a background propagated from `body`. |
| `DocumentElementStyle` on either wrapper | The document element's own style, including when its background is transparent. |
| Background positioning size | `LayoutView::RootBox().StitchedSize()` across all fragments, including repeated decorations when the root uses `box-decoration-break: clone`. |
| Border and padding | The current page border fragment. |
| Sheet image origin | The link to that border fragment and the root's first paint offset. |
| Document image origin | The area's offset in the continuous fragmentation context. Vertical writing modes advance on the physical x axis. |

The box painter now borrows `FragmentPaintData::PageCanvasStyle()` in place of
`PaintFragmentCursor::DocumentElementBackground()`. Only the style crosses
this boundary. The screen canvas keeps its existing root and body selection.

The border fragment's style still supplies the print policy. With background
printing disabled, `print-color-adjust: exact` inherited from the document
element retains the canvas color. The color can come from a different element.
PrePaint omits the frame overflow clip and the embedding viewport clip for a
paginated root. The initial containing block sizes content, while the sheet
also includes the margins. Descendants still install their own clips.

The [page regressions](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
change page height, collect the layout heap and compare both page wrappers'
geometry. With a 320 px sheet height, 20 px vertical margins, 4 px borders
and 8 px vertical padding, consecutive areas start at 0, 256 and 512 px.
The 614 px root stays continuous. A separate 743 px flow with cloned root
decorations contributes 12 px per fragment, giving 779, 791 and 767 px over
three, four and two pages respectively.

A paint regression replays a 320 × 200 single sheet with 24 px horizontal
and 20 px vertical margins. It checks the first and last painted regions
and the white margins just beyond the bottom right corner. This catches a
clip ending at (272, 160) even when the background query correctly describes
a rectangle extending to (296, 180).

## Recording one page

`Page::PrintPage(index)` updates dirty layout, then requests a transient
recording through `PaintEngine::Update(Until::PrintPage(index))`. This path
requires print settings and Paint. The zero-based index selects one
logical page at every setting of `pages_per_sheet`. A missing page returns
an input error. Ordinary paint of the paginated document defaults to the
first page. Selecting another page keeps the compositor's artifact and
pending scroll updates in place.

`PrintPages` borrows the paginated root's children. The layout query and
the paint lease both use `GetPageContent(index)` to read the accepted
container, its border link and the previous area's break token. The result
describes two rectangles in CSS pixels.

| Field | Coordinates |
|---|---|
| `stitched` | Continuous document space. In vertical writing the previous break advances along the physical x axis. |
| `target` | Paper space. Scale the border's local content rectangle, then add the border link's offset. Header and footer reservations can differ from this offset. |

PrePaint inserts one transform and clip between the paginated root and the
page areas. Each area starts at its own offset in the continuous flow.
The shared transform maps a point `p` to
`target.origin + scale * (p - stitched.origin)`. The clip is `target`.
Changing the selection rebuilds this property ancestry so a recording held
by the caller can still be replayed. Repeated fixed-position fragments
stay with their areas. Sheet decorations and margin boxes remain outside
this clip. The border scales around its link offset.

The layer walk selects one page container for decorations and visits
document layers across the continuous flow. A 40 px box shifted down
140 px in a 160 px area contributes 20 px to each of two pages. Restricting
the document walk to the selected container would lose the second strip.
The browser tests also paint a half-scale sheet and select pages in the
order 2, 0, 1, 2 without another full layout. They replay held artifacts
after layout heap collection.

### Culling the continuous flow

[PageProperties](../../../crates/paint/prepaint/prepaint/src/pagination.rs)
keeps a cull rectangle in stitched coordinates alongside the transform and
destination clip. When [PrePaint](../../../crates/paint/prepaint/prepaint/src/walk.rs)
enters a page area it gives that area its own paint offset and the selected
page's cull rectangle. Every area receives the same window. This preserves
ink crossing a page break and works for negative x offsets in vertical
writing. Decorations stay outside this branch.

The regular cull updater maps the window into each layer's local space.
For paginated content, PrePaint disables the expansion used to prepare
for scrolling. Screen rendering retains the configured expansion policy.
Transform animations and other cases that require an infinite cull still
use the existing conservative decision. This change reduces recorded
drawing commands. Traversal still includes neighboring fragments.

A [two-page regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
prints a red page above a blue one. At 96 dpi the red page ends at
y = 142.5 pixels. Recording the blue fill that begins at this edge can
tint a partially covered row. The test compares each half of the sheet
with a recording where the other page is transparent. It checks every
pixel at 72, 96 and 144 dpi. A separate test checks the actual recorded
fills when selecting pages in the order 2, 0, 1, 2.

## Scope

The default sheet has zero margins. [Named pages](layout-named-pages.md),
[author margins](layout-page-margins.md) and [CSS page boxes](layout-page-boxes.md)
can change the area on each page. [Generated margin boxes](layout-margin-boxes.md)
follow the border box in the page container. Positioning can append
pages to the builder. The [counter pass](layout-page-counters.md) uses
that final sequence and retains the positioned page areas.
[Paper fitting](layout-page-boxes.md#fitting-pages-to-paper) belongs to
the page container. After layout the browser [turns the finished page](layout-page-boxes.md#recording-an-oriented-sheet)
and [places it on a physical sheet](layout-page-boxes.md#placing-multiple-pages-on-a-sheet).
Page counters and break tokens still advance by logical page. The print
dialog and PDF writer remain open.
The scheduler and both children implement `Measure` and `Layout`. A fixed
viewport enters `Layout` directly. These tests exercise page geometry
measurement but skip intrinsic measurement of the printed root.

## Chromium references

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`.

- `page/print_context.cc:71-91` and `frame/web_local_frame_impl.cc:472-485` supply the stitched cull rectangle.
- `frame/local_frame_view.cc:4303-4366` records a page outside the ordinary paint cycle. `paint/cull_rect_updater.cc:107-178,210-216` covers printing exceptions and disabling expansion.
- `frame/pagination_state.cc:73-122` and `paint/pre_paint_tree_walk.cc:1060-1107` place the continuous contents in the selected window.
- `paint/paint_property_tree_builder.cc:4771-4801` fits the border. `paint/box_fragment_painter.cc:1100-1152` selects the page container.
- `frame/local_frame.cc:2645-2660` and `paint/paint_property_tree_builder.cc:2946-2952` omit the frame clip for paginated layout.
- `paint/box_fragment_painter.cc:1782-1797,2205-2217` and `paint/box_painter_base.cc:620-650` select the canvas style and the page border's print policy.
- `paint/box_background_paint_context.cc:92-114,134-154,176-200` and `paint/view_painter.cc:345-354` select the positioning box, stitched size, edges and image origins.
- `frame/local_frame.cc:1570-1668` and `frame/local_frame_view.cc:3586-3667` describe frame selection, the initial containing block and teardown.
- `css/resolver/style_resolver.cc:3698-3701` and `style/computed_style.cc:3128-3136` update viewport font orientation.
- `layout/block_node.cc:1241-1250` and `layout/pagination_state.cc:22-40` store and own detached page boxes.
- `layout/paginated_root_layout_algorithm.cc:29-162,165-190,200-292` describes the sequence and extra pages. Its header at lines 120-122 marks intrinsic sizing unreachable.
- `layout/page_container_layout_algorithm.cc:279-308` and `layout/page_border_box_layout_algorithm.cc:24-103` build the wrappers and page area.
- `layout/pagination_utils.cc:208-243` and `layout/layout_view.cc:874-909` describe the initial containing block.
- `layout/out_of_flow_layout_part.cc:531-576,615-687,2867-2920` uses the containing block, visits top-layer children and can create additional fragmentainers.
- `layout/column_layout_algorithm.cc:913-968,995-1067,1622-1697` passes separate tokens for each balancing attempt and its continuation.

## Fragmentainer execution checks

The page tests exercise the public Page entry. The selected page-area
algorithm reduces a proposed width of 100 CSS pixels to 93. In page
coordinates the fixed cover spans (10, 5, 93, 50) and the bottom-right
badge occupies (91, 47, 8, 5). The decoration test checks both the sheet
origin and the page-area origin in RTL and vertical-rl.

An external Page host observed the incoming and outgoing token identities
on a document flowing from Cover to chapter. It saw the following attempts
in the final layout. The numbers label identities within that pass.

| Page | Area width × height | Input | Candidate | Consumed CSS px | Decision |
|---|---|---|---|---:|---|
| 1 | 120 × 60 | start | A | 60 | retry as Cover |
| 1 | 80 × 40 | start | B | 40 | accept |
| 2 | 80 × 40 | B | C | 80 | accept |
| 3 | 80 × 40 | C | D | 120 | retry as chapter |
| 3 | 114 × 50 | C | E | 130 | accept |
| 4 | 102 × 60 | E | end | — | finish |

The print viewport change caused two layout passes of six attempts each.
A subsequent clean update called no content algorithm. The host used
the page counter in a margin and released the injected child on teardown.

A separate Linux dev host compared page-local rectangles from the resident
Paint cursor with filled drawings in Chromium 156.0.8078.79 print output.
Coordinates are rounded to CSS pixels. The top-layer comparison tracks
both backdrops in drawing order and skips the unpainted flow container.
The second host replaced both the page-area and column-content children
and recorded 19 page continuations and 73 column continuations.

| Scenario | States | Matching pages | Matching visible rectangles |
|---|---:|---:|---:|
| Fixed and absolute positioning, modal and popover, mixed sheets, RTL and both vertical directions | 24 | 73/73 | 293/293 |
| Columns in paginated flow, balancing, spanner, named page and live changes | 10 | 24/24 | 71/71 |

These checks cover layout and ordering. They do not exercise a Rechrom
printer driver or PDF writer.

## Execution checks

The browser tests in
[layout_packages/paged.rs](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
enter through Page. They inspect the document's resident fragments and
the metadata published for Paint. They cover repeated size changes,
same-size transitions, rejected inputs, a screen resize during printing,
a blank document, forced breaks, media queries and a real child frame.
A forced heap collection after layout checks the lifetime of the detached
objects. Another pass mutates ordinary content into positioned content.
Omitting the page engine still allows non-paginated printing.

A supplied root uses a supplied area algorithm that reduces the flow
width from 120 to 113 CSS pixels. Both documents use the same instances.
Resending the same area and performing a clean update leaves the call
counts unchanged. A descendant at top 130 on a 60-pixel page asks that
root for two extra pages. The middle one is empty. Dropping the Page and
then the externally held root releases the nested provider.

Chromium 156.0.8078.79 supplied a separate reference for eleven fixed-page
cases. The comparison uses its printed page counts and local filled
rectangles against the Rust fragment assertions. Dimensions below are
CSS pixels.

| Case | Observed result |
|---|---|
| 145 high, page height 60, 90 or 200 | 60 + 60 + 25, 90 + 55, or 145 |
| Vertical right to left, same widths | 3, 2 or 1 pages with final fragment x of 35, 35 or 55 |
| Forced break after 20 | Second page starts with 15 at y = 0 |
| Absolute at 130 | Third page starts with an 8 by 10 box at y = 10 |
| Fixed at (4, 5) | One 8 by 7 box on each of the three pages |
| Print media with maximum width 120 | 80 splits into 60 and 20 |
| Empty document | One page |

The targeted run passed 87 tests. This includes 46 browser layout and
style tests, 25 column tests, 14 package, trace, DOM and dependency checks,
and two package examples. The browser tests and desktop application also
passed cargo check. The Layout facade passed cargo check with default
features disabled.

The native dev build also matched the reference browser on 104 screen
states across repeated table sections, column breaks, nesting, spanners,
positioning and DOM rectangles. All 104 pairs of viewport images had
identical RGB values. This screen comparison is separate from the eleven
printed geometry references.

### Replacing the page container

A [browser regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
installs a different page container while keeping the standard area.
It reserves 5 px during measurement and moves the border by 5 px
during layout. A 120 by 60 sheet with 10 px margins then lays out
95 px of content at x = 15. The first page receives two measurements
and one new border after the name changes to `Cover`. The next page
receives one of each. Both receive a further measurement and reuse
their borders for the final page numbers, 1/2 and 2/2.

Resending the sheet causes no further calls. A replacement document
uses the same instance for its initial page, two pages added by
positioning and the final count pass. The positioned child starts at
(5, 10) on page three. The test checks the remaining reference count
after dropping the page and the externally held root.

On Linux, 18 documents each ran at three heights and then returned
to their first height. Four of the documents used explicitly enabled
Grid Lanes. Across 72 print layouts the new code and `3c6fc9cb5`
agreed with Chromium 156.0.8078.79 on 214 pages and 284 colored item
rectangles. The native probe read whole CSS pixels from the Paint
cursor. The reference probe converted filled paths in Chromium print
output to CSS pixels, keeping three decimal places. This checks page
counts and item geometry only. It does not compare printed pixels,
printer media rounding or a Rechrom PDF writer.

### Linux client sizes for the container split

The same x86-64 test-profile dependencies and a standalone client
compiled with opt-level 1 kept six `ILayoutEngine` methods in each
configuration. The table gives bytes after stripping. All self-contained
clients constructed and released the engine twice.

| Registry | Before at `3c6fc9cb5` | With separate container | Change |
|---|---:|---:|---:|
| Supplied by caller | 10,349,032 | 10,349,400 | +368 |
| Minimal | 15,911,080 | 15,911,480 | +400 |
| Minimal with pagination | 16,038,008 | 16,048,344 | +10,336 |
| Full with pagination omitted in assembly | 18,758,312 | 18,758,632 | +320 |
| Full with pagination overridden to None | 18,882,040 | 18,892,360 | +10,320 |
| Full | 18,881,624 | 18,891,944 | +10,320 |

The first two clients and explicit omission linked none of the three
pagination implementations. Overriding the default retained all three.
These figures do not measure release size or runtime speed.

## Earlier Wasm measurements

The probes target wasm32-wasip1-threads. They keep the same toolchain,
tail calls, release opt-level 1, 16 codegen units, LTO off, panic abort,
and two exported operations. The optimized figures use Binaryen 125
with `wasm-opt -Oz --strip-debug --strip-producers`. Brotli uses quality
11 over the optimized module. The previous measurements reuse the
artifacts at 249f56127. All 10 link maps kept 13 ILayoutEngine methods.
Each self-contained host was instantiated and its engine created and
destroyed twice. The base expects an external registry.

| Host | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Previous base | 1,341,839 | 1,055,653 | 341,668 |
| Current base | 1,346,448 | 1,058,975 | 343,010 |
| Previous block, inline and positioning | 2,902,151 | 2,417,716 | 716,240 |
| Current block, inline and positioning | 2,905,002 | 2,419,224 | 717,067 |
| Current with pagination added to positioning | 2,911,058 | 2,422,714 | 718,353 |
| Previous with columns added to positioning | 2,924,673 | 2,436,239 | 723,119 |
| Current with columns added to positioning | 2,927,501 | 2,437,521 | 723,411 |
| Previous full | 5,520,045 | 4,566,981 | 1,348,096 |
| Current full with paged omitted | 5,523,283 | 4,568,290 | 1,348,166 |
| Current full | 5,528,979 | 4,571,164 | 1,347,798 |

Compared with the previous full host, the complete change costs 8,934 raw
and 4,183 optimized bytes. The compressed stream shrank by 298 bytes.
Within this revision, installing pagination adds 3,490 optimized bytes
to positioning or 2,874 to the full host with pagination omitted. These
deltas overlap. Compression can change in either direction with symbol
layout. The base retains the common frame state, dispatch and teardown.
The linked page_area and paged_layout implementations appeared only in
the two hosts that explicitly selected pagination. These measurements
describe standalone Layout probes. They do not measure a shipped browser.
