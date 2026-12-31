# Retaining prepared inline items during a text edit

At `af06d5f3a` a DOM character edit dirtied the parent for attachment.
The builder replaced the text after the old paragraph had lost its
prepared inputs. The existing paragraph editor had no production caller.
An injected font shaper saw all 37, 38 and 36 UTF-16 units on three
successive edits to a 36-unit Latin paragraph.

## Who owns a change

1. [DOM](../../../crates/dom/dom/src/layout_mapping/layout_mutations.rs)
   reads the pending editing nodes before clearing them. It lends Layout
   the current value of connected text whose parent needs attachment.
   It still runs the parent's normal whitespace and structural checks.
2. The [tree update](../../../crates/layout/layout_base/src/internal/layout_object_builder/layout_invalidation_managed_object_update.rs)
   checks for a single retained ordinary text object with valid items.
   It compares the stored source to the final value. A shared
   [TextDiffRange](../../../crates/layout/layout_base/src/internal/text_diff_range.rs)
   describes the enclosing change in UTF-16 units, excluding disjoint
   common prefix and suffix. The builder records the applied source so
   the subsequent attachment can recognize it.
3. [LayoutText](../../../crates/layout/layout_base/src/internal/layout_text/layout_algo_inline_layout_text_interface.rs)
   borrows the owning view's registered Inline engine through
   `IInlineFormattingEngine::TryUpdateText`. The default Inline engine
   passes that call to its one boxed formatter. A custom formatter may
   decline by keeping the default implementation. LayoutText then handles
   full invalidation. It always retains responsibility for layout and paint
   invalidation after a successful update.
4. The formatter's private [editing.rs](../../../crates/layout/inline/formatting/inline_formatting/src/editing.rs)
   checks the block, previous items, transformation and mapping before
   taking the paragraph data. Whole replacements, stale paragraphs,
   secure text, bidi controls, combined text and changes with a
   variable-length transform take the normal collection path. A stack
   editor rebuilds the items, checks common text again after whitespace
   processing and reuses shapes only at safe boundaries. It segments,
   shapes and associates the result before returning success.
5. [Line layout](layout-line.md) keeps its paired `Measure` and `Layout`
   operations. Both preparation and line breaking still use the selected
   font's shaping service through `inline_runs`. The edit callback has no
   independent engine, registry entry or line context.

During first attachment, converting `ß` to `SS` needs an offset map before
the text has a parent. Following the parent chain alone caused a null
dereference. The [mapping operations](../../../crates/layout/layout_base/src/internal/layout_text/layout_algo_inline_layout_text_interface/layout_text_members.rs)
can now reach the view through the document's live root binding at this
stage. The view continues to own the map.

Blink references at `6c1d401f` are
[Text::UpdateTextLayoutObject](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/text.cc#L466-L529),
[LayoutText::SetTextWithOffset](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/layout_text.cc#L812-L838),
[InlineNodeDataEditor](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/inline/inline_node.cc#L697-L1047)
and [LayoutObject::View](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/layout_object.h#L1729-L1732).

## Observable effects

The [browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
replace Inline and its formatter independently. They check the changed
range, accepted and declined edits, a clean frame, whole replacement,
mapping access and release. Fresh and edited uppercase text both match
`STRASSE`. The [font probe](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/shaping.rs)
sets 13 and 19 px advances. Widths for all three edits follow the chosen
advance while the shaper receives only part of the Latin buffer.

With the default shaper and a 20 px sans-serif font the same buffer
started at `abcdefghijklmnopqrstuvwxyz0123456789`. The ranges below are
half-open UTF-16 offsets into the current text.

| Operation | Previous range | Current range | Width on both revisions (px) |
|---|---|---|---:|
| Replace one unit at 12 with `WW` | 0..37 | 3..15 | 389.484375 |
| Insert `M` at 9 | 0..38 | 8..11 | 406.9375 |
| Delete two units at 10 | 0..36 | 9..11 | 392.03125 |
| Replace the entire buffer | 0..11 | 0..11 | 110.890625 |

All 12 widths across the Latin, Hebrew and Greek samples matched the
previous revision. Mixed scripts still reshape the relevant script runs.
Sixteen additional edits matched direct loads, including folded spaces,
preformatted whitespace, RTL, combining marks, a surrogate pair, letter
spacing, masked text and expanding uppercase. Two consecutive Page writes
restoring the original text also restored its width for all three scripts.
Each Page write can update the frame. A clean layout added no shaping
calls. These are behavioral observations.

## Standalone Wasm hosts

The probe uses the [same toolchain and options](layout-line.md#linked-wasm-sizes)
as the line split. Numbers cover the linked Layout host in bytes.
DOM delivery and the rest of the browser are outside this measurement.

| Host | Revision | Stripped | Optimized | Brotli |
|---|---|---:|---:|---:|
| Caller supplies registry | Before | 1,336,199 | 1,049,535 | 340,685 |
| Caller supplies registry | After | 1,335,300 | 1,047,654 | 339,742 |
| Block, Inline and paint | Before | 2,795,289 | 2,327,579 | 688,378 |
| Block, Inline and paint | After | 2,802,107 | 2,332,236 | 688,861 |
| Full defaults | Before | 5,459,110 | 4,517,319 | 1,336,858 |
| Full defaults | After | 5,468,112 | 4,523,769 | 1,336,842 |
| External line engine | After | 5,089,896 | 4,192,968 | 1,257,332 |
| External formatter | After | 4,894,575 | 4,040,413 | 1,210,891 |

All eight link maps retain the same 13 `ILayoutEngine` methods. The
two default configurations each completed two create/destroy cycles in
Node on both revisions. The external inputs were link checks only.

The full host gained 9,002 raw bytes and lost 16 compressed bytes.
With only the line engine supplied externally, the formatter retains
`InlineNodeSetTextWithOffset` and `InlineNodeGetOffsetMapping`. Supplying
the entire formatter externally removes both functions and the line
algorithm while keeping Inline object creation and the forwarding call.
The two external choices omit 79,510 and 125,951 compressed bytes
respectively, before adding the host's implementations.

## Native frame comparison

On Linux, a headless iteration build and Chromium 156.0.8078.79 loaded
the three samples at 460 × 200 CSS pixels, DPR 1. Each page had a
max-content box and a 140 px box with `word-break:break-all`. Both used
16 px DejaVu Sans with a 24 px line height. The CDP replay called
`replaceData` on both text nodes, then read the data and client rectangles
and captured each initial, replaced, inserted, deleted and fully replaced
frame. All 30 text and rectangle pairs matched Chromium. Across the 15
frames no Rechrom pixel changed from the parent revision. Comparing
Rechrom to Chromium still showed 1,100 to 4,292 differing pixels per
frame, unchanged from the baseline.

Tracing only the four edits after navigation recorded eight formatter
edit calls on each page. Formatter and line engine counts agreed for both
measurement and layout. The three pages each used four measurements,
and the layout counts were 14, 11 and 11. Trace counts establish dispatch
only. No release timing was measured.
