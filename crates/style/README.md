# Style engine assembly

Start with [StyleComponents](style/src/engine/assembly.rs).
The [browser](../browser/browser/src/page/lifecycle/assembly.rs) supplies
instances to the document. The same instances can serve another document.
Each document owns its DOM, pending mutations, retained rules and styles.

## Construction

[StyleEngine::new](style/src/engine.rs) takes the DOM
and one `StyleComponents` value. Pass `StyleComponents::default()` for the
normal assembly. Pass named fields for selected implementations. For
example, use `StyleComponents { resolver, matching, ..Default::default() }`
to supply a resolver and the matcher shared across the document. If every
field is supplied, no default assembly runs.

[Document replacement](../browser/document_engines/src/lib.rs)
calls the same constructor with the chosen services. Each new document
owns its selector, pending mutations and caches. Attach the document's
font cache through `StyleFrameUpdate::AttachFontEngine` when one is available.
The optional metrics and text measurement services stay in `components.fonts`.

## Frame lifecycle

The [injected interface](style/src/engine/lifecycle.rs) has four methods.

| Method | Responsibility |
|---|---|
| `UpdateTree` | Attach or detach a DOM, deliver interaction and container changes, and resolve element, pseudo and editing requests synchronously. |
| `UpdateFrame` | Deliver media, focus and font facts or borrow a resolver for one print pass. |
| `RecalcStyle()` | Recalculate dirty styles and return the impact, pending font work and CSS animation changes. |
| `Query()` | Borrow a read-only `StyleQueries` view, including `NeedsStyleUpdate(document)`. |

The frame owns the document and style engine. The style engine keeps a
weak reference to the matching DOM. During recalc, a parent publishes
its computed style before a child inherits it. The document retains
changed node IDs for layout. Font retries merge animation work by node.
Standalone callers with a stack-owned DOM can still use the concrete
engine's borrowed-DOM operations.

The frame checks `NeedsStyleUpdate` before entering style recalc and before
reusing a clean frame. Direct calls to `RecalcStyle()` use the same check.
Document owns the dirty roots and pending CSSOM edits. The engine also
records changes such as new container sizes that can invalidate styles
without a DOM mutation. A successful full pass consumes those inputs.
A pending font request or a failed pass leaves them available for retry.

Synchronous element, pseudo and editing requests can populate resolver
caches. They go through `UpdateTree` so `Query()` stays read-only. The
engine borrows the document for each call. It never builds a second DOM.

## Components

The tree shows who selects each child. The right column names the package
or module that implements the default. Use the [embedder exports](style/src/lib.rs)
to select instances from outside Style.

```text
IStyleEngine = StyleEngine                       style/src/engine.rs
├── IStyleSheetEngine                           sheets/sheet_update/src/engine.rs
│   ├── IActiveStyleSheetsEngine                sheets/active_sheets/src/engine.rs
│   └── IRuleSetSynchronizationEngine           sheets/rule_sync/src/engine.rs
├── IStyleInvalidationEngine                    invalidation/invalidator/src/engine.rs
│   ├── IInvalidationTraversalEngine            invalidation/traversal/src/engine.rs
│   └── IRuleSetInvalidationEngine              invalidation/rule_changes/src/engine.rs
├── IStyleRecalcEngine                          recalc/src/engine.rs
├── IStyleResolverEngine                        resolve/resolver/src/engine.rs
│   ├── IStyleCascadeEngine                     resolve/cascade/cascade/src/engine.rs
│   │   ├── IVariableSubstitutionEngine         resolve/cascade/substitution/src/engine.rs
│   │   └── IInterpolationApplicationEngine     resolve/cascade/interpolation/src/engine.rs
│   └── IStyleAdjusterEngine                    resolve/adjustment/adjuster/src/engine.rs
│       └── IControlAppearanceEngine            resolve/adjustment/appearance/src/engine.rs
├── IStyleRuleMatchingEngine                    matching/matching/src/engine.rs
│   ├── IEasySelectorEngine                     matching/easy_selector/src/engine.rs
│   └── ISelectorCheckingEngine                 matching/selector_checking/src/engine.rs
├── IContainerQueryEngine                       container/container_query/src/engine.rs
│   ├── IContainerSelectionEngine               container/container_selection/src/engine.rs
│   └── IContainerEvaluationEngine              container/container_evaluation/src/engine.rs
└── CSSFontSelector                             style/src/css_font_selector.rs
    ├── IFontMetricsEngine                      optional
    └── ITextMeasurementEngine                  optional
```

The [sheet branch](sheets/README.md) and the
[invalidation branch](invalidation/README.md) each have a main package
and two children. The document supplies each branch with one request at
a time and retains the state required for the next update.
The [resolver branch](resolve/README.md) assembles the cascade and a nested
adjustment branch. The resolver owns the cache and pass order. The
cascade owns the temporary state for applying each set of declarations.
Both use [property application and conversion](resolve/style_builder/src/lib.rs).
The adjustment base selects the control appearance engine. Shared computed
style operations live below all three consumers.

## Source layout

Read the paths in the tree from this directory. The directory immediately
above `src/` is the Cargo package name. For example, the cascade package
is `cascade` and its tests run with `cargo test -p cascade --lib`.
Each engine package lists its public API in `src/lib.rs` and defines its
interface and default implementation in `src/engine.rs`. The document
keeps the algorithms that borrow its private state together under
[`style/src/engine/`](style/src/engine/). These modules share one owner.

| Responsibility | Module |
| --- | --- |
| Dispatch mutations and coordinate fast paths and retries | [update](style/src/engine/update.rs) |
| Walk marked paths and commit each element in order | [recalc](style/src/engine/recalc.rs) |
| Bind requests and cascade inputs | [resolve](style/src/engine/resolve.rs) |
| Collect scoped rules for pseudos and serialization | [rules](style/src/engine/rules.rs) |
| Resolve generated boxes and nested markers | [pseudo](style/src/engine/pseudo.rs) |
| Keep highlights on the originating style | [highlights](style/src/engine/highlights.rs) |
| Answer uncached part and corner requests | [scrollbar](style/src/engine/scrollbar.rs) |
| Publish SVG resource lengths after the walk | [svg](style/src/engine/svg.rs) |

The nine shared packages serve more than one part of the update.
[Selector state](matching/selector_core/src/lib.rs) supplies the same live
DOM, checking context and caches to rule matching and DOM selector queries.
[`style_model`](style_model/src/lib.rs) and [`style_parser`](style_parser/src/lib.rs)
supply CSS values and parsing. [`style_sheets`](style_sheets/src/lib.rs)
and [`style_invalidation`](style_invalidation/src/lib.rs) own rule indexes
and invalidation data. Resolution shares
[`style_variables`](style_variables/src/lib.rs),
[`style_builder`](resolve/style_builder/src/lib.rs) and
[`style_computed`](resolve/style_computed/src/lib.rs).
[`style_computed_declaration`](style_computed_declaration/src/lib.rs)
reads computed properties for CSSOM.

## One update

1. The [document](style/src/engine/sheets.rs) synchronizes
   CSSOM owners. The sheet base selects cached or freshly collected lists.
   The document keeps the previous rule sets for invalidation, prepares
   typed contents and calls the selected rule synchronizer.
   The [scope index](style/src/engine/rules.rs) retains author sheet positions
   in local cascade order. All scopes share the user-agent prefix. Scopes
   without author sheets need no entry. A declaration edit can reuse positions
   while replacing the sheet owners and selector dependencies. The engine
   commits these together only after a successful pass.
2. [Invalidation](invalidation/invalidator/src/engine.rs)
   schedules pending sets, collects DOM marks and adds subjects affected
   by changed rule sets. The document finishes the pass once. The
   [recalc walk](recalc/src/traversal.rs) uses the selected
   scheduler to limit the elements visited.
3. [Resolution](resolve/resolver/src/engine.rs) borrows the
   document's [matcher](matching/matching/src/engine.rs).
   The [document's resolver state](resolve/resolver/src/style_resolver/document_state.rs)
   stores caches only when the built-in resolver handles a request. The
   resolver controls reuse, applies the chosen cascade and runs adjustment
   with the selected control appearance service.
4. The [document](style/src/engine/commit.rs) commits the
   element results. Both the ordinary and empty-path updates ask the
   selected resolver for the [viewport style](resolve/resolver/src/style_resolver/viewport.rs).
   The document keeps the previous viewport object if its value is equal.
   [Detach](style/src/engine.rs) releases document state
   and notifies the same instances.

For paginated updates the document lends its
[page styles](style/src/engine/page.rs) to Layout. The selected resolver
handles `ResolvePageStyle(PageStyleRequest)`. Its
[page rule collector](resolve/resolver/src/style_resolver/match_rules/page.rs)
uses the same scoped rule collections and cascade as element matching.
For [generated margin text](../../docs/logs/architecture/layout-margin-boxes.md),
the request's `margin` field identifies a physical slot. Each margin
inherits from the accepted page. Hosts providing `IPageStyleResolver`
must implement `StyleForPageMargins`. They can return
`PageMarginsStyle::default()` when no margin content is generated.
The [page margin tests](../browser/browser/src/page/layout_output_tests/layout_packages/paged.rs)
exercise an injected resolver across document replacement.
For [print viewport units](../../docs/logs/architecture/layout-print-viewport.md),
`FrameMediaFacts.print_initial_containing_block` carries the first area
in CSS pixels. Set it to `None` on screen and before the first layout.
The page style cascade uses the sheet dimensions throughout.

## Shared matching

[ElementRuleCollector](matching/matching/src/element_rule_collector.rs) borrows the
selected matcher. [Invalidation](invalidation/rule_changes/src/rule_set_invalidation.rs)
tests changed rules until the first match. [Resolution](resolve/resolver/src/style_resolver/match_rules.rs)
collects every admitted declaration. [Retained signatures](matching/matching/src/retained_rule_signature.rs)
let later updates compare rule identity, specificity and scope proximity.
An incomplete signature always requires resolution.

The [matching base](matching/matching/src/engine.rs) takes the easy and full
engines in that order. A rule entirely covered by bucketing can succeed
without either call. A scoped rule always takes the full path to obtain
scope proximity. The full checker retains subject flags even on a miss.

## Container queries

`NeedsContainerSizes()` uses the active collection's container-query flag
and live unit dependencies. The frame lends an iterator over layout's size
observations. Each publication covers the entire set. Missing sizes clear
only the size observation and preserve scroll and anchor state.

The document supplies one [query engine](container/container_query/src/engine.rs)
to rule collection, resolution, and container unit conversion. The same
instance serves element, pseudo, highlight, scrollbar, rule-only, serialization
and SVG requests. Each request borrows the current document maps for its
lifetime. The query engine walks flat-tree candidates and asks the
[selection engine](container/container_selection/src/engine.rs) which one
qualifies. A name-only query can stop there. The
[evaluation engine](container/container_evaluation/src/engine.rs) returns a
three-valued result and unit flags. The collector retains selector dependencies
on a miss and its cache only lasts for the current request.

The [Page test](../browser/browser/src/page/layout_output_tests/style_branches.rs)
replaces the query branch, each of its children, both matching children and
both cascade children separately. It checks committed widths and detach
notifications across document replacement.

The [container evaluator](container/container_query/src/engine.rs)
and cascade read [custom properties](style_variables/src/custom_properties.rs).
The [persistent trie](style_variables/src/persistent_hash_trie.rs) preserves
the previous values across clones. A document still owns the live style.
The collector, signatures and variables carry no independent engine selection.

## Text control styles

The [document walk](style/src/engine/recalc.rs) identifies
an [inner editor or editing viewport](style/src/engine/controls.rs)
once per visited element. It uses the host's computed style for inheritance
when available. The selected resolver runs before these elements apply
their own styles, as in [EditingViewPortElement](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/html/forms/text_control_inner_elements.cc#L50-L71)
and [TextControlInnerEditorElement](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/html/forms/text_control_inner_elements.cc#L133-L219).
The editor sets user-modify before applying the [white-space rule](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_adjuster.cc#L410-L431).
The viewport remains read-only. This document module has no dependency
on the default adjustment engine.

## Reading a computed declaration

The [Web API caller](../script/webapi/webapi_css/src/computed_style.rs)
checks the property, updates style and any required layout, then borrows
the current computed style. [Editing](style/src/editing_style.rs) and
[serialization](style/src/serialization_style_query.rs) call the same
[computed declaration](style_computed_declaration/src/css_computed_style_declaration.rs)
through `style::css_computed_style_declaration`. This follows
[CSSComputedStyleDeclaration::GetPropertyCSSValue](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/css_computed_style_declaration.cc#L332-L399).

`style_computed_declaration` maps the borrowed style to a typed property
value. Its [dispatcher](style_computed_declaration/src/css_value_from_computed_style.rs)
and private modules own the layout, shorthand, animation, font and effect
conversions. Only the string getter serializes the result. A missing style
returns no value, and the typed getter preserves unsupported-property errors.
The package uses `style_model` and `style_parser` for property metadata and
CSS values. It has no document, engine selection or mutable style builder.

The [logical property mapping](style_model/src/properties/css_direction_aware_resolver.rs)
serves both reads and writes. It follows [CSSDirectionAwareResolver](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/properties/css_direction_aware_resolver.cc#L336-L460).
The [generator](style/generate_longhand_dispatch.py) emits this mapping and
the builder's dispatch from the same Chromium longhands.

## Lower packages

The [sheet model](style_sheets/src/lib.rs) supplies shared CSS syntax,
rule sets, [read access to active rules](style_sheets/src/active_style_sheets.rs)
and media evaluation. The [invalidation primitives](style_invalidation/src/lib.rs)
sit below that model because a RuleSet contains invalidation sets.
Invalidation and recalc share the [marked paths](style_invalidation/src/dirty_path_visit_set.rs)
for a single update. The document assembles sheets, invalidation, recalc and
resolution independently. The
[dependency checks](../../tools/crate_ladder/tests/ladder.rs) cover nested
manifests, enforce the direction of Cargo edges and limit public entry
points. See the [refactoring guide](../../docs/logs/architecture/engine-refactoring.md)
for the criteria for moving an algorithm to its own package.
