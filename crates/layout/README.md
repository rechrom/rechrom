# Layout package map

Layout is being separated by lifecycle responsibility instead of mirroring the
old `layoutng_*` source-package names at the repository boundary.

## Document lifecycle

Construct a standalone engine with `LayoutEngine::new(&registry)`.
Each browser `LocalFrame` holds the live [ILayoutEngine](layout/src/engine_lifecycle.rs)
directly. The [document assembly](../browser/document_engines/src/lib.rs)
supplies that instance and a constructor for later documents. It calls
`LayoutEngine::new_in(registry.clone(), allocator)` with an `Arc<LayoutRegistry>`.
Only the immutable registry is shared. Each child frame and navigation gets
a fresh object tree, scroll state and fragment output.

| Operation | Owner and result |
|---|---|
| `UpdateTree(document, update)` | The document sends attachment, edits and detachment. Layout owns the resident tree. |
| `UpdateFrame(update)` | The host supplies root constraints, frame facts and typed commands. Synchronous results use borrowed slots. |
| `UpdateScroll(update)` | Apply scroll commands synchronously. For offsets, report the target, previous and applied positions and whether the scroller moved. |
| `Layout()` | The engine consumes dirty state and reports work and pending font requests. |
| `Query()` | Borrow current facts, including node dimensions and input geometry. |
| `Fragments()` | Traverse a published tree with `Ids()` or `Iter()` and query its fragment IDs. |

The frame installs a document with `UpdateTree(document, LayoutTreeUpdate::Initialize)`.
Layout owns the empty LayoutView even before the parser creates an element.
DOM selects the dirty roots and supplies a synchronous child builder. Layout
retains compatible objects. A declined `RebuildChildren` can retry as `Rebuild`,
then widen to an ancestor. `Attach` reconciles the whole document. Each
`Detach(id)` removes the named subtree, and `DetachDocument` releases the view.
This follows Document::Initialize and Document::Shutdown (document.cc:3292-3428)
and Element::RebuildLayoutTree (element.cc:6096-6186).

```rust
use layout::mutation::{FrameUpdate, LayoutTreeUpdate};
use layout::values::Size;
use layout::lifecycle::DocumentLease;

let mut layout = layout::LayoutEngine::new(&registry);
layout.UpdateFrame(FrameUpdate::SetLayoutSize {
    available_size: Size { width: 320., height: 240. },
    viewport: None,
});
layout.UpdateTree(document, LayoutTreeUpdate::Initialize);
layout.UpdateTree(document, LayoutTreeUpdate::Attach(&mut attach_children));

let _lease = DocumentLease::new(document);
let result = layout.Layout();
if !result.font_pending {
    let output = layout.Query().Output();
    let node = output.as_ref().and_then(|tree| tree.Node(node_id));
    // A rendering host also sends FrameUpdate::PreparePaint before painting.
}
```

Root size can arrive before a document exists. Attaching live nodes and
reading them still require the document. The hosting lifecycle leases it
for each pass, or uses `WithPageStyles` for a printed document.
If `font_pending` is set, complete the host font requests before calling
`Layout()` again. The current font catalog and font engine still come
from frame inputs.

Both script reads and rendering enter the same no-argument `Layout()`.
Only the engine decides whether to run the algorithms. It reuses clean
geometry and services pending sticky updates. This follows
LocalFrameView::UpdateLayout (local_frame_view.cc:854,2786).
`FrameUpdate::PreparePaint` publishes paint inputs under the same lease.
`FrameUpdate::PaintInputs` and `FrameUpdate::ScrollPaint` refresh retained
inputs only. A scroll that dirties geometry returns a refusal so the
frame can run `Layout()`. Writes by the paint lifecycle use
`PaintInputScope::WriteFragmentPaintData` with a current fragment ID.

## Packages

- `layout_invalidation` owns stable invalidation vocabulary and tree-agnostic
  propagation policy. The base crate implements a narrow adapter for its
  private `LayoutObject` identity; container-chain, intrinsic-width, anchor,
  inline-collection, multicol, subtree-listener, spanner/out-of-flow parent,
  layout-caused paint, and paint-only ancestor walks execute from the
  invalidation package. Its base module `layout_base/src/internal/layout_object_builder/layout_invalidation_package.rs` owns
  subtree collection/preparation, full update begin/finish, object retirement,
  and failed-transaction cleanup. The cached resident-tree facts scan is
  likewise an out-of-line `layout_invalidation_tree_facts` traversal,
  exposed as `layout_invalidation.CollectTreeFacts` rather than core engine
  self time. Chromium `LayoutObject` invalidation adapters, dirty-bit mutation,
  subtree-listener entry points, container-chain propagation,
  inline-formatting-context lifecycle, and geometry/paint invalidation methods are physically in
  `layout_tree_invalidation.rs` and
  `geometry_invalidation.rs`; core keeps only compatibility facades.
  The hot `SetNeedsLayout*`, `ClearNeedsLayout*`, and intrinsic-width dirtying
  composition lives in `layout_object_dirty_state.rs`; these small
  per-object operations stay inlineable and delegate only the actual ancestor
  propagation to the out-of-line invalidation traversal frames.
  Generic LayoutObject topology—including generated/enclosing-node resolution,
  root-view discovery, descendant checks, common-ancestor search, root
  attachment checks, and cached preorder ordering—is physically owned by
  `layout_object_tree.rs`.
  Tree-sized queries retain invalidation sampling frames, while single-step
  preorder iteration stays inlineable.
  The source child-list record and its insertion, removal, destruction, inline
  item invalidation, and listener-propagation policy live in
  `layout_object_child_list.rs`. Tree-sized mutation paths retain
  invalidation sampling frames, while first/last-child access stays inlineable.
  LayoutObject-level add/remove dispatch, factory-aware base insertion, text
  normalization, and adjacent box-model merging live in
  `layout_object_child_mutation.rs`. Derived and base add/remove stages
  retain separate invalidation frames for structural churn attribution.
  Box-model child moves, anonymous-branch splitting, and recursive anonymous
  box merging are similarly owned by
  `layout_box_model_tree_mutation.rs`; fixed-cost padding and width
  queries remain in the core compatibility module instead of being mislabeled
  as invalidation work.
  Overflow-recalc container propagation and anonymous-child style propagation
  are split out of the generic hot-object module into
  `layout_object_hot_invalidation.rs`. Their ancestor/subtree scans keep
  invalidation sampling frames, while first-line style and view access remain
  ordinary inlineable core paths.
  Editing and selection-triggered invalidation are similarly owned by
  `input_invalidation.rs`; selection reports root, visited, and text
  leaf counts once per operation rather than emitting per-object events.
  Positioned-object removal and OOF fragment scanning live in
  `positioned_object_invalidation.rs`; affected objects and their
  absolute-position containing block are dirtied beneath one invalidation
  sampling frame instead of `LayoutBlock` self time.
  LayoutBlock descendant insertion routing and anonymous-container ancestry
  discovery live in `layout_block_child_mutation.rs`, keeping structural
  mutation traversal in the same invalidation performance domain.
  The targeted `NodeInput` transaction's validation, inherited-text expansion,
  and mutation batch live in `node_input_update.rs`, preserving the
  existing operation-level trace while adding an invalidation sampling frame.
  CSS zoom keeps its unit-zoom borrowed fast path in the compatibility facade;
  non-unit style cloning plus grid, shadow, and background-layer scaling live
  in `css_zoom.rs` under one invalidation sampling frame.
  Constraint-space equality—including provider identity, font catalog, image
  geometry, and shape-image revisions—is owned by
  `constraint_equivalence.rs`; the complete admission check remains an
  out-of-line invalidation sampling entry while the engine records only one
  operation-level summary.
  Engine mutation admission and dispatch—including tree/subtree transactions,
  node and paint input updates, scroll offsets, editing invalidation, and the
  retained-fragment invalidation handoff—live in
  `engine_mutation.rs`. `LayoutEngine` keeps source-compatible public
  forwarding methods, while the expensive decision tree retains an
  invalidation-owned sampling frame.
  Chromium tree preparation is owned by `prepare_tree.rs`; its out-of-line
  sampling frame is split into relation finalization, font rebinding,
  shape/image refresh, and inline-fragment preparation trace phases so a slow
  `PrepareTree` operation can be assigned to the specific invalidation class.
  Both the targeted and full resident-tree font-rebinding walks are physically
  in that owner as out-of-line symbols, so their self time does not fall back
  into the generic source boundary. The complete fixed-field source style
  conversion body is physically owned by `input.rs`, and its per-node
  transaction plus root constraint-space projection live in
  `input_projection.rs`. The former core boundary is now a re-export-only
  facade. StyleEngine identity reuse remains an inline fast path; actual style
  reconstruction and root constraint construction have out-of-line
  invalidation frames containing the existing algorithm/reuse/fragment
  subframes, so profiles show both the outer input cost and the expensive
  specialized step.
  Variable-size input equivalence is owned by the same package:
  `computed_style_equivalence.rs` compares generated source-style
  invalidation bits, shared extended style, and layout fields, while
  `element_data_equivalence.rs` compares frame, SVG, custom-layout, and
  form-control metadata. Their inline trait/inherent methods forward to
  package-qualified, out-of-line invalidation sampling functions (Rust method
  symbols otherwise omit the impl's source module). The shared
  `layout_input.rs` file remains the
  schema and implementation loader, so regressions in retained-input admission
  resolve to `layout_invalidation` instead of generic core self time.
  Managed-input descriptor admission and geometry-metadata normalization live
  in `managed_input_admission.rs`; metadata cloning, non-style equality,
  and source-style root retention keep distinct invalidation sampling frames,
  while the fixed-size form-control paint-state check remains inlineable.
  The complete per-node retained-object admission transaction is physically in
  `managed_object_update.rs`: unchanged reuse, compatibility fallback,
  style preparation, metadata refresh/allocation, object creation, placement,
  and retained-record publication execute beneath one package-qualified
  invalidation frame while preserving the nested reuse, algorithm, and
  fragment-owner frames.
  Initial retained node-input construction and subsequent descriptor replacement
  are implemented by `node_input_state.rs`; cloning author-sized element
  metadata and debug text therefore appears under invalidation-qualified frames
  rather than `StandaloneNodeData` or `Node` core methods.
  Chromium `LayoutObject` factory selection, element dispatch, and block/list allocation live in
  `layout_object_factory.rs`, giving text, SVG, form, table, flex/grid
  and custom object creation invalidation-owned sampling entries inside the
  tree-update transaction. Tree preparation invokes initial-letter cap-height
  fitting through `layout_base/inline/initial_letter_style.rs`; the
  traversal remains invalidation work while the typography policy and its
  decreasing-size font-resolution loop remain part of the inline algorithm.
  Incremental attachment placement and sibling scanning now live with the rest
  of the tree transaction in `tree_update.rs`, so object reordering and
  metadata relation attachment are charged to invalidation rather than the
  builder facade. Batched reattachment-id admission is routed through the same
  owner, preventing subtree-sized set extension from appearing as a core
  `LayoutObjectTree` method.
  Transform-change admission that scans retained fragments for propagated
  anchors lives in `transform_invalidation.rs`; style invalidation can
  therefore be distinguished from fragment geometry projection in sampling
  profiles.
  LayoutBox retirement disassociates inline items, the measure cache, and all
  physical fragments from `layout_box_fragment_retirement.rs`, keeping
  destruction cleanup under an invalidation-owned sampling frame.
  LayoutView anonymous-page teardown is owned by
  `layout_view_destruction.rs`; its object-count-sized destruction walk
  retains an invalidation sampling frame rather than appearing as root-view
  self time.
  LayoutView resize-result tracking, annotation-driven relayout, base style
  refresh/diff dispatch, counter-style invalidation, and descendant paint
  invalidation are colocated in `layout_view_invalidation.rs`. The
  propagation/provider entries remain out of line, so root-level style and
  explicit invalidation regressions resolve to `layout_invalidation` rather
  than the core view type.
  Root child admission and insertion are owned by
  `layout_view_child_mutation.rs`; the potentially structural base
  insertion retains an invalidation frame while fixed-cost admission checks
  remain inlineable.
  Generic visual-overflow, paint, and display-item client invalidation dispatch
  lives in `layout_object_paint_invalidation.rs`. Propagating provider
  entries and anonymous-wrapper cleanup retain invalidation sampling frames;
  the empty base line-dirty hook remains inlineable.
  Hit-test paint flags, selection invalidation, prepaint subtree propagation,
  touch/wheel interaction state, soft-navigation and container-timing marks,
  scroll-anchor cleanup, SVG transform descendants, reinsert handling, and
  selection-child style invalidation plus self-painting-layer overflow marking
  are grouped in
  `layout_object_prepaint_invalidation.rs`. Propagation/provider stages
  retain separate invalidation frames. Delayed paint state, container-timing
  inheritance, effective touch-action policy, and flag clearing are colocated
  there; direct bit work and simple predicates/setters remain inlineable.
  Layout, prepaint, and paint display-lock gates plus context lookup are unified
  in `layout_object_display_lock.rs`. These shared fixed-cost admissions
  remain inlineable across layout, reuse, prepaint, and paint callers.
  PaintLayer tree insertion, removal, moves, and insertion-point search live in
  `layout_object_layer_mutation.rs`, with distinct invalidation frames
  so structural layer churn is separated from layer lookup cost.
  LayoutBox style-change admission and dispatch are owned by
  `layout_box_style_change.rs`: position-chain invalidation, grid
  placement, overflow clips, inline recollection, multicol spanners, and
  transform-triggered relayout remain distinguishable from the lifecycle
  facade.
  PaintLayer creation, refresh, and destruction triggered by those style
  changes live in `layout_box_model_layer_invalidation.rs`, with
  separate invalidation sampling frames; fixed-cost layer-type classification
  remains on the core typed record.
  The enclosing `LayoutBoxModelObject` lifecycle transaction—destruction,
  base style dispatch, transform/layer refresh, and anchor-position scroll-data
  admission—lives in `layout_box_model_lifecycle.rs`. Destruction and
  completed style updates retain invalidation-owned sampling frames.
  Style-derived LayoutObject/LayoutBoxModelObject/LayoutBox flags—including
  positioned-container admission, inline/floating classification, transform
  state, overflow clipping, and scrollable-area refresh—are physically owned
  by `layout_node_style.rs`. The two per-object `UpdateFromStyle`
  stages retain distinct invalidation sampling frames.
  Derived block style-change stages are split into
  `layout_block_style_change.rs` and
  `layout_block_flow_style_change.rs`; SVG text scaling, positioned
  object removal, anonymous-child propagation, multicol refresh, column
  pseudo changes, and inline reshape callbacks remain invalidation-owned.
  The multicol refresh implementation itself lives in
  `layout_block_flow_multicol_update.rs`, including form-control
  admission, descendant flag propagation, and inline/block child conversion,
  so its subtree walk is visible as invalidation work rather than core time.
  The base `LayoutObject` style transaction and complete transform-difference
  classifier are owned by `layout_object_style_update.rs`; mask-image
  observer updates, derived style-difference adjustment, pseudo-element and
  first-line application, anonymous-child style dispatch/override policy, and
  will/did-change dispatch remain inside the same invalidation sampling domain.
  Element refresh, first-line style lookup,
  cached/uncached pseudo-style services, and explicit mutation outside style
  recalc are owned by `layout_object_style_services.rs`. Refresh,
  uncached resolution, and explicit mutation retain separate invalidation
  sampling frames while cached lookups remain inlineable. The public style and
  pseudo-style transaction entry points also live in the invalidation owner;
  pseudo inheritance and the nested style transaction remain separately
  attributable in profiles.
  Base and box-level tree lifecycle policy is physically split into
  `layout_object_tree_lifecycle.rs` and
  `layout_box_tree_lifecycle.rs`: inline dirtying, implicit-anchor
  propagation, leftover-child destruction, shape/fragment retirement, and
  custom-child attachment all remain invalidation-owned. Object-level virtual
  dispatch and base work retain separate frames so profiles distinguish derived
  lifecycle overhead from invalidation propagation.
  Tree-depth recomputation, descendant depth propagation, scroll-anchor style
  propagation and priority notification, plus paint-property ancestor marking,
  live in
  `layout_object_state_propagation.rs`. Mask fill-layer comparison and
  the complete image-observer subscription/update surface live in
  `layout_object_image_observers.rs`; mask, fill, cursor, shape, and
  first-line update paths keep their work under invalidation sampling frames.
  The pre-paint subtree-walk reason bitset is physically owned by
  `pre_paint_subtree_walk_reasons.rs`; its constant-time bit operations
  stay inlineable beneath the invalidation entry frames.
  Default trigger scope remains an inline no-op; non-default scope validation,
  atom/list construction, and name iteration are owned by
  `trigger_scope_projection.rs` and sampled as invalidation work.
  Shared anchor/trigger `NamingScope` identity and its parent-element plus
  scoped-name lookup live in `naming_scope.rs`; the complete lookup uses
  one invalidation frame without per-ancestor trace events.
  The fragment-retained trigger scoped-name alias and named-trigger map live in
  `layout_base/src/internal/trigger_scoped_name/layout_fragment_trigger_scoped_name.rs` with `ToTriggerScopedName`;
  the ancestor lookup `NamingScope::FindScopeElement` lives in
  `layout_base/src/internal/naming_scope/layout_invalidation_naming_scope.rs` and keeps one
  non-inlined frame.
  Empty timeline-trigger metadata remains an inline no-op; nonempty name
  validation and scoped-name allocation live in
  `timeline_trigger_metadata.rs` under an invalidation sampling frame.
  Element metadata construction and incremental input refresh—including
  form/SVG/replaced/canvas/scroll validation and derived-state updates—live in
  `element_metadata_input.rs` as separate invalidation sampling entries.
  Metadata-tree append admission, ancestor-cycle detection, detach, insertion,
  and link mutation are owned by `metadata_append.rs`, keeping structural
  mutation samples out of the metadata value facade.
  Whole-tree node-metadata finalization—including preorder collection, viewport
  propagation, implicit-anchor resolution, frameset/list-marker validation, and
  input sealing—is owned by `node_metadata_finalize.rs`; its multi-pass
  transaction has one invalidation-qualified sampling frame.
  Per-node control-host ancestry and generated form-control relationship
  admission are owned by `node_metadata_incremental_relations.rs`, so
  incremental relation walks no longer accrue to the metadata facade.
  The general parent-element ancestry lookup is physically isolated in
  `node_metadata_tree.rs` with an invalidation sampling frame, leaving
  scalar node metadata accessors in the core record.
  Anonymous block-flow normalization is owned by
  `layout_block_flow_child_normalization.rs`: inline-run discovery,
  anonymous-wrapper collapse/creation, child-mode conversion, and changed-line
  dirtying retain invalidation-owned sampling frames instead of appearing as
  `LayoutBlockFlow` self time.
  Its sibling `layout_block_flow_child_mutation.rs` owns insertion and
  removal routing, anonymous-block merge admission, and floating/out-of-flow
  reparenting. This keeps structural mutation walks attributable to the same
  invalidation package while leaving source-compatible methods in core.
- `layout_reuse` owns caches and the size-based and
  block-formatting-context cache decision trees. Chromium
  geometry is supplied through core fact adapters rather than pulling
  `LayoutObject`, `ConstraintSpace`, or fragment implementation types into the
  standalone package. The complete source `CachedLayoutResult` decision tree
  is physically owned by the base module `layout_base/src/layout_reuse_package.rs`
  (one direct call per box on the layout hot path); `LayoutBox` retains a thin entry
  method for source compatibility. Reusable font-environment snapshot matching,
  cache transfer, and per-pass resolver binding are physically owned by
  `layout_environment_cache.rs`; one low-cardinality
  `layout_reuse.FontEnvironment` phase records reuse versus rebuild, while the
  matching and binding entries stay visible to sampling profilers. Deferred,
  shared-engine, and newly-created resolver selection remains in
  `font_resolver.rs`. The request schema, resolver interface, direct
  `FontEngine` adapter, and selector-backed family projection are shared layout
  boundary services; cache reuse does not own general font resolution.
  Per-pass resolver TLS installation and style request projection live with
  source input preparation in `layout_invalidation`.
  Resident `LayoutEngine` output admission is owned by
  `engine_output_reuse.rs`; fragment validity, pending scroll/paint/
  inline/subtree work, output kind, and source dirty state form one explicit
  out-of-line reuse predicate rather than core lifecycle self time.
  Per-box measure-result admission, measure-cache invalidation, cached fragment
  lookup, and measure lookup are owned by
  `layout_box_result_cache.rs`; the transition into publication is an
  explicit call to the commit owner instead of one mixed `LayoutBox` routine.
  Chromium size-based admission, geometry validation, and block-formatting-
  context reuse adaptation are physically owned by
  `layout_utils.rs`; their two public decisions retain reuse sampling
  frames. Shared content-alignment and static-position policy stays in
  `layout_alignment_utils.rs` and is inlined into its block, table, inline, or
  out-of-flow caller. `MinMaxSizesCache` owns cached entries, while the
  `MinMaxSizes` value and arithmetic live in `layout_geometry`.
  The managed-input lookup index keeps a branch-only inline hit path, while its
  first full map scan and incremental key removal/insertion are owned by
  `managed_input_index.rs`; cache-hit overhead stays minimal, while
  cache-build and mutation samples resolve to `layout_reuse`.
  Existing-object class/style compatibility, including author-sized timeline
  trigger comparison and source reinsertion admission, lives in
  `managed_object_compatibility.rs`; inline method shims lead to distinct
  reuse-qualified object-kind, complete-update, and targeted-style frames.
  Chromium style reconstruction keeps its object-identity fast return in the
  facade. Font-family validation and request construction remain part of the
  input projection transaction in
  `layout_base/invalidation/style_font_resolution.rs`; the resolver delegates
  selection and caching to FontEngine.
  Paint-only source-style replacement preserves the previously resolved font
  through `paint_only_font_binding.rs`, so the occasional style clone is
  charged to reuse rather than generic tree-builder self time.
  LayoutObject regular/first-line fallback validity admission is likewise owned
  by `layout_object_font_validity.rs`, giving stale-font cache misses a
  reuse-qualified sampling frame without per-object trace events.
- `layout_base/src/layout_engine/engine/` holds the core `LayoutEngine`'s method families,
  one directory per family (`scroll`, `pointer`, `selection`, `form_control`,
  `observers`, `frame_view`, `event_registry`, `hit_test`), matching the
  facade's `layout::queries::<family>` views and `LayoutMutation` family
  variants. The module is a child of `layout_engine`, re-exported as
  `layout_base::engine`, so the families keep the engine's private state;
  files that extend `LayoutNode` are declared from `layout_output.rs`.
- [`pointer_queries`](pointer_queries/src/pointer.rs) implements the default
  mouse, drag image, scrollbar and resize queries. The base roots the
  target and scroll area for each borrow.
- [`scroll_queries`](scroll/scroll_queries/src/engine.rs) resolves live scrollers,
  viewport geometry and [compositor identities](scroll/scroll_queries/src/compositor.rs).
  Its constructor takes a [timeline sampler](scroll/scroll_timelines/src/timeline.rs)
  and a [marker policy](scroll/scroll_markers/src/marker.rs). The document lends
  native scroll sources and commits offsets under the original exclusive borrow.
- [`selection_queries`](selection_queries/src/selection.rs) handles selection
  changes, bounds, focus invalidation and [text control wrapping](selection_queries/src/wrap.rs).
  The document commits editing state and updates resident paint inputs together.
- [`intersection_geometry`](intersection_geometry/src/lib.rs) implements the
  observer query on the borrowed tree. Its flat modules cover
  [bounds](intersection_geometry/src/bounds.rs),
  [clipping](intersection_geometry/src/clip.rs),
  [observation](intersection_geometry/src/observer.rs) and
  [scroll thresholds](intersection_geometry/src/scroll.rs).
  Its contract and call scopes live in `layout_base/src/layout_engine/queries.rs`.
  The facade reaches the scroll children through `scroll_queries`. Each
  query branch can use the base and shared roots without importing algorithms.
- [Layout paint](paint/layout_paint/src/lib.rs) assembles the three
  [publication services](#prepaint-publication) that supply inputs to
  PrePaint after geometry has settled.
- [Grid](grid_layout/src/lib.rs) and [Flex](flex_layout/src/lib.rs) each
  supply a single engine for their native boxes, measurement and layout.
- [Form controls](forms/form_controls/src/lib.rs) create and size controls.
  [Fieldset](forms/fieldset_layout/src/lib.rs) measures and lays out the
  legend and anonymous content box. Each can be chosen independently.
- [Multicol](multicol/multicol_layout/src/lib.rs) sizes and balances columns
  and rechecks spanner eligibility. Its [column algorithm](multicol/column_content/src/lib.rs)
  measures anonymous content and produces each column fragment.
- [Paged layout](paged/paged_layout/src/lib.rs) schedules a sequence of pages.
  Its [page container](paged/page_container/src/lib.rs) measures the printable
  window and builds the page with its margin boxes. Its
  [page area](paged/page_area/src/lib.rs) resumes document flow at each break.
- [Fragment repetition](fragment_repeater/src/lib.rs) copies repeated roots
  and finalizes their descendants and continuation tokens for Table and
  positioning. It can operate in a column without a paged root.
- [Out-of-flow positioning](positioning/out_of_flow/src/lib.rs) places absolute and
  fixed descendants on the current fragment builder. Its optional
  [fragmentainer algorithm](positioning/simplified_oof/src/lib.rs)
  extends a page area or column with positioned children.
- [Float placement](floats/float_placement/src/lib.rs) positions floating
  boxes for Block and Inline. Its optional [shape engine](floats/shape_outside/src/lib.rs)
  computes CSS exclusion contours.
- [List markers](list_markers/src/lib.rs) supplies item and marker objects,
  symbol geometry and editing ordinals to the host. Block and Multicol
  use the selected service for outside marker alignment and placement.
- [Replaced](replaced_layout/src/lib.rs) supplies the algorithm, box creation
  and resource handling for images and media.
- [Table](table/table_layout/src/lib.rs) supplies the table algorithm and its
  objects. Its [row](table/table_row/src/lib.rs) and
  [section](table/table_section/src/lib.rs) algorithms are independent packages.
- `layout_algo_*` packages own the other formatting and replaced-content algorithms.
  Shared page/column breaking policy is a base library in
  `layout_base/src/fragmentation/` (its control data, `BreakAppeal` and
  `EarlyBreak`, in `layout_base/src/fragment/fragmentation/`); the former
  `layout_algo_fragmentation` package was folded in because nothing dispatches
  into it. Fragment-builder setup, finalization,
  child-break selection, breakpoint advancement, soft-break attempts,
  fragmentainer constraint-space construction, and stitched-fragment offset
  projection retain coarse out-of-line sampling frames. The source-compatible
  core module is a re-export-only facade, and the policy adds no per-child
  trace events. The
  allocating `ConstraintSpace::CloneWithoutFragmentation` projection also
  forwards to a package-qualified fragmentation sampling function.
  Cross-format intrinsic and used-size policy is likewise a base library in
  `layout_base/src/sizing/` (formerly the `layout_algo_sizing` package).
  Min/max block and inline resolution, fragment inline/block sizing,
  replaced-size resolution, initial fragment geometry, and content contribution calculation retain sizing-owned sampling frames. This
  separates regressions in common CSS sizing from the concrete block, flex,
  grid, table, form, float, or out-of-flow caller without emitting a trace for
  every box. Orthogonal fallback constraint sizing has its own coarse sizing
  sampling frame, and the min/max constraint-space builder is colocated with
  that policy. Baseline-mode/group helpers are forced inline into flex/grid
  callers. `length_utils`, `space_utils`, `baseline_utils`, and the min/max
  builder's legacy core module remain only compatibility facades.
  `ConstraintSpace` itself remains a shared core schema: its fixed-cost clone
  body is forced inline, while exclusion-state cloning forwards to a
  package-qualified float-owner frame and the block-in-inline text-trim clone
  keeps its slow path in the base module
  `constraint_space::layout_algo_inline_constraint_space_block_in_inline`.
  Inline collapsible-whitespace predecessor lookup, including floating/out-of-flow
  sibling skipping and transformed-text tail inspection, is base code in
  `layout_base/src/internal/layout_object_builder/layout_algo_inline_collapsible_whitespace.rs` (with the other 18
  editing-query files, R5 part 2); its linear sibling walk retains its
  sampling frame instead of generic tree self time.
  Ownership follows Chromium's directories (R5 part 2):
  the `core/layout/*.cc` object model (LayoutText, LayoutInline,
  LayoutTextCombine, LayoutBR, LayoutWordBreak, LayoutCounter,
  LayoutRubyAsBlock and their member bodies) is base code in
  `layout_base/src/` and its `internal/` modules. The
  [LayoutWordBreak constructor](layout_base/src/layout_word_break.rs)
  sets the subtype on LayoutText so the inline item builder recognizes
  an explicit `<wbr>` even under `white-space: nowrap`.
  The `core/layout/inline/*` algorithms (InlineNode
  preparation, item building, segmentation, shaping, line breaking, inline
  layout) live under `inline/`. The parent owns the paragraph and calls
  item preparation and horizontal line breaking directly. Object creation and
  text-combine operations live in `inline/inline_layout`. The base reaches
  those engines through the two views of one registered instance.
  `HyphenResult` is colocated in `hyphen_result_interface.rs`, and its HarfBuzz
  shaping provider retains an out-of-line inline-package sampling frame without
  adding a high-frequency trace event.
  Used-font metrics, text-fit scale state, and text-item classification are
  similarly colocated in `used_font_interface.rs`, `text_fit_scale.rs`, and
  `text_item_type.rs`; fragments retain their values through the boundary
  facade while metric computation remains attributable to the inline package.
  The `LayoutInline` and `LayoutText` typed interfaces now live in
  `layout_inline.rs` and `layout_text_interface.rs`. Their lifecycle and
  geometry calls still delegate to the specialized providers—including the
  separately sampled fragment client-geometry owner—while core retains only
  stable re-export paths.
  Variable-length transform mappings and the small `LayoutText` core impl are
  colocated in `variable_length_transform_result.rs` and
  `layout_text_core.rs`, completing the typed text boundary without
  moving shared editing or selection state into the algorithm package. The
  LayoutView index that registers those per-text results is owned by
  `layout_view_variable_length_transform_index.rs`; mutation entries
  retain inline-algorithm sampling frames while lookup remains inlineable.
  Generic `LayoutObject` editing-position queries—including point-to-position,
  affinity construction, before/after traversal, and DOM-node/object
  association—are owned by `layout_object_editing_queries.rs`. Provider
  entries retain inline-algorithm frames, while selection-leaf predicates and
  the default association wrapper remain inlineable.
  Per-object construction determines page versus column fragmentation through
  `layout_base/src/internal/layout_object_builder/layout_algo_block_fragmentation_context.rs`; its containing-chain
  scan has a block-algorithm sampling frame instead of builder self time.
  Block sibling inline-run skipping, first layout-child selection, and fieldset
  legend discovery are owned by
  `layout_base/src/internal/block_node/layout_algo_block_block_node/layout_algo_block_block_node_traversal.rs`; each traversal retains
  its own block-algorithm sampling frame.
  The `BlockNode` algorithm interface and callback dispatch are physically
  colocated in `layout_base/src/internal/block_node/layout_algo_block_block_node.rs`; the generic core
  path is now a re-export-only facade, while shared `LayoutInputNode` and
  `ConstraintSpace` abstractions remain outside any concrete algorithm package.
  LayoutObject containing-block, absolute/fixed container, column-spanner, and
  fragmentation-root queries are physically owned by
  `layout_object_containers.rs`. DOM scroll-parent and offset-parent
  resolution share that owner. The tree-sized scans retain block sampling
  frames while high-frequency default wrappers remain inlineable.
  Container-chain containment, enclosing-box lookup, and rendered-fieldset-
  legend scans no longer accumulate in generic `LayoutObject` core services.
  Root-view constraint-space construction, intrinsic minimum-width calculation,
  and the first `BlockNode::Layout` dispatch live in
  `layout_view_root_layout.rs`, so root block work enters profiles
  beneath block-algorithm sampling frames rather than `LayoutView` core time.
  Root-box lookup and paginated-layout admission live in
  `layout_algo_block_layout_view_block_queries.rs`. The paged algorithm
  creates the detached anonymous boxes for its pages.
  `LayoutBlock` and `LayoutBlockFlow` typed interfaces are likewise colocated in
  `layout_block.rs` and `layout_block_flow.rs`. Their style,
  child-mutation, positioned-object, and multicol invalidation scans remain
  delegated to `layout_invalidation`, preserving lifecycle attribution beneath
  the block-owned object boundary.
  LayoutBlock first-line sibling skipping and nested inner-block descent are
  owned by `layout_base/src/internal/layout_block/layout_algo_block_layout_block/layout_algo_block_layout_block_traversal.rs`; both scans
  retain block-algorithm sampling frames rather than LayoutBlock self time.
  Column-spanner traversal state and block-level list-marker placement state are
  physically owned by `column_spanner_path.rs` and
  `unpositioned_list_marker.rs`. Marker layout uses the installed atomic
  inline path. Alignment, float avoidance, fragment insertion, content
  creation and symbol measurement belong to `list_markers`.
  The list service returns the symbol rectangle through
  the resident text fragment so Paint can draw it in fragment coordinates.
  Line-clamp state, ancestor-chain resolution, and final clamped block-size
  calculation are physically owned by
  `layout_base/src/internal/line_clamp_data/layout_algo_block_line_clamp_data.rs`; their small value queries
  remain inlineable through a re-export-only compatibility facade.
  Custom layout's serialized payload and constraint-space custom state are
  physically owned by `layout_base/src/internal/custom_layout_payload/layout_algo_custom_custom_layout_payload.rs`
  and `constraint_space_custom_data.rs`. Byte copying retains a custom
  algorithm sampling frame, while pointer-identity reuse admission and state
  access remain inlineable.
  Grid track-list expansion, named-line normalization, auto-track projection,
  line-position conversion, and template-area construction are physically owned
  by `layout_base/src/internal/boundary/input/layout_invalidation_input/layout_algo_grid_style_projection.rs`; input-sized work has
  Grid sampling frames while small value conversions remain inlineable.
  Authored track-list copying, owned-vector admission, and clearing are likewise
  implemented by `grid_track_list_input.rs`; public value-type methods
  inline into package-qualified Grid sampling functions, and the shared
  `layout_input.rs` retains only the input schema and owner-module loader.
  `grid_layout` owns the grid tree, subtree cursors, two-dimensional
  placement and gap aggregation. The [grid_tracks](grid_tracks/src/lib.rs)
  package owns line resolution, item data, contribution rules,
  track sizes, expanded line positions and baseline storage.
  Both Grid and Grid Lanes use it. Each [item](grid_tracks/src/item.rs)
  resolves its [alignment](grid_tracks/src/alignment.rs) and caches its
  track indices. On each axis the item records whether it inherits tracks,
  whether its direction reverses and whether it participates in sizing.
  An included axis takes contributions from the item's descendants if it
  inherits tracks and from the item itself otherwise.
  The [collection](grid_tracks/src/items.rs) keeps directly
  placed items in stable CSS order before projected subgrid descendants.
  Placement, reading flow and resuming a fragment use `DirectItems()`.
  Track sizing includes projections with `IncludeSubgriddedItems()`.
  The [range builder](grid_tracks/src/ranges.rs)
  borrows the track lists until it finalizes one axis. Ordinary Grid lends
  each item's placement indices to that pass. Grid Lanes covers candidate
  positions without writing them back. Each [sizing collection](grid_tracks/src/sets.rs)
  owns its sets in track order. [Free-space distribution](grid_tracks/src/track_sizing.rs)
  sorts indices into that collection. Both engines read the resulting
  [geometry](grid_tracks/src/tracks.rs). For each inherited axis,
  [SubgridAxis](grid_tracks/src/subgrid.rs) borrows the parent tracks.
  It projects geometry and [baseline pairs](grid_tracks/src/baselines.rs)
  in child order, exchanging the two groups when the axis reverses.
  A Grid Lanes sizing pass borrows its direct items. It owns the
  [groups and virtual items](grid_lanes_layout/src/groups.rs) and stores
  each projected descendant with the two margin adjustments supplied by
  `IGridLayoutEngine::VisitSubgridItems`. Grid keeps its sizing tree private.
  Constraint-space reuse checks pointer identity first and
  delegates structural equality to the producer for distinct subtrees.
  Table constraint-space rows, sections, cells, and reuse admission are owned by
  `layout_base/src/internal/table_constraint_space_data/layout_algo_table_table_constraint_space_data.rs`; row-cell and
  section-row scans retain distinct table sampling frames. Collapsed-border
  state and column locations are colocated in `table_borders_types.rs`
  and `table_column_location.rs`; the border computation lives in
  `table/table_layout/src/borders.rs`. The table algorithm owns
  its cell, column, row, section and grouped-child records in
  `table/table_layout/src/data.rs`. `TableNode`
  remains a shared input to sizing, flex and table layout.
  `layout_base/src/style_projection.rs` reads the computed shape.
  `floats/shape_outside/src/geometry.rs` resolves the contour against
  the reference box. `ShapeOutsideInfo` owns the cached shape.
  A contour, shape margin or image threshold change invalidates the
  cached value and marks the floating box's containing block for layout.
  The complete exclusion-space implementation—including shelf maintenance,
  opportunity enumeration, derived-geometry cache rebuild, exclusion insertion,
  incremental update, and space merge—is physically owned by
  `layout_base/src/internal/exclusions/exclusion_space/layout_algo_float_exclusion_space.rs`. The legacy core path is a
  re-export-only facade, and all input-sized operations retain float-qualified
  sampling frames while the cache-hit path stays lightweight.
  `ExclusionArea`, its optional shape payload, allocation, initial-letter
  construction, offset-copy path, and identity equality are physically owned by
  `exclusion_area.rs`; allocation/copy entries remain out of line while
  the old core source is a re-export-only facade.
  The shape trait, line-segment value, raster `ShapeInterval` state, and
  per-line `ShapeExclusions` collections are likewise owned by
  `shape.rs`, `shape_interval.rs`, and
  `shape_exclusions.rs`; fixed-size shape math remains inlineable,
  while cloning an input-sized exclusion list retains a float sampling frame.
  Shape-aware `LayoutOpportunity` projection is colocated in
  `layout_opportunity.rs`; below-shape admission, left/right exclusion
  scans, and excluded-segment geometry retain distinct float sampling frames.
  Positioned and unpositioned float state are colocated in
  `positioned_float.rs` and `unpositioned_float.rs`, leaving their
  tiny accessors inlineable while exclusion search and placement stay visible in
  float-qualified frames.
  Flex diagnostic line/item geometry is physically owned by
  `flex_layout/src/devtools.rs`; exporting diagnostic data
  no longer makes flex-specific state appear as generic core ownership.
  SVG path commands, shape transforms, and textPath point validation are owned
  by `layout_base/src/internal/layout_node_metadata/layout_algo_svg_metadata_validation.rs`; ordinary element
  construction bypasses the owner while SVG geometry gets an SVG sampling frame.
  LayoutObject SVG provider dispatch and the default SVG geometry surface live
  in `layout_object_svg_dispatch.rs`; recursive update work enters through
  one SVG-qualified frame while constant/default virtual bodies stay inlineable.
  SVG character positioning, inline-node ranges, layout flags, length-adjust
  policy, and text-attribute build requests are physically colocated in
  `svg_character_data.rs`, `svg_inline_node_data.rs`,
  `svg_layout_info.rs`, `svg_length_adjust_type.rs`, and
  `svg_text_attributes_request.rs`. Their legacy core modules are
  re-export-only facades, so SVG state no longer appears to be generic core work.
  Resolved text-layout attribute iteration is colocated in
  `resolved_text_layout_attributes_iterator.rs`; ordinary same/current
  index access remains inlineable, while advancing through the resolved list
  retains an SVG sampling frame even when invoked by inline line breaking.
  The LayoutView-owned SVG text descendant map is mutated from
  `svg_text_descendant_index.rs`; add/remove operations retain SVG
  sampling frames rather than accumulating in root-view self time. The map
  accessor and non-scaling-stroke summary bit are colocated there as inlineable
  SVG-owned state.
  The typed `LayoutReplaced`/`LayoutInputReplaced` interface is likewise owned by
  `layout_base/src/internal/layout_replaced/objects.rs`, and its member bodies
  (Chromium `layout_replaced.cc`, `layout_image.cc`, `layout_video.cc`,
  `layout_media.cc`) by the sibling `layout_replaced_core.rs`, `layout_video.rs`
  and `layout_media.rs` (R7a); they are direct calls. Cross-algorithm natural
  sizing keeps its package-qualified `replaced_layout.NaturalSizingInfo`
  sampling entry.
  Multicol break-token state is physically owned by
  `multicol/multicol_layout/src/token.rs`, keeping retained
  algorithm state adjacent to the code that creates and consumes it.
  The shared control classification and sizing types remain in
  `layout_base/src/internal/form_control_types/` and
  `layout_base/src/internal/form_control_sizing_service/`. Control creation
  and sizing use the `form_controls.CreateObject`, `IntrinsicInlineSize`
  and `IntrinsicBlockSize` spans. Fieldsets use `fieldset_layout.Measure`
  and `fieldset_layout.Layout`.
  `list_markers/src/marker.rs` looks up the generated marker through
  the item's live pseudo-element. Root-level counter and list-item population
  counts live in `layout_view_list_index.rs`; their O(1) mutations stay
  inlineable while no longer appearing as generic LayoutView policy.
  Block/multicol column-spanner admission, including ancestor scanning and
  formatting-context barriers, is physically owned by
  `layout_base/src/internal/layout_box/layout_algo_block_column_spanner_admission.rs`; its complete
  admission and ancestry walk remain distinct block-algorithm sampling frames.
  Out-of-flow anchor-map traversal, explicit target selection, and implicit
  anchor admission are physically owned by
  `layout_base/src/internal/layout_box_core_services/layout_algo_out_of_flow_anchor_lookup.rs`; their out-of-line
  sampling frames keep anchor-positioning search cost out of generic
  `LayoutBox` core services.
  AnchorMap ordering, enumeration, acceptable-reference search, duplicate
  merge, and child-fragment projection are physically owned by
  `layout_base/src/internal/anchor_map/layout_algo_out_of_flow_anchor_map/layout_algo_out_of_flow_anchor_map_operations.rs`; every
  anchor-count or fragment-count scan retains an out-of-flow sampling frame.
  `AnchorMap`, its keys, entries, and `PhysicalAnchorReference` are colocated in
  `anchor_map.rs`; transform-animation admission lives beside it in
  `anchor_map_services.rs`, leaving both former core paths as re-export
  facades.
  Anchor-position scroll state is likewise physically owned by
  `layout_base/src/internal/anchor_position_scroll_data/layout_algo_out_of_flow_anchor_position_scroll_data.rs`:
  scroll-container ancestry, fallback-range validation, chained-anchor
  invalidation, and dependent recursion retain separate out-of-flow sampling
  frames while the legacy core module is a re-export-only facade.
  Its source scroll-container id/offset/origin snapshot and transform-overscroll
  admission live in `anchor_scroll_services_interface.rs`; these fixed-cost facts
  stay inlineable beneath the surrounding out-of-flow frames.
  Its `NonOverflowingScrollRange` fallback value is physically colocated in
  `non_overflowing_scroll_range.rs`, keeping anchor fallback state out of
  generic core modules without forcing a sampling frame around its tiny query.
  Physical/logical OOF candidates, inline and containing-block descriptors,
  fragmented descendants, pending multicol state, and coordinate conversion
  are physically owned by
  `layout_base/src/internal/oof_positioned_node/layout_algo_out_of_flow_oof_positioned_node.rs`; the tiny value
  accessors remain inlineable instead of adding artificial profiling frames.
  Position-try fallback state is physically owned by
  `successful_position_fallback.rs`, while remembered/speculative
  anchor-scroll maps live in `out_of_flow_data.rs`; its fixed-cost state
  access remains inlineable, and fallback/pending-map equivalence checks retain
  separate out-of-flow sampling frames.
  Inline containing-block geometry, its traced map, and provider entry points
  are colocated in `inline_containing_block_utils_interface.rs`, so future provider
  sampling and allocation cost resolve directly to the out-of-flow package.
- Fragments are base. Fragment data (ConstraintSpace and its exclusion
  space, grid track data, used fonts, scoped names, snap areas, ...) and the
  fragment tree (PhysicalFragment, PhysicalBoxFragment, FragmentItem(s),
  InlineCursor, LayoutResult, break tokens, builders) live in
  `layout_base` and compile with the rest of base. Data modules mount at
  `crate::internal::<module>` (declared in `layout_base/src/lib.rs`, their
  files under `src/internal/`), the fragment tree at the crate root through
  `layout_base/src/layout_fragment_package.rs` (a profiler attribution name). Fragment
  data holds the real base types (`Member<LayoutBox>`, `Member<Element>`,
  ...) and keeps its behaviour as inherent methods with Chromium's names.
  Paint and Interaction name the result through the facade's `layout::result`
  module. The former `layout_fragment` crate is gone.
  Each LayoutObject embeds its FragmentDataList head. Additional fragments
  are individually traced so resizing the list keeps existing addresses
  stable. Geometry-only layouts leave the paint sidecar empty. The first
  paint occurrence stores its key on the sidecar itself. An object needs a
  key map only for further occurrences. Key zero belongs to the first
  physical fragment, and inline items and fragmentainers use their existing
  nonzero identities. Old result leases pin sidecars removed by shrinking.
  A PhysicalBoxFragment indexes its optional fields by presence bits and
  rank. The ordered vector stores only live values, including traced
  references. Container layout can insert margins or update overflow
  without a second geometry tree. The box builder transfers its column and
  reading-flow buffers to the fragment. The table root stores the column
  count alongside its grid geometry. Simplified fragments share immutable
  column, border and row-offset storage. Cell indices stay inline.
  `BoxFragmentBuilder::SetAlgorithmData` takes one traced layout-heap edge.
  Publication moves it into the result's rare data. The owning algorithm
  reads the value through `LayoutResult::AlgorithmDataAs` and defines its
  simplified-layout policy via `ILayoutAlgorithmData`. Grid retains its
  tracks, Flex drops diagnostics, and custom data requires a full layout.
  A new payload type needs no shared result variant or tracing switch.
  The fragment area owns the source-result lifetime handle and fragment-local
  revision policy, plus engine-neutral retained-paint boundary values such as
  fragment identity/geometry, sticky and scroll geometry, inline client
  geometry, collapsed-table section geometry, scrollbar-axis client state,
  fieldset/column/table/scrollbar paint payloads, root-canvas background
  selection, resolved form-control paint
  state, immutable glyph runs, MathML/text-combine paint payloads, retained
  font/image resources, SVG text/viewport geometry, shared fragment-local
  geometry/revision storage, and PrePaint invalidation facts. The heavy paint
  property payload remains assembly-supplied but is retained through a generic
  fragment-owned shared handle. Shared edges, border styles, resolved appearance/control/font enums,
  font variations, host viewport geometry, linear paint colors, the three-value
  Layout/Paint writing mode, and the 4×4 boundary transform live in
  `foundation` (`crates/base`), so these values do not depend on the concrete Layout
  engine. Table and canvas payloads are parameterized by the assembly-owned
  immutable style snapshot, keeping their topology and geometry in the
  fragment owner without importing LayoutNG's style implementation. The
  canonical graph sources remain in this directory while their
  concrete LayoutNG type edges are progressively moved behind adapters.
  Frame-set row/column sizes, border admissions, and paint flags are physically
  owned by `frame_set_layout_data.rs`; cloning its variable-length
  vectors retains a fragment sampling frame rather than appearing as core
  value-copy self time.
  The retained `MathMLPaintInfo` payload is physically owned by
  `layout_base/src/internal/mathml_paint_info/layout_fragment_mathml_paint_info.rs`; the old core path only
  re-exports it, separating retained paint memory from MathML algorithm time.
  Inline client-geometry enumeration, including culled-inline discovery,
  ruby-text exclusion, border-box projection, and per-container bounds, is
  physically owned by `inline_client_geometry.rs`; `LayoutInline`
  retains only a compatibility entry point, so this fragment walk is visible
  as fragment work in sampling profiles.
  Root viewport geometry is likewise physically owned by
  `layout_view_geometry.rs`: layout/viewport-unit sizes, scrollbar
  deduction and modes, printing/pagination viewport state, overflow clipping,
  fixed-position offsets, and retained background rectangles no longer accrue
  as generic `LayoutView` self time. Layout-size and overflow-clip projection
  retain distinct out-of-line fragment sampling frames; scalar state accessors
  remain inlineable.
  Root hit testing, hit-test cache clearing, visual-rect/quad projection, and
  local/ancestor coordinate mapping are physically owned by
  `layout_view_fragment_queries.rs`. Traversal-capable provider entries
  retain fragment sampling frames while the leaf result update remains
  inlineable, keeping query attribution without adding a frame per result.
  Hit-test counters and view-transition-root lookup are colocated with those
  queries. Fixed root paint/compositing defaults live in
  `layout_view_paint_policy.rs`; because they are O(1), they remain
  inlineable instead of manufacturing profiler noise.
  The same boundary now covers every `LayoutObject` through
  `layout_object_fragment_queries.rs`: all-phase and point hit testing,
  occlusion testing, visual-rect projection, property-container lookup, caret
  geometry dispatch, hit-test request admission, and local/ancestor mapping are
  no longer core-owned.
  Traversal-capable provider entries retain fragment frames; node/result leaf
  adapters, hit-test admission, and the explicitly optimized visual-rect fast
  path remain inlineable.
  Selection state policy and retained selection geometry are grouped in
  `layout_object_selection_queries.rs`. Absolute rectangle aggregation
  retains a fragment sampling frame while fixed-cost selection predicates stay
  inlineable, separating selection geometry cost from inline editing traversal.
  Container offsets and the complete ancestor/local/absolute rect, quad, point,
  and transform conversion family are physically owned by
  `layout_object_coordinate_conversion.rs`. Scroll-origin projection,
  the five provider-backed conversion operations, and direct ancestor-offset
  lookup retain fragment frames; container admission, overscroll defaults,
  type conversion, and null-ancestor convenience wrappers remain inlineable.
  Quad enumeration and the absolute bounding-box variants live in
  `layout_object_bounding_geometry.rs`; provider-backed aggregation,
  including layer rectangles, descendant bounds, and scroll-into-view geometry,
  has distinct fragment sampling frames.
  Scroll-container, overscroll-backdrop, and scroll-marker classification plus
  containing scroll box/layer lookup are owned by
  `layout_object_scroll_container_queries.rs`. Fixed policy remains
  inlineable, while the three axis/view-aware ancestry providers retain
  separate fragment sampling frames.
  Object paint dispatch, draggable-region/compositing queries, outline
  collection, canvas drawing-owner lookup/subtree policy, and debug rectangles
  are colocated in `layout_object_paint_dispatch.rs`. Per-object paint
  dispatch and recursive canvas predicates remain inlineable, while the three
  potentially multi-fragment outline collection entries and canvas drawing
  ancestry lookup retain fragment sampling frames.
  Background-attachment/compositing flags, obscured-background state, and image
  orientation policy live in `layout_object_paint_state.rs`. These are
  fixed-cost per-object values and remain inlineable instead of producing a
  misleading fragment frame for every paint candidate.
  Retained-fragment style-variant selection, visited color resolution, grouping,
  and clip predicates live in `layout_object_effective_style.rs`. The
  standard-style path remains inlineable; only the non-standard variant path,
  which may resolve a containing block, retains a fragment sampling frame.
  Generic stitched row-gap dispatch lives in
  `layout_object_gap_queries.rs` and remains inlineable. The concrete
  flex and grid break-token/gap-data paths retain separate algorithm-package
  frames, so stitched-gap cost is attributed to its formatting algorithm.
  Fragment-less-box classification plus generic inline-fragment presence and
  first-item-index bookkeeping live in
  `layout_object_inline_fragment_state.rs`. Its per-object base/dispatch
  surface remains inlineable; scans stay attributable to fragment items and
  cursors rather than a synthetic bookkeeping frame.
  Paint-effect predicates plus enclosing and painting-layer lookup are owned by
  `layout_object_layer_queries.rs`; the ancestor-capable lookups retain
  fragment frames while fixed-cost predicates and default wrappers stay
  inlineable.
  Multi-fragment bounding-box and ancestor-quad projection are similarly
  owned by `layout_box_fragment_geometry.rs`, with separate out-of-line
  entries for aggregate geometry and coordinate mapping. Inline-fragment
  resolved-direction lookup is owned by the same geometry module, with style
  direction as its explicit no-fragment fallback.
  Direct layout-result/physical-fragment access, cached-geometry validity,
  inline-fragment indices, and fragment-consistency checks are physically
  owned by `layout_box_fragment_access.rs`. These fixed-cost hot
  accessors remain inlineable; only their aggregate geometry consumers create
  fragment sampling frames.
  The same owner now contains previous break-token lookup, physical-edge
  selection, stitched block-size scanning, contracted border/padding geometry,
  multi-result size aggregation, and location-container ancestor lookup. These operations retain distinct
  out-of-line frames so fragmented-size regressions do not appear as generic
  `LayoutBox` self time.
  Layout-result scrollable-overflow aggregation—including writing-mode
  stitching, repeated-fragment termination, and padding containment—is owned
  by `layout_result_overflow.rs`, keeping this potentially linear scan
  out of `LayoutBox` self time.
  The physical-fragment list, index search, item-presence scan, and iterator
  advancement are physically owned by `physical_fragment_list.rs`;
  `LayoutBox` re-exports the compatibility types without owning their scans.
  Multi-fragment ink-overflow stitching is owned by
  `fragment_visual_overflow.rs`, including writing-mode offsets,
  repeated-fragment termination, and the single-fragment fast path. The full
  `LayoutBox` visual-overflow mutation, clipping, and query surface is
  colocated in `layout_box_visual_overflow.rs`. Scrollable, visual, and
  previous-overflow storage is colocated in `overflow_model.rs`; core
  only re-exports these modules.
  The compact `InkOverflow` storage, mutation policy, and text-overflow provider
  traits are physically owned by `ink_overflow.rs`; the core path only
  re-exports them, while box/inline export remains in the separately sampled
  `ink_overflow_export.rs` stage.
  Base `LayoutObject` scrollable- and visual-overflow child recursion is owned
  by `layout_object_overflow_recalc.rs`; its public base dispatch surface
  is colocated there while derived dispatch remains intact and parent traversal
  self time is charged to the fragment package. Its
  normal-flow child refresh entry also retains a fragment sampling frame, so
  conditional overflow work cannot collapse back into LayoutObject core time.
  Scroll-container ancestor discovery and local-to-ancestor point projection
  are owned by `layout_object_geometry_queries.rs`, separating shared
  geometry traversal from sticky and out-of-flow algorithm self time.
  PaintLayer identity, outline metrics/geometry/collection, and post-layout
  text-overflow scroll snapshots are physically owned by
  `paint_layer.rs`, `outline_info.rs`,
  `outline_geometry.rs`, `outline_rect_collector.rs`, and
  `text_overflow_post_layout_snapshot.rs`. Snapshot refresh keeps a
  fragment sampling frame because it may schedule layout invalidation.
  Its assembly-only source object-index module owns both the document-order
  LayoutObject scan and the uncullable-paint ancestor walk used by fragment
  publication and paint-only refreshes. Its source sticky-offset module owns
  the complete logical-preorder, per-axis constraint refresh, keeping
  `UpdateStickyOffsets` samples out of the core boundary facade. Scroll-only
  source collection, fragment recursion, scrollbar-thumb refresh, and revision
  propagation live in `scroll_paint_property_refresh.rs` under the
  `layout_fragment.RefreshScrollPaintProperties` phase. The targeted
  source-object-to-fragment directory is physically owned by
  `scroll_paint_property_index.rs`; rebuild and refresh remain
  out-of-line, and targeted refresh emits
  `layout_fragment.RefreshScrollPaintIndex` with dirty-id and fragment counts.
  Fragments carry no style projection: a fragment records only its
  effective `ComputedStyle` identity, and Paint borrows that owner. The pure
  `ComputedStyle` -> paint-value conversions Paint applies when it reads the
  style live in `crates/layout/layout_style_paint` (`style_paint_values`, a
  shared root for Layout and Paint). CSS color resolution and viewport-unit
  scrollbar calculations live with `ComputedStyle` in `layout_style`.
  Layout tree attachment projects generated pseudo-element images from the
  retained `StyleImage`. The document resources paired
  with the style (SVG clip, mask and filter graphs, paint servers, markers)
  are bound when PrePaint reads them (`FragmentPaintData::ClipPath`,
  `FilterOperations`, `MaskLayers`, `DocumentStyleResources`).
  Retained paint-input admission and mutation live in
  `paint_input_update.rs`; the `PaintInput` and `ValidatePaintInput`
  phases now contain fragment-owned sampling frames rather than builder logic.
  The retained clip, shader, filter, transform and mask value schema is
  physically owned by `paint_input_types`; `paint_input.rs` re-exports it.
  Scroll-offset input fan-out and source node metadata synchronization are
  physically owned by `scroll_input_update.rs`; the out-of-line entry
  makes scroll-only retained-input cost resolve to `layout_fragment`.
  Chromium paint-grouping/filter projection and transform-operation projection
  are physically owned by `style_effect_projection.rs`; author-sized
  effect lists retain separate fragment sampling frames while the input facade
  only sequences the projections. Clip command serialization and percentage
  polygon construction live in `clip_path_operation_projection.rs` beneath one
  fragment sampling frame; the former core module is a thin re-export facade.
  Gradient-stop admission and ordered mask-layer construction live in
  `mask_image_style_projection.rs` beneath one mask-chain sampling frame;
  fixed-cost enum and length conversions remain in the boundary facade.
  The same module owns the targeted paint-only style rebinding and resource-version
  admission. The following retained-fragment source scan, inline ink-overflow
  invalidation, recursive paint payload refresh, and global canvas/scroll
  refresh live in `retained_paint_refresh.rs` behind an out-of-line
  fragment sampling frame, completing the fragment-owned paint-only update
  boundary. Full source `LayoutResult` publication is likewise physically
  owned by `layout_result_publish.rs`; object indexing, sticky update,
  cull construction, fragment population, logical-parent resolution, and
  global paint export retain distinct fragment trace phases beneath that
  package-owned sampling frame. Its physical-fragment and inline-item recursive
  population chain is physically separated into
  `fragment_paint_population.rs`, with both recursive entries retained
  out of line so self time and recursion resolve directly to `layout_fragment`.
  Root-canvas background transfer admission and its document-element metadata
  recursion live in `background_transfer.rs` under a fragment sampling
  frame instead of `LayoutBoxModelObject` core self time.
  Retained gap geometry—including grid/flex/multicol intersection generation,
  fragmentation-range adjustment, equality, crossing-size scans, and ink
  extents—is physically owned by `gap_geometry.rs`. The old nested core
  path is a re-export-only facade, and input-sized public operations retain
  fragment sampling frames while scalar geometry access stays inlineable.
  Its complete retained data model is colocated in `cross_gap.rs`,
  `main_gap.rs`, `gap_intersection.rs`, `gap_utils.rs`, and
  `gap_decoration_utils.rs`; the corresponding core modules are all
  re-export-only compatibility paths.
  Per-object paint-property projection—including pre-paint invalidation facts,
  source client state, cached style projection, SVG resource resolution,
  sticky metadata, and form-control payloads—lives in
  `fragment_property_export.rs`; ordinary publication and retained
  refresh have separate out-of-line fragment entry symbols. Shared numeric,
  writing-mode, source/style-map, node-identity and text-decoration projection
  support is physically grouped in `fragment_export_support.rs` rather
  than leaking back into the core boundary. Paint-time glyph
  run construction, ShapeResult traversal, text-combine emphasis/geometry,
  text baseline queries, and list-marker payload projection are physically in
  `text_paint_export.rs`; the shape traversal and public paint-time
  glyph builder retain separate fragment sampling frames. SVG text transforms,
  stitched decorations, box paint geometry, scroll-container geometry, and
  content sizing are grouped in `fragment_geometry_export.rs`, with
  separate SVG-text and box-geometry sampling entries. Specialized payloads
  are split again by cost domain: `scrollbar_paint_export.rs`,
  `specialized_paint_export.rs` for table/MathML/frameset/fieldset/
  column work, and `collapsed_table_paint_export.rs` for collapsed-edge
  and fragmented-section reconstruction. Their expensive entries retain
  package-qualified sampling symbols without introducing per-node trace events.
  Publication culling, fragment instance identity allocation, and source SVG
  child expansion share `fragment_export_state.rs`; cull construction
  and SVG expansion remain distinct sampling entries while the shared state is
  hidden behind the reciprocal assembly boundary. Chromium box/inline ink and
  glyph-bound overflow projection live in `ink_overflow_export.rs`;
  border, mask-box, and reflection nine-piece resource resolution lives in
  `nine_piece_image_export.rs`. Each cost domain has its own fragment
  sampling entry. Whole-tree post-publication work is also separated:
  `global_paint_export.rs` owns canvas and main-thread-scroll facts,
  and `sticky_paint_export.rs` owns sticky constraint projection.
  Logical-parent occurrences and sliced-inline stitching are resolved by
  PrePaint ([walk.rs](../paint/prepaint/prepaint/src/walk.rs), `inline_stitched_decoration.rs`) and
  the client-rect walk, not per publication. The successful layout
  transaction's preorder source
  collection and sticky update are grouped with their trace phase in
  `sticky_layout_commit.rs`, preventing that whole-tree scan from being
  charged to `LayoutEngine::RunLayout`. Scrollbar thumb geometry has its own
  `scrollbar_thumb_geometry.rs` sampling frame. Paint-backed inline
  materialization policy is owned by `inline_fragment_paint_policy.rs`; both
  typed-style and source-style admission retain fragment sampling frames even
  when invoked from object construction or invalidation preparation.
  Retained fragment style mutation, source mutable-fragment traversal, and
  flattened PrePaint input collection are owned by
  `prepaint_input_update.rs`, with separate sampling entries beneath
  the existing operation-level fragment trace phases.
  Engine-level paint publication, targeted paint-data refresh, retained
  paint-input refresh, and scroll CullRect republishing are implemented by the
  out-of-line extension entries in `engine_paint_update.rs`;
  `LayoutEngine` retains only stable public forwarding methods, so profiler
  stacks resolve the work to the fragment package without changing callers.
  The no-layout retained-scroll path is isolated in
  `retained_scroll_refresh.rs`: targeted index refresh, full fragment-walk
  fallback, index reconstruction, and heap handoff share one fragment sampling
  frame, while actual relayout fallback remains core orchestration.
  The move-only `LayoutPaintOutput` facade likewise delegates CullRect scroll
  threshold search and mutable paint-input recursion to
  `layout_paint_output.rs`; both outer entries and recursive walks stay
  out of line for fragment-owned sampling attribution.
  Chromium cursor child expansion across physical fragments, inline items and
  SVG LayoutObject children is owned by
  `fragment_cursor_children.rs`; the public cursor keeps only a thin
  compatibility method, paint-input filtering is performed by the same owner,
  and all expansion stages keep fragment sampling frames.
  The reusable physical/inline descendant listener framework is physically in
  `tree_traversal_utils.rs`, including culled-inline discovery and its
  recursive entry; the legacy core module is a re-export-only facade.
  Page border-box discovery, page-area extraction, and stitched page content
  geometry are owned by `pagination_fragment_utils.rs`; the former
  pagination core module is also a re-export-only facade.
  Chromium child-box location projection is grouped in
  `layout_box_location_update.rs`: inline/physical descendants,
  fragmentainer offsets, deferred OOF locations, pagination stitching and the
  traversal listener are physically fragment-owned; the core utility is a
  re-export-only facade.
  Post-layout scrollable-overflow recalculation is isolated in
  `scrollable_overflow_recalc.rs`, including fragmentainer recursion,
  inline-item descent, per-fragment calculator calls, mutable overflow updates,
  and child result aggregation.
  The calculator's fragment recursion, item walk, transform projection, and
  fragmented out-of-flow ancestor clipping are physically owned by
  `scrollable_overflow_calculation.rs`, with separate sampling frames for
  recursion, item aggregation, and propagation. The calculator record, result
  accumulation, padding/origin policy and child/item entry points are colocated
  in `scrollable_overflow_calculator.rs`; core only re-exports it.
  Sticky per-axis constraint state and offset calculation live in
  `sticky_position_scrolling_constraints.rs`; ancestor coordinate
  mapping, complete constraint construction, and sticky-container lookup live
  in `layout_sticky_constraints.rs`. The tree-depth-dependent operations
  retain fragment-qualified sampling frames while small value queries remain
  inlineable.
  `PaintLayerScrollableArea`, scrollbar existence and geometry, scroll-origin
  updates, offset clamping, and disposal are physically owned by
  `paint_layer_scrollable_area.rs`. LayoutBoxModelObject admission,
  allocation, replacement, and disposal of that retained client live in
  `layout_box_model_scrollable_area.rs`, with lifecycle sampling frames.
  Post-layout scrollbar client state remains fragment-owned. Per-box scrollbar
  struts, stable-gutter admission, overlay policy, and hypothetical theme
  thickness affect the available layout space and therefore live in
  `layout_base/sizing/layout_box_scrollbars.rs`.
  Chromium scrollbar and scroll-corner display-client identity is colocated in
  `scrollbar_identity.rs`; the old core module is re-export-only.
  Custom scrollbar part lifetime, style mutation, button/track rectangles,
  margins, thickness, and length resolution live in
  `custom_scrollbar.rs` and
  `layout_custom_scrollbar_part.rs`, with the scalar part identity in
  `scrollbar_part.rs`. Part allocation/style mutation keeps a fragment
  sampling frame; fixed-size identity and geometry remain inlineable.
  Scroll snap-area element identity, consumed/pending axes, and container
  writing direction live in `snap_area.rs`, next to the fragment builder
  that propagates and resolves them; all scalar access stays inlineable.
  Freeze/root/delayed-clamp lifetimes and
  the delayed clamp queue live in `paint_layer_scrollable_area_scope.rs`; queue
  draining retains a fragment sampling frame while thread-local counter checks
  remain inlineable.
  Table column geometry and collapsed-border geometry retained by physical
  fragments are owned by `table_fragment_data.rs`, rather than being
  grouped with the table algorithm merely because their names are table-specific.
  The embedding supplies `LayoutGeometry` through `LayoutOptions`. Each
  engine retains its service instances across document replacement and
  makes them available on the resident `LayoutView`, including during
  transform updates outside the layout pass.
  For compiled CSS shape-outside paths, `IShapeCoverageEngine` fills
  Layout's borrowed, zero-initialized A8 rows. The browser registers
  `paint_skia::shape_coverage::ShapeCoverageEngine`, which invokes the
  Skia path scan converter directly. Logical axes, exclusion intervals
  and shape margins stay with `shape_outside`.
  CSS motion-path geometry (Blink core/style/computed_style.cc
  CalculatePointAndTangentOnBasicShape / OnPath) lives in
  `internal/transform_utils/motion_path.rs`. Layout resolves the reference
  box, builds a neutral `ShapePath` and handles zoom and distance wrapping.
  `IPathMeasureEngine` measures the borrowed path once. Its `IPathMeasure`
  provides contour length, closure and point/tangent samples. The browser
  registers the platform-independent `PathMeasureEngine`.
  Transform reference-box selection, child-fragment transform construction,
  motion-path box projection, and transform-state accumulation live in
  `transform_utils.rs`. The two fragment-dependent projection entries
  retain fragment sampling frames; the core transform utility is a facade.
  Retained `LayoutBoxModelObject` transform rebuild, container transform and
  perspective composition, anonymous-ancestor lookup, and perspective-origin
  resolution are owned by `paint_layer_transform.rs`, with out-of-line
  frames around the tree/geometry-sized paths.
  CSSOM client-rect queries—including recursive fragment-path discovery,
  sticky/SVG/CSS transform composition, scroll translation, inline rect
  collection and final mapping—are grouped in `fragment_client_rect_queries.rs` with
  separate out-of-line sampling frames beneath the existing fragment trace.
  CSSOM scroll ranges and scalar layout metrics are isolated in
  `layout_metrics.rs`, including fragmented border-box union, source
  scroll-area fallback, padding/border/content projection, table/view sizing,
  and CSS zoom conversion.
  On-demand text cursor operations live in
  `text_fragment_queries.rs`: glyph payload construction, primary-font
  baseline, caret inline position, text-range rectangles, and point-to-offset
  hit testing retain separate fragment sampling frames.
  Text-control caret rectangles and hit testing are built on top of those
  queries by `caret_geometry.rs`; visible-text traversal and empty-editor
  fallback recursion are fragment-owned. `CaretShape` lives in
  `caret_rect.rs`; the two legacy
  caret modules retain only compatibility APIs and result types.
  Targeted update cache maintenance is isolated
  in `paint_cache_refresh.rs`; style-source, sticky-object, and
  uncullable-object index rebuilds report the single low-cardinality
  `layout_fragment.RefreshBoundaryCache` phase and package-owned symbols.
- The base `layout_commit` module owns the ordered transactions for
  environment publication and completed Paint client commit;
  `layout_commit_package.rs` owns the hot source-client traversal. Per-box layout-result append/replace/truncate, fragment-item
  finalization, validation, and post-layout spine rebuilding are physically
  owned by `layout_box_result_commit.rs`, with separate sampling frames
  for each publication stage. `layout_box_post_layout_commit.rs` owns
  the post-install overflow, transform, scroll-area and dirty-state handoff,
  keeping that lifecycle step visible as commit time rather than LayoutBox
  algorithm self time.
  Root-view post-layout dispatch, pending-selection publication, and scroll
  dimension snapshotting are physically owned by
  `layout_view_commit.rs`; each provider boundary retains its own
  out-of-line commit frame rather than accumulating as `LayoutView` core time.
  Stable input-id lookup of the published non-generated LayoutObject is owned
  by `output_node_lookup.rs`; immutable and mutable facade accessors
  inline into one commit-qualified candidate-selection frame.
  Completed-result publication remains commit-owned. Per-pass font,
  hyphenation, phrase-break, text-transform, and shape-image resolver
  installation/teardown live in the shared boundary's
  `layout_environment.rs`, because environment creation precedes the
  algorithm pass. Each concrete resolver retains its functional owner.

`layout_base` is Layout's base crate: the LayoutObject tree, the LayoutNG
shared runtime, the fragment tree and the `LayoutEngine` boundary compile
from its own `src/lib.rs` (R7b). No Layout package compiles another
package's files. Modules follow the file layout their path implies: there is
no `#[path]` and no `include!` of Rust sources anywhere in the workspace (only
build-script output through `include!(concat!(env!("OUT_DIR"), ...))`);
`layout/tests/source_layout.rs` guards that, the module trees and link-time
pairs. A source directory or module records functional source
ownership; only a Cargo manifest compiled as a dependency establishes an
independent crate boundary. Documentation and ownership tests must preserve
that distinction instead of describing composition modules as independently
compiled packages. Cargo package names, library names, dependency keys, source
paths, and trace prefixes deliberately use the same names where a real package
boundary exists; compatibility aliases are not allowed because they make
profiles and dependency reports ambiguous. Fragments compile as base modules,
so there is no fragment crate, dependency key or alias; the
`layout_fragment.` trace prefix and the `layout_fragment_*` sampling module
names are kept for profile continuity.

`layout_invalidation`, `layout_reuse` and `layout_commit` are base modules
(formerly vocabulary crates below base with one-impl traits). In Blink their
work is LayoutObject and LayoutBox methods (SetNeedsLayout,
MarkContainerChainForLayout, CachedLayoutResult) and there is no commit
step, so they work on the concrete LayoutObject, LayoutBox, LayoutResult
and LayoutEnvironment. They keep their trace names, and the base modules
named `layout_<owner>_*` call their trace API, so profiles still attribute
the work to the lifecycle owner.

### Algorithm engines and object construction

`LayoutEngine::new(&registry)` takes one snapshot of the selected packages.
An immutable `Arc<LayoutRegistry>` keeps the table addresses stable for
the resident tree, including LayoutObject virtual calls outside a pass.
Document replacement shares that registry and starts with fresh tree and
cache state. Layout, measurement and scroll publication borrow the table.
A package can be called recursively, so its node-specific work stays on
the invocation, as in Blink's per-node LayoutAlgorithm construction.

Block and Inline both implement the same
`ILayoutAlgorithmEngine<L, M>` contract. Each slot selects the borrowed
inputs to `Layout` and `Measure` at compile time. Two optional result
parameters select alternatives to the fragment result and intrinsic
widths. Line layout writes its result in place. A page container
returns the geometry of one sheet from `Measure`. A generic decorator
can intercept these calls for either input pair. A specialized slot also
requires the operations that belong to that algorithm, so replacing it
cannot silently leave the previous algorithm's sizing or reuse code installed.

| Registry slot | Contract | Responsibility |
|---|---|---|
| `algorithms.block` | `IBlockLayoutEngine` | Block layout, intrinsic sizing and simplified layout on the previous result |
| `BlockLayoutEngine::new(flow)` | `Box<BlockAlgorithm>` | Intrinsic sizing and full layout on ordinary blocks |
| `algorithms.inline` | `IInlineLayoutEngine` | Inline layout, intrinsic sizing, input preparation and lazy offset mapping |
| `algorithms.grid`, `objects.grid` | `IGridLayoutEngine` | Grid boxes, sizing, layout, child mutation, track queries, gaps and anchor geometry |
| `algorithms.flex`, `objects.flex` | `IFlexLayoutEngine` | Flex boxes, intrinsic sizing, layout, overflow sides and stitched row gaps |
| `algorithms.fieldset`, `objects.fieldset` | `IFieldsetLayoutEngine` | Fieldset creation, legend and content layout, intrinsic widths and scroll metrics |
| `algorithms.multicol` | `IMulticolLayoutEngine` | Size, balance and extend columns with the same instance used for spanner invalidation |
| `MulticolLayoutEngine::new(content)` | `Box<BlockAlgorithm>` | Measure one anonymous column and lay out each balancing or final fragment |
| `algorithms.table` | `ITableLayoutEngine` | Table objects, layout and measurement, row and section dispatch, borders, caption sizing and cell finalization |
| `algorithms.replaced` | `IReplacedLayoutEngine` | Replaced layout, measurement and natural dimensions |
| `algorithms.mathml`, `objects.mathml` | `IMathMLLayoutEngine` | MathML blocks, intrinsic widths, layout and math metrics |
| `algorithms.grid_lanes`, `objects.grid_lanes` | `IGridLanesLayoutEngine` | Grid Lanes blocks, intrinsic widths, layout, track queries, overflow sides and anchor containing blocks |
| `algorithms.repeater` | `IFragmentRepeaterEngine` | Repeated table sections and fixed-position roots |
| `algorithms.paged` | `IPagedLayoutEngine` | Page sequence, named retries and extra pages for positioning |
| `PagedLayoutEngine::new(container, area)` | `Box<PageContainerAlgorithm>`, `Box<BlockAlgorithm>` | Page geometry and wrapping, document flow inside one area |
| `objects.forms` | `IFormLayoutEngine` | Text control construction, editor operations and intrinsic control sizes |
| `objects.list` | `IListLayoutEngine` | List objects, marker placement in blocks and columns, and ordinals |
| `objects.svg` | `ISvgLayoutEngine` | Construct SVG objects, lay out SVG roots and text, lend geometry and resolve resources |
| `objects.floats` | `IFloatPlacementEngine` | Compute a margin-box width, place the float and add its exclusion |
| `FloatPlacementEngine::new(shapes)` | `IShapeOutsideEngine` | Placement handles `UpdateShape` and `CreateShape` with the same selected child |
| `objects.out_of_flow` | `IOutOfFlowLayoutEngine` | Process positioned descendants on the current fragment builder |
| Child of `OutOfFlowLayoutEngine` | `SimplifiedOofAlgorithm` | Build a temporary fragmentainer for an empty continuation or positioned results |
| `paint` | `ILayoutPaintEngine` | Publish and refresh PrePaint inputs on the resident result |
| `pointer` | `ILayoutPointerEngine` | `pointer.MouseLocalPoint`, `pointer.MouseLayerOrigin`, drag images, scrollbar interaction and resizing |
| `selection` | `ILayoutSelectionEngine` | `selection.Apply`, `selection.AbsoluteLayoutSelectionBounds` and `selection.TextControlValueWithHardLineBreaks` |
| `scroll` | `ILayoutScrollEngine` | Wheel and autoscroll sources, zoom, scroll markers and compositor interaction |
| `intersection` | `ILayoutIntersectionEngine` | Resolve observer geometry against the resident layout |
| `objects.replaced` | `IReplacedLayoutEngine` | Create replaced objects and dispatch image, poster, video and overflow updates |
| Named object factories | `ILayoutObjectFactory` | Create the selected subtype from the attachment facts and computed style |
| Anonymous block factories | `IAnonymousLayoutBlockFactory` | Create an anonymous block without DOM attachment inputs |

A host can replace individual instances on a registry before construction.
For selective linking, start with `LayoutRegistry::default()` and call only
the required package registrations from `layout::registry`. Each family with a concrete subtype
installs one object engine in `LayoutObjectFactorySet`. Its trait requires
the constructor and the operations that depend on the concrete subtype.
For example, replacing `objects.grid` replaces both constructors, child
mutation, style changes and track queries together. The compiler checks
that the methods are present. Implementations must still guarantee the
concrete representation assumed by their downcasts.

The construction scope binds a borrowed pointer to the immutable set when
`LayoutObject` is created. The tree owns the registry through teardown.
A resident object reads its own set during layout, later queries and
destruction, including when another document has installed a nested scope.
Anonymous block construction uses the parent’s set. The dispatch path
borrows engine instances without cloning an `Arc` per node or virtual call.

`LayoutOptions` selects the four query services independently. Its default
supplies all four. `CreateLayoutRegistry` moves each instance into its slot
once, including when the embedding selects `None`. A bare `LayoutRegistry`
starts with all four absent. To omit all queries while keeping the formatting
algorithms and publication, set the four fields explicitly.

```rust
let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
    pointer: None,
    selection: None,
    scroll: None,
    intersection: None,
    ..Default::default()
});
```

`LayoutRead` lends the current tree, zoom and completed geometry.
`LayoutWrite` lends exclusive access for mutations and scroll sources.
Live and published queries consult the same services, including mouse
target lookup, local coordinates, layer origins and descendant bounds.
Implement both coordinate methods on custom pointer engines. The published
`output.MouseLocalPoint` and `output.MouseLayerOrigin` return `None` when
the pointer service is absent. Import both built-ins from `layout::registry`.
Omitting queries leaves the resident
tree, viewport dimensions, CSS scroll offsets, anchoring, sticky constraints
and SVG paint resource resolution available. Input queries return empty
results when their service is absent. A missing intersection service
returns `RequiredIntersectionMechanism::LayoutGeometry`. See the
[query ownership and validation report](../../docs/logs/architecture/layout-queries.md).

The active layout pass borrows algorithms for recursive dispatch. Outside a
pass, inline editing and MathML paint follow the owning LayoutView's frozen
registry. List and SVG queries follow the object's construction table, even
when another page has since run layout on the same thread. SVG hit testing
borrows `ISvgShape` on the actual LayoutSVGShape. Its path and paint data
remain on that object. The resource resolver borrows the tree only for the
current query. See `../browser/browser/src/page/layout_output_tests/layout_packages.rs`
for instance sharing, delegation and cross-document editing queries.

### Host-supplied Grid Lanes and MathML

A host can install either family separately. The default registry
leaves both absent. Layout reports `foundation::UnsupportedLayout` on a
request for an uninstalled family. Style owns the experimental CSS gate
for Grid Lanes.

For single-axis track sizing and placement, select
`grid_lanes: Some(Arc::new(layout::registry::GridLanesLayoutEngine))`.
The [Grid Lanes algorithm](grid_lanes_layout/src/algorithm.rs) runs
with `grid: None`. It uses [shared track sizing](grid_tracks/src/track_sizing.rs)
and keeps its own [running positions](grid_lanes_layout/src/placement.rs).
For intrinsic and flexible tracks it [measures the children](grid_lanes_layout/src/contributions.rs)
in groups by span and baseline. Each group owns its measured contributions.
The shared algorithm keeps the original collection index even when it
visits items in span order. Grid Lanes uses that index in the callback
to find the group for that candidate and applies the candidate's own track
limits. An additional row pass reuses the candidate positions and measures
the groups again. Definite tracks need only the range boundaries. For an
intrinsic `auto-fill` or `auto-fit` repeat, a trial pass measures the growth
limits before the algorithm computes the repeat count. Collapsed
`auto-fit` tracks stay out of the stacking extent.
Column layouts measure the combined track extent. Row layouts measure
the inline stack by placing the children's max-content contributions.
Both passes exclude the trailing stacking gap. Dense packing checks
[earlier openings](grid_lanes_layout/src/openings.rs) after resolving the
child's outer size. It can move the item only to a span of the same size.
[Stacking-axis alignment](grid_lanes_layout/src/alignment.rs) uses the
remaining space directly after the item in every track it spans. Only
stretch on an automatically sized item requires another child layout.
For grid-axis baseline alignment, [both engines](grid_tracks/src/baselines.rs)
use the first or last set of a span according to the baseline group.
When an item requests baseline alignment, Grid Lanes places ordinary
in-flow items on the sized tracks to collect baselines. It skips subgrid
containers and [measures their contributing descendants](grid_lanes_layout/src/contributions.rs)
separately. Final placement retains the assigned spans, starts with fresh
running positions and streams children directly into the fragment
builder. For `fill-reverse` with an indefinite column height,
`StackingAxis` reflects the child links after the container publishes
its first and last baselines. Only a translation of the entire stack
moves those baselines. Fragment collection records spans and offsets
instead. The initial pass completes the reversal once, before the
[break token](grid_lanes_layout/src/fragmentation.rs) carries those
offsets to later fragments.

The box asks its selected `IFlexLayoutEngine` or `IGridLanesLayoutEngine`
for `OverflowSides(&ComputedStyle)`. Return `layout::registry::LogicalBoxSides`
with exactly one side per axis. A host using the ordinary direction
returns `LogicalBoxSides::new(false, true, false, true)`. A decorator can
forward to `self.inner.OverflowSides(style)`. The base maps those sides
to the box's writing direction before computing the scrollable area.

Grid Lanes translates reversed overflowing tracks once during Layout.
Normal flow, positioned children, gap rules and continuations all use
the same translated lines. The scrollable track area includes empty
tracks. The other axis ends at the last occupied position before the
trailing gap. In a 92 px content box with 14 px of inline padding,
three empty columns of 56, 68 and 46 px and two 7 px gaps therefore
give a scroll width of 198 px and a scroll range of 92 px.

For [positioned descendants](grid_lanes_layout/src/geometry.rs),
the result retains final geometry on the track axis. The selected engine
uses the same [grid lines](grid_tracks/src/positioned.rs) for the static
position and for the containing block used by insets and percentages.
Custom engines with their own track geometry implement
`IGridLanesLayoutEngine::AdjustAnchorContainingBlock`. Its default keeps
the supplied padding box.

For `grid-template-columns` and `grid-template-rows`, LayoutBox lends the
last completed result to the Grid or Grid Lanes instance that created
the box. Its `TrackMetricsForComputedStyle(result, direction)` returns
`Option<layout::registry::GridTrackMetrics>`. Hosts with no retained
geometry can return `None` to keep the computed value. A collapsed
track has size zero. The Grid Lanes stacking axis has an empty list.

The shared [collection](grid_tracks/src/tracks.rs) expands the ranges
once per axis. Ordinary Grid also reads its cached placement. Grid Lanes
uses the start offset and repetition count on its retained tracks.
`LayoutNode::GridTracksForComputedStyle` divides sizes by the effective
zoom and returns an owned `layout::result::UsedGridTracks`. It replaces
the scalar `GridTrackCount` and `GridTrackSize` metrics. Hosts migrating
a decorator should forward the result and direction together, then
read the `sizes` array. The axis also carries `start_offset`,
`auto_repeat_tracks` and `subgrid_span`. The Page releases its document
lease before Style serializes track sizes and bracketed line names.

When an ordinary Grid child uses `subgrid` on the Grid Lanes track axis,
install both engines. Grid Lanes supplies the inherited span and the
[parent track geometry](grid_tracks/src/lanes.rs) on the child's constraint
space. [Grid](grid_layout/src/lanes.rs) resolves the other axis and lays
out any nested grids. The host's `IGridLayoutEngine::VisitSubgridItems`
supplies descendant positions and edge adjustments for intrinsic sizing
and baseline alignment. This includes fixed tracks. Intrinsic sizes use
both edges. A shared baseline uses the edge of its alignment group.

[SubgridProjection](grid_layout/src/positions.rs) maps a descendant's
local lines back to the parent grid. [Ordinary Grid](grid_layout/src/node.rs)
uses both resolved axes when both participate. For Grid Lanes the sizing
tree combines offsets and directions as it enters each nested subgrid.
The visitor receives each contributing item in the outer coordinate
system with its immediate parent's style. An automatic ancestor leaves
the starting line unresolved during sizing and preserves the span width.

Grid reads the parent's single axis directly from the constraint.
Changing a peer's baseline can invalidate layout at constant track size.
For an automatically placed child, geometry follows the final span and
the baseline slice follows the initial span. A reversed column subgrid
can select a missing baseline and place descendants outside the viewport.
The [comparison with Chromium](../../docs/logs/architecture/layout-optional.md#sharing-track-baselines-with-a-grid-child)
includes a case that changes only the peer's alignment.

The default implementation of this hook reports an unsupported
operation. A custom engine can delegate
to `GridLayoutEngine`. Hosts with only Grid Lanes can still lay out
ordinary block items and implicit tracks.

When Grid contains a Grid Lanes child, the child sizes its own tracks.
A `subgrid` declaration on that child uses implicit tracks. For example,
two parent columns of 36px and 52px with a 4px gap give the child a
92px area. Its two automatically placed items stack in one 92px column.

Hosts upgrading an `IGridLanesLayoutEngine` implementation can delete
`BuildSizingSubtree`, `ConstructSubgriddedItems` and their imports of
`GridLanesSizingSubtreeRequest`, `GridLanesSubgriddedItemsRequest` and
`GridItems` from `layout::registry`. Grid now handles recursion internally.

[LaneItems](grid_lanes_layout/src/lane_data.rs) groups adjacent tracks
between item boundaries. The group stores one sequence of item indices.
Gap decorations and fragmentation use this representation at different
times. For [gap rules](grid_lanes_layout/src/gaps.rs), the algorithm
records each span and forward start once, including items packed above
a spanner. Each group is sorted at most once for dense placement. Empty
tracks participate in rule visibility. Collapsed tracks have no boundary.
Only the emitted gap geometry survives the layout pass.

For visible gap rules, Grid Lanes uses
the same [track centers](grid_tracks/src/gaps.rs) as Grid. On the
stacking axis it finds each gutter from the start of the next item
in that lane. A child that spans neighboring lanes interrupts the rule
between them. The fragment retains the geometry for painting. Its
cross-gap color, style and width lists start over for each lane.
Style keeps author `repeat()` patterns in the computed rule lists.
When a lane has three gaps, `row-rule: repeat(auto, 2px solid blue),
4px solid black` paints two blue rules followed by one black rule.
A lane with one gap paints only the black rule.

In a multi-column container or a printed page, the first Layout pass
sizes the tracks and assigns the items once. The [Grid Lanes break
token](grid_lanes_layout/src/fragmentation.rs) keeps that placement,
the identities of interrupted items and the progress for the selected
axis. [LaneOrder](grid_lanes_layout/src/iteration.rs) retains each
item's group span, the shared item sequences and their fill direction.
Empty intervals have no cursor. The starting track reports whether
[the selected opening](grid_lanes_layout/src/openings.rs) ends at
another item. This keeps an exact fit nested even when its position
equals the open end of the track. As in Chromium 156, fragmentation
skips nested starts and omits gap decorations even if the container
fits in one column. Leaving the fragmentation context restores both.

Each attempt resumes interrupted children before starting siblings.
`ColumnCursor` advances contiguous columns with the same item sequence
together. A spanner waits for earlier starts in the groups it occupies.
When a secondary track holds a nested entry, there is no direct
wrapper to stop the walk there. The cursor visits the remaining
starts on that track first.
An unfinished group without a pending token can revisit its own starts
from this attempt. When it reaches a shared item whose starting group
has already advanced, the cursor passes that entry without laying out
the item again. A finished group keeps its own position.

`RowCursor` starts all siblings in a row together. The token stores the
index of the next occupied row as a single `u32`. A resumed child in
the last started row can defer that next row if it starts at or beyond
the available space. Children in earlier rows may still be continuing.
Retries start from the same incoming token. The parent multi-column or
paged algorithm controls the next fragmentainer.

After fragmentation, `BoxFragmentBuilder::ShouldBreak()` tells Flex,
Grid and Grid Lanes whether the box or its contents will continue.
Grid Lanes aligns a positioned child in the full container and subtracts
the block size consumed by previous fragments. If the static position
lies beyond this fragment's capacity, the break token carries that child
forward. The selected positioning service receives it once, from the
fragment that contains the static position or from the final fragment.

The [child constraint space](grid_lanes_layout/src/space.rs) preserves
the resolved grid area across passes. The first pass can use inherited
tracks to place and measure an ordinary Grid child. When laying out the
individual fragments, Blink currently supplies the area and the offset
in that fragmentainer, leaving the child Grid to resolve its own tracks.
This applies to the first fragment as well as continuations. Returning to
an unfragmented container restores track inheritance.

The experimental display value still requires a computed style supplied by the host. The
[browser tests](../browser/browser/src/page/layout_output_tests/layout_packages/lanes.rs)
exercise the selection and the default exposure guard. See the
[scope and remaining work](../../docs/logs/architecture/layout-optional.md#grid-lanes-track-sizing-and-placement).

For math rows, spaces, padded content, fractions, radicals, scripts, text
and operators, select
`mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine))`.
The [MathML package](mathml_layout/src/lib.rs) uses the same registry
entry as a host engine. Its [token algorithm](mathml_layout/src/token.rs)
uses the installed Inline engine to measure and lay out one line for
`mi`, `mn`, `ms`, `mtext` and ordinary `mo` tokens. The selected font supplies
the ink bounds of the original characters. Empty and mixed tokens use
the installed Block engine. The [operator resolver](mathml_layout/src/operator.rs)
uses the MathML Core dictionary and the core operator's computed style.
The enclosing row adds the leading and trailing space during both intrinsic
measurement and placement. For vertical stretch, the row also measures
the other children to find the target ascent and descent.
The [operator algorithm](mathml_layout/src/stretch.rs) asks FontEngine
for intrinsic widths and the final glyphs. It preserves the Inline line
and publishes the selected shape on the fragment for MathMLPainter.

The [radical algorithm](mathml_layout/src/radical.rs) uses the same shaper.
The bundled engine's `IMathMLLayoutEngine::AddChild` groups the contents
of each `msqrt` or `mpadded` in an anonymous row. The default trait method
keeps direct insertion for hosts that supply their own engine.
An `mroot` needs two in-flow children. Otherwise it uses row layout.

The [script algorithm](mathml_layout/src/scripts.rs) pairs subscripts
and superscripts, including the prescripts of `mmultiscripts`. Invalid
groups use row layout. The [under/over algorithm](mathml_layout/src/under_over.rs)
centers limits and supplies horizontal stretch targets. In compact math,
a core operator with movable limits uses side scripts instead.
The block asks the document's engine whether a math-style change
requires layout through `NeedsLayoutOnMathStyleChange`. The default
answer is false. The bundled engine opts in for under/over elements.

The [padded algorithm](mathml_layout/src/padded.rs) measures the
anonymous row and uses its baseline and descent when the corresponding
attributes are absent. A positive `voffset` raises the row. The
`lspace` and `voffset` offsets leave the outer box metrics unchanged.
The style resolver supplies the width hint and math lengths.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{IGridLanesLayoutEngine, IMathMLLayoutEngine};
use std::sync::Arc;

fn create(
    grid_lanes: Option<Arc<dyn IGridLanesLayoutEngine>>,
    mathml: Option<Arc<dyn IMathMLLayoutEngine>>,
) -> LayoutEngine {
    let registry = CreateLayoutRegistry(LayoutOptions {
        grid_lanes,
        mathml,
        ..Default::default()
    });
    LayoutEngine::new(&registry)
}
```

For a manual registry, call `registry::RegisterGridLanes` or
`registry::RegisterMathML` once. Each engine implements
`ILayoutObjectFactory` and `IAnonymousLayoutBlockFactory` as well as
`ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>`.
Construct a `LayoutBlock` over `creation.node` for elements and `None`
for anonymous wrappers. Set its runtime class to `LayoutObjectClass::GridLanes`
or `LayoutObjectClass::MathMLBlock` before returning the heap allocation.
Text tokens may instead use `LayoutBlockFlow` with runtime class
`MathMLBlockFlow`. Preserve the corresponding base prefix in each
allocation. Both algorithm calls use the selected engine. The [page fixture](../browser/browser/src/page/layout_output_tests/layout_packages/optional.rs)
shows the two constructors and checks intrinsic widths through the public
registry. See the [scope and measurements](../../docs/logs/architecture/layout-optional.md).

### Inline layout, formatting and lines

Choose one `IInlineLayoutEngine` through `LayoutOptions.inline`. A manual
host calls `RegisterInline(&mut registry, inline)`. The `inline_layout`
feature bundles the defaults. Both entry points also accept a host engine
when the feature is off. With `None`, touching inline content reports
`UnsupportedLayout` on demand.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{InlineFormattingEngine, InlineLayoutEngine, LineLayoutEngine};
use std::sync::Arc;

let inline = InlineLayoutEngine::new(
    Box::new(InlineFormattingEngine),
    Box::new(LineLayoutEngine),
);
let registry = CreateLayoutRegistry(LayoutOptions {
    inline: Some(Arc::new(inline)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

The engine in `inline/inline_layout` implements both registry views.
`objects.inline` constructs inline boxes, text, breaks and block ruby,
and owns text-combine and selection behavior. Ink overflow borrows an
`InlineCursor` for the call. `algorithms.inline` uses the same Inline
engine for `Measure`, `Layout`, paragraph callbacks, line reuse and scale.

The parent takes two direct children under `inline/`. Its
`IInlineFormattingEngine` prepares items, including bidi, script and
orientation runs, and handles lazy editing offsets. Its `ILineLayoutEngine`
implements `ILayoutAlgorithmEngine<LineLayoutParams<'a>, InlineMeasureParams<'a>, ()>`.
It measures intrinsic widths and breaks the horizontal item stream.
`InlineLayoutEngine::default()` selects both defaults.

Inline also owns the style of the horizontal wrapper for digits in a
vertical line. The registered `UpdateAnonymousTextCombineStyle` receives
the anonymous object and a builder inheriting the vertical style. At
creation the object has no parent, children or installed style yet.
Use the builder for the font and writing mode. Layout repeats this call
on style propagation and after resolving the parent font. The default
uses that font's metric height for the wrapper width and one em for its
height before selecting the horizontal font. See the
[combined text measurements](../../docs/logs/architecture/layout-combined-text.md).

A retained character edit reaches the same formatter through
`IInlineFormattingEngine::TryUpdateText` before DOM attachment can
invalidate the prepared paragraph. The callback borrows the text and
a `TextDiffRange` in UTF-16 units. Return `true` only after updating both
the text and the paragraph items. The default returns `false` and leaves
them intact for normal invalidation. The parent still checks whether the
subtree needs reattachment. See [editing and reuse](../../docs/logs/architecture/layout-inline-edit.md).

Inline owns the paragraph context for the duration of
`IInlineContainer::LayoutLines`. Block lends its builder, drives the loop
and reads parallel break tokens from the shared context prefix.
Block has no Cargo dependency on Inline.

For each uncached attempt, Inline configures a `LineBreaker` and lends it
and a reusable `LineInfo` to `line_layout.Layout`. The latter fills
`LineInfo` in place. Inline uses that result to build the line box.
Balance, pretty and ellipsis retries go through the same line algorithm.
Within a text item FontEngine's `ShapingLineBreaker` uses prepared advances
and safe break offsets. Preparation and edge reshaping share `inline_runs`
and the selected font's `IFontShapingEngine` in the original UTF-16 context.
See the [Inline migration](../../docs/logs/architecture/layout-inline.md)
and [line layout measurements](../../docs/logs/architecture/layout-line.md).

### Block layout and reuse

An ordinary document needs Block for its root. Choose the entire
`IBlockLayoutEngine` in `LayoutOptions.block` or supply the ordinary
flow algorithm to `BlockLayoutEngine::new`. A manual host passes
the same instance to `RegisterBlock(&mut registry, block)`.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{BlockFlowEngine, BlockLayoutEngine, IBlockLayoutEngine};
use std::sync::Arc;

let flow = Box::new(BlockFlowEngine);
let block: Arc<dyn IBlockLayoutEngine> = Arc::new(BlockLayoutEngine::new(flow));
let registry = CreateLayoutRegistry(LayoutOptions {
    block: block.clone(),
    ..Default::default()
});
assert!(Arc::ptr_eq(registry.algorithms.block.as_ref().unwrap(), &block));
let engine = LayoutEngine::new(&registry);
```

The default in `block/block_layout` borrows the same flow instance for
`Measure`, `Layout` and retries. The `block/block_flow` package creates a
fresh algorithm for each borrowed input. The resident tree and its
successors share the selected instance. A clean cache hit skips both calls.

When BlockNode asks for `LayoutSimplified`, the parent reuses geometry
and children from the previous result. This private path has no intrinsic
width request. A null result tells BlockNode to select the full algorithm
for the node, which may be a grid or a flex box. Supply the whole
`IBlockLayoutEngine` to change the reuse decision. A custom flow should
produce fragments compatible with default reuse or request full layout
through the result's reuse policy.

A table row and section use `layout_base::internal::block_child_iterator`
to traverse children. The default anonymous column still needs
`block_flow::BlockLayoutAlgorithm` to set the column box type. Its choice
is independent of ordinary block flow. See [multicol containers](#multicol-containers)
and the [Block validation and size report](../../docs/logs/architecture/layout-block.md).

### Form controls and fieldsets

Choose the control service and fieldset algorithm independently.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{FieldsetLayoutEngine, FormLayoutEngine};
use std::sync::Arc;

let registry = CreateLayoutRegistry(LayoutOptions {
    forms: Some(Arc::new(FormLayoutEngine)),
    fieldset: Some(Arc::new(FieldsetLayoutEngine)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

`RegisterForms` installs control construction, inner editor operations and
intrinsic control sizes. `RegisterFieldset` installs a single instance for
the fieldset object and both algorithm entries. The fieldset retains its
legend and creates the anonymous content box. A fieldset containing ordinary
blocks can run with `forms: None`. An input inside that fieldset needs the
control service too. A page with controls and no fieldsets can select
`fieldset: None`. See the [assembly checks](../../docs/logs/architecture/layout-forms.md).

### Float placement and contours

Select the two services together through the float branch.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{FloatPlacementEngine, ShapeOutsideEngine};
use std::sync::Arc;

let floats = FloatPlacementEngine::new(Some(Box::new(ShapeOutsideEngine)));
let registry = CreateLayoutRegistry(LayoutOptions {
    floats: Some(Arc::new(floats)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

`FloatPlacementEngine::new(None)` supports ordinary rectangular floats.
Hosts without floats can set `floats: None`. An absent capability reports
`UnsupportedLayout` when needed. The default installs both services.
Only `float_placement` depends on the concrete `shape_outside` package.

The line breaker can ask for the float's margin-box width. This calls
the child's actual layout and saves its result on `UnpositionedFloat`.
Placement reuses that result where fragmentation allows it. The child
formatting algorithm retains its own Measure and Layout operations.
The width query has its own `float_placement.MarginBoxInlineSize` trace.

Block and Inline borrow the service from the float's construction table.
The resident box updates its reference geometry even when the layout
result came from the cache. When an exclusion needs a contour,
`ShapeOutsideInfo` calls the same branch's selected engine. See the
[assembly and cache checks](../../docs/logs/architecture/layout-floats.md).

### Multicol containers

The host selects the engine for the whole container. The default parent
takes one required child through the same paired `Measure` and `Layout`
contract used by other block algorithms.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{ColumnContentEngine, MulticolLayoutEngine};
use std::sync::Arc;

let columns = MulticolLayoutEngine::new(Box::new(ColumnContentEngine));
let registry = CreateLayoutRegistry(LayoutOptions {
    multicol: Some(Arc::new(columns)),
    ..Default::default()
});
assert!(Arc::ptr_eq(registry.algorithms.multicol.as_ref().unwrap(),
                    registry.objects.multicol.as_ref().unwrap()));
let engine = LayoutEngine::new(&registry);
```

The parent owns column widths, gap distribution, balancing and retries.
It calls the child's `Measure` for intrinsic widths. Balancing runs
`Layout` because it needs a fragment's height, shortages and break token.
Only `column_content` depends on the concrete Block implementation in
this branch. Both parent and Block use the shared alignment routine in
`layout_base`. The tree borrows its multicol instance during style changes.

A specified `column-height` enables row wrapping under `column-wrap:auto`.
Explicit `wrap` and `nowrap` override that choice. Each line resumes the
same column algorithm with the preceding break token. Its inline origin
resets at the new row. The private [column geometry](multicol/multicol_layout/src/geometry.rs)
uses the container's available block size for percentage gaps and keeps
the final row's reserved height. See [wrapped columns](../../docs/logs/architecture/layout-column-rows.md).

With gap decorations, the [column gap accumulator](multicol/multicol_layout/src/gaps.rs)
records only accepted rows. It shares cross gaps between rows, marks
empty segments in shorter rows and blocks rules across spanners. The
container hands the completed `GapGeometry` to the fragment builder after
positioning. Paint uses the same gap-rule path as Grid and Flex.

An inner multicol uses the same registered engine. During outer balancing
it reports its tallest unbreakable content, then the space shortage on
constrained retries. When the line reaches the outer boundary, the
container's break token carries the inner column token. An unfinished
row also stores its progress in [private token data](multicol/multicol_layout/src/token.rs).
A definite inner height that fits in the current outer column permits
inline overflow unless wrapping is enabled. See
[nested columns](../../docs/logs/architecture/layout-nested-columns.md).

Spanners contribute once to intrinsic width after the ordinary column
widths and gaps have been combined. When the column algorithm reports a
spanner path, the parent balances that line, lays out consecutive
spanners through their own nodes and resumes the column algorithm at
the returned token. The private [part walker](multicol/multicol_layout/src/parts.rs)
reads the container's ordered child tokens on resumption. A spanner uses
the outer fragmentation constraints and its own token. If a break moves
earlier, the new builder uses the same column algorithm. See
[column spanners](../../docs/logs/architecture/layout-spanners.md) and
[nested spanners](../../docs/logs/architecture/layout-column-parts.md).

An absolutely positioned descendant can start beyond the last column
built for in-flow content. The positioning pass calls
`IMulticolLayoutEngine::CreateEmptyColumn` on the same instance. The
engine derives the next column's size and break token from its predecessor
and lends `BlockLayoutParams` to the supplied callback. The callback
returns `*const LayoutResult` synchronously. The column engine returns
the physical column after `FragmentainerPass` validates that result. See [positioned column continuations](../../docs/logs/architecture/layout-column-continuation.md).

Manual hosts call `layout::registry::RegisterMulticol(&mut registry, engine)`.
Omitting both slots permits ordinary blocks. A multicol container then
reports `UnsupportedLayout`. Installing a single slot or unrelated
instances fails at engine construction. See the
[execution and size checks](../../docs/logs/architecture/layout-multicol.md).

### Repeated fragments and paged layout

`LayoutOptions.repeater` selects the document's fragment repetition service.
Table decides which header or footer qualifies and when it has reached the
last section. A positioning pass may finish a repeated root separately.
The selected service calls `RepeatableRootParams::LayoutOriginal` to reuse
the node's layout algorithm for the first occurrence. Its `ShouldRepeat`
query reports whether another occurrence may follow. The service copies
the original for subsequent occurrences, then clones the subtrees and
updates fragment sequences once the count is known.
Omitting the service leaves ordinary tables available. Repetition then
reports `UnsupportedLayout`.

LayoutEngine supplies [`FragmentainerPass`](layout_base/src/layout_engine/fragmentation.rs)
to both page and column parents through `layout::registry`. It borrows
the selected content algorithm for one sequence. Calling `Layout` again
reuses the incoming break and replaces the trial result. `Advance`
accepts its continuation and returns whether more content remains.
Each nested context and each trial column line starts its own pass.
For positioned continuations use `FragmentainerPass::Positioned(token, layout)`.
This replaces `EmptyPage(previous, layout)` and also accepts the preceding
column token or the incoming break of an existing fragmentainer.

The host selects an `IPagedLayoutEngine` through `LayoutOptions.paged`.
The default scheduler owns two algorithms. Hosts that supplied just a
page area now pass the container first. Both come from `layout::registry`.

```rust
use layout::registry::{PageAreaEngine, PageContainerEngine, PagedLayoutEngine};
use std::sync::Arc;

let pages = PagedLayoutEngine::new(Box::new(PageContainerEngine), Box::new(PageAreaEngine));
let options = layout::LayoutOptions {
    paged: Some(Arc::new(pages)),
    ..Default::default()
};
```

A printed frame already has fixed dimensions, so the root can enter
`Layout` directly. The root delegates intrinsic measurement to the area.
For each attempt it calls the container's `Measure`, then gives the
returned `PageGeometry.area` and the incoming break to the area algorithm.
A change of page name repeats these two steps. Only the accepted attempt
enters the counter context and calls the container's `Layout`. A final
count pass measures the page again and supplies `PageContent::ExistingBorder`
to preserve the original content and its positioned descendants.
See [page scheduling](../../docs/logs/architecture/layout-paged-layout.md).

For an extra page the positioning service calls the same root's `EmptyPage`
and lends its simplified algorithm through `EmptyPageParams.layout_area`.
Existing hosts that construct these parameters must supply this callback.
A bare registry or an explicit `paged: None` leaves screen layout and
non-paginated print media available. For a smaller link, build the registry
or the options explicitly. Using `paged: None, ..Default::default()`
constructs the default pagination service before dropping it and can keep
the scheduler and both children in the binary.

Call `Page::SetPrintPageArea(Some(size))` with the default sheet size in CSS pixels
before the next layout. This makes the entire sheet printable and keeps
each CSS page at its source size. To supply a printable rectangle,
the number of pages per sheet or a paper fitting mode, call
`Page::SetPrintParams(Some(params))` with a [PrintParams](../../docs/logs/architecture/layout-page-boxes.md#printer-edges)
value. The root frame uses the sheet size and child frames keep
their viewport sizes. The root `LocalFrameView` retains the print settings
across navigation. When the frame installs a new document it passes the
complete settings to the new Layout engine through
`UpdateFrame(FrameUpdate::SetPrintParams(Some(params)))`. The new document
resolves its own first page area for viewport units. A style pass on the
printed root sends `FrameUpdate::PageStyleChanged` even when only page
selectors changed. Both operations, like `FrameUpdate::SetLayoutSize`,
can run without borrowing the DOM.
Passing `None` restores the screen viewport.
Each page container has one border box and one page area. The content
continues across page areas. An element's CSS `page` value can force a
break and name the following page. After layout, borrow `Query().Output()`
to read `PageCount()`, `NamedPageAtIndex(index)`, `GetPageDescription(index)`,
`StitchedPageContentRect(index)` and `GetPageContent(index)` from the current
fragments. Indices start at zero. Screen layout has zero pages.

With Paint installed, [Page::PrintPage(index)](../../docs/logs/architecture/layout-paged-layout.md#recording-one-page)
records one sheet as a separate paint artifact. The selected sheet supplies
the decorations and the clip. Document layers stay in continuous coordinates
so overflow from an adjacent fragment can reach this sheet. Keep earlier
artifacts for replay or request pages in any order.

To [fit CSS pages to paper](../../docs/logs/architecture/layout-page-boxes.md#fitting-pages-to-paper),
set `PrintParams::print_scaling_option` to
`layout::values::PrintScalingOption::kCenterShrinkToFitPaper`. The
page container centers smaller pages and shrinks larger ones. The page
description supplies `target_scale` for content inside the border box.
Stitched content and continuation tokens stay in document coordinates.

The [CSS page box](../../docs/logs/architecture/layout-page-boxes.md) can
override the default size and orientation on each page. Margins, borders
and padding reduce its content area. Both default and CSS sheets use CSS
pixels independently of the screen scale. The
[page style resolver](../../docs/logs/architecture/layout-page-margins.md)
uses the page name, index and root direction. When the content selects a
different name, the root can repeat the page from its incoming break token.
The [first page area](../../docs/logs/architecture/layout-print-viewport.md)
determines the document's viewport units, root client dimensions and
positioning containing block. Its size is the accepted area's physical
size, even when a custom child adjusts it. In-flow page containers
have physical origin (0, 0) in every writing direction.
The default sheet determines media features and viewport lengths in page styles.
[Page margin boxes](../../docs/logs/architecture/layout-margin-boxes.md)
can add generated text along all sixteen physical edges and corners.
After the page name settles, the selected page style resolver supplies
margin styles. The page container lays out each box through the selected
block and inline engines. The border box stays first in fragment order.
[Page counters](../../docs/logs/architecture/layout-page-counters.md)
advance once per accepted page. When a margin uses the total count or
positioning appends pages, the root rebuilds the containers around the
completed border boxes. Counter text and list markers share predefined
representations. Only list markers request the suffix.
[Generated quotes](../../docs/logs/architecture/layout-page-quotes.md)
use the selected inline engine for object creation and text updates.
Each margin has its own nesting depth. The font locale supplies the
default pairs when the page has no explicit quotation style.
After layout, [GetPageDescription](../../docs/logs/architecture/layout-page-boxes.md#reading-an-accepted-page)
reports each logical page's size, size type, orientation and available
header and footer margins. `Page::PrintPage(index)` records that page in
CSS pixels. [Page::PrintSheet(index)](../../docs/logs/architecture/layout-page-boxes.md#placing-multiple-pages-on-a-sheet)
orients completed pages and returns a physical `browser::PrintedSheet`
with dimensions and a vector recording in points. Use `Page::PrintSheetCount()`
to include the last partially filled sheet. Printer drivers and PDF output
remain open.
See the [page tests](../browser/browser/src/page/layout_output_tests/layout_packages/paged.rs),
[named pages](../../docs/logs/architecture/layout-named-pages.md)
and [fragment repetition](../../docs/logs/architecture/layout-fragment-repetition.md).

### Absolute and fixed positioning

The `inline_layout` feature bundles `OutOfFlowLayoutEngine`. Hosts may
supply their own `IOutOfFlowLayoutEngine` through the registry with or
without that feature. A bare registry has no positioning service.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{IOutOfFlowLayoutEngine, OutOfFlowLayoutEngine};
use std::sync::Arc;

let service: Arc<dyn IOutOfFlowLayoutEngine> = Arc::new(OutOfFlowLayoutEngine::default());
let registry = CreateLayoutRegistry(LayoutOptions {
    out_of_flow: Some(service.clone()),
    ..Default::default()
});
assert!(Arc::ptr_eq(registry.objects.out_of_flow.as_ref().unwrap(), &service));
let _engine = LayoutEngine::new(&registry);
```

Use `OutOfFlowLayoutEngine::default()` in place of the former unit value.
To select a child directly, pass `Some(Box::new(child))` to
`OutOfFlowLayoutEngine::new`. The child implements
`ILayoutAlgorithmEngine<SimplifiedOofLayoutParams<'a>, BlockMeasureParams<'a>>`
for every call lifetime. Its `Layout` receives an already sized area.
`Empty` builds a continuation from the previous fragmentainer.
`Append` invokes the supplied layout callback once with the builder's
append operation. `Measure` is unreachable for this algorithm.
Passing `None` keeps ordinary positioning, columns and printing available.
A request to build or merge a positioned fragmentainer then raises
`UnsupportedLayout`. The [host test](../browser/browser/src/page/layout_output_tests/layout_packages/positioning.rs)
changes the output of both branches across two documents.

For manual assembly call `layout::registry::RegisterOutOfFlow(&mut registry,
service)`. Both normal and simplified layout reach
`BoxFragmentBuilder::HandleOofsAndSpecialDescendants`. The builder borrows
the container's service to process candidates after size-dependent data
has propagated. Each child uses its own measurement and layout algorithm.
During multicol layout the same instance also receives
`HandleFragmentation(builder, Some(trial))` for a provisional column
line with positioned descendants. It reports additional columns, space
shortage and break quality through `ColumnBalancing`. With `None`, it
processes actual fragmented descendants before a spanner. The final
`Run` takes place after sizing, before scroll-marker handling.
After ordinary candidates, the positioning service visits top-layer
children in order. `BoxFragmentBuilder::NextTopLayerCandidate` reads
the next sibling after layout of the current child. The missing-service
check uses the same traversal.

An omitted service allows
in-flow layout and reports `UnsupportedLayout` on pending positioning work.
See the [execution checks](../../docs/logs/architecture/layout-oof.md).

### List items and markers

Hosts can replace the entire list object service or omit it on pages
without list items. Both Block and Inline keep their Measure and Layout
entries.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::ListLayoutEngine;
use std::sync::Arc;

let registry = CreateLayoutRegistry(LayoutOptions {
    list: Some(Arc::new(ListLayoutEngine)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

`RegisterList` installs one `IListLayoutEngine` in `registry.objects.list`.
It creates both kinds of list item and marker, formats default marker text
and computes symbol width, outside offset and the painted symbol rectangle.
Implement `OutsideMarkerBaseline` and `PositionOutsideMarker` for both
ordinary and multicol list items. The first returns `None` while a line or
box has no usable baseline. The second receives the atomic marker result
and a borrowed `layout::registry::OutsideMarkerPlacement`. The `Aligned`
case can adjust the content offset. The `WithoutLineBoxes` case can grow
the intrinsic block size. A host decorator can forward either operation
to `ListLayoutEngine`. See the [outside marker tests](../browser/browser/src/page/layout_output_tests/layout_packages/list.rs)
and [the execution order](../../docs/logs/architecture/layout-lists.md#outside-marker-placement).

Implementations handle both item classes through `StyleDidChange`, including
their base style update. A retained list or item receives attribute changes
through `UpdateFromElement`. Each item owns its ordinal. The default marker
starts with an empty text fragment. Block measurement or inline collection
requests `MarkerText` on the attached item after its siblings are available.
Insertion and removal invalidate dependent values for layout and editing.
Default and cascaded marker styles
use the same logical margins. See the [assembly and rendering checks](../../docs/logs/architecture/layout-lists.md).

### Replaced elements

A host supplies a single `IReplacedLayoutEngine` for image and media boxes.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::ReplacedLayoutEngine;
use std::sync::Arc;

let registry = CreateLayoutRegistry(LayoutOptions {
    replaced: Some(Arc::new(ReplacedLayoutEngine)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

Selective hosts can use `layout::registry::RegisterReplaced(&mut registry, engine)`.
The object and algorithm slots retain the same allocation. A host can omit
both with `replaced: None`. A missing half or two separate allocations
fail when `LayoutEngine::new` freezes the registry.

`IReplacedLayoutEngine` extends the image and video operations in
`IReplacedLayoutObjectFactory` and pairs `Measure` with `Layout`.
For the direct intrinsic-width branch in Blink's `BlockNode`, the engine
reads the initial border box before the generic width cache. Only
`Layout` builds a new fragment. Natural dimensions come from the box's
current image or media resource. See the
[call paths and checks](../../docs/logs/architecture/layout-replaced.md).

### Grid and Flex

A host supplies each family through its own `LayoutOptions` field. The
default is a stateless engine whose `Measure` and `Layout` entries construct
fresh per-node algorithm state. A replacement implements the same pair plus
the constructors and operations for its concrete boxes.

```rust
use layout::{CreateLayoutRegistry, LayoutEngine, LayoutOptions};
use layout::registry::{FlexLayoutEngine, GridLayoutEngine};
use std::sync::Arc;

let registry = CreateLayoutRegistry(LayoutOptions {
    grid: Some(Arc::new(GridLayoutEngine)),
    flex: Some(Arc::new(FlexLayoutEngine)),
    ..Default::default()
});
let engine = LayoutEngine::new(&registry);
```

For selective assembly use `RegisterGrid(&mut registry, grid)` or
`RegisterFlex(&mut registry, flex)` from `layout::registry`. The two
views of each family share a single allocation. `LayoutEngine::new` rejects
a missing half or two different instances. Passing `None` in the options
leaves both views empty and preserves the existing missing-module error
if the document later needs that family.

A Grid inside Flex still enters through `BlockNode`. The Grid implementation
owns auto-placement and track distribution. A subgrid borrows its sizing
subtree inside that operation. After the pass, computed track sizes go
through the factory retained by the grid's own tree. Grid Lanes remains a
separate optional capability. See the [assembly and verification notes](../../docs/logs/architecture/layout-grid-flex.md).

### Table algorithms

An embedding can select how table sections and rows produce fragments.
`TableLayoutEngine::new` takes two built block algorithms. The built-in
choice uses the same constructor.

```rust
use layout::registry::{TableLayoutEngine, TableRowEngine, TableSectionEngine};
use std::sync::Arc;

let table = TableLayoutEngine::new(Box::new(TableRowEngine), Box::new(TableSectionEngine));
let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
    table: Some(Arc::new(table)),
    ..Default::default()
});
let engine = layout::LayoutEngine::new(&registry);
```

For a hand-built registry use `layout::registry::RegisterTable(&mut registry, table)`
with an `Arc<dyn ITableLayoutEngine>`. Passing `table: None` to `LayoutOptions`
leaves both table slots empty. The object factory and table sizing must use
the same engine. Layout checks their identity when freezing the registry.

| Caller | Borrowed service | Work |
|---|---|---|
| `BlockNode` | `algorithms.table` | Intrinsic sizing and table fragment layout |
| `BlockNode` | `table.Section()` | Dispatch rows through the current pass and advance section break tokens |
| `BlockNode` | `table.Row()` | Lay out cells using resolved column locations, baselines and row break tokens |
| Sizing, Flex and Block | `algorithms.table` | Borders, inline size, caption size and cell finalization |
| Tree construction and object queries | `objects.table` | Create and update table parts, resolve spans, geometry, editing and focus facts |

Each algorithm implements the block `Layout` and `Measure` pair. Blink
computes column constraints from cells. Direct intrinsic measurement of a
row or section is unreachable. Measurement and row layout share the cell
constraint builder and baseline tabulator in
`layout_base/src/internal/table_constraint_space_data/cell.rs`. The table
keeps its own distribution, fragment generation and concrete object types
private. See the [table verification notes](../../docs/logs/architecture/layout-tables.md).

### Other layout packages

Block, out-of-flow, float and list packages use the same link-time
boundary (R7a). Packages extend base types through local traits such as
`UnpositionedListMarkerAlgorithms` and `InlineContainingBlockUtilsAlgorithms`.
The shape package keeps `CurrentShapeImage` private to its image module.
The base uses these slots.

| slot | signature | filled by | read through |
|---|---|---|---|
| `objects.svg` | `ISvgLayoutEngine` | `layout_algo_svg` | `ISvgLayoutTree`, `ISvgResources`, geometry, text and resource queries. The engine owns the three instances below. |
| `objects.out_of_flow` | `IOutOfFlowLayoutEngine::Run` | `layout::registry::RegisterOutOfFlow` | the container’s factory set during fragment construction |
| `objects.multicol` | `IMulticolLayoutEngine` | `multicol_layout` | Spanner invalidation on box style changes |
| `LayoutObjectFactorySet::list` | `IListLayoutEngine::ListItemValue` | `layout::registry::RegisterList` | the object’s factory set, including editing after layout |
| `BreakTokenAlgorithmData::total_row_gap_count_` | `TotalRowGapCountOverride = fn(*const BreakTokenAlgorithmData) -> u32` | the flex/grid data constructors (`NewWithTotalRowGapCount`) | the data value itself (a per-object vptr) |

`LayoutEngine::new` checks package performance ownership. Registering
an engine with only a subset of its required overrides is a type error.
The optional `grid_lanes` and `mathml` slots require both named and anonymous
construction, and `custom` requires custom child construction as well.

### Value queries and read-only fragment walks

Focus reads use the frame's current layout after the lifecycle barrier.
The query resolves the node within Layout and returns values. A geometry-only
page can perform the read without a paint producer.

```rust
let query = layout.Query();
let mut facts = None;
query.Query(layout::queries::LayoutQueryRequest::Focus { node, result: &mut facts });
```

The [node queries](layout_base/src/layout_engine/layout_output.rs)
keep native geometry and CSSOM projection separate. `ClientRects()`
returns the layout coordinates. For CSSOM the frame supplies its
layout zoom and the document's zoom policy. `HTMLClientRectsForDocument`
adjusts each quad's bounding rectangle. `HTMLBoundingClientRectForDocument`
unites the bounds before adjustment. Both scale a `gfx::RectF` before
converting coordinates to doubles. This order matters at fractional
zoom, even for a box only one layout unit tall. See Blink
`core/dom/element.cc:3373-3384,3424-3467` and
`core/layout/adjust_for_absolute_zoom.h:42-50,116-124`.

For a physical walk, keep the document lease open and borrow
`layout.Fragments()`. `FragmentTree` retains the native pass scope privately.
`Root()` and `Iter()` return `None` without a committed paint cursor.
A view exposes values such as offset, size, kind, identity and logical
order. The same node can have multiple occurrences. The iterator follows
native physical links, inline items and SVG children in source order
(box_fragment_painter.cc PaintBlockChildren and PaintInlineItems,
pre_paint_tree_walk.cc:1543-1582).

```rust
let tree = layout.Fragments()?;
let root = tree.Root()?;
for child in root.GetChildren() {
    visit(child.NodeId(), child.Size());
}

let mut walk = root.Iter();
while let Some(fragment) = walk.next() {
    if fragment.IsSVGHiddenContainer() {
        walk.SkipChildren();
        continue;
    }
    visit_at_depth(walk.Depth(), fragment.Identity());
}
```

`GetChildren()` streams immediate children. `Iter()` includes its root at
depth zero. `Descendants()` starts at depth one. Both support early exit,
pruning and ordinary Rust iterator adapters. Only the path of active
ancestors is saved. There is no occurrence index or copied subtree.

For a single request use `LayoutQueryRequest::Fragment { id, read }`.
Inside a loop, borrow the tree once and call `tree.Query(id)`. The read
validates the same ID as the writer and returns `FragmentFacts`. Reading
kind, node ID, size or logical order uses the already resolved occurrence.
No virtual dispatch or re-entry to the layout engine is needed per field.
The offset is relative to a parent link and stays on the traversal view.

Use `tree.Ids()?` for preorder IDs or `root.ChildIds()` for direct children.
Each `FragmentId` identifies one physical or inline occurrence and borrows
its existing slot for the lifetime of the publication view. The ID cannot
expose the slot or its LayoutObject. It can outlive the iterator. It is local
to the process and cannot be serialized. A later publication rejects it
even if the physical slot survives. Resolving a write takes constant time
and needs no second walk or ID table.

```rust
use layout::lifecycle::PaintInputScope;

let tree = layout.Fragments()?;
let id = tree.Root()?.ChildIds().next()?;
// The lifecycle writer has exclusive access to this payload.
unsafe {
    layout.WriteFragmentPaintData(id, |data| {
        data.RefreshScrollInvalidation();
    })
}?;
let size = tree.Query(id)?.Size();
```

A writer must finish reading the payload before editing it. The callback's
mutable borrow ends before further reads or a child visit. PrePaint reuses
the slot already resolved for its visit (pre_paint_tree_walk.cc:418-436).
The retained node has read-only access to its source.

Paint updates are independent of traversal. With the engine and a document
lease, import `layout::lifecycle::PaintInputScope` and call
`engine.WithPaintInput(|input| ...)`. The bridge lends the write-capable
publication for one operation. `WithChildPaintInputs` keeps every prepared
child frame's publication alive during a shared paint update. The native
hit-test bridge borrows a cursor internally via `WithNativeFragments`.

Interaction owns hit requests, traversal policy and target selection.
Layout can resolve a given node's current attachment and local geometry
without knowing how Interaction chose that node.

The browser uses this view for selection text. Retained scroll paint
narrows its current cursor with `AsView()` to preserve the current display
item fragment scope. Hit testing and paint writers still use the full
cursor within their respective operations.

### PrePaint publication

`CreateLayoutRegistry` moves `LayoutOptions.paint` into the document registry.
`LayoutOptions::default()` includes the standard producer, whereas a bare
`LayoutRegistry::default()` leaves it absent. Set `paint: None` to read
geometry through `Query().Output()` without retaining paint data.
A Page that records paint needs this producer as well as its Paint engine.

```rust
use layout::registry::{
    LayoutPaintEngine, LayoutPublicationEngine, RetainedPaintEngine,
    ScrollPaintPropertyEngine,
};
use std::sync::Arc;

let paint = LayoutPaintEngine::new(
    Box::new(LayoutPublicationEngine),
    Box::new(RetainedPaintEngine),
    Box::new(ScrollPaintPropertyEngine),
);
let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
    paint: Some(Arc::new(paint)),
    ..Default::default()
});
let layout = layout::LayoutEngine::new(&registry);
```

The [layout_paint package](paint/layout_paint/Cargo.toml) assembles these
children. `LayoutPaintEngine::default()` calls the same constructor.
The document calls `paint.Update(pass, update)` and
`paint.UpdateScroll(pass, offset_only, refresh_cull_rect)` on its selected
producer. Each call lends that document's live inputs. The registry can
serve several documents without sharing their fragments or scroll indices.

| Package under `paint/` | Selected instance calls | State retained by the document |
|---|---|---|
| [layout_paint](paint/layout_paint/src/engine.rs) | `paint.UpdateSelection`, `paint.UpdateResources` and [scroll fallback](paint/layout_paint/src/scroll.rs) | Live object tree, current result and pending source IDs |
| [paint_publication](paint/paint_publication/src/publication.rs) | `publication.BuildResources` then `publication.UpdateDescendantDependentFlags` before commit | LayoutResult leases, pinned sidecars and boundary cache |
| [retained_paint](paint/retained_paint/src/style.rs) | `retained.UpdateStyle`, `retained.Refresh` and `retained.UpdateAnimatedStyle` | Pending ink changes, object styles and physical fragments |
| [scroll_properties](paint/scroll_properties/src/properties.rs) | `scroll.RefreshIndexed`, `scroll.RefreshAll` and `scroll.CommitCullOrigins` | Active and spare scroll directories and scroll offsets |

The [contracts and document transactions](layout_base/src/layout_engine/paint.rs)
live in `layout_base`. A custom producer can use `pass.PublishDocument`,
`pass.RefreshPending`, `pass.RefreshAnimated` and `pass.UpdateScroll` without
linking a default provider into the base. None of these services occupies
a formatting algorithm's Measure or Layout slot.

A rejected retained update leaves its IDs pending for the caller's fallback.
A scroll index miss runs the selected full walk with sticky constraints
reused. A mixed update with the same root result recomputes constraints.
A new root uses the same publication path as the first frame. The next
scroll can build its directory lazily. A coverage-only cull update skips
the property walk when no scroll IDs remain.

For a scrollable box, [the live area](layout_base/src/internal/boundary/layout_boundary/layout_fragment_fragment_geometry_export.rs)
decides whether the fragment needs a local Scroll and ScrollTranslation.
`ViewScrollContainer()` supplies the full inputs for a new pair.
`ViewHasScrollContainer()`, `ViewScrollOrigin()` and `ViewScrollPosition()`
read the same decision without projecting scrollbar or background data.
The position includes the scroll origin. A zero position with a nonzero
offset still needs a pair. An absent position rules out a direct
translation update. When the builder needs to update properties, it
removes the pair. When only the origin changes, the [scrollable
area](layout_base/src/internal/layout_scrollable_area/layout_fragment_paint_layer_scrollable_area.rs)
updates scrollbar positions and requests a subtree invalidation check.
[PrePaint](../paint/prepaint/prepaint/src/walk.rs) can visit the
children with the new origin while retaining the existing translation.
The [frame lifecycle test](../browser/browser/tests/scroll_frame_lifecycle.rs)
covers a direction change followed by a one-pixel scroll.

For text, `FragmentPaintData::ViewTextLineGeometry()` reads the line
top relative to the item and the line height from the resident inline
items. The [text painter](../paint/paint_painter_text/src/text_fragment_painter.rs)
adds the actual paint offset before rounding the line top. It shares
the resulting adjustment between glyph placement, the drawing bounds
and selected glyph clipping. The background uses unrounded geometry.
This replaces `PaintFragmentCursor::TextLineSnapDelta()`, which used
the container's offset before the painter had placed the item.

See the [document tests](../browser/browser/src/page/layout_output_tests/layout_paint.rs)
and [link measurements](../../docs/logs/architecture/layout-paint.md).

### SVG assembly

`CreateLayoutRegistry` moves `LayoutOptions.svg` into `objects.svg`.
A selective registry can set that slot directly. The default browser
assembles the following branch when SVG is enabled. The Layout facade
exports the contracts and implementations through `layout::registry`.

| Slot | Interface | Implementation and owner |
|---|---|---|
| `objects.svg` | `ISvgLayoutEngine` | [SvgLayoutEngine](svg/layout_algo_svg/src/engine.rs) constructs SVG objects and dispatches their layout, geometry and resource operations |
| ├─ `paths` | `ISvgShapePathEngine` | The browser supplies [CreateSvgShapePath](../paint/paint_skia/src/svg_shape_path.rs). LayoutSVGShape keeps the native path until its geometry changes |
| ├─ `attributes` | `ISvgTextAttributesEngine` | [SvgTextAttributesEngine](svg/layout_algo_svg_text_attributes/src/lib.rs) resolves character positions, textLength and textPath ranges |
| └─ `text` | `ISvgTextLayoutEngine` | [SvgTextLayoutEngine](svg/layout_algo_svg_text/src/lib.rs) positions characters, maps paths and writes back physical fragment geometry |

The selected engine also owns [SVG coordinate mapping](svg/layout_algo_svg/src/svg_visual_rect_mapping.rs)
through `ISvgGeometry`. LayoutObject walks the CSS ancestors. At an SVG
child, `MapLocalToParent` moves an HTML box by its physical location,
applies its local SVG transform and crosses the root viewport once.
`MapAncestorToLocal` uses the root's CSS mapping, undoes the SVG transforms
and finally subtracts the box location. Visual bounds use that same
location. See Blink’s `layout_svg_block.cc:165-207` and
`svg_layout_support.cc:181-222`.

For a `foreignObject`, the [style resolver](../style/resolve/resolver/src/svg_presentation_attributes.rs)
puts x, y, width and height into the cascade. [LayoutSVGForeignObject](svg/layout_algo_svg/src/layout_svg_foreign_object.rs)
resolves the viewport from the computed style. Its HTML descendants inherit
the local paint offset inside the SVG transform. The
[Page test](../browser/browser/src/page/layout_output_tests/pre_paint/geometry.rs)
checks the mask bounds, DOM rectangle and inverse point mapping before
and after moving the box.

The two text phases run at different points. InlineNode collects attributes
directly for zero or one character. Longer runs use FindSvgTextChunks and
consume the returned IFC offsets to map anchored chunks to DOM text
(`core/layout/inline/inline_node.cc:1126-1214`). Both move the attribute
buffers into the same InlineNode's heap data. After conversion to physical
coordinates, FragmentItemsBuilder lends the node, writing mode and text
alongside a disjoint mutable slice of items. It returns the selected engine's
size after constructing FragmentItems (`fragment_items_builder.cc:444-455`).
The path mapper reads the live textPath node. Font and scale queries use
the item's own SVG object. Per-pass buffers stay local to each call.

The [Page test](../browser/browser/src/page/layout_output_tests/layout_svg.rs)
changes the resolved x coordinate, checks the character allocation and
native path identities, and exercises clean updates, mutation, document
replacement and release. See the [assembly example](../browser/README.md#assembling-svg-layout)
and [Wasm link measurements](../../docs/logs/architecture/layout-svg.md).

#### Writing modes and trace ownership

The public Layout/Paint writing mode is explicitly named
`LayoutPaintWritingMode` at the foundation boundary. It intentionally differs
from Chromium's five-value source `WritingMode`: `sideways-rl` collapses to its
paint-equivalent `vertical-rl`, while `sideways-lr` remains distinct because
text rotation and selection-bound edge orientation differ from `vertical-lr`.
The source-to-artifact adapter is the only place where that equivalence is
applied.

Inline dispatch uses `inline_layout.Measure` and `inline_layout.Layout`.
The parent also records `inline_layout.LayoutParagraph` and
`inline_layout.ReuseLines`. The formatter records
`inline_formatting.PrepareLayoutIfNeeded`, `inline_formatting.TryUpdateText`
and `inline_formatting.GetOffsetMapping`. The line engine records
`line_layout.Measure` and `line_layout.Layout`.
Chromium hyphenation, text-transform, and phrase-break provider adapters are
physically owned by `layout_base/src/internal/boundary/layout_boundary/layout_algo_inline_text_input_environment.rs`;
their validation calls retain sampling frames without per-word trace events.
Shape images use a resolver scoped to the frame's image inputs in
`layout_base/src/internal/shapes/shape_image_services/`.
`floats/shape_outside/src/image.rs` resolves the current bitmap.
The placement and contour services come from the object's registry.

- `paint_input_types` (shared root, not an internal package) holds the plain
  paint values Layout publishes, including the resolved SVG filter geometry
  (`svg_filter_geometry`, one algorithm for SVG Layout, Paint and Raster) and
  the sticky-constraint and overscroll-behavior values PrePaint reads.

## Performance attribution contract

- Every concrete formatting entry is traced as
  `<package>.Layout` or `<package>.Measure`. Supporting hot
  paths such as float positioning, out-of-flow layout, inline layout, list
  marker measurement, form intrinsic sizing, table constraint resolution, and
  SVG text preparation retain that package prefix. Chromium algorithm
  registration validates both trace names against its declared
  package owner, and retains that owner on the installed algorithm
  entry so the final browser assembly can verify every supported slot. Support
  callback groups (inline, float, table, forms, list, replaced sizing, SVG, and
  out-of-flow) retain the same owner metadata for the same reason. Optional root-dispatch traces travel through the same
  registered entry instead of being named by core, so a generic or
  cross-package name fails during assembly. `LayoutEngine` also validates the
  complete algorithm registry at construction: an executable slot must install
  its package owner, layout callback, and measurement callback atomically, and
  every support-callback group must install its owner together with its first
  callback. A deliberately unsupported slot must remain fully empty. This
  prevents partially assembled algorithms or support paths from producing
  unowned samples. Cross-algorithm replaced-content sizing enters through the
  out-of-line `replaced_layout.NaturalSizingInfo` callback, so its CPU
  time is not charged to the outer block, flex, or grid algorithm.
  The generic source layout/measure trampolines are also kept out of line and
  monomorphized with the concrete algorithm type; demangled sampling symbols
  therefore include `block_flow`, `flex_layout`,
  `grid_layout`, `table_layout`, `table_row`, `table_section`, or the corresponding package even
  though the shared trampoline implementation lives at the assembly boundary.
  Assembly contracts allow core `#[inline(never)]` frames only for the generic
  algorithm trampolines and an explicit, reviewed list of shared boundaries
  whose operation spans multiple functional owners. Input/tree-sized work with
  a narrower owner must move to that lifecycle or concrete algorithm owner.
  Shared fixed-cost helpers remain inlineable so their CPU cost folds into the
  package-qualified caller instead of creating an ownerless core bucket.
  The custom package exposes no `Layout` span until an executable algorithm is
  installed, but its input-sized payload-copy support already has a custom
  sampling frame. The optional MathML implementation owns
  `mathml_layout.Measure` and `mathml_layout.Layout` when installed.
  The optional Grid Lanes engine owns `grid_lanes_layout.Measure` and
  `grid_lanes_layout.Layout`. Shared track code runs under its caller.
- Lifecycle work is traced with its owning package prefix:
  `layout_invalidation.*`, `layout_reuse.*`, `layout_fragment.*`, and
  `layout_commit.*`. Invalidation adapters select a package-owned `TracePhase`
  rather than spelling trace names in the assembly layer.
- `layout_commit.*` is limited to transaction ordering and completed-client
  publication. Fragment export, object indexing, paint-input certification,
  sticky/cull refresh, logical-parent resolution, and scroll-property index
  construction use package-owned `layout_fragment.*` subphases. This keeps the
  commit facade's inclusive time from hiding which fragment stage consumed it.
  Completed-client publication is split into package-owned
  `CollectClients` and `RefreshFragmentClients` phases, with one summary
  field set per traversal rather than per-node events. Their out-of-line
  `layout_commit_package::commit_paint_client_state` sampling symbol keeps the
  source and fragment walks under the same performance owner.
  The concrete `LayoutEngine` backend for auxiliary-client validation, source
  client commit, PrePaint revision commit, and resident-result publication is
  physically in `engine_paint_commit.rs`; each ordered transaction
  stage keeps a commit-owned sampling frame while the engine retains only the
  typed construction site.
  Successful source layout publication is handled by
  `engine_layout_publish.rs`: its begin frame transfers the previous
  resident owner, scroll index, PrePaint revision and targeted-subtree hint;
  after source layout, PrePaint certification and scroll-index construction
  retain fragment-owned subphases while installing the new resident result
  remains one out-of-line commit transaction. The retained-scroll fallback
  which intentionally runs layout without publication is implemented in the
  same owner and reports `layout_commit.RunLayoutWithoutPublication` instead
  of generic engine self time.
  Post-layout container-query size publication is likewise owned by
  `container_query_sizes.rs`; its complete source preorder scan and
  content-box/zoom projection stay behind one out-of-line commit sampling
  entry, while the public engine query remains source compatible.
  Page scroll-offset snapshot publication is isolated in
  `scroll_offset_snapshot.rs`; scanning managed source records,
  excluding generated objects and reading retained element offsets no longer
  appears as `LayoutObjectTree` builder self time.
- Assembly tests recursively reject lifecycle and algorithm trace-name
  literals declared outside their owner directory. The same contract verifies
  that every performance owner's directory, Cargo package/library name, and
  dependency key agree; only the documented composition-only fragment alias is
  exempt. Bottom-up, call-tree, and overview views derive grouping, explicit
  package labels, filters, and color from the same package prefix as the flame
  chart. Each algorithm owner has a stable package color instead of
  collapsing all algorithms into the generic Layout color. Exported
  performance summaries also include exclusive owner totals and package-owned
  percentile rows, so API consumers and the Statistics pane use the same
  attribution as the interactive views.
- Reuse is aggregated once per source layout pass. The dispatch span reports
  lookup count, hit/miss outcomes, and total cache-lookup time; per-node cache
  events are forbidden because they distort the hot path and flood traces.
  Package-owned `PassSummary` and `DecisionSummary` events stay below the
  trace collector's eight-field limit while distinguishing incompatible
  constraint spaces, intrinsic-size changes, equal/stable-size hits, and
  source geometry checks. `BfcDecisionSummary` separately groups BFC reuse
  rejection pressure by float context, margin mutation, descendant geometry,
  self-collapsing clearance, forced offsets, and exclusion clearance. The BFC
  decision function is out of line in `layout_reuse`, so sampling and trace
  diagnostics point at the same owner. The enclosing source lookup is also an
  out-of-line `layout_reuse_package::cached_layout_result` symbol, preventing
  the core `LayoutBox` facade from absorbing its inclusive CPU time.
  Only lookups taking at least 50 microseconds emit a
  `layout_reuse.SlowLookup` interval for outlier localization.
  The source eight-entry measurement cache is physically implemented in
  `layout_base/src/internal/measure_cache/layout_reuse_measure_cache.rs`; its `Find` decision remains
  out-of-line for sampling while continuing to contribute to the enclosing
  aggregated reuse session instead of emitting a span for every node.
- A facade span may orchestrate several packages, but it must not be the only
  visible span around package-owned work. New unlabelled loops crossing a
  package boundary should be treated as an observability regression.
- DevTools derives the performance owner from the trace-name prefix. Flame
  chart color, selected-event package, and self-time totals therefore use the
  same package identity instead of the generic `layout` trace category.
- `LayoutEngine.*` is reserved for top-level transactions that may cross
  package boundaries. Leaf work must use one of the package prefixes above.
- Hot tree policy is also kept out-of-line in its owner package, so sampling
  profilers resolve propagation to `layout_invalidation::propagation::*` even
  when the concrete tree adapter lives in `layout_base`.
- LayoutObject update entry points delegate to the out-of-line
  `layout_invalidation_package::{update_subtree,begin_update,finish_update}`
  transaction. Consequently `CollectSubtree`, `PrepareSubtree`, and
  `RetireObjects` spans contain package-qualified sampling frames instead of
  core `layout_object_builder` loops.
- The opaque source result owner resolves to
  `layout_base::layout_result_handle::LayoutResultHandle`
  (`layout_base/src/layout_result_handle.rs`). The `layout_fragment.*`
  trace constructors (`PublishFragmentTree`, `UpdatePrePaintInputs`, ...) are
  declared in `layout_commit/src/fragment_trace.rs`, keeping their historical
  names; base adapters only add source traversal work and statistics. Revision counters are package-owned and split into a main
  interval plus `RevisionReasonSummary`, so all counters survive the trace
  collector's field limit. Chromium graph casts remain confined to the assembly
  cursor adapter.
- Fragment object indexing resolves to the out-of-line
  `layout_fragment_object_index::ensure_layout_boundary_object_index` symbol. Core
  boundary functions only preserve the translated entry point, so
  `IndexObjects` inclusive time and sampling stacks agree on the fragment
  owner.

The fragment tree has reciprocal concrete-type dependencies with LayoutNG
and compiles as base modules composed by `layout_base`, nested under
`layout_fragment_package` so demangled sampling symbols retain their owner.
`inline_layout` depends directly on `inline_formatting` and `line_layout`.
All three packages use `inline_runs` for operations on the same text buffer.
