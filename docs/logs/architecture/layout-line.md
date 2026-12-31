# Line layout beneath inline formatting

At `10ec1e382`, a host that wanted to change line breaking had to replace
the entire formatter. Its private code also collected items, selected
script runs, shaped text and built the mapping used by editing.
The host can now keep those operations and supply one line engine.
The previous [Inline assembly report](layout-inline.md) describes the
outer choice in `LayoutOptions.inline`.

## Assembly and ownership

Paths below `crates/layout/inline/` follow the constructor chain.
`inline/` and `formatting/` group packages. Only the concrete owners have
Cargo manifests. Rust modules within each package are private.

| Parent | Constructor input | Package and implementation | Work |
|---|---|---|---|
| Layout host | `Arc<dyn IInlineLayoutEngine>` | [inline_layout](../../../crates/layout/inline/inline_layout/src/lib.rs) | The object and algorithm views share this instance. It owns construction, selection and combined text. |
| Inline | `Box<InlineAlgorithm>` | [formatting/inline_formatting](../../../crates/layout/inline/formatting/inline_formatting/src/engine.rs) | The formatter prepares the node for both algorithm calls and owns lazy editing offsets. |
| Formatter | `Box<dyn ILineLayoutEngine>` | [formatting/line_layout](../../../crates/layout/inline/formatting/line_layout/src/engine.rs) | The same engine measures widths, creates the paragraph context, lays out each line, fits text and reuses previous items. |
| Both children | Borrowed items, ranges and font | [formatting/inline_runs](../../../crates/layout/inline/formatting/inline_runs/src/lib.rs) | Shared segment operations and range shaping have no per-document service or registry slot. |

The host assembles the leaf first. See the [constructor example](../../../crates/layout/README.md#inline-layout-formatting-and-lines).
The Layout engine keeps the two views when the host releases its registry.
The two nested boxes live with their parent. Each invocation borrows the
node, constraints and any continuation. Prepared items stay on the node.

- `Measure` calls [measure.rs](../../../crates/layout/inline/formatting/line_layout/src/measure.rs).
  Intrinsic widths account for floats, cached max sizes and the same
  [line breaker](../../../crates/layout/inline/formatting/line_layout/src/line_breaker.rs)
  that content layout uses.
- `Layout` creates the private [InlineLayoutAlgorithm](../../../crates/layout/inline/formatting/line_layout/src/algorithm.rs)
  for the available space and break token. The result carries the line
  fragment and any continuation. The engine owns no current line between calls.
- [Block](../../../crates/layout/block/block_flow/src/inline.rs) lends
  `IInlineContainer`. The line engine borrows its builder, chooses the
  simple or optimal [stack context](../../../crates/layout/inline/formatting/line_layout/src/context.rs)
  and calls `LayoutLines`. Block reads parallel-flow tokens and passes the
  same context back through the installed algorithm. That context expires
  when the callback returns. Nested combined text asks the active formatter
  to prepare its own node through the current layout pass.
- Clean frames keep the previous result. When a later line changes, Block
  can ask the same line engine for reusable items and a resumption token.
  Editing outside a layout pass still follows the owning LayoutView.

## Font selection

[Segmentation](../../../crates/layout/inline/formatting/inline_formatting/src/segmentation.rs)
assigns bidi levels, script and orientation. [Shaping](../../../crates/layout/inline/formatting/inline_formatting/src/shaping.rs)
borrows the optional segment table and compatible prior items. A packed
run goes directly through `ShapeSingleRange`. A mixed run uses the segment
table and `ShapeWithRanges`. This follows Chromium's
[InlineNode::Reshape path](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/inline/inline_node.cc#L298-L314).
Preparation, rebreaking and text fitting pass offsets in the original UTF-16
buffer. Each caller controls spacing. The resolved platform font carries
the host's [IFontShapingEngine](../../../crates/text/font_engine/src/engine/components.rs)
through fallback and shaping. No additional shaper is installed in Layout.

## Migration

Use `InlineFormattingEngine::default()` in place of the previous unit
value. To customize lines, pass a boxed engine to
`InlineFormattingEngine::new`. A custom formatter moves `LayoutParagraph`,
`MeasureParagraphScale` and `ReuseLines` to its `ILineLayoutEngine` impl
and retains `PrepareLayoutIfNeeded` and `GetOffsetMapping` on
`IInlineFormattingEngine`. Both use the existing
`ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>>`.
Disabling the facade's default features removes all four Inline packages
from its dependency tree. Its algorithm contracts remain available.

## Page evidence

The [Inline Page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
inject the outer engine, formatter and line engine separately. They add
4, 7 and 11 CSS pixels respectively to max-content width. The parent
reflects the selected change while the child keeps its specified width.
Both algorithm calls reach the same instance on a second document and
after the child grows. Clean updates leave the counters unchanged.
Dropping the Page releases the probe.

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

## Linked Wasm sizes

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

## Desktop verification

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

## Focused checks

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
