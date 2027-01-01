# Generated text in page margins

On a 160 by 88 CSS pixel sheet, these rules give the top edge 116 px
between the two corners. The center takes 36 px. Each side gets 40 px.
The letters belong to the sheet. They do not advance the document's
break token or reduce the area available to the next fragment.

```css
@page {
  margin: 12px 20px 16px 24px;
  font: 8px/10px sans-serif;
  @top-left   { content: "L" }
  @top-center { content: "C"; width: 36px }
  @top-right  { content: "R" }
}
```

## From a stylesheet to an accepted page

1. The [sheet parser](../../../crates/style/style_sheets/src/parsed_style_sheet.rs)
   dispatches allowed margin at-rules to `ConsumePageMarginRule`. A parent
   with only child rules participates in matching.
2. For one paginated update the [document](../../../crates/style/style/src/engine/page.rs)
   collects the physical slots used in active document-scope author rules.
   The default HTML rules set alignment but do not generate content. Each
   candidate goes through the selected `ResolvePageStyle` implementation
   with the page index, resolved name and `PageStyleRequest.margin`.
   The [collector](../../../crates/style/resolve/resolver/src/style_resolver/match_rules/page.rs)
   applies the matching nested declarations in cascade order with the
   page property filter. A margin inherits from the accepted page style.
   Root-relative lengths keep their root and viewport lengths use the
   default sheet.
3. The [pagination parent](../../../crates/layout/paged/paged_layout/src/algorithm.rs)
   finishes the [named-page retry](layout-named-pages.md) before requesting
   margin styles. An unusable author geometry discards its margin content
   along with the rest of the page style. Additional pages requested by
   positioning use the same placement code.
4. The border box remains the first child of each page container.
   [Margin boxes](../../../crates/layout/paged/paged_layout/src/margins.rs)
   follow it clockwise starting at the top left. The slots use physical
   paper edges even in vertical or right-to-left documents. The sheet
   margins come from the snapped destination of the border box.

### Embedding change

Implement `IPageStyleResolver::StyleForPageMargins(index, name, page)`.
The input page is rooted for the call. Return a
[`PageMarginsStyle`](../../../crates/layout/layout_style/src/style/page_style.rs)
with a computed style per participating `PageMarginSlot`, or
`PageMarginsStyle::default()` for a host without generated margins.
The document lease releases the resolver after the synchronous update.
Embedders implementing `ResolvePageStyle` receive `None` for the page and
`Some(slot)` for a margin in the request's `margin` field.

## Measurement, layout and ownership

The host selects `LayoutOptions.paged` and `LayoutOptions.inline`.
`PagedLayoutEngine` owns the page area child. Its two private margin
modules share the page builder, with no additional registry entries.
The [sizing helper](../../../crates/layout/paged/paged_layout/src/margin_sizes.rs)
gets min and max content contributions along the inline axis and uses a
block layout to obtain a content-dependent block length. An auto center
must fit against a mirrored pair of either side. Without a center, the
two sides share the edge using their intrinsic sizes. Corners have their
own two-axis constraints. Each resulting block uses the document's
selected block layout.

`LayoutView` retains anonymous page objects. They are created after the
attached tree's font pass. Each new margin block binds the computed font
through the document's resolver before its text inherits the style.
The [selected inline factory](../../../crates/layout/inline/inline_layout/src/objects.rs)
creates a generated text fragment without a DOM node. The regular
`inline_layout` → `inline_formatting` → `line_layout` path measures and
lays out the text. Formatting uses the existing font shaping service.
The paged package has no dependency on a concrete inline engine.
A clean frame keeps the fragments. Rebuilding or detaching the view
destroys the anonymous objects.

## Verification and limits

The [page tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
check retained text and snapped box edges against Chromium print
geometry for all sixteen slots, vertical and RTL documents, sizing,
selector changes, named pages and positioning. The
[inline test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
substitutes each layer and changes intrinsic widths. The resulting
margin split changes and a clean frame performs no extra line work.

Strings, [counters](layout-page-counters.md) and
[quotes](layout-page-quotes.md) produce content here.
An empty string can generate a box. `normal` and `none` suppress it.
Generated images are pending. The geometry
checks do not cover printed glyph pixels, hardware fitting or PDF export.

## Chromium references

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`

- `css/page_margins_style.h:15-55` and
  `css/resolver/style_resolver.cc:2272-2336` for the slots and inheritance.
- `css/page_rule_collector.cc:77-184` for selector and child matching.
- `style/content_data.cc:102-107` for generated text.
- `layout/page_container_layout_algorithm.cc:58-96,311-533,535-779,781-908`
  and `layout/page_container_layout_algorithm.h:96-126` for construction,
  sizing, order, auto margins and placement.
