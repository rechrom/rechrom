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
   finishes the [named-page retry](layout-named-pages.md) before the
   [page container](../../../crates/layout/paged/page_container/src/algorithm.rs)
   requests margin styles. An unusable author geometry discards its margin content
   along with the rest of the page style. Additional pages requested by
   positioning use the same placement code.
4. The border box remains the first child of each page container.
   [Margin boxes](../../../crates/layout/paged/page_container/src/margins.rs)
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
The [sizing helper](../../../crates/layout/paged/page_container/src/margin_sizes.rs)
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

### Generated images

A page margin can contain a sequence such as
`content: "L" url(logo.png) counter(page) "/" counter(pages)`. The logo
occupies one position in the inline sequence. It can appear on several
pages, each with its own anonymous box and the same decoded image.

| Owner | Responsibility |
|---|---|
| [Print style resolver](../../../crates/style/style/src/engine/page.rs) | Resolve margin styles for the accepted page name and index. Collect the fetched URLs selected by the cascade once per print pass, including the pass that resolves total page counts. |
| [Frame lifecycle](../../../crates/browser/browser/src/page/lifecycle/frame_step.rs) | After layout releases the document, transfer `TakePageImageSources()` to its document. Clean updates keep the existing set. Leaving print mode clears it. Hosts managing their own image discovery can keep the default empty result. |
| [Document](../../../crates/dom/dom_node/src/persistent_document.rs) and [resource scheduling](../../../crates/browser/browser/src/page/frame_resources.rs) | Associate the margin sources with the document separately from element styles. Changes in the reference revision request a resource turn even if layout found the first URL after ordinary discovery. A matching completion invalidates print style so the next pass sees the decoded resource. |
| [Margin builder](../../../crates/layout/paged/page_container/src/margins.rs) | Insert each image in content order. Text, quotes and counters still use the inline factory. The page box retains the children for the lifetime of that pagination result. |
| [Image creation](../../../crates/layout/layout_base/src/internal/layout_replaced/objects.rs) | Ask the owner's `IReplacedLayoutEngine` to create the anonymous image. Apply the inherited pseudo style, use `SetStyleImage` for natural size and retain the resource ID or gradient shader for Paint. Gradients match the parent size. A fetched PNG keeps its natural dimensions. |

The host selects `LayoutOptions.replaced` independently of
`LayoutOptions.paged`. The existing [replaced engine](layout-replaced.md)
handles image sizing and layout. A margin image retains its virtual
`LayoutImage` identity even though it has no DOM node. A host can omit
the replaced engine for a text-only header. A header that needs an image
then raises `UnsupportedLayout` at construction.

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

The image regression supplies a replaced engine and a bitmap provider.
Two documents reference different PNGs only in a margin. The test checks
a single URL for both pages, an anonymous image on each page, intrinsic
size, the exact resource ID passed to Paint, total page counts, clean
reuse, switching to screen and release after dropping the page.

An independent Linux dev host used the desktop system font service.
Chromium 156.0.8078.79 printed the same local documents to PDF.
The reference contained 68 image rectangles across 56 pages. The host
read the sheet-local rectangles, text and image bindings from Rechrom's
published fragments. The comparison rounds edges after accumulating
offsets. It covers single and repeated PNGs, gradients, mixed text, CSS
changes, page selectors, corners and different font families. The
portable host without system fonts used Roboto across the font cases.
All 68 sizes and resource bindings matched, but 20 images had different
horizontal positions. The offset ranged from one CSS pixel after the
letter L to eleven after four Ms in place of Liberation Mono. With the
desktop font service, all 56 pages matched the reference text and
image rectangles. These checks do not compare printed pixels, hardware
fitting or PDF export from Rechrom.

## Chromium references

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`

- `css/page_margins_style.h:15-55` and
  `css/resolver/style_resolver.cc:2272-2336` for the slots and inheritance.
- `css/page_rule_collector.cc:77-184` for selector and child matching.
- `style/content_data.cc:84-107`, `layout/layout_image.cc:54-58` and
  `layout/layout_image_resource_style_image.cc:80-92` for anonymous images,
  their natural dimensions and generated text.
- `css/resolver/style_resolver.cc:2333-2351` and
  `css/resolver/element_style_resources.cc:429-441` for resource loading.
  Blink also preloads the first unnamed page. Rechrom discovers margin
  URLs when resolving accepted pages, so initial layout may precede decode.
- `layout/page_container_layout_algorithm.cc:58-96,311-533,535-779,781-908`
  and `layout/page_container_layout_algorithm.h:96-126` for construction,
  sizing, order, auto margins and placement.
