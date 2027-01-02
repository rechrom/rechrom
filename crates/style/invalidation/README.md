# Style invalidation

The [document](../style/src/engine.rs) holds one
`IStyleInvalidationEngine`. The [browser](../../browser/README.md) can
select the whole branch or assemble either child through the public
[Style exports](../style/src/lib.rs).

```text
style
└── IStyleInvalidationEngine = StyleInvalidationEngine    invalidator/
    ├── IInvalidationTraversalEngine                      traversal/
    │   = InvalidationTraversalEngine
    └── IRuleSetInvalidationEngine                        rule_changes/
        = RuleSetInvalidationEngine
```

For each new sheet the document calls
[`SelectorDependencies`](invalidator/src/engine.rs) on the selected
invalidator. Reused sheets keep the previous result. A shared typed
sheet is scanned once. A quirks-mode sheet or a CSSOM edit may require
parsing selector text instead. The document keeps the cache, merges
the resulting flags and retains their scope and sheet order.

| Owner | Responsibility |
| --- | --- |
| [Document](../style/src/engine/active_sheets.rs) | Synchronize active sheets, retain previous rule owners, lend the document's matcher, selector state and match signatures. Commit a successful update and keep pending interaction changes for retries. |
| [StyleInvalidationEngine](invalidator/src/engine.rs) | Choose full or incremental work. Schedule DOM and interaction changes, collect each batch's node flags, dispatch changed rules, and combine ordinary, inline and animation subjects. |
| [InvalidationTraversalEngine](traversal/src/engine.rs) | Walk one live pending batch with [StyleInvalidator](traversal/src/style_invalidator.rs). Restore sibling and descendant state at each recursion boundary. |
| [RuleSetInvalidationEngine](rule_changes/src/engine.rs) | [Compare](rule_changes/src/diff.rs) old and new sheets. [Probe](rule_changes/src/rule_set_invalidation.rs) changed rules through the selected matcher. Preserve earlier marks and widen to affected scopes when necessary. |

## One class change and a sheet replacement

1. The document lends both sheet generations to the same pass. Its old
   rules still describe the DOM changes recorded before synchronization.
2. [Attribute and relational invalidation](invalidator/src/relations.rs)
   schedule sets. The base consumes local and subtree marks once per
   traversal, even if no set entered the pending map.
3. The base dispatches rule changes after the DOM changes. The rule-set
   child compares the retained owners with the [active rule view](../style_sheets/src/active_style_sheets.rs)
   and adds subjects, including elements that lost old matches. A clean
   pass skips that child. Full invalidation skips both children.
4. The document calls `Finish` even with a custom invalidator. An element
   query retains only the requested chain of missing styles. The
   [recalc root](../style_invalidation/src/style_recalc_root.rs) propagates
   child flags up the style-parent chain. The [document](../style/src/engine/recalc.rs)
   lends the root to [recalc](../recalc/src/traversal.rs) for [child selection](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/container_node.cc#L1588-L1621).
   An empty path bypasses recalc. A retry gets fresh borrows.
5. The [document](../style/src/engine.rs) calls
   `DidDetach` on its selected service. The base notifies the traversal
   and then the rule-set child for that document. Other frames can
   continue using the same instances.

[Invalidation sets and pending batches](../style_invalidation/src/lib.rs)
remain below the sheet model because RuleFeatureSet constructs sets.
[Selector buckets](../matching/matching/src/selector_bucket.rs) and
[match signatures](../matching/matching/src/retained_rule_signature.rs) are
common inputs to invalidation and resolution. Both call the same
[collector](../matching/matching/src/element_rule_collector.rs) with the document's
chosen matcher. Invalidation stops at the first relevant match. It has
no dependency on the sheet engine, recalc walk or resolver. The
[dependency check](../../../tools/crate_ladder/tests/ladder.rs) restricts
direct dependencies on the two children to their local base.

## Reference and tests

Blink [StyleEngine::InvalidateStyle](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L2448-L2454),
[StyleInvalidator::Invalidate](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/invalidation/style_invalidator.cc#L24-L50),
[StyleEngine::InvalidateForRuleSetChanges](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L2823-L2865)
and [Element::EnsureComputedStyle](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/dom/element.cc#L10249-L10346)
describe the operation. The [pending batch tests](traversal/tests/pending_invalidations.rs)
use the traversal interface. The [page fixture](../../browser/browser/src/page/layout_output_tests/engine_lifecycle.rs)
selects both children and checks retained style identities, clean updates
and detach on navigation.
