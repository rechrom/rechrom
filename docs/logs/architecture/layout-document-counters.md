# Counters in generated document content

In `section::before { content: counters(chapter, ".") }` the value
depends on the attached ancestors and earlier siblings. A local edit can
change the text of a sibling whose layout object survives the edit.

## Ownership

| Owner | Responsibility | Lifetime |
| --- | --- | --- |
| `style` and `resolver` | Publish the computed author counter maps on successful style recalculation. Look up the winning declaration's scope and ancestors. Lists share the same maps. | One active rule bundle. The document holds an optional read-only `ICounterStyleResolver` with the computed definitions. No reference back to the document or active sheets. |
| `dom_node` and `dom` | Preserve `CounterContentData` among the ordered generated children. Attach a child through `LayoutTreeBuilder::AddCounter` at the corresponding position. | The projection retains the declaration through attachment. |
| `layout_base` | Reconcile the text source. Ordinary text, first-letter fragments and counters have distinct creation inputs. | Reuse a counter with the same declaration. Changes to the formatted number leave that declaration intact. |
| `inline_layout` | Construct `LayoutCounter` from `CounterCreation`. The installed inline formatter, line layout and item shaping handle its text. | The counter traces its declaration and view. The view counts live counters. |
| `list_markers` | Supply the implicit HTML `list-item` directive through the selected `IListLayoutEngine`. | Read the attached list, explicit start, reversed item count and item value at the time of the walk. |

## Which tree defines the style

A document and its shadow root can both define `@counter-style Key`.
The element's position determines the counter **value**. The declaration
that wins the cascade determines where to look up **Key**.

| Winning rule | Element lives in | Start the lookup in |
| --- | --- | --- |
| Document rule on `x-host::part(label)::before` | Shadow tree | Document |
| Shadow rule on `slot::slotted(div)::after` | Light tree | Slot's shadow tree |
| Shadow rule on `:host::before` | Host's enclosing tree | Host's shadow tree |
| Inline `list-style-type` | Any tree | Element's own tree |

The [pseudo-element inventory](../../../crates/style/style/src/engine/rules.rs)
passes the same style request through the host, slotted, element and
outer part rules. The placeholder keeps its UA implementation element.
The collector calls the selected matcher through `self.matching.Match(...)`
and records each author scope in `MatchResult`. The resolver lends this
result to the configured cascade through `engine.Apply(...)`. After
substitution, the cascade uses the winning rule's tree order to populate
the two identifiers in each counter function. An adopted stylesheet
keeps the original declarations for its other shadow roots.

The document creates a shared identity on the first scoped reference in
each shadow tree. It contains the arena and root node IDs. The document
scope keeps its null binding. The document owns the GC roots, and neither
a declaration nor a computed style keeps the document alive. Tree-scoped
references prevent reuse through the matched properties cache.

The resolver binds a marker during style resolution. A generated counter
stores its tree identity in `CounterData` and looks up the current map
when its text needs to be updated. The call
`styles.FindCounterStyle(root, name)` uses the current document's
read-only resolver. The list service and inline formatter
receive the same inputs they use for local rules.

## When values change

The source tree records changes when a counter is created, a directive
or style containment changes, or a corresponding scope attaches or
detaches. A targeted in-place restyle makes the same comparison before
replacing the retained input. These changes coalesce before the layout
base checks whether geometry is reusable. A view with no counters skips the
walk. The private
[attachment context](../../../crates/layout/layout_base/src/layout_engine/counters_attachment_context.rs)
visits the document element and its descendants in layout tree builder
order, including the pseudo-elements. The call `counters.Update(root)`
consumes the context. It borrows the list service chosen at assembly
and calls `lists.ListItemCounter(element)` for implicit HTML directives.
The context releases all node references when the walk finishes.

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
- Style publishes counter definitions through `IStyleDocument::SetCounterStyles` on a
  successful pass. Layout calls `document.Query().FindCounterStyle(scope, name)`.
  A pass without new dependencies preserves the previous definitions.
- Pass a `StyleRequest` to `CollectShadowRuleMatchesInto`. A custom
  `match_result::TreeScope` supplies its arena root through `RootNode`.
  The default represents the document.
- `CSSValueTreeScope::PopulateWithTreeScope` returns an owned `ValueRef`.
  Keep that handle while borrowing the result. The resolver callback
  `ICounterStyleResolver::FindCounterStyle` receives the declaring root.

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

A separate comparison used different definitions of `Key` in the document
and its shadow roots. The previous build matched 62 of 134 rectangles
and one of 37 screenshots. After binding the declaration's scope all 134
rectangles and 37 screenshots matched. These cases include `::marker`,
changing `exportparts` across two boundaries, `!important` rules, variable
substitution and adopting one sheet in two shadow roots. A Page regression
checks that the published text changes from `AX` to `BY` after collection.
The same build also matched the 175 rectangles and 31 screenshots in the
ordinary document, list and local shadow controls.

The implementation follows the configuration with CSS list counter
accounting disabled. Content-based CSS reversed resets, alternative
text for accessibility and anonymous `symbols()` in the content builder
still need work. The pinned Chromium revision lists
`CSSCounterStyleSymbolsFunction` as experimental.

## Chromium sources

Revision `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`, under
`third_party/blink/renderer/core`.

- `css/resolver/style_resolver.cc` lines 1030–1048 and `css/resolver/style_cascade.cc` lines 991–998 and 3110–3128
- `css/css_value_list.cc` lines 128–154 and `css/css_custom_ident_value.cc` lines 108–125
- `css/css_counter_content_value.cc` lines 41–50 and `css/css_counter_content_value.h` lines 51–80
- `css/properties/longhands/longhands_custom.cc` lines 3218–3228 and 6677–6695
- `style/list_style_type_data.cc` lines 80–99
- `dom/element.cc` lines 5773–5784 and `dom/pseudo_element.cc` lines 554–688
- `css/style_engine.cc` lines 773–784, 865–950, 3432–3441 and 4765–4789
- `css/counters_attachment_context.cc` lines 22–129, 207–401 and 482–664
- `style/content_data.cc` lines 116–126 and 162–170
- `layout/layout_counter.cc` lines 84–112
