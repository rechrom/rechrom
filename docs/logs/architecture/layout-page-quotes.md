# Generated quotes in page margins

A margin can mix strings, quotes and [page counters](layout-page-counters.md).
Only the generated text enters line layout. A quote also owns an
anonymous inline so the pseudo style and text fragment can change
independently of the page and its document.

```css
@page {
  margin: 20px;
  quotes: "«" "»" "‹" "›";
  @top-center {
    content: open-quote "Page " counter(page) "/" counter(pages) close-quote;
  }
}
```

## Ownership

| Owner under crates | Responsibility and feedback |
|---|---|
| `style/style_sheets/src/parsed_style_sheet.rs` | The rule set retains each page and its nested margins. The flat element-selector projection skips the page without reporting it as unsupported. |
| `style/resolve/resolver/src/style_resolver/presentation_attribute_style.rs` | A nonempty HTML `lang` becomes a string-valued locale hint. An empty attribute resets it. Author CSS and inheritance use the normal cascade. |
| `text/text_properties/src/layout_locale.rs` | The font description refers to a shared locale. Its first request for quotation marks resolves the two ICU pairs and caches four UTF-16 units. |
| `layout/paged/page_container/src/margins.rs` | A local depth starts at zero in each margin. The block accepts the inline before consuming its next depth. A total-count pass creates new margins. |
| `layout/layout_base/src/layout_quote.rs` | LayoutQuote holds a LayoutInline, the quote kind and depth. Page quotes have no DOM pseudo owner or containment scope. Tracing and destruction follow the inline tree. |
| `layout/inline/inline_layout/src/objects.rs` and `quote.rs` | The selected inline engine constructs the object and creates or updates its anonymous text fragment. The object calls back into the same factory after style and depth changes. |
| `layout/inline/inline_formatting` and `line_layout` | Generated fragments participate in the existing paragraph preparation, shaping, measurement and line layout. |

A host implementing `IInlineLayoutObjectEngine` must supply
`CreateQuote(QuoteType)` and `UpdateQuoteText(&mut LayoutQuote)`.
Both types are available through `layout::registry`. A wrapper can
delegate both calls to its selected inline implementation. The factory
returns the anonymous inline before style assignment. `UpdateQuoteText`
can run before attachment, then again after the margin supplies its
depth. This is an object lifecycle operation. The layout algorithms
keep their existing `Measure` and `Layout` interfaces.

## Depth and locale

An opening quote selects the current pair, then increments the depth.
A closing quote uses the previous pair and cannot decrement below zero.
The two silent forms still adjust the depth. A margin with only silent
content can have a nonempty background and border. Adjacent boxes and
following sheets start with independent depth.

An explicit `quotes` list supplies complete strings and repeats the last
pair at greater depths. An empty list from `quotes: none` suppresses text.
For `auto`, the font locale selects the ICU delimiters. Locale lookup
ignores ASCII case, normalizes separators and drops trailing subtags until
a match. The root pairs are “ ” and ‘ ’.

The [generator](../../../crates/text/text_break/generate_quotes.py)
takes the archive pinned in [the source notices](../../../third_party/NOTICE.chromium-quotes).
It resolves CLDR parent exceptions and partial delimiter sets before
omitting entries with the same pairs as their subtag fallback. The
checked-in table adds no runtime data or platform library dependency.

## Validation and scope

The [page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
read actual fragment text and sheet-local rectangles after layout.
They cover nested and unmatched quotes, silent forms, explicit pairs,
language fallback, stylesheet changes, heap collection, returning to screen
mode and total-page counters. The
[inline tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
replace the inline, formatting and line engines separately.
This covers page margins. Quotes across ordinary DOM pseudo-elements
need a document containment scope. [Generated page images](layout-margin-boxes.md#generated-images)
use the selected replaced engine. Print rasterization remains open.

## Chromium references

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer`

- `core/layout/page_container_layout_algorithm.cc` lines 471–533
- `core/style/content_data.cc` lines 189–194
- `core/layout/layout_quote.h` lines 40–121 and `layout_quote.cc` lines 39–156
- `core/html/html_element.cc` lines 455–460 and `core/dom/element.cc` lines 12683–12715
- `platform/text/layout_locale.cc` lines 73–134 and 339–366
