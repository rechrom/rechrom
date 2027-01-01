# Page counters and retained page areas

A header such as `content: "Page " counter(page) " / " counter(pages)`
needs the total number of sheets after positioning. The width of the
generated text affects the [margin boxes](layout-margin-boxes.md).
The page area has already been laid out at that point.

## Ownership

Paths are relative to `crates/layout`. No new package is needed.

| Responsibility | Owner | Interface and lifetime |
| --- | --- | --- |
| Page sequence | `paged/paged_layout/src/algorithm.rs` | The host installs `IPagedLayoutEngine` through `LayoutOptions.paged`. The root owns a fresh counter context for each pass. |
| Counter scope | `paged/paged_layout/src/counters.rs` | Private to pagination. Uses resolved directives from the document element, accepted page and current margin. Returns values and reports a dependency on the final page count. |
| Flow | `paged/page_area/src/lib.rs` | The parent owns the selected block algorithm through `PagedLayoutEngine::new`. Both use `Measure` and `Layout`. The area returns the fragment, name and break token. |
| Generated children | `paged/paged_layout/src/margins.rs` | Borrows the document's selected inline factory. The enclosing anonymous block owns the text children. |
| Text creation | `inline/inline_layout/src/objects.rs` | The same inline engine creates ordinary text and counters and routes the resulting paragraph to the selected formatting and line engines. |
| Object lifetime | `layout_base/src/layout_counter.rs` | A counter is a text object. It traces its content and view because page boxes have no parent chain to the view. Creation and destruction update the view's counter count. |
| Representations | `layout_style/src/style/counter_style.rs` | Shared predefined values. `list_markers/src/marker.rs` also requests the suffix. The list engine owns ordinal lookup. |

The style builder accepts the implemented predefined list styles.
The resolver excludes overridable names from its matched properties cache.
The DOM tree builder passes the originating list item's style to the
selected list service. The marker pseudo style still governs its box.

The [page style resolver](layout-page-margins.md) supplies styles through
the current document lease. The root consumes those values synchronously.
The view retains the anonymous objects across clean frames and releases
them on the next full layout or detach.

## Sequencing

1. Seed the first pass from the document element. Resolve each tentative
   page and, on a name change, retry from the same incoming token. Advance
   counters only for an accepted page. A directive for `page` replaces
   its implicit increment. Page resets shadow the previous value until
   the next sheet. Page sets and increments persist. A margin's changes
   are local to that box.
2. Construct the anonymous text children in content order before
   measuring the margin. A request for `pages` records that the total is
   needed. Positioned content can append empty pages with provisional
   counters through `EmptyPage`.
3. After positioning, use the builder's final child count. If a margin
   requested the total or positioning added pages, start a fresh context
   at the first page, as in Blink. Rebuild the containers and margins
   with the final total. Keep each original border box result, including
   its area and positioned descendants. Replace the container at the
   original offset. This pass leaves the initial containing block alone.
4. On a clean frame, reuse the completed output. The next full layout
   starts a new sequence. Leaving print mode drops all page counters.

## Factory migration

The public `layout::registry::LayoutObjectCreation` gains `counter`.
Set it to `None` for ordinary objects and first-letter text. A supplied
inline factory should forward the complete creation record or return
a `LayoutCounter` for `Some(CounterCreation { content, view })`.
`LayoutCounter::GenerateCounterText` takes `Option<&CounterStyle>`.
`None` suppresses the representation. Unresolved names in generated counters use decimal.

## Evidence and limits

The [pagination tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
read inline fragment text, force heap collections, change the length of a
named flow and return to screen mode. A supplied page area narrows a
120 px area to 113 px. A three-page document with totals makes three
calls to that implementation. A positioned continuation can supply the
only reference to the total. The
[inline test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/inline.rs)
replaces each level independently. The
[list test](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/list.rs)
checks ordinal rollover, Roman range fallback, padding, kana and the circle
symbol, including suffixes. The native screen comparison embeds the
repository Roboto font and checks the position and width of the inline
box following each of six ordinal markers. The resolver tests verify
that decimal and circle can be cached and overridable names are excluded.

This covers page and margin scopes. [List markers](layout-lists.md#author-counter-styles)
resolve author definitions from active stylesheets. Page counters still
use predefined names. Nested document counters, language-specific numbering
systems and generated images remain open.
[Generated quotes](layout-page-quotes.md) share the same inline engine. Rechrom reads the
resident fragments. The reference PDF comes from Chromium.

## Chromium references

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15` under
`third_party/blink/renderer/core`

- `layout/paginated_root_layout_algorithm.cc` lines 42–49, 107–190
- `layout/page_container_layout_algorithm.cc` lines 226–263, 471–533
- `css/counters_attachment_context.cc` lines 56–111, 207–288, 341–480
- `style/content_data.cc` lines 116–126 and `layout/layout_counter.cc` lines 53–156
- `css/counter_style.cc` lines 149–219, 983–1081 and `css/ua_counter_style_map.cc` lines 32–470
- `layout/list/list_marker.cc` lines 159–215
- `css/properties/longhands/longhands_custom.cc` lines 6654–6695
