# Combined digits in a vertical line

At `15a42c84d` the vertical span's background and client rectangle were
correct. The first dark pixel of `42` appeared at x=34 instead of x=10.
Both vertical directions were affected. The
[original comparison](layout-inline.md#additional-vertical-writing-fixture)
also showed that checking the font orientation alone missed this failure.

## From font binding to the fragment

The anonymous `LayoutTextCombine` box was created before the platform
font had been resolved. Its style adjustment read a zero font height and
set width, min-width and max-width to zero. Preparation replaced the
horizontal font while preserving all three lengths. The containing inline
item had a 24 px width. Its zero-width child started at the far edge,
and PrePaint faithfully carried that position to the glyphs.

The default adjustments now live in
[inline_layout/src/combine.rs](../../../crates/layout/inline/inline_layout/src/combine.rs).
The [object engine](../../../crates/layout/inline/inline_layout/src/objects.rs)
implements `UpdateAnonymousTextCombineStyle` for the wrapper and
`AdjustCombinedTextStyle` for combined text inside it. The base retains
the object, its style assertion, and the order of the following steps.

1. During [creation](../../../crates/layout/layout_base/src/internal/layout_text_combine/layout_algo_inline_layout_text_combine_interface/layout_text_combine_members.rs),
   the wrapper asks its registered Inline object engine to adjust the
   builder. This happens before the first child is inserted. A host
   must read the inherited style from the supplied builder at this point.
2. [Normal propagation](../../../crates/layout/layout_base/src/internal/layout_object_hot/layout_invalidation_layout_object_hot_invalidation.rs)
   and creation share `LayoutObject::AnonymousStyleBuilder`.
3. During [font preparation](../../../crates/layout/layout_base/src/internal/boundary/layout_boundary/layout_invalidation_prepare_tree.rs)
   the parent has its resolved vertical font. Layout uses the same
   builder path and engine again, then resolves the horizontal font
   on the adjusted builder. The text child inherits that final style.

The default width is the vertical font's metric height. CSS line height
controls how the surrounding line positions the span. The height of the
wrapper is one em. This follows Blink's
[LayoutTextCombine::CreateAnonymous](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/layout_text_combine.cc#L30-L43)
and [StyleAdjuster](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_adjuster.cc#L433-L474).
The extra call during preparation accounts for the timing of font resolution
in Rechrom. The [line algorithm](layout-line.md) still owns `Measure` and
`Layout`. The [formatter](layout-inline-edit.md) and FontEngine still
own their respective parts of shaping.

## Verification

The [browser regression](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
observes creation and changes the selected engine's width by 7 px. It checks
the physical fragment after layout and again after increasing the font size
from 20 to 32 px. The default case also checks the local x coordinate.
Both vertical directions use the selected width.

The fragment probe used DejaVu Sans at 20 px with 8 px margins on two
inline blocks. The positions below are CSS pixels, with one x value per
writing direction. All eight wrapper fragments had zero local x after
the change, including the one-digit and four-digit cases.

| CSS line height | Vertical font height | Wrapper width before → after | Absolute x before → after | PrePaint x after |
|---:|---:|---:|---|---|
| 24 | 24 | 0 → 24 | 32, 72 → 8, 48 | 8, 48 |
| 36 | 24 | 0 → 24 | 38, 90 → 14, 66 | 14, 66 |

For `42` the scale remained 0.97947824 and the baseline remained 17 px.
The horizontal advances were 11.23046875 px per digit on both revisions.

## Linked package ownership

The standalone Layout host uses the [line probe settings](layout-line.md#linked-wasm-sizes).
Each row compares the same host across revisions. The external Inline
case uses the full set of other defaults and accepts a host-supplied
`Arc<dyn IInlineLayoutEngine>`. Values are linked bytes.

| Host | Stripped before → after | Optimized before → after | Brotli before → after |
|---|---:|---:|---:|
| External registry | 1,335,300 → 1,335,778 | 1,047,654 → 1,047,835 | 339,742 → 339,773 |
| Block, Inline and paint | 2,802,107 → 2,802,740 | 2,332,236 → 2,332,917 | 688,861 → 688,841 |
| All defaults | 5,468,112 → 5,468,580 | 4,523,769 → 4,524,393 | 1,336,842 → 1,338,053 |
| External Inline | 4,881,689 → 4,882,113 | 4,031,762 → 4,032,417 | 1,209,002 → 1,209,498 |

All eight link maps retain the same 13 dynamic Layout methods. In the full
host, the two named adjustments moved from `layout_base` (336 and 160
bytes) to `inline_layout` (312 and 160 bytes) before Binaryen. Supplying
Inline externally drops both default functions, the default formatter's
edit handler and the line algorithm on both revisions. The full compressed
host grew by 1,211 bytes. The external case omits 128,555 compressed bytes
at the new revision before adding the replacement implementation.

Node created and destroyed the minimal and full hosts twice each on both
revisions. The external hosts were link checks. The size comparison covers
standalone Layout, without the rest of the browser.

## Headless comparison

Chromium 156.0.8078.79 and the Linux iteration application loaded the
same page at 320 × 200 CSS pixels, DPR 1. Each frame contained a
vertical-rl and a vertical-lr inline block. CDP used `Page.navigate`,
`Runtime.evaluate` and `Page.captureScreenshot`. The test changed the
two text nodes through `replaceData`, then changed line height and font
size on the same page. All 32 text and client rectangle pairs matched
Chromium on both revisions. Pixel counts come from `tools/pixel_diff.py`.

| Stage | Differing pixels before | Differing pixels after |
|---|---:|---:|
| 42 at 20 px | 565 | 266 |
| 1 | 264 | 104 |
| 1234 | 658 | 394 |
| Restore 42 | 565 | 266 |
| 36 px CSS line height | 266 | 266 |
| 32 px font | 1,143 | 398 |
| 16 px font | 422 | 212 |
| Restore 20 px font and 24 px line height | 565 | 266 |

For the original sample, the two pairs of digits together occupied
x=34..92 before and x=10..68 after. Chromium also produced x=10..68.
The top dark pixel was y=10 here and y=11 in Chromium. Across the eight
frames the outer bounds of dark pixels differed by at most one pixel
per edge. Glyph pixels still differ. The next comparison should isolate
font selection and glyph rasterization using the same face and baseline.
No release timing was measured.

### Linux strike follow-up

A Linux dev build with [shared strike metrics and Chromium's Linux
text rendering defaults](layout-line.md#linux-strike-advances-for-inline-layout)
repeated the eight states at device scale 1. All 32 rectangle pairs and
all eight dark-pixel bounds matched Chromium 156. With only the strike
backend and hinting connected, the first frame differed by 218 pixels.
With the Linux gamma and contrast defaults all eight frames matched
pixel for pixel. This comparison used the dev profile.
