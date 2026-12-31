# Style resolution

The [document](../style/src/document_style_engine/resolve.rs) selects a
resolver and lends the same rule matcher to each request. The [browser
exports](../../browser/README.md) let the embedder replace any selected
instance, including the innermost appearance engine.

```text
IStyleResolverEngine = StyleResolverEngine          style_resolve/
├── IStyleCascadeEngine = StyleCascadeEngine        style_cascade/
└── IStyleAdjusterEngine = StyleAdjusterEngine      adjustment/style_adjuster/
    └── IControlAppearanceEngine                    adjustment/style_control_appearance/
        = ControlAppearanceEngine
```

| Owner | Decisions and state |
| --- | --- |
| [StyleResolverEngine](style_resolve/src/style_resolver/engine.rs) | Select the cascade and adjuster. The [resolver](style_resolve/src/style_resolver.rs) controls matching, cache eligibility, parent selection, retries and publishing the result. |
| [StyleCascadeEngine](style_cascade/src/style_cascade/engine.rs) | Apply filtered declarations, interpolations and inline changes. Resolve variables for single-value queries on the borrowed clone. |
| [StyleAdjusterEngine](adjustment/style_adjuster/src/engine.rs) | Adjust the borrowed builder, enforce the element and appearance conditions and select a control appearance implementation. |
| [ControlAppearanceEngine](adjustment/style_control_appearance/src/lib.rs) | Use native control type, author flags and theme metrics to compute effective appearance and control dimensions. |

## Viewport style

The [document](../style/src/document_style_engine/recalc.rs) asks the selected
resolver to `ResolveViewportStyle` both after the element walk and when
there is no marked path. The [viewport request](style_resolve/src/style_resolver/viewport.rs)
lends current document and media facts. This operation belongs to the same
resolver as element and single-value resolution.

The built-in resolver starts from [StyleForViewport](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L1315-L1332)
and applies [root and body propagation](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L3429-L3705), including
containment checks, overflow and scrollbar properties. The [DOM owner](../../dom/dom_node/src/persistent_document.rs)
retains an equal style and schedules layout for a changed style. A custom
resolver supplies the result without taking over the commit.

## Per-document state

[DocumentResolverState](style_resolve/src/style_resolver/document_state.rs)
holds the CSSOM source and owns a pair of caches for one document.
[Request dispatch](style_resolve/src/style_resolver/engine.rs) validates
the element, parent and pseudo before delivering the request. An external
resolver can return inherited style without building either cache. When it
delegates to the built-in resolver, the first accepted request initializes
the matched-properties and declaration caches. The latter keeps the
document's presentation attribute allocator. Ordinary elements, highlights,
generated pseudos, overscroll parents and uncached scrollbar parts use
the same state. A new document starts with a fresh state even if it
shares the same resolver.

[Active style updates](../style/src/document_style_engine/update_active_style.rs)
trigger weak processing and full or viewport-only invalidation. These
notifications ignore uninitialized caches. [Document detach](../style/src/document_style_engine/doors.rs)
drops both owners even if the document remains reachable. Compare
[StyleEngine::ClearResolvers](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L1042-L1055),
[StyleResolver::Dispose](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L645-L653)
and [cache invalidation](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L2753-L2765).

## One declaration

1. The resolver decides between reusing matched properties, applying
   independent inline changes and running a full pass. The [cascade
   entry points](style_cascade/src/style_cascade/apply.rs) lend the selected
   engine a temporary [state](style_cascade/src/style_resolver_state.rs).
   Return the same match result before the resolver handles failure or
   starts another pass.
2. For [single-value serialization](../style/src/resolver/document_cascade.rs)
   the document clones its published style. If a custom property needs
   variable substitution, the resolver calls `ResolveSubstitutions` before
   `Apply`. This lets `--size: var(--size)` read the original value. Both
   calls use the same selected engine, state and tree scope. Only the
   computed value leaves the clone.
3. The resolver and cascade share [property application](style_builder/src/lib.rs)
   and conversion. The [collector](../style_match/src/element_rule_collector.rs)
   owns candidate order and container checks. Matching and the cascade read
   [custom properties](../style_variables/src/custom_properties.rs) through
   the same storage. The [request types](../style_match/src/style_request.rs)
   carry the original element and pseudo identities.

## One control

1. The resolver borrows the current document, inheritance parent,
   layout parent and builder. It applies the cascade and runs computed
   adjustment when the cached style does not already include that work.
2. Computed adjustment establishes display, overflow, stacking, decoration
   propagation, touch action and forced colors. Its effects can be cached.
3. Uncacheable adjustment runs on the current element even after a cache
   hit. If the concrete element is missing or appearance is `none`, the
   adjuster clears effective appearance. Otherwise it calls the selected
   appearance engine on the same builder.
4. A failed adjustment returns to the resolver's failure path before a
   successful result can be published. Independent inline updates and
   animated recascades use the same two adjustment passes.
5. Detach flows from the resolver to the adjuster and its appearance
   engine, then to the cascade. It concerns only the named document.

The [computed style helpers](style_computed/src/lib.rs) hold the common
[element predicates](style_computed/src/element.rs), [system color
resolution](style_computed/src/layout_theme.rs) and [font staging](style_computed/src/font_builder.rs).
These functions use the existing DOM and builder. They own no engine
instances, caches or extra document state. The [dependency
check](../../../tools/crate_ladder/tests/ladder.rs) enforces each direct
parent edge in the resolution branch.

The document owns [text control inner elements](../style/src/document_style_engine/text_control_inner_elements.rs).
Their custom styles run on the resolver's result before pseudo processing.
They do not call either adjustment pass again.

The [computed declaration](../style_computed_declaration/src/lib.rs)
reads already committed styles for CSSOM and editing, including when the
embedder supplies its own resolver. The [direction mapping](../style_model/src/properties/css_direction_aware_resolver.rs)
is shared by reads, animation, cascade and property application.

## Sources and verification

[ComputeValue](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L3020-L3086)
calls [ResolveSubstitutions](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_cascade.cc#L442-L459)
before applying the declaration. The [document test](../style/src/document_style_engine_test.rs)
`incremental_appended_sheet_resolves_its_targets_without_revisiting_older_rules`
overrides substitution once and checks the original value on the next call.

Blink [StyleResolver](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_resolver.cc#L1839-L1865)
orders the two passes. [StyleAdjuster](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/resolver/style_adjuster.cc#L1389-L1458)
calls [LayoutTheme](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/layout/layout_theme.cc#L281-L365).
The [resolver tests](style_resolve/src/style_resolver/tests.rs) exercise
cache reuse and rejected appearance adjustments. The [page
test](../../browser/browser/src/page/layout_output_tests/engine_lifecycle.rs)
supplies a different appearance engine and checks the resulting control
width and detach history across navigation.
