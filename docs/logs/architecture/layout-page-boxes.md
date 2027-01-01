# CSS page boxes and source-size printing

`Page::SetPrintPageArea(Some(size))` supplies the default physical sheet in
CSS pixels. A document can request a different size on any page. With
`@page :first { size: 96px 48px; margin: 4px 8px }` and a 120 by 60
default sheet, the first content area is 80 by 40. An element of height
`125vh` occupies 40 pixels there and 10 on the next sheet. That sheet gets
its full 120 by 60 area. Both sheets keep the same geometry when the
screen scale changes.

## Where the work belongs

| Location under `crates` | Owner and responsibility |
|---|---|
| `browser/browser/src/page/lifecycle/frame_environment.rs` | The host sets the default sheet and transitions between screen and print. |
| `layout/layout_base/src/internal/boundary/input.rs` | The printed root takes its size in CSS pixels. Screen layout keeps its existing frame zoom. |
| `style/resolve/resolver/src/style_resolver/match_rules/page.rs` | The document's selected resolver matches current rules. The existing style builder computes the size type and dimensions. |
| `layout/paged/paged_layout/src/lib.rs` | The registry selects the root through `LayoutOptions.paged`. Its constructor takes the page area algorithm. Both implement `Measure` and `Layout`. A definite print root enters `Layout` directly. |
| `layout/paged/paged_layout/src/geometry.rs` | Private geometry calculations for one page use the existing sizing functions from `layout_base`. The input is a computed style on a real anonymous block. |
| `layout/paged/paged_layout/src/algorithm.rs` | The root feeds the content size to its child and commits the accepted page to the fragment tree. |
| `layout/paged/page_area/src/lib.rs` | Block flow returns the area, propagated page name and next break token. For extra pages, positioning supplies the simplified layout callback. |
| `browser/browser/src/page/lifecycle/frame_step.rs` | The first accepted area supplies the document's viewport units. Media queries and viewport units in page rules continue to use the default sheet. |

The existing `paged` directory groups the parent and child packages. The
parent uses the page style service lent for this document update. The
resolver, its cache and the rule sets stay with Style. LayoutView traces
the anonymous boxes until the next full layout or detach. An ordinary
screen or a layout without the selected pagination service does not need
a page box. Reading a sheet uses the existing Layout query interface.

## From sheet to content

1. Read `GetPageSizeType()`. Auto uses the host default. Portrait and
   landscape orient its physical axes. A fixed size uses `PageSize()`,
   including lengths and named paper sizes already resolved by Style.
2. Convert to page writing mode. Calculate the border box with the same
   constraints and sizing functions used by block layout. Percentage
   decorations use both sheet axes. Distribute remaining space to auto
   margins. The final sheet encloses the border box and its margins. For
   example, adding `width: 60px; height: 20px` to the rule above gives
   a sheet of 76 by 28.
3. Subtract borders and padding. If either content dimension is below
   one pixel, fall back to the entire default sheet. Otherwise round up
   the area, convert to document axes and resume at the incoming break.
4. If the content selects another name, restyle the same anonymous
   container and try once more at that break. Allocate the border box
   only for the accepted result. The first accepted area also determines
   the initial containing block.
5. Keep the page area link at physical (0, 0) inside its border box,
   including in right-to-left and vertical flow. The border box retains
   its own borders and padding. To locate content on paper, combine the
   snapped box position with its content inset. Stitched queries use the
   previous break token's consumed block size.

## Printer edges

`layout::values::PrintParams::new(size)` gives the entire default
sheet to one page. An embedding can set `printable_area` to the
printer's nonempty `gfx::RectF` inside that sheet and pass the result to
`Page::SetPrintParams(Some(params))`. All dimensions are CSS pixels.
Passing `None` restores the screen. An invalid rectangle or zero
`pages_per_sheet` leaves the last accepted settings intact.

With one page per sheet, the largest gap between the printable rectangle
and the four paper edges is the safe inset. The default paper supplies
this distance even when a named page requests a different size. With
multiple pages per sheet the layout inset is zero. The output backend
would place the group inside the printable rectangle.

The outer sheet is resolved before the inset is applied. The inner
border box uses the existing block sizing rules, with all four paper
edges marked in its constraint space. For example, a 160 by 88 sheet
with printable rectangle (3, 2, 149, 80) has an 8 pixel safe inset.
With four 2 pixel author margins and no decorations, the results are

| `page-margin-safety` | Each margin | Page area |
|---|---|---|
| `none` | 2 | 156 × 84 |
| `clamp` | 8 | 144 × 72 |
| `add` | 10 | 140 × 68 |

Only a generated margin box's outward sides touch paper edges. When
both margins along such an axis are auto and the box fits, it can move
inward by borrowing space from the opposite margin. A corner can move
along both axes. The same rules apply when counters regenerate the
margin boxes around a retained page area.

## Reading an accepted page

On the resident `LayoutOutput` borrowed through `Query().Output()`,
`GetPageDescription(i)` returns a `layout::result::PrintPageDescription`
for a zero-based page index. It returns `None` on screen or outside the
page sequence. The query reads the accepted container after any named
page retry or total-page pass. It needs no new style resolution or layout.

- `size` is the physical sheet in CSS pixels before output rotation.
  `page_size_type` records the CSS size choice. For example, `size: portrait`
  can swap the default sheet dimensions before fragmentation.
- `orientation` records the separate `page-orientation` descriptor.
  With `size: 144px 80px` and `page-orientation: rotate-left`, layout
  still uses 144 by 80. A print backend would rotate the finished page
  onto an 80 by 144 surface.
- `margins` records the space available for browser headers and footers.
  Layout measures from the physical sheet edges to the snapped border-box
  origin and its unrounded far edges. Each strip intersected by a generated
  margin box is reported as zero. A corner box can suppress two edges.
  To read the actual content area, use `StitchedPageContentRect(i)`.

## Checks and limits

[Browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
cover fixed and named paper, orientation, page selectors, auto margins,
minimum and maximum sizes, unusable areas, fractional rounding, decoration
metadata, positioned continuations, stylesheet edits, screen scale and
screen restoration. The Chromium reference uses print backgrounds and
`preferCSSPageSize`. Compare the red fill rectangles per page in CSS pixels.
The enclosing PDF media box may be quantized. Rechrom checks the resident
fragments and the sheet-local translation. This validates layout geometry.
It does not validate a Rechrom PDF writer or printed border rasterization.

The snapped border box defines the space for
[generated margin text](layout-margin-boxes.md). The
[total-page pass](layout-page-counters.md) keeps this border box and
its page area. Fitting a source page to different physical paper,
placing multiple pages together and rotating a print canvas remain open.

## Source correspondence

Chromium `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`

- `css/resolver/style_resolver.cc:2182-2270,2372-2377` and
  `frame/local_frame_view.cc:942-1009` for page styles and initial zoom.
- `layout/pagination_utils.cc:83-124,150-206,284-313` for the desired size,
  the two logical axes, auto margins and source-size output.
- `layout/pagination_utils.cc:127-148`, `layout/length_utils.cc:1406-1441`
  and `layout/page_container_layout_algorithm.cc:45-93,851-902` for
  printable insets and margin box placement.
- `css/parser/css_parser_fast_paths.cc:1323-1326` for the orientation
  keywords and `layout/pagination_utils.cc:490-544` for the description.
  The consumer applies the transform in Chromium's
  `printing/metafile_skia.cc:136-164`.
- `layout/paginated_root_layout_algorithm.cc:55-80,196-292` for retries,
  unusable page styles and over-constrained sheets.
- `layout/page_container_layout_algorithm.cc:25-43,205-225,279-308` for
  the snapped destination and retained border geometry.
- `layout/page_border_box_layout_algorithm.cc:44-103` for the area origin,
  content writing mode and upward rounding.
