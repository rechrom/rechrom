# Style sheet assembly

The [document](../style/src/engine/sheets.rs) synchronizes
CSSOM owners and lends the previous lists and revision to the sheet branch.
The [browser](../../browser/README.md) selects the branch once through
`StyleComponents`. A document owns its lists and rule cache across updates.
The selected algorithms can serve more than one document.

```text
style
└── IStyleSheetEngine = StyleSheetEngine                 sheet_update/
    ├── IUserAgentStyleSheetEngine                       user_agent_sheets/
    ├── IStyleSheetSourceEngine                           sheet_sources/
    ├── IActiveStyleSheetsEngine = ActiveStyleSheetsEngine   active_sheets/
    └── IRuleSetSynchronizationEngine                       rule_sync/
        = RuleSetSynchronizationEngine
```

| Owner | Work |
| --- | --- |
| [StyleSheetEngine](sheet_update/src/engine.rs) | Reuse a valid pair of lists or invoke the collector. Dispatch rule synchronization when the document has prepared typed contents. Detach the synchronizer, collector, source parser and UA engine in reverse order. |
| [UserAgentStyleSheetEngine](user_agent_sheets/src/lib.rs) | Lend the cached default sheets and select desktop or mobile controls for documents with media elements. |
| [StyleSheetSourceEngine](sheet_sources/src/lib.rs) | Parse new style element text, materialize live CSSOM edits and rebuild typed contents when an owner's mode changes. |
| [ActiveStyleSheetsEngine](active_sheets/src/engine.rs) | Select author entries in cascade order. The request preserves the UA prefix, tree scopes and identical owners across updates. |
| [RuleSetSynchronizationEngine](rule_sync/src/engine.rs) | Compare media results, maintain the primary and supplemental indexes, and reuse live parsed contents. The [sheet model](../style_sheets/src/lib.rs) provides CSS parsing and RuleSet construction. |

The two phases follow Blink [StyleEngine::UpdateActiveStyleSheets](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L673-L734).
A collection error discards the pending lists. The document checks the
returned owner, keeps the old rule sets alive for invalidation and commits
the medium after synchronization. A viewport change can require the second
phase even when the first phase reused both lists.

The [synchronizer](rule_sync/src/engine.rs) owns writes to each
document's rule cache. It lends an [active rule view](../style_sheets/src/active_style_sheets.rs)
for [sheet lookup](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L1025-L1031)
and dependency scans. Lookup requires both sheet identity and revision.
The view excludes the supplemental UA index, weak entries and media baseline.
The [document](../style/src/engine/active_sheets.rs)
retains old owners across the update, so readers can still compare a removed
sheet's rules with the current ones.

## Choosing the UA prefix and source parser

```rust
use std::rc::Rc;
use style::embedder::*;

let sheets = StyleSheetEngine::new(
    Some(Rc::new(UserAgentStyleSheetEngine::default())),
    Some(Rc::new(StyleSheetSourceEngine)),
    Rc::new(ActiveStyleSheetsEngine),
    Rc::new(RuleSetSynchronizationEngine),
);
let components = StyleComponents::new(
    Rc::new(sheets),
    Rc::new(StyleInvalidationEngine::default()),
    Rc::new(StyleRecalcEngine),
    Rc::new(StyleResolverEngine::default()),
    Rc::new(ContainerQueryEngine::default()),
    Rc::new(StyleRuleMatchingEngine::default()),
);
```

Pass `None` as the first argument to omit browser defaults, or supply
your own `IUserAgentStyleSheetEngine`. Omitting defaults changes the
cascade, including body margins and element display. Both ordinary
recalculation and an ensured style query borrow the selected prefix.
Stable owners let the collector compare identities across updates.
The renderer can bind its allocator after assembly and before the first
request. The default engine parses each variant lazily.

Pass `None` as the second argument only for a host that supplies typed
sheets. The document still walks dirty style candidates, owns the weak
cache and commits updates. A text edit, live CSSOM edit or missing typed
backing that requires a parser returns an error before the update is
acknowledged. Typed content can still have an outer media attribute.
The selected synchronizer parses those queries on cache misses.

Deferred rules share one [lazy state](../style_sheets/src/parsed_style_sheet.rs)
per source. The parser binds its declaration function at creation.
Materializing a rule invokes that function on the original text and
offset, using the original context and allocator.

Only `sheet_update` depends directly on the four children. Use the
[Style exports](../style/src/lib.rs) for embedding. The
[dependency check](../../../tools/crate_ladder/tests/ladder.rs) walks the
nested packages and enforces this direction.

See the [standalone assembly measurements](../../../docs/logs/architecture/style-wasm-size.md#measuring-a-branch-through-assembly)
for the linked code and data retained by each choice.
