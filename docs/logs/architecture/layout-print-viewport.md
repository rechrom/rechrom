# Print viewport and the first page

[CSS page boxes](layout-page-boxes.md) can change the size and insets of
individual pages. The default sheet determines the
width and height media features and the viewport for `@page` declarations.
The first page's content area determines viewport lengths in the document.
These lengths keep their basis on subsequent pages, even when page names
and margins change. The accepted area already uses CSS pixels even when
the screen has a different layout zoom.

On a 120 by 60 CSS px sheet, `@page Cover { margin: 10px 20px }` leaves
an 80 by 40 first area. A block sized to `50vw` by `50vh` occupies 40 by
20 px. A print query for `max-width: 80px` stays false. If the page
margin itself is `10vh 10vw`, the insets are 6 and 12 px. The resulting
96 by 48 area gives a 48 by 24 block.

## Owners and feedback

| Owner | Input and result |
|---|---|
| Browser's `LocalFrameView` | Retains the host's sheet and the first area in CSS pixels. Changing the sheet, leaving print mode or adopting a new document clears the previous estimate. |
| `style_model` | Builds media values from `FrameMediaFacts`. Only a printed frame with an initial containing block overrides the small, large and dynamic dimensions used for viewport units. |
| `style` and `resolver` | Borrow the active document rules and selected cascade. `ForPageBox` gives page declarations a local copy with the sheet dimensions, keeping page margins independent of their own result. |
| `cascade` | A writing-mode declaration can change axes after the cascade has already borrowed conversion data. Invalidate those data when the builder changes writing mode, before applying later lengths. |
| `style_builder` | Converts logical viewport lengths using the target writing mode. Min and max units use the physical dimensions. These conversions also serve screen layout. |
| `paged_layout` | Sets the tentative initial containing block on the view before laying out page zero. A named retry replaces the estimate. The accepted page area supplies the final physical size, including any adjustment by the selected child. |
| `layout_base` | Keeps the default sheet in the document's existing layout facts. LayoutView supplies the initial containing block to root client metrics and viewport-unit readers. |
| Browser's frame lifecycle | Reads `StitchedPageContentRect(0)` from the resident output. If the accepted size differs from the estimate, it updates the frame's style inputs before the container-query and post-layout steps. |

The host still chooses `LayoutOptions.paged` and `StyleComponents.resolver`.
The default pagination root owns its area algorithm. Both keep the
`Measure` and `Layout` contract. Fixed sheets enter `Layout` directly.
Feedback carries dimensions over the existing output and media interfaces.
No style resolver or layout object changes owners.

The first estimate for a fresh document is the sheet. The frame can
correct it once during that layout update. This also covers a first name
discovered during pagination. An unchanged result keeps the normal clean
path. The correction reuses Style's viewport invalidation and may require
one extra layout even when the first area differs only by fixed margins.
Print fitting, CSS sheet selection and page margin boxes remain open.

## Host migration

Hosts constructing `FrameMediaFacts` directly can set
`print_initial_containing_block: None` before pagination and on screen.
Pass `Some(foundation::LayoutSize { width, height })` in CSS pixels once the
first area is known. Existing callers using `..Default::default()` get
`None`. The public `Page::SetPrintPageArea` call is unchanged.

## Verification

[Browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
exercise named retries, later pages, edits to page rules, sheet resizing,
navigation, screen restoration and child frames. A replacement page area
algorithm takes 7 px off a 100 px proposal. Its `100vw` child becomes 93 px
wide. A second clean frame leaves the call count unchanged. Tests check
document element client dimensions separately from the content fragments.

The Chromium 156 comparison uses 19 print fixtures. The reference
rectangles come from filled boxes in Chromium PDFs. The Rechrom tests
read resident layout fragments. A separate screen check in the native
application switches between horizontal and vertical writing for four
viewport unit families and restores the original style. The 27 element
rectangles and client sizes matched Chromium. All nine 480 by 320
screenshots matched pixel for pixel in RGB.

Source correspondence uses Chromium revision
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`.

- `frame/local_frame_view.cc:942-1009,3586-3638` supplies viewport units and
  corrects the initial containing block after discovering the first page.
- `layout/pagination_utils.cc:208-243` uses the first accepted page.
- `layout/layout_view.cc:808-814,954-1005` separates layout size, viewport
  units and the default print media size.
- `css/resolver/style_resolver.cc:2145-2178,2208-2210` temporarily uses the
  default sheet while resolving page styles.
- `css/resolver/style_resolver_state.cc:347-353` invalidates conversion data
  after a writing-mode change.
- `css/css_length_resolver.cc:11-117,179-249` selects viewport axes.
