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

With only generic `sans-serif` after Roboto the original width difference
remains. Chromium reports Liberation Sans. The Linux Rechrom trace shows
OpenAI Sans candidates followed by Noto Serif. Check the host's generic
family mapping separately. Current Wasm sizes are unmeasured.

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
