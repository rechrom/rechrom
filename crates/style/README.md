# Style engine assembly

Start with [StyleComponents](style/src/document_style_engine/assembly.rs).
The [browser](../browser/browser/src/page/lifecycle/assembly.rs) supplies
instances to the document. The same instances can serve another document.
Each document owns its DOM, pending mutations, retained rules and styles.

## Construction

[StyleEngine::new](style/src/document_style_engine/doors.rs) takes the DOM
and one `StyleComponents` value. Pass `StyleComponents::default()` for the
normal assembly. Pass named fields for selected implementations. For
example, use `StyleComponents { resolver, matching, ..Default::default() }`
to supply a resolver and the matcher shared across the document. If every
field is supplied, no default assembly runs.

[Document replacement](style/src/document_style_engine/engine_lifecycle.rs)
calls the same constructor with the chosen services. Each new document
owns its selector, pending mutations and caches. Attach the document's
font cache through `StyleMutation::AttachFontEngine` when one is available.
The optional metrics and text measurement services stay in `components.fonts`.

The tree shows who selects each child. The right column names the package
or module that implements the default. Use the [embedder exports](style/src/lib.rs)
to select instances from outside Style.

```text
IStyleEngine = StyleEngine                       style/
├── IStyleSheetEngine                           sheets/style_sheet_engine/
│   ├── IActiveStyleSheetsEngine                sheets/style_active_sheets/
│   └── IRuleSetSynchronizationEngine           sheets/style_rule_set_sync/
├── IStyleInvalidationEngine                    invalidation/style_invalidation_engine/
│   ├── IInvalidationTraversalEngine            invalidation/style_invalidation_traversal/
│   └── IRuleSetInvalidationEngine              invalidation/style_rule_set_invalidation/
├── IStyleRecalcEngine                          style_recalc/
├── IStyleResolverEngine                        resolve/style_resolve/src/style_resolver/engine.rs
│   ├── IStyleCascadeEngine                     resolve/style_cascade/src/style_cascade/engine.rs
│   └── IStyleAdjusterEngine                    resolve/adjustment/style_adjuster/src/engine.rs
│       └── IControlAppearanceEngine            resolve/adjustment/style_control_appearance/src/lib.rs
├── IStyleRuleMatchingEngine                    style_match/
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

## One update

1. The [document](style/src/document_style_engine/sheets.rs) synchronizes
   CSSOM owners. The sheet base selects cached or freshly collected lists.
   The document keeps the previous rule sets for invalidation, prepares
   typed contents and calls the selected rule synchronizer.
2. [Invalidation](invalidation/style_invalidation_engine/src/invalidate_style.rs)
   schedules pending sets, collects DOM marks and adds subjects affected
   by changed rule sets. The document finishes the pass once. The
   [recalc walk](style_recalc/src/traversal.rs) uses the selected
   scheduler to limit the elements visited.
3. [Resolution](resolve/style_resolve/src/style_resolver/engine.rs) borrows the
   document's [matcher](style_match/src/selector_checker/rule_matching.rs).
   The [document's resolver state](resolve/style_resolve/src/style_resolver/document_state.rs)
   stores caches only when the built-in resolver handles a request. The
   resolver controls reuse, applies the chosen cascade and runs adjustment
   with the selected control appearance service.
4. The [document](style/src/document_style_engine/commit.rs) commits the
   element results. Both the ordinary and empty-path updates ask the
   selected resolver for the [viewport style](resolve/style_resolve/src/style_resolver/viewport.rs).
   The document keeps the previous viewport object if its value is equal.
   [Detach](style/src/document_style_engine/doors.rs) releases document state
   and notifies the same instances.

## Shared matching

[ElementRuleCollector](style_match/src/element_rule_collector.rs) borrows the
selected matcher. [Invalidation](invalidation/style_rule_set_invalidation/src/rule_set_invalidation.rs)
tests changed rules until the first match. [Resolution](resolve/style_resolve/src/style_resolver/match_rules.rs)
collects every admitted declaration. [Retained signatures](style_match/src/retained_rule_signature.rs)
let later updates compare rule identity, specificity and scope proximity.
An incomplete signature always requires resolution.

The [container evaluator](style_match/src/container_query_evaluator.rs)
and cascade read [custom properties](style_variables/src/custom_properties.rs).
The [persistent trie](style_variables/src/persistent_hash_trie.rs) preserves
the previous values across clones. A document still owns the live style.
The collector, signatures and variables carry no independent engine selection.

## Text control styles

The [document walk](style/src/document_style_engine/recalc.rs) identifies
an [inner editor or editing viewport](style/src/document_style_engine/text_control_inner_elements.rs)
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
