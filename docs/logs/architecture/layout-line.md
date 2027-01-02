# Inline layout, line breaking and shaping

`LayoutOptions.inline` selects one `IInlineLayoutEngine` for both object
construction and layout. The host may replace the whole branch, the
item formatter or the line algorithm. See the [constructor example](../../../crates/layout/README.md#inline-layout-formatting-and-lines)
and the [initial registration change](layout-inline.md).

## Assembly and ownership

| Scope | Owner | Per-call state and result |
|---|---|---|
| Paragraph | [InlineLayoutEngine](../../../crates/layout/inline/inline_layout/src/lib.rs) | Creates the paragraph context and owns fitting, reuse and the current attempt's breaker. Builds the line box from the selected items. |
| Horizontal line | [LineLayoutEngine](../../../crates/layout/inline/line_layout/src/engine.rs) | Measures intrinsic widths and advances the borrowed breaker over the item stream, filling a reusable `LineInfo`. |
| Text within an item | [ShapingLineBreaker](../../../crates/text/font_engine/src/fonts/shaping/shaping_line_breaker.rs) from FontEngine | Reads advances and safe break offsets from `ShapeResult`. Requests shaping for ranges whose edges cannot safely reuse the original run. |

[InlineFormattingEngine](../../../crates/layout/inline/inline_formatting/src/engine.rs)
is a direct child of Inline alongside the line algorithm. It collects and
prepares items, tries retained edits and maps offsets on demand.
[inline_runs](../../../crates/layout/inline/inline_runs/src/lib.rs) supplies
operations on shared ranges for preparation, line breaking and text fitting.

## Production path

The Chromium references below are under `third_party/blink/renderer/core/layout/inline/`
at `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`.

1. `inline_node.cc:1551,1888–1895,1932–1942` prepares and shapes runs before
   layout. Inline prepares the same node before intrinsic measurement.
   [Measure](../../../crates/layout/inline/line_layout/src/measure.rs) walks
   min-content and max-content opportunities as in `inline_node.cc:2010,2235,2251`.
2. Block lends its builder through `IInlineContainer::LayoutLines`.
   [Inline](../../../crates/layout/inline/inline_layout/src/context.rs)
   keeps the simple or optimal context alive throughout this callback.
   The [algorithm](../../../crates/layout/inline/inline_layout/src/algorithm.rs)
   checks for cached line data. Each fresh attempt starts a stack
   `LineBreaker` with the opportunity, floats and continuation token.
   See `inline_layout_algorithm.cc:1240–1251,1271–1278,1386`.
3. For a normal line, a retry without the ellipsis, paragraph balancing
   or scoring, Inline calls the same selected `ILineLayoutEngine`.
   `Layout` fills the borrowed output by running `NextLine`. Atomic items
   consume space as a unit. Text can break within an item. A line break
   carries the remaining offset to the next attempt. See
   `line_breaker.h:39–62` and `line_breaker.cc:893,1322,1603–1678`.
4. Inline consumes `LineInfo`, positions boxes and ruby annotations and
   publishes the line fragment. The engine object never retains the cursor
   or a borrow of the line across calls.

## Font selection

[Segmentation](../../../crates/layout/inline/inline_formatting/src/segmentation.rs)
assigns bidi levels, script and orientation. [Shaping](../../../crates/layout/inline/inline_formatting/src/shaping.rs)
borrows the optional segment table and compatible prior items. A packed
run goes directly through `ShapeSingleRange`. A mixed run uses the segment
table and `ShapeWithRanges`. This follows Chromium's
[InlineNode::Reshape path](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/inline/inline_node.cc#L298-L314).
Preparation, rebreaking and text fitting pass offsets in the original UTF-16
buffer. Each caller controls spacing. The resolved platform font carries
the host's [IFontShapingEngine](../../../crates/text/font_engine/src/engine/components.rs)
through fallback and shaping. No additional shaper is installed in Layout.

## Migration

- Pass a boxed `IInlineFormattingEngine` and a boxed `ILineLayoutEngine`
  directly to `InlineLayoutEngine::new`. The default item formatter is
  the unit value `InlineFormattingEngine`.
- A custom formatter implements `PrepareLayoutIfNeeded`, `GetOffsetMapping`
  and optionally `TryUpdateText`. Paragraph callbacks, `ReuseLines` and
  `MeasureParagraphScale` belong to `IInlineLayoutEngine`.
- With the `inline_layout` feature, `layout::registry` exports
  `ILineLayoutEngine` and `LineLayoutParams`. Implement
  `ILayoutAlgorithmEngine<LineLayoutParams<'a>, InlineMeasureParams<'a>, ()>`
  for the line algorithm. A decorator can check `IsContinuation` or
  override the available width and pass the borrow to `LineLayoutEngine`.
  The parent returns a `*const LayoutResult` as before. Disabling the
  feature keeps the parent contract available for a host implementation.

## Page evidence

The [Inline Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
replace the parent and the line algorithm separately. They add 4 and 11
CSS pixels respectively to max-content width. Both algorithm calls
reach the selected instance across documents and after the child grows.
A custom formatter separately sees preparation, edits and offset queries.

- A 44 px container fits two 20 px atomic items on one 12 px line.
  Limiting only the line algorithm to 30 px keeps the container at 44 px
  and produces two lines, 24 px high. The line engine sees the continuation.
- A 44 px paragraph starts with four lines. Widening the last inline block
  from 20 to 30 px increases the height from 48 to 60 px. The probe sees
  a continuation token and counts lines actually returned by successful
  reuse, so a fresh layout of the entire paragraph would fail this test.
- With Latin and Greek text, 1 px letter spacing and `text-fit:grow consistent`,
  Block passes the measured scale greater than one back to the selected
  engine. A clean update skips the second pass.
- The [font test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/shaping.rs)
  changes horizontal advances on the real shaper's output. In a
  `word-break:break-all` box, 13 and 19 px advances give 39 and 57 px for
  `abc`, 52 and 76 px for `abcd`, and two and three lines respectively for
  `abcdef` at 44 px. Shaping `abcαβγ` exposes ranges `0..3` and `3..6`
  against the same six-unit buffer. A clean frame adds no Latin shaping calls.

## Native comparison after moving the paragraph

The Linux dev application and headless Chromium used the same HTTP
fixture. Four 20 px items in 64 px split 3 + 1 normally and 2 + 2 with
`balance` and `pretty`. At 30 px each item took its own line. The box and
item rectangles matched for all four cases. The Latin break-all, two-line
clamp and ruby heights also matched. This measures geometry only.

With the same downloadable Liberation Sans, all ten cases matched,
including range widths and offsets for `abcαβγabc`. With the repository
Roboto subset, the Greek range used a fallback. Chromium measured
26.453125 px and Rechrom measured 28.359375 px. At 28 px the paragraph
therefore took three and four lines respectively. The binary from
`159df055d` produced the same difference before the move.

## Missing glyphs and the next CSS family

In `3124c5395`, even an explicit second downloadable family after
Roboto stayed idle if a later system face covered the Greek glyphs.
The [fallback iterator](../../../crates/text/font_engine/src/fonts/font_fallback_iterator.rs)
now checks CSS families when advancing between available families.
It passes the missing character hints to the
[resolved font](../../../crates/text/font_engine/src/resolver.rs).
The [web font registry](../../../crates/text/font_engine/src/web_fonts.rs)
checks weight, style and Unicode ranges up to the next available family.
A pending face covers its matching hints before a later download can
claim them. The document resource owner drains the resulting rule IDs.
Inline and LineLayout continue to consume the selected font's shape data.

This follows `platform/fonts/font_fallback_list.cc:148–187` and
`platform/fonts/font_fallback_iterator.cc:46–65,166–229` at Chromium
`6c1d401fcca5e1b0030563a90c2f2bba168e0c15`. The resolver regression uses two missing clusters separated by
a character covered by the primary face. Moving the available family
ahead of the dormant web font suppresses that download.

With Roboto followed by downloadable Liberation Sans, all ten native cases
match Chromium. Editing `abc` into `abcαβγabc`, deleting the Greek text
and reinserting it gives heights of 20, 60, 20 and 60 px. Each selected
font is fetched once and the third family stays unloaded.

## Linux generic families and item advances

At `78ac04e74`, changing the second family from the downloadable face to
`sans-serif` still produced four lines. The Linux host passed the generic
name directly to Fontconfig. The Rechrom trace included OpenAI Sans and
Noto Serif, while Chromium reported Liberation Sans for the Greek range.

Chromium's `chrome/browser/ui/prefs/prefs_tab_helper.cc` selects defaults
from `chrome/app/resources/locale_settings_linux.grd`. Blink's
`platform/fonts/generic_font_family_settings.cc` looks up a family list
by content script. In Rechrom, both LayoutLocale and the Linux host use
[the same script lookup](../../../crates/text/text_properties/src/locale_to_script_mapping.rs)
from `platform/text/locale_to_script_mapping.cc`. It checks a full locale
before removing suffixes. For example, `zh-HK` selects Traditional Han
and `zh-Hans-HK` selects Simplified Han.

The [Linux host](../../../crates/platform/platform_linux/src/system_font_provider.rs)
applies [Chrome's Linux defaults](../../../crates/platform/platform_linux/src/system_font_provider/generic_font_family_settings.rs)
for the English UI to `MatchGeneric`. Each candidate goes through the
[family matcher](../../../crates/platform/platform_linux/src/system_font_provider/fontconfig_matching.rs).
An empty result leaves the original generic available. The host returns
the physical face under the requested CSS name. The shaping engine supplies
its advances to line breaking.

Chromium's `components/services/font/font_service_app.cc` calls
`SkFontConfigInterfaceDirect::matchFamilyName` (Skia `cacf77bdba7ba7df8ea7236d7e14b08c658ff368`).
Fontconfig can append strong bindings to a default family even when the
specified name is absent. For example, this machine returned OpenAI Sans
for the uninstalled Noto Sans JP. The direct interface checks names against
the requested family, the first configured alias and Skia's metric
equivalence classes. If the direct match fails that check, the matcher
searches the sorted candidates. This lets the next preference, Noto Sans
CJK JP, win. Only contextual fallback sends the content language to
Fontconfig. The UI family follows `ui/linux/fallback_linux_ui.cc` for a
host without a toolkit. It queries a normal 12 px face without specifying
a family, then applies the requested weight and style to that family.

### One platform answer per requested family

[FontResolver](../../../crates/text/font_engine/src/resolver.rs) stores
faces for many requests in a shared catalog. A primary match alone did
not isolate the font group. In a Hindi paragraph, Noto Sans Devanagari
won the first position, but the Latin letters then came from Liberation
Sans admitted under the English `sans-serif` alias. After an exact host
match the group keeps only platform faces belonging to that answer,
alongside caller-owned faces such as CSS Unicode-range segments.
A missing glyph continues to the next CSS family or contextual fallback.

The standard family appended by `FontFallbackList::GetFontData` uses
the internal `-webkit-standard` generic. In the Linux preferences,
Devanagari and CJK have distinct standard and serif settings. The
Windows and CoreText hosts map the internal name to their existing
standard defaults. Android and Web already recognize it. Static catalogs
without the internal generic retain Style's initial serif fallback.

### Reusing an open face for a new role

The [font engine](../../../crates/text/font_engine/src/engine.rs) can
receive a contextual fallback with the same host ID as a previously
opened generic. For example, the Linux UI font can supply Latin text
missing from a Devanagari face. Discovery then produces no second open.
If the new metadata adds a family or role, the response itself must
invalidate the cached catalog and resolver. The new entry shares the
opened bytes, collection index and variations. A later change of rank
alone keeps the catalog. The regression test holds the original fragment
catalog across both responses and checks that its single entry survives.

### CSS local sources

The Linux host test also looks the selected face up by its PostScript
name. With Liberation Sans, the old `FcFontMatch` call returned the default
face, which failed the name check. Like Chromium's
`components/services/font/fontconfig_matching.cc`, the Linux host now
filters with `FcFontList`, first by PostScript name and then by full name.
The host keeps metadata for the matched face until the separate open.

[DocumentEngines::ConnectResources](../../../crates/browser/browser/src/page/frame_resources.rs)
binds the document fetcher's existing local resolver. Following
`core/css/local_font_face_source.cc:43–109`, it looks up a name when the
source is used. It checks that the document still belongs to the frame,
borrows the Page's current provider to complete that query and its exact
open, and leaves other pending requests to their lifecycle phase.
[The CSS face](../../../crates/browser/document_resources/src/resource_fetcher/font_face_resources.rs)
retains the opened bytes, collection index and variations under the
declared family. Only that family can select it. On a miss the fetcher
continues with the next source.

### Linux geometry at `cc8d0b5b6`

The same Linux dev executable and headless Chromium 156 compared ten
inline layouts and 27 max-content widths at device scale 1. With the
repository Roboto and generic `sans-serif`, the Greek range now measures
26.453125 px. The 28 px paragraph is 60 px high in both browsers. All ten
inline cases match, including range offsets. The separate edit sequence
still loads each used web font once. Two installed `local()` sources
(LiberationSans and Liberation Serif) and a missing name generated one
network request in each browser. Previously Rechrom fetched all three.

Exact width matches increased from 7 to 23 of 27 relative to `78ac04e74`.
Three monospace cases (ja, zh-Hans and zh-TW) are 1/64 px narrower.
The Hindi serif sample measures 80.84375 px against 81.671875 px. The
trace shows Noto Sans for its Latin letters where Chromium reports
Noto Serif. This comparison covers geometry and font requests.
Wasm sizes, release performance and pixel output were not measured.

### Linux character fallback for the same primary face

A CSS generic can affect the shape of a word even after the primary face
has been selected. On this Linux host, both `serif` and an explicit
`"Noto Serif Devanagari"` select Noto Serif Devanagari for Hindi. When
the same font lacks Latin letters, the last resort for `serif` is the
raw system serif. An explicit name alone uses the default family.
[SystemFontQuery::Fallback](../../../crates/text/font_engine/src/system_fonts.rs)
now carries `description.GenericFamily()`. Embedders constructing the query
directly should use `GenericFamilyType::kNoFamily` when there is no generic.
The collector keeps separate ranks for these requests even if the base
face ID, language and UTF-16 text agree.

[LinuxFontHost](../../../crates/platform/platform_linux/src/system_font_provider/font_fallback_linux.rs)
owns the Fontconfig sets for the lifetime of the provider's font context.
Following Chromium's `ui/gfx/font_fallback_linux.cc:441–516`, it sorts
scalable faces by locale and looks up coverage in that order. An ordinary
system match precedes last resort. When a WOFF2 container wins the
character query, the host treats it as unavailable for native SFNT use.
It then tries the original generic, sans and Arial, following Blink's
`alternate_font_family.h:106–125` and `font_cache_skia.cc:146–174`.
This stays within the existing metadata request. FontEngine opens the
selected face separately. Inline and LineLayout consume the resulting
advances through the same shaping interface.

At 16 px with a 20 px line height, `ABC देवनागरी` measures 81.671875 px
under `serif` and 80.84375 px with the explicit family alone. In an
81 px container this produces two lines and one line respectively.
At 80 px both wrap and at 82 px neither wraps. Adding `serif` after the
explicit family restores the first behavior. Widths and relative tops
of each range rectangle agree with Chromium in all nine cases.

Excluding WOFF2 in a temporary Fontconfig configuration makes a regular
Noto Sans face win the character query. In that environment both browsers
use Noto Sans for the Latin letters even with `serif`. All 33 Hindi
samples agree under each configuration. The initial matrix now matches
24 of 27 max-content widths. The three 1/64 px monospace differences
remain. These observations use a Linux dev build based on `a72946586`
and compare geometry against Debian Chromium 156 at device scale 1.

## Linux strike advances for inline layout

The browser's [native font services](../../../crates/platform/platform_system/src/lib.rs)
install one `FontRasterBackendFactory` through `FontComponents.raster`.
The Page and its frame environment share the factory. FontEngine asks it
for a backend when it prepares an admitted face. The factory caches the
backend by shared font data, collection index, family and variation axes.
The [implementation](../../../crates/graphics/raster/replay/paint_canvas/src/font_raster.rs)
lives in `paint_canvas` alongside replay. An owned font file remains shared
through SkData, including for collections. Borrowed file slices are copied.

This completes an existing path in
[HarfBuzzFace](../../../crates/text/font_engine/src/fonts/shaping/harfbuzz_face.rs).
Both the single-glyph and batched callbacks read Skia strike advances,
as in Blink's `skia_text_metrics.cc:17–72`. At 16 px the Linux Noto Sans
Mono CJK JP strike advances `A` by 524289 units of 16.16 fixed point.
The previous Linux assembly left the raster factory empty and HarfBuzz
produced 524288. The same `ShapeResult::SnappedWidth` now yields
8.015625 px instead of 8 px. The difference was visible in Canvas before
any line breaking. Inline still owns the breaker and LineLayout still
uses the shaped ranges in both `Measure` and `Layout`.

[Fontconfig defaults](../../../crates/platform/platform_linux/src/system_font_provider/font_render_params_linux.rs)
come from the empty query in Chromium's `ui/gfx/font_render_params_linux.cc`.
The native host supplies hinting and antialiasing preferences to the
measurement and replay paths. The tested host selects slight hinting,
which keeps linear advances in Skia's `SkTypeface_fontations.cpp:413–429`.
When constructing `FontRenderSettings` directly, use `..Default::default()`
to leave the host hinting preference unset and autohinting disabled.
This covers the page default at device scale 1. Per-family and per-size
Fontconfig overrides and fractional display scales need separate checks.

The [Skia build configuration](../../../crates/base/skia/build.rs) also
takes its Linux text gamma and contrast from Chromium's
[skia/BUILD.gn:112–119](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/skia/BUILD.gn#L112-L119).
Explicit embedding values still take precedence. These settings affect
coverage during drawing after the glyph positions have been computed.


On Linux dev at device scale 1, the build based on `5a94f7792` matched
Chromium 156 in all 156 element, Range and Canvas width comparisons.
The same cases previously matched in 117, 117 and 37 measurements,
respectively. All 27 generic-family comparisons and 24 line geometries
near a break threshold matched. With the strike backend alone, 5,832 of
446,400 pixels still differed on the threshold page. Applying the Linux
text gamma and contrast defaults brought the difference to zero.

At `588789273` all 48 min-content and max-content widths matched. One case still
produced eight lines where Chromium produced six. It used Hindi serif
text `ABC देवनागरी` in a 12.15625 px min-content box with
`word-break: break-all`. The difference concerns which breaks are
permitted after a combining mark.

## Resuming a break-all search

The [line algorithm](../../../crates/layout/inline/line_layout/src/line_breaker.rs)
selects the break policy for each item. Within a text item,
[ShapingLineBreaker](../../../crates/text/font_engine/src/fonts/shaping/shaping_line_breaker.rs)
uses the fitted width to propose a UTF-16 offset. Its backward probe and
its forward overflow search can both start inside the same shaped run.
See Blink `shaping_line_breaker.cc:389–416`.

[LazyLineBreakIterator](../../../crates/text/text_break/src/text_break_iterator.rs)
keeps the previous line-break class for one search, following
[Blink's iterator](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/platform/text/text_break_iterator.cc#L277-L337).
The initial class comes from the code point just before the starting
offset. During the scan, a combining mark leaves that class unchanged.
Previously the UTF-16 path walked backwards past marks at each candidate.
That also inherited a base class from before the search started.

For example, in `देवन` a search starting at the vowel sign at offset 1
can return 2. A new search starting at offset 2 sees the vowel sign as
its initial context and returns 3. The [iterator regression](../../../crates/text/font_engine/tests/text_break_iterator.rs)
checks both directions for Devanagari and Latin text. This state belongs
to the individual query. Paragraph continuation and intrinsic width
measurement use the same iterator API.

On Linux dev, the 12.15625 px Hindi case above now produces six lines
and a height of 120 px. All 48 intrinsic width cases matched Chromium in
width, height and Range rectangles. A second comparison used eight
Devanagari and Latin samples, eight width constraints and three wrapping
rules. Of the 64 break-all cases, 33 matched before this change and all
64 matched after it. All 128 normal and overflow-wrap anywhere controls
continued to match. The 24 threshold cases also kept their line geometry
and pixel match.

## Historical measurements at `af06d5f3a`

The following evidence covers the earlier formatter-owned line engine.
The trace names, package contents and linked sizes refer to that revision.

### Linked Wasm sizes

The same standalone Layout host was linked before and after this change.
Rust 1.98.0 targeted `wasm32-wasip1-threads` with tail calls, opt level 1,
16 codegen units, panic abort and LTO off. The last two columns use
Binaryen 125 `wasm-opt -Oz` and then Node 24 Brotli quality 11. Values
are bytes of the linked probe. These are separate from desktop builds.

| Host | Revision | Stripped | Optimized | Brotli |
|---|---|---:|---:|---:|
| Registry supplied by caller | Before | 1,336,144 | 1,049,481 | 340,598 |
| Registry supplied by caller | After | 1,336,199 | 1,049,535 | 340,685 |
| Block, Inline and paint | Before | 2,791,871 | 2,324,276 | 687,443 |
| Block, Inline and paint | After | 2,795,289 | 2,327,579 | 688,378 |
| Full defaults | Before | 5,455,682 | 4,513,620 | 1,335,523 |
| Full defaults | After | 5,459,110 | 4,517,319 | 1,336,858 |
| External line engine | After | 5,078,836 | 4,184,522 | 1,256,757 |

All seven maps retain the same 13 dynamic `ILayoutEngine` methods.
Node created and destroyed each complete default host twice on both
revisions. The two caller-supplied variants were link checks only.

The full host grows by 1,335 compressed bytes. Supplying only the line
engine externally removes 80,101 compressed bytes from that host before
adding the replacement. The map retains object construction, formatting
and editing, and drops `LineLayoutEngine`, `InlineLayoutAlgorithm` and
`InlineNodeComputeMinMaxSizes`. Five shared generic functions (168 bytes)
still come from the line archive. Default line layout contributes 604
mapped functions (165,478 bytes) before Binaryen in the full host.

### Desktop verification

A headless iteration build rendered the same two documents on Linux as
Chromium 156.0.8078.79 at 320 × 200 CSS px and DPR 1. Each document has
four atomic inlines and a forced break. The seven frames cover initial
layout, child growth, wrapping, a height change, nowrap, restored width
and a horizontal offset. The native comparison executable came from
`409371762`, before the upstream merge. The Wasm baseline above includes
that merge.

- All 70 rectangles matched Chromium. All 14 screenshots had zero
  changed RGBA pixels. A second run reproduced both results.
- The outer engine, formatter and line engine each recorded 9 measures
  and 39 layouts. Paragraph layout (17 calls) and reuse checks (4 calls)
  moved to `line_layout`. Both runs had the same counts.
- Offset mapping remained on the formatter. The earlier build recorded
  625 and 723 lookups. The new build recorded 1,448 and 1,073. The runs
  include browser queries and paint. These counts vary within a revision.
  A comparison with fixed frame counts on the same integration base is
  needed to attribute the difference. No release performance was measured.
- In a separate vertical writing document, the four rectangles for
  combined digits matched. The two Rechrom revisions produced identical
  pixels. Both differed from Chromium by 565 pixels within (9, 10) to
  (93, 24). The earlier [24 px displacement](layout-inline.md#additional-vertical-writing-fixture)
  was subsequently traced to [wrapper sizing](layout-combined-text.md).

The fixture used the Page WebSocket found through target discovery,
`Page.navigate`, `Runtime.evaluate`, PNG `Page.captureScreenshot` and
a layout recording retrieved with `Performance.snapshot`. It checks one
target and covers neither the local channel nor general event ordering.

### Focused checks

The browser and desktop app type-checked, including browser tests.
The formatter also type-checked with `expensive_dchecks`. Both native
hosts accepted options and manual registration, released the supplied
instance, and rejected a missing view or a pair from different engines.
The ladder rejected five deliberately added dependency edges in a temporary
copy, covering facade access, bypassing the formatter, a reverse dependency,
a shared package depending on its caller and Block importing the run helper.

| Suite | Passed |
|---|---:|
| Browser Page output, performance owners and table tests | 73 |
| Inline package and documentation tests | 1 |
| Layout source and dependency boundaries | 3 |
| Performance ownership contracts | 3 |
| Crate ladder | 5 |
| Multicolumn integration | 13 |
| Browser window performance attribution | 1 |
| Algorithm dispatch and registration | 7 |
| Total | 106 |

The existing C++ table comparison was ignored because the native
reference fixtures are missing. This run did not exercise the entire workspace.
