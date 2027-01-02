# CSS page boxes and paper fitting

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
| `layout/paged/paged_layout/src/lib.rs` | The registry selects the root through `LayoutOptions.paged`. Its constructor takes a page container and a page area. All three implement `Measure` and `Layout`. A definite print root enters `Layout` directly. |
| `layout/paged/page_container/src/geometry.rs` | The container measures a sheet with the existing sizing functions from `layout_base`. The input is a computed style on a real anonymous block. |
| `layout/paged/paged_layout/src/algorithm.rs` | The root feeds the measured content size to the area, accepts or retries its page name and commits the completed page to the fragment tree. |
| `layout/paged/page_container/src/algorithm.rs` | The container wraps the accepted area or reuses its positioned border during the count pass. |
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
   margins. The source page encloses the border box and its margins. For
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
   its own borders and padding. To locate content on paper, add the
   scaled content inset to the snapped box position. Stitched queries use the
   previous break token's consumed block size.

## Fitting pages to paper

`PrintParams::new(size)` selects `PrintScalingOption::kSourceSize`. The
sheet then has the size of the source page. To fit to the default sheet,
set `print_scaling_option` to `PrintScalingOption::kCenterShrinkToFitPaper`
before calling `Page::SetPrintParams`. Both types are in `layout::values`.

The page container reads the original paper dimensions to the nearest
1/64 CSS pixel. For example, a width of 298 PDF points gives 397.328125
CSS pixels. Using the rounded viewport width of 398 would widen the output.
The container matches the paper orientation to each source page.
A square source keeps the printer orientation. The smaller paper-to-source
ratio across the two axes gives the scale, capped at one. Center the
scaled source page on the sheet, add the scaled margins and round the
border box origin once. The border box and area fragments keep their
source dimensions for fragmentation. Margin boxes use paper coordinates.

For example, a source page of 800 by 640 with 16 pixel margins has a
768 by 608 content area. On 400 by 320 paper, the border box starts at
(8, 8) and the scale is 0.5. A continuation still starts after 608
document pixels. At that same paper size a 240 by 160 source page with
16 pixel margins has its border box at (96, 96) and a scale of one.

## Printer edges

`layout::values::PrintParams::new(size)` gives the entire default
sheet to one page. An embedding can set `printable_area` to the
printer's nonempty `gfx::RectF` inside that sheet and pass the result to
`Page::SetPrintParams(Some(params))`. All dimensions are CSS pixels.
Passing `None` restores the screen. The supported values for
`pages_per_sheet` are 1, 2, 4, 6, 9 and 16. Invalid settings leave the
last accepted settings intact. Multi-page output also requires a nonempty
centered printable area in whole points.

With one page per sheet, the largest gap between the printable rectangle
and the four paper edges is the safe inset. The default paper supplies
this distance even when a named page requests a different size. With
multiple pages per sheet the layout inset is zero. The browser fits
the group inside the printable rectangle once.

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

When the destination shrinks, the layout algorithm converts the safe
inset back to source pixels, rounding up to a layout unit, and resolves
the inner box again. For example, with a scale of 0.5 and `clamp`, an
8 pixel safe inset on paper requires 16 source pixels on each edge.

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
- `target_scale` maps coordinates relative to the border box to paper.
  Use `paper_origin + target_scale * local_point` where `paper_origin`
  is the physical offset of the border box link. The container retains
  a non-unit scale in fragment rare data. A client using struct literals
  must supply the new fields on `PrintParams` and `PrintPageDescription`.
- `orientation` records the separate `page-orientation` descriptor.
  With `size: 144px 80px` and `page-orientation: rotate-left`, layout
  still uses 144 by 80. The finished sheet occupies 60 by 108 points,
  equivalent to 80 by 144 CSS pixels.
- `margins` records the space available for browser headers and footers.
  Layout measures from the physical sheet edges to the snapped border-box
  origin and its unrounded far edges. Each strip intersected by a generated
  margin box is reported as zero. A corner box can suppress two edges.
  To read the actual content area, use `StitchedPageContentRect(i)`.

## Recording an oriented sheet

With Paint installed, call [Page::PrintSheet](../../../crates/browser/browser/src/page/printing.rs)
to record a zero-based physical sheet. This one-up example assumes that CSS
selects `size: 320px 200px` and `page-orientation: rotate-left` for the
first page.

```rust
page.SetPrintPageArea(Some(layout::values::Size { width: 320., height: 200. }))?;
let sheet = page.PrintSheet(0)?;
assert_eq!(sheet.size_in_points.width(), 150);
assert_eq!(sheet.size_in_points.height(), 240);
let record = sheet.record;
```

The caller can keep the `cc_paint::PaintRecord` and its resources after the
Page closes. Replay at a uniform scale of `dpi / 72`. The enclosing target
needs the ceiling of each scaled physical dimension in pixels. The separate
[PrintPage](layout-paged-layout.md#recording-one-page) call still returns
the unrotated artifact in CSS pixels.

PrintSheet updates dirty layout, then reads each selected page's accepted
description before recording it. Let `s = 72 / 96`,
`W = round(s * width)` and `H = round(s * height)`. The rotation uses the
rounded paper edge, even when the page size in points is fractional.

| Orientation | Paper in points | Destination of CSS point (x, y) |
|---|---|---|
| upright | W × H | (s x, s y) |
| rotate-left | H × W | (s y, W − s x) |
| rotate-right | H × W | (H − s y, s x) |

Paint clips to the physical surface and appends the page's drawing commands
under this transform. The same turn covers the paper background, margin
boxes, border and document layers. Paper fitting and the page-area clip are
already part of that picture. Applying `target_scale` again here would make
a fitted document too small.

For a 211 × 137 CSS pixel page turned left, the surface is 103 × 158 points.
A 48 × 28 CSS pixel rectangle starting at (24, 20) occupies a 21 × 36 point
rectangle at (15, 104). The regression checks all pixels at 72 dpi. Other
cases replay at 96 and 144 dpi, edit the first page's orientation, and check
that page breaks and a previously held recording survive the change.

## Placing multiple pages on a sheet

```rust
let mut params = layout::values::PrintParams::new(layout::values::Size {
    width: 320., height: 200.,
});
params.pages_per_sheet = 2;
page.SetPrintParams(Some(params))?;
let count = page.PrintSheetCount()?;
for sheet_index in 0..count {
    let sheet = page.PrintSheet(sheet_index)?;
    // Replay sheet.record into sheet.size_in_points at the output DPI.
}
```

For three logical pages, `PrintSheet(1)` contains only the third page.
`PrintPage(1)` still records the second logical page. Both indices start
at zero. Counting sheets updates dirty layout without recording a page.
The browser prepares the frame tree once per requested sheet. Paint
converts each recording while its property nodes still describe that
page. Each placement has a separate destination clip. The sheet shares
one resource catalog and owns the combined resource revisions.

[Grid selection](../../../crates/browser/browser/src/page/nup.rs) follows
Chromium's whole-document conversion. The first page after rotation
determines the grid, even if a later sheet is requested first. A square
source follows the portrait rule. With one page per sheet each page
keeps its own oriented dimensions.

| Pages per sheet | Portrait first page, columns × rows | Landscape first page, columns × rows |
|---|---|---|
| 2 | 2 × 1 | 1 × 2 |
| 4 | 2 × 2 | 2 × 2 |
| 6 | 3 × 2 | 2 × 3 |
| 9 | 3 × 3 | 3 × 3 |
| 16 | 4 × 4 | 4 × 4 |

For 2 and 6 pages the paper takes the opposite orientation to the first page.
For square grids it follows that orientation. The default paper size
rounds down in points. Pages fill the grid from left to right, top to
bottom, preserving each oriented page's aspect ratio and centering it
in its own slot. Empty slots receive no drawing commands.

Round the printable rectangle inward to whole points. On each axis use
the larger of the two opposing margins on both sides. The entire grid
scales uniformly about the center of the paper to fit this rectangle.
For example, a 320 × 200 CSS pixel sheet with printable rectangle
(8, 4, 288, 176) has margins of 18 and 15 points after symmetrization.
A landscape sheet fits at 80% in the 204 × 120 point printable rectangle.
The grid occupies 192 × 120 points at (24, 15).

## Checks and limits

[Browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
cover fixed and named paper, orientation, page selectors, auto margins,
minimum and maximum sizes, unusable areas, fractional rounding, decoration
metadata, positioned continuations, stylesheet edits, screen scale and
screen restoration. The Chromium reference uses print backgrounds and
`preferCSSPageSize` enabled for source size or disabled for fitting.
Compare each page's projected fill rectangles in CSS pixels.
For a vector comparison use the PDF drawing transform and clip in points.
The enclosing PDF media box may be quantized independently. For example, a
207 × 135 point clip can be enclosed by a 206.88 × 135.12 point media box
in Chromium output. At 96 dpi this adds one row to the PDF replay. Check
the raster dimensions before comparing the common region.

The snapped border box defines the space for
[generated margin text](layout-margin-boxes.md). The
[total-page pass](layout-page-counters.md) keeps this border box and
its page area. The browser returns a vector record. PDF writing remains
open. These checks use a layout zoom of one.

## Source correspondence

Chromium `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`

- `css/resolver/style_resolver.cc:2182-2270,2372-2377` and
  `frame/local_frame_view.cc:942-1009` for page styles and initial zoom.
- `layout/pagination_utils.cc:29-68,83-124,150-206,256-335` for the
  desired size, logical axes, auto margins, scale and paper orientation.
  `platform/geometry/physical_size.h:108-110` and
  `platform/geometry/layout_unit.h:146-149` under the Blink renderer
  define the precision of the input size.
- `layout/pagination_utils.cc:127-148`, `layout/length_utils.cc:1406-1441`
  and `layout/page_container_layout_algorithm.cc:45-93,851-902` for
  printable insets and margin box placement.
- `css/parser/css_parser_fast_paths.cc:1323-1326` for the orientation
  keywords and `layout/pagination_utils.cc:490-544` for the description.
  The consumer applies the transform in Chromium's
  `components/printing/renderer/print_render_frame_helper.cc:2607-2646`
  and `printing/metafile_skia.cc:132-193`.
- `layout/paginated_root_layout_algorithm.cc:55-80,196-292` for retries,
  unusable page styles and over-constrained sheets.
- `layout/page_container_layout_algorithm.cc:25-43,167-237,279-308` for
  inset adjustment, the snapped destination and retained border geometry.
- `layout/page_border_box_layout_algorithm.cc:44-103` for the area origin,
  content writing mode and upward rounding.

For whole-document imposition, the same Chromium revision uses
`chrome/browser/ui/webui/print_preview/print_preview_ui.cc:738-751,890-924`,
`printing/page_setup.cc:108-125`, `printing/nup_parameters.cc:16-62`,
`pdf/pdfium/pdfium_print.cc:229-255,334-353` and
`pdf/pdf_transform.cc:34-47,78-85`. Its PDFium revision
`bd682d8a6d97d70f055a5591658475bd2043924a` positions each page in
`core/fpdfapi/edit/cpdf_npagetooneexporter.cpp:88-128`.
