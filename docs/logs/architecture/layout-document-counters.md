# Counters in generated document content

In `section::before { content: counters(chapter, ".") }` the value
depends on the attached ancestors and earlier siblings. A local edit can
change the text of a sibling whose layout object survives the edit.

## Ownership

| Owner | Responsibility | Lifetime |
| --- | --- | --- |
| `style` and `resolver` | Publish the computed author counter maps on successful style recalculation. Look up the originating element's scope and ancestors. Lists share the same maps. | One active rule bundle. The document holds an optional read-only `ICounterStyleResolver` with the computed definitions. No reference back to the document or active sheets. |
| `dom_node` and `dom` | Preserve `CounterContentData` among the ordered generated children. Attach a child through `LayoutTreeBuilder::AddCounter` at the corresponding position. | The projection retains the declaration through attachment. |
| `layout_base` | Reconcile the text source. Ordinary text, first-letter fragments and counters have distinct creation inputs. | Reuse a counter with the same declaration. Changes to the formatted number leave that declaration intact. |
| `inline_layout` | Construct `LayoutCounter` from `CounterCreation`. The installed inline formatter, line layout and item shaping handle its text. | The counter traces its declaration and view. The view counts live counters. |
| `list_markers` | Supply the implicit HTML `list-item` directive through the selected `IListLayoutEngine`. | Read the attached list, explicit start, reversed item count and item value at the time of the walk. |

## When values change

The source tree records changes when a counter is created, a directive
or style containment changes, or a corresponding scope attaches or
detaches. A targeted in-place restyle makes the same comparison before
replacing the retained input. These changes coalesce before the layout
base checks whether geometry is reusable. A view with no counters skips the
walk. The private
[attachment context](../../../crates/layout/layout_base/src/layout_engine/counters_attachment_context.rs)
visits the document element and its descendants in layout tree builder
order, including the pseudo-elements. It borrows nodes for one walk.

Each name has a stack. A reset replaces an earlier instance on a sibling.
It can also start a nested instance. An increment or set updates the current
instance or creates one if absent. The element's own directives apply
before entering its style containment boundary. Reads can cross the boundary.
Updates inside it leave the outer values intact. Leaving the scope discards
local instances.

For `counter()`, read the nearest value. For `counters()`, read the stack
from the inside out. `LayoutCounter::GenerateCounterText` joins the values
in display order, using the current definition for the entire stack. Missing
counters yield zero. As with [page margins](layout-page-counters.md), the
result omits [list marker](layout-lists.md#author-counter-styles) affixes.

A changed string goes through `LayoutText::SetTextIfNeeded`. A later
sibling can be outside a previously targeted subtree. Drop that target
and the partial font list when generated text changes.

The update trigger matters. In Chromium 156, changing only the start
of an ordered list from 7 to 12 leaves existing generated
`counter(list-item)` text at 7 and 8. The next counter directive update
reads 12 and 13. The default list marker has its own ordinal invalidation.
Changing only a custom counter style also leaves the generated string
intact until the next counter update. The walk reads the latest map at
that point, including definitions in enclosing tree scopes.

## Host changes

- Implement `IListLayoutEngine::ListItemCounter` when supplying a custom
  list service. Return an implicit `CounterDirectives` or `None`. Explicit
  CSS directives for `list-item` take precedence.
- Handle `PseudoContent::Counter` in exhaustive matches. An inline factory
  must forward `LayoutObjectCreation::counter` for document content as
  well as page margins.
- Code that initializes `StyleState` directly must provide `counter_styles`.
  Start with `None` until the document has computed author definitions.

## Verification and limits

The [browser tests](../../../crates/browser/browser/src/page/layout_output_tests/layout_packages/list.rs)
read the published inline fragments, check their object type and force
heap collection after edits. The selected list service adds 40 to the
initial value of an ordered list. Its generated numbers are 47 and 48,
then 52 and 53 after the counter update. Another document covers nested
resets and style containment. It changes the definitions in a separate
style element without replacing the content declaration.

On Linux, the dev build matched Chromium 156 in 41 document states at
device scale 1 with Roboto. All 210 measured rectangles matched, and all
41 screenshots had identical RGB pixels. The cases cover nested scopes,
lists, shadow trees, inserting and moving children, removing an ancestor,
and updating or clearing a pseudo-element's directives.

The implementation follows the configuration with CSS list counter
accounting disabled. Content-based CSS reversed resets, alternative
text for accessibility, the source scope of selectors such as `::part`
and `::slotted`, and anonymous `symbols()` in the content builder still
need work.

## Chromium sources

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`, under
`third_party/blink/renderer/core`.

- `dom/element.cc` lines 5773–5784 and `dom/pseudo_element.cc` lines 554–688
- `css/style_engine.cc` lines 773–784, 865–950, 3432–3441 and 4765–4789
- `css/counters_attachment_context.cc` lines 22–129, 207–401 and 482–664
- `style/content_data.cc` lines 116–126 and 162–170
- `layout/layout_counter.cc` lines 84–112
