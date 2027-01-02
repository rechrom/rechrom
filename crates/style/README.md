# Style engine assembly

Start with [StyleComponents](style/src/engine/assembly.rs).
The [browser](../browser/browser/src/page/lifecycle/assembly.rs) supplies
instances to the document. The same instances can serve another document.
Each document owns its DOM, pending mutations, retained rules and styles.

## Construction

[StyleEngine::new](style/src/engine.rs) takes a weak document reference, an injected
`IStyleEnvironment`, a `StyleComponents` value, two optional font services, optional tracing
and an `Rc<dyn IUnicodeProvider>` for font-family case folding. Pass `StyleComponents::default()` for the
normal assembly. Pass all six instances to `StyleComponents::new` or use named fields for selected implementations. For
example, use `StyleComponents { resolver, matching, ..Default::default() }`
to supply a resolver and the matcher shared across the document. If every
field is supplied, no default assembly runs.

The browser injects `icu_text::UnicodeProvider`. Documents and standalone
parsers supply an `IURLProvider` for URL resolution, referrer stripping and
fragment comparisons. The parser keeps this instance with its base URL
through CSSOM edits, imports and deferred variable substitution.

```rust
let urls = Rc::new(weborigin::URLProvider);
let sheet = style::ParseCSSWithBase(urls.clone(), css, "https://example.org/site.css");
let context = StyleDocumentContext::new(urls);
```

[Document replacement](../browser/document_engines/src/lib.rs)
calls the same constructor with the chosen services. Each new document
owns its selector, pending mutations and caches. Pass metrics and measurement
directly to the constructor. Both implement the [font contracts](../text/font_contracts/src/lib.rs).
Metrics resolve font-relative units, math scaling and system settings.
Measurement supplies UTF-16 text widths for date and time controls.
A service queues its own misses and returns `StyleFontResult`. Call
`StyleEnvironment::FontsChanged()` when the available fonts change.

The document's computed style shares an immutable `FontDescription` with
descendants that inherit the same font. Use `GetFontDescription()` for CSS
values, including before layout. Layout binds a `Font` on its own style
copy. A paint-only update can retain that binding when the font request
is unchanged. `BoundFont()` returns `None` before selection and a borrowed
[`IStyleFont`](../text/font_contracts/src/style_font.rs) afterwards. The
interface supplies primary metrics, character coverage and a way to bind
an adjusted description. Native layout recovers its own concrete font
through `LayoutStyleFont` for shaping. Neither the style engine nor its
shared computed values require the native font engine in production.

## Production dependencies

| Operation | Style uses | The embedding supplies |
|---|---|---|
| Tracing | [trace_event](../base/trace_event/src/lib.rs) numeric fields and borrowed text | [TracingProvider](../base/tracing/src/recording.rs) records events for the browser timeline. |
| CSS animations and transitions | [CSSAnimationUpdate](../animation/css/css_animation_update/src/lib.rs) values computed during recalc | The frame delivers these values to the animation engine for sampling and compositor planning. |
| Unicode text | [icu_text](../base/icu/icu_text/src/lib.rs) for case mapping and bidi classes, [text_properties](../text/text_properties/src/lib.rs) for shared locale, hyphenation and base direction | Layout supplies [grapheme counting](../base/icu/icu_break/src/lib.rs) during counter formatting. The browser selects Intl services and the editing locale. |
| Document access | [style_contracts](../dom/style_contracts/src/lib.rs) for borrowed node data, traversal, sheet access and publication | The [browser adapter](../dom/dom_node/src/style_document.rs) reads the live tree. Standalone hosts may supply their own tree. |

Pass `None` as the last argument to turn off probes for an engine, even
during a browser recording. A provider applies to the synchronous call,
including nested matching, cascade and invalidation. On-demand queries and
deferred print resolution enter their own scopes. A nested document restores
the previous selection on return. Each admitted span retains its original
writer until it closes. Outside these scopes DOM and GC probes use the
process recorder when installed. The standalone probe package uses only
the Rust standard library.

The Style packages and the browser DOM both depend on the contract.
Only tests that construct a browser document need the concrete DOM as a
development dependency. The contract owns no document arena. Each host
owns its dirty queues, active sheets, caches and retained styles.

The animation engine re-exports the same update type. The frame can move
`changes.animation` directly into `AnimationMutation::ApplyCSSAnimationUpdate`.
Recalculation requires no animation engine instance.

`style_three_doors` checks the transitive workspace dependencies. Inspect
the production graph with `cargo tree -p style -e normal` and check the
standalone library with `cargo check -p style --lib`.

## Standalone style calculation

The built-in DOM implements [IStyleDocument](../dom/style_contracts/src/style_document.rs).
A program with an existing DOM can use the default engine directly.
Keep the same engine for subsequent edits to reuse its rule and selector caches.

```rust
use std::{cell::RefCell, rc::Rc};
use style::{
    embedder::{IStyleDocument, StyleEnvironment, StyleRelation},
    queries::IStyleEngine,
    StyleEngine,
};

let _heap = foundation::LayoutHeapScope::new();
let owner = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
    "<!doctype html><style>body { width: 42px }</style><body>text</body>",
)));
let source = Rc::downgrade(&owner);
let inputs = Rc::new(StyleEnvironment::default());
let mut engine = StyleEngine::new(source, inputs, Default::default(), None, None, None, Rc::new(icu_text::UnicodeProvider));
let changes = engine.RecalcStyle().unwrap();
assert!(!changes.font_pending);

let tree = owner.borrow();
let document: &dyn IStyleDocument = &*tree;
let root = document.Root();
let html = document.Traverse(root, StyleRelation::Children)
    .AsSlice().iter().copied()
    .find(|&id| document.Query(id).node.IsHTMLElement("html")).unwrap();
let body = document.Traverse(html, StyleRelation::Children)
    .AsSlice().iter().copied()
    .find(|&id| document.Query(id).node.IsHTMLElement("body")).unwrap();
let text = document.Traverse(body, StyleRelation::Children).First().unwrap();
assert_eq!(document.Query(text).node.Data(), "text");
let style = document.Query(body).style.unwrap().ComputedStyle().unwrap();
assert_eq!(style.Width().Pixels(), 42.0);
```

The browser and standalone trees use one `IStyleDocument` contract. Two
updates have defaults for trees without native pickers or display locks.

| Method | Meaning during a pass |
|---|---|
| `Root()` | Get the document node index. |
| `Traverse(index, relation)` | Follow edges to indices with `First()`, `Iter()` or `AsSlice()`. |
| `Query(index)` | Borrow node facts and previous style. Query the root for document metadata. |
| `GetDirtyTraverser()` | Iterate direct targets or borrowed notifications and inspect the sheet revision. |
| `DirtyFlags(index)` | Borrow the node’s single byte of style flags to inspect, mark or clear work. |
| `RecordScrollbarFontDependency(index)` | Track elements whose scrollbars depend on fonts. |
| `RecordPickerAppearance(select, is_base)` | Record the matched picker appearance on a native select. |
| `UpdateDisplayLock(index, visibility, has_scroller)` | Update the host’s lock and report whether it skips contents. |
| `InvalidateStyle(scope)` | Schedule global or font-dependent work after an environment change. |
| `SetUserActionTargets(hover, active)` | Synchronize the document’s hover and active chains before matching. |
| `StyleSheets()` | Borrow the stylesheet collection. Enumerate active sheets on a cache miss. |
| `SetStyleSheet(update)` | Publish newly parsed sheets in order or materialize pending CSSOM edits. |
| `SetComputedStyle(index, change)` | Publish node style, its visual impact and its reattachment decision together. `Ensured` stores a query result. |
| `SetCounterStyles(counters)` | Replace the retained definitions for scoped counter lookup. A no-work pass leaves them intact. |
| `ClearDirty(index, kind)` | Clear a specific node bit or acknowledge the original document notifications at the root. |

Resolve external handles against their owning document. Use the resulting
indices locally. Ordinary children are borrowed in tree order. The DOM
computes assigned nodes on demand. `Parent` follows the DOM tree, while
`FlatParent` follows the inheritance tree through slots and shadow hosts.
`LayoutParent` and its sibling and child edges include generated pseudos.
For a plain tree, implement both parent edges as `Parent` and use the same
child and sibling order for the layout-builder edges. Release node borrows
before publishing styles. The host remains borrowed for the pass.

### Data and publication

[Style commit](style/src/engine/commit.rs) compares computed values and
publishes `StyleUpdateImpact` for reattachment, layout and paint. The
[PrePaint walk](../paint/prepaint/prepaint/src/visit.rs) updates paint
property trees using fragment geometry. A pseudo-element retains the CSS
image and, for gradients using `currentColor`, its color dependency.
[Layout tree attachment](../dom/dom/src/layout_mapping/persistent_tree_builder.rs)
creates the shader when it creates the image box. A pending fetched image
stays separate from generated content until it has a resource ID.

`document.Query(document.Root()).DocumentInfo()` supplies the root handle,
compatibility mode, node count, settings, media and fullscreen presence,
cache allocators and version keys. Traverse `ActiveTreeScopes` from the
document root for the document and each connected shadow root in arena
order. A single-scope host returns `StyleNodes::Single(Some(root))` here.
`StyleIndex` checks the arena before following the `NodeId` edge.
Use `FirstWithId` or `AllWithId` for HTML ID attributes within a scope.
The browser uses its existing tree-scope index.

`StyleSheets().ParserEnvironment()` lends policy, URL data and the use
counter. Its `CreateExecutionContext` binds a parser to the document lifetime.
Only the document can end that lifetime.

`Query(index).Image(url)` returns the request ID and borrows resource metadata
in one lookup. The dependency-free `image_values` package defines the shared
metadata, orientation and natural sizing. Computed styles retain request and
resource IDs, revision and sizing. The document owns the drawable frame.
Paint resolves resource IDs through its catalog. Cursor selection checks the
request and resource IDs against the hit document before acquiring a frame.
A retry at the same URL cannot supply content to the previous request.
`Resources()` reads the node’s SVG lengths.
Scrollbar matching records font dependencies through the document after
releasing the node borrow. Style computes image fallback adjustments and
date field widths using borrowed facts and the injected text metrics.

Use `Iter()` to borrow the focused element and SVG instance registries.
Requesting `AsSlice()` on these sparse edges materializes a list of indices.
The same call on ordinary children borrows the existing slice.

```rust
use style_contracts::DOMNodeType;

let focused = document.Traverse(document.Root(), StyleRelation::FocusedElements);
for index in focused.Iter() {
    let node = document.Query(index).node;
    assert_eq!(node.Type(), DOMNodeType::kElement);
}
```

`ComputedStyleChange::Retain` completes element recalc even if the style
compares equal. Style synchronizes display locks through `UpdateDisplayLock`
during recalc. The browser updates overscroll membership at publication.
An on-demand ensure skips overscroll membership changes. If publication returns a generated parent, the resolver
computes its style after releasing the element borrow and publishes it with
`ComputedStyleChange::OverscrollParent`.

### Single-scope HTML trees

Implement `IStyleDocument` on the tree. The optional
[StyleDocumentContext](../dom/style_contracts/src/style_document/context.rs)
owns storage for one tree. Delegate `GetDirtyTraverser()` to
`self.context.GetDirtyTraverser(self)` and forward `SetCounterStyles` to
`self.context.SetCounterStyles(counters)`. For `DirtyType::StyleChanges(consumed)`
check the root index, take `current = self.GetDirtyTraverser().Revision()`
and call `self.context.ClearStyleChanges(current, consumed)`. For a node
call `self.DirtyFlags(index).Clear(kind)`.
Give the document node type `kDocument`.
Return its local index from `Root()`. Map each stable node ID to its local
index for the `NodeId` edge and implement scoped HTML ID lookup in tree order.
Return `self.context.StyleSheets(self.Root())` for reads and pass writes to
`self.context.UpdateSheets(update)`. When only full invalidation is available,
both invalidation scopes can call `self.context.InvalidateAllStyles()`.

Build selector facts with `StyleNodeData::new`. Return a reference to
`nodes[index].dirty` from `DirtyFlags`. The single-scope
adapter covers ordinary HTML trees. Shadow distribution, native controls
and resource loading require the browser owner. See the
[standalone host test](style/src/engine/selector_test.rs) for construction,
selector matching, publication and sheet cache reuse.

### Node state

[`StyleNodeView`](../dom/style_contracts/src/style_document/node.rs) borrows the
tag, namespace, attributes, text, inline declarations and the existing style.
Reads may populate lazy caches. Dirty flags have a separate access path. It gives Style no access to layout slots or arbitrary
DOM mutations. Tree relationships, including the owner of an option and
the host of a text editor, go through `Traverse`.

```rust
use style::embedder::{IStyleDocument, StyleNodeState};

fn checked_input(document: &dyn IStyleDocument, index: usize) -> bool {
    let view = document.Query(index);
    view.node.IsHTMLElement("input")
        && view.Has(StyleNodeState::Checked)
        && !view.Has(StyleNodeState::Indeterminate)
}
```

The browser evaluates a state only when a selector or style adjustment
asks for it. Reading a class name never runs form validation. The standalone
implementation can keep a `StyleNodeFlags` value beside each element and
return `context.NodeView(index, count, node, style, flags, text_utf16)` to include pointer targets.
Pass a borrowed UTF-16 slice for character data and `&[]` for elements.
After changing a flag, record a style invalidation. The flag describes
the current state and does not schedule work on its own.

## Frame lifecycle

The [injected interface](style/src/engine/lifecycle.rs) has two methods.
`RecalcStyle()` reads the document and [environment](style/src/engine/environment.rs)
and returns `StyleChangeSet`. `Query()` lends a shared view for reentrant reads.
`AsMut<dyn StyleQueries>` gives exclusive access for on-demand resolution of elements, first
lines, scrollbars, editing and print. A shared `StyleQuery` exposes only
read methods. Inspector declaration edits go through CSSOM.

```rust
use std::rc::Rc;
use style::{StyleEngine, embedder::{StyleEnvironment, IStyleEnvironment}, queries::IStyleEngine};

let source = Rc::downgrade(document.arena());
let inputs = Rc::new(StyleEnvironment::default());
let mut style = StyleEngine::new(source, inputs.clone(), components, None, None, None, Rc::new(icu_text::UnicodeProvider));
inputs.SetFrameMedia(&facts);
let changes = style.RecalcStyle()?;
assert!(changes.font_pending || inputs.GetDirty().IsEmpty());
```

Each document has its own environment. Media, theme, fonts, interaction,
page focus and container observations have separate dirty flags. Producers
publish current values. The engine reads only flagged inputs and acknowledges
the captured revision after a successful pass. An intervening change or
pending font retry keeps the inputs available. Repeated identical container
snapshots reuse the retained storage.

A clean check shares the live document cell with other readers. A dirty pass
takes one exclusive document borrow. Each borrow must identify the original
root. Document shutdown calls `IStyleDocumentObserver::DidDetach` after layout
detach to release cached resources even when a client retains the old engine.
Isolated SVG images and markup sanitization use the same weak binding.
Release the document borrow before calling `RecalcStyle()`. SVG consumes
`changes.animation` before the next layout and retries style after applying
animation mutations. Stack-owned fixtures use `style::testing` in tests only.

### Dirty inputs

```rust
use style::embedder::StyleDirtyNode;

for target in document.GetDirtyTraverser() {
    match target {
        StyleDirtyNode::Recalc(index) => { /* already selected */ }
        StyleDirtyNode::Change(change) => { /* check selector dependencies */ }
    }
}
```

The traverser borrows the original notifications on incremental passes.
A full traversal visits connected elements lazily through DOM and shadow
edges, skipping text and avoiding duplicate visits through slots.
Frame and sheet invalidation can also request a full walk with `ForRecalc`.
`Notifications` inspects recorded reasons for cache maintenance without
expanding the tree. The loop above leaves notifications intact.

The invalidator uses `SetNeedsStyleInvalidation` and `SetNeedsStyleRecalc`
on the traverser to mark nodes. Both browser and standalone hosts store the
flags on the nodes themselves. `DrainStyleChanges()` consumes the sparse
recalc queue as it yields targets. Dropping the iterator early returns
unvisited targets to the queue and preserves newly scheduled work.

The shared invalidator clears the local and child invalidation bits on the
borrowed flags independently. During recalc the engine clears `StyleRecalc`
after publishing the node and `ChildStyleRecalc` on exiting its subtree.
The walk retires skipped ancestor marks after the selected root finishes.

```rust
let revision = document.GetDirtyTraverser().Revision();
// Run invalidation and recalc. Only a successful normal pass reaches here.
document.ClearDirty(document.Root(), DirtyType::StyleChanges(revision));
```

A targeted ensure and an interrupted pass leave document notifications
pending. Repeated changes to one node coalesce. A stale revision keeps the
merged set for retry, including the repeated change. No node list is copied.
Layout and paint consume their own updates. Each published layout impact
advances the geometry revision, so compare revisions for equality only.
Read the last successful pass's counts with `engine.Query().StyleStats()`.

For example, changing a checkbox's checked state runs
[`SetControlChecked`](../dom/dom_node/src/persistent_document.rs) and
`InvalidateNodeStyle`. Document stores the current value and records a
`StyleChange::Node` notification. The [invalidator](invalidation/invalidator/src/engine.rs)
expands changes into a deduplicated set of affected elements. Selectors
can depend on siblings or ancestors. When matching `:checked` on an input,
the [selector checker](matching/selector_core/src/selector_checker.rs)
checks `Checked` and `Indeterminate` on one borrowed view. The notification
identifies work. The current state determines the match.

The active sheet cache compares the revision and the user-agent prefix.
Reading `StyleSheets().HasPendingEdits()` or `Registered()` skips active
sheet collection. On a miss, `StyleSheets().Active()` enumerates one scoped
reference per adoption in cascade order. The browser builds a list of
references and the single-scope host iterates its existing slice. Changed
sheet snapshots clone owner metadata and share rule contents.

After selector invalidation, [StyleRecalcRoot](style_invalidation/src/style_recalc_root.rs)
marks targets and their ancestors through `IStyleDocument`. The default
[recalc walk](recalc/src/traversal.rs) starts at the selected root.
It reads the retained parent style and custom properties for inheritance,
the document element for root units and the shadow host for text controls.
If a parent has no usable style, the walk starts high enough to resolve it
first. Clearing ancestor marks also checks for hidden ancestors and scroll
marker groups. The recalc walk allocates no ancestor path. Selector matching
maintains its own ancestor filter.

An injected scheduler that may select a clean ancestor or widen the walk
there keeps its ancestor callbacks. Schedulers that only propagate from
the selected root can return `false` from `NeedsAncestorTraversal()`.
A script query always stays on its missing chain. On failure, the engine
clears remaining traversal marks and retains the inputs for retry.

During recalc, a parent publishes its computed style before a child inherits
it. The document retains changed node IDs for layout. Font retries merge
animation work by node.

The frame checks `NeedsStyleUpdate` before entering style recalc and before
reusing a clean frame. Direct calls to `RecalcStyle()` use the same check.
Document owns the dirty roots and pending CSSOM edits. The engine also
records changes such as new container sizes that can invalidate styles
without a DOM mutation. A successful full pass consumes those inputs.
A pending font request or a failed pass leaves them available for retry.

The engine borrows the document for each call. It never builds a second DOM.

## Components

The tree shows who selects each child. The right column names the package
or module that implements the default. Use the [embedder exports](style/src/lib.rs)
to select instances from outside Style.

```text
IStyleEngine = StyleEngine                       style/src/engine.rs
├── IStyleSheetEngine                           sheets/sheet_update/src/engine.rs
│   ├── IUserAgentStyleSheetEngine              sheets/user_agent_sheets/src/lib.rs
│   ├── IStyleSheetSourceEngine                sheets/sheet_sources/src/lib.rs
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

The [sheet branch](sheets/README.md) selects an optional UA engine,
an optional source parser, an author collector and a rule synchronizer. The
[invalidation branch](invalidation/README.md) selects two children. The document supplies each branch with one request at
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
Invalidation marks local and child flags on the live nodes and selects a
[recalc root](style_invalidation/src/style_recalc_root.rs). The
[dirty inputs](#dirty-inputs) section describes subtree entry and retry.
The document assembles sheets, invalidation, recalc and
resolution independently. The
[dependency checks](../../tools/crate_ladder/tests/ladder.rs) cover nested
manifests, enforce the direction of Cargo edges and limit public entry
points. See the [refactoring guide](../../docs/logs/architecture/engine-refactoring.md)
for the criteria for moving an algorithm to its own package.
