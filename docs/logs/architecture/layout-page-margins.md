# Author margins on fixed sheets

The host supplies the default sheet size in CSS pixels through
`Page::SetPrintPageArea`. The default margins
are zero. Each page gets a separate content area, including any extra
page created for an absolutely positioned descendant.

## Who owns the work

| Owner | Responsibility | Lifetime |
|---|---|---|
| `style_sheets` | Dispatch `@page` to the existing parser and store its declarations in the active rule set | Sheet |
| `style` | Lend the root style, rule owners, inherited custom properties, media and selected resolver through `IStyleEngine::PrintPageStyles` | One paginated update |
| `resolver` | Match the requested page, reuse the document's scoped rule collection and apply the selected cascade with the page property filter | One request |
| `layout_style` | Define `IPageStyleResolver` in [page_style.rs](../../../crates/layout/layout_style/src/style/page_style.rs) | Shared contract |
| `layout` and `layout_base` | Borrow the service in `Until::Paginated` and restore the previous document lease when the update returns or unwinds | One synchronous call |
| `paged_layout` | Choose the next area and decide whether to retry | Selected root |
| `page_container` | Measure page margins and area, then wrap accepted content | Child owned by the root |
| `page_area` | Lay out block flow at the resulting size from the incoming break token | Child owned by the root |

The host selects the style resolver with `StyleComponents.resolver` and
the pagination root with `LayoutOptions.paged`. The resolver owns its
cascade. Screen layout and print documents without active document-scope
author page rules use the existing settled path. Layout neither parses
CSS nor retains Style's caches. The page-style query returns a rooted
computed style. Each anonymous page box lives in the layout heap.

## A named first page

Take a 120 by 60 sheet. A 55 px tall block requests `page: Cover`.
The first attempt starts unnamed. The content returns `Cover`, so the
root retries the same incoming token with the style for `Cover`.
With `@page Cover { margin: 10px 20px }` the selected area is 80 by
40 and starts at (20, 10). The next sheet takes the remaining 15 px.
The retry reuses the sizing box before publishing either wrapper.
A subsequent change of name can retry from a non-null token. Only the accepted result advances
the page sequence. Both algorithms keep their `Measure` and `Layout`
methods. Fixed sheets enter `Layout` directly.

The page-local coordinates include margins. The stitched content
coordinates omit the margins and accumulate the actual consumed block
size. A stylesheet edit can change only page rules. A style pass for
the printed root sends `FrameUpdate::PageStyleChanged` to invalidate
its geometry even when all element styles compare equal. This is
conservative for unrelated print style changes. A clean frame skips
the notification.

## Source correspondence

Chromium revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`,
under `third_party/blink/renderer/core`.

- `css/parser/css_parser_impl.cc:1845-1884` consumes a page rule.
- `css/page_rule_collector.cc:44-184` matches names, first and left or
  right pages. Direction comes from the document element. Stable ordering
  by cascade layer and specificity stays local to each rule set.
- `css/resolver/style_resolver.cc:2182-2270` inherits from the root and
  cascades declarations in the page context.
- `layout/pagination_utils.cc:83-126,159-206` and
  `layout/paginated_root_layout_algorithm.cc:55-80,165-190,232-254`
  cover sheet geometry, fallback for unusable areas and the named retry.
  Horizontal percentages use sheet width and vertical ones use height.
- `layout/page_container_layout_algorithm.cc:279-308` and
  `layout/page_border_box_layout_algorithm.cc:24-103` position the
  border box and lay out the page area.

## Verification and limits

The [browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
compare sheet-local fragment rectangles with fills extracted from Chromium
156 print output. They cover fixed and percentage margins, invalid areas,
first and alternating pages, right-to-left and vertical writing, named
retries, layers, print media, inherited variables, positioned continuation,
stylesheet replacement and returning to a document without page rules.
An injected resolver sets the left margin to 13 px. The printed content
moves to x = 13 and shrinks to 103 px. The tests also check reuse on a
clean frame and release after document replacement.

[CSS page boxes](layout-page-boxes.md) can override the default size and
orientation and add borders and padding. The resolver also supplies
[generated margin text](layout-margin-boxes.md) for each accepted page.
[Page counters](layout-page-counters.md) use the resolved directives.
Printer fitting and PDF export remain open.
The [print viewport change](layout-print-viewport.md)
makes document viewport units and root client dimensions follow the
first area while retaining the default sheet for page declarations.
