# Style sheet assembly

The [document](../style/src/document_style_engine/sheets.rs) synchronizes
CSSOM owners and lends the previous lists and revision to the sheet branch.
The [browser](../../browser/README.md) selects the branch once through
`StyleComponents`. A document owns its lists and rule cache across updates.
The selected algorithms can serve more than one document.

```text
style
└── IStyleSheetEngine = StyleSheetEngine                 style_sheet_engine/
    ├── IActiveStyleSheetsEngine = ActiveStyleSheetsEngine   style_active_sheets/
    └── IRuleSetSynchronizationEngine                       style_rule_set_sync/
        = RuleSetSynchronizationEngine
```

| Owner | Work |
| --- | --- |
| [StyleSheetEngine](style_sheet_engine/src/lib.rs) | Reuse a valid pair of lists or invoke the collector. Dispatch rule synchronization when the document has prepared typed contents. Detach the synchronizer before the collector. |
| [ActiveStyleSheetsEngine](style_active_sheets/src/lib.rs) | Select author entries in cascade order. The request preserves the UA prefix, tree scopes and identical owners across updates. |
| [RuleSetSynchronizationEngine](style_rule_set_sync/src/lib.rs) | Compare media results, maintain the primary and supplemental indexes, and reuse live parsed contents. The [sheet model](../style_sheets/src/lib.rs) provides CSS parsing and RuleSet construction. |

The two phases follow Blink [StyleEngine::UpdateActiveStyleSheets](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L673-L734).
A collection error discards the pending lists. The document checks the
returned owner, keeps the old rule sets alive for invalidation and commits
the medium after synchronization. A viewport change can require the second
phase even when the first phase reused both lists.

The [synchronizer](style_rule_set_sync/src/lib.rs) owns writes to each
document's rule cache. It lends an [active rule view](../style_sheets/src/active_style_sheets.rs)
for [sheet lookup](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/css/style_engine.cc#L1025-L1031)
and dependency scans. Lookup requires both sheet identity and revision.
The view excludes the supplemental UA index, weak entries and media baseline.
The [document](../style/src/document_style_engine/update_active_style.rs)
retains old owners across the update, so readers can still compare a removed
sheet's rules with the current ones.

Only `style_sheet_engine` depends directly on the two children. Use the
[Style exports](../style/src/lib.rs) for embedding. The
[dependency check](../../../tools/crate_ladder/tests/ladder.rs) walks the
nested packages and enforces this direction.
