# dom

Blink `core/dom` (plus the HTML element state it owns): the canonical
Document arena (`PersistentDocument`, behind the Page's `Rc<RefCell<DOM>>`
owner), typed DOM mutation, event paths, ranges, mutation observers and the
`LayoutTreeBuilder` transaction. See AGENTS.md 1.3 "DOM".

## Packages

| Package | Sits | Holds |
|---|---|---|
| `style_contracts` | shared by DOM and Style | Stable handles, borrowed node and sheet views, dirty traversal and computed style values. |
| `dom_node` (`crates/dom/dom_node`) | below Layout | the node tree: Document arena, `Node` / `Element` handles, DOM mutation, event paths, ranges, mutation observers, the DOM-owned SVG resource graphs (`layout_mapping::{svg_clip_path_graph, svg_filter_graph, svg_shape_data}`) and the node facts a LayoutObject reads (`node_layout_facts`: `ContentLockState`, `VideoLayoutState`, `MediaChildKind`, `EditingNodeFacts`). Names no Layout package. |
| `dom` (`crates/dom`) | above Layout | `pub use dom_node::*`, so every `dom::...` path names the same item; Blink's `LayoutTreeBuilder` (`layout_mapping`: `AttachLayoutTree`, the element metadata projection, and the `DOMLayoutMutations` methods `EmitLayoutMutations`, `DetachLayoutTree`, ... that send `LayoutTreeUpdate` requests to `LayoutEngine::UpdateTree`); the image completions that write the Document's PaintImage catalog Layout receives through `LayoutMutation::ImagesChanged` (`image_resource`). |

The Style engine uses [IStyleDocument](style_contracts/src/style_document.rs).
The [native adapter](dom_node/src/style_document.rs) implements the interface
for the DOM and its document. It projects attributes and control state on
demand. Standalone trees can reuse the same handles and dirty traversal
without linking the browser DOM. `layout_base` depends on
`dom_node` so a LayoutObject can reach its real node
(`LayoutObject::GetNode`); the `dom -> layout` edge stays for the builder.
Callers of the `Emit*` / `DetachLayoutTree` methods import
`dom::DOMLayoutMutations`.

## Document style and rendering updates

The document owns style invalidations, resolved style metadata, outstanding
layout work and frame paint work. Callers borrow two views from the live
[Document](dom_node/src/persistent_document/updates.rs).

```rust
let tree = owner.GetDocument();
let query = tree.Query();
let impact = query.StyleImpact();
let revision = query.GeometryRevision();
let update = tree.GetUpdate();
for id in update.LayoutStyleNodes() {
    // Check this node against the resident layout tree.
    let reattach = update.NeedsReattach(id);
}
```

Reading either view leaves all work pending. The ID iterators borrow the
document and preserve the source queue's order. Release the borrow before
acknowledging work.

| Consumer | Completion | Work preserved |
| --- | --- | --- |
| Style | `SetComputedStyle` publishes node results. `ClearDirty` clears individual flags and acknowledges the captured revision at the root after success. | Pending attachment, geometry and paint work survive another recalc. |
| Layout | `DidApplyEditingInputs` acknowledges editing metadata. `DidApplyLocalLayout` accepts a slice of applied IDs. `DidApplyLayoutTree` finishes attachment and geometry. | Rejected IDs remain available for a broader attachment. Synchronous layout preserves frame paint work. |
| Paint | `DidCommitPaint` retires frame impact, paint clients and completed attachment work. | New style invalidations and outstanding geometry and editing inputs remain visible. |

Style algorithms use `IStyleDocument::Query(tree, index)` for node facts and
`GetDirtyTraverser()` for invalidation. On a concrete Document, `Query()`
reads document-wide facts. Layout resolves counters through
`tree.Query().FindCounterStyle(scope, name)`.

## Node construction

`PersistentDocument::AllocateNode` assigns identity, stores the node and its
UTF-16 data in the document arena, and publishes node references. The caller
selects the dynamic class before insertion. Document roots, fragments,
character data, document types and processing instructions use
`AllocateNonElement`. Creating a document alone therefore has no dependency
on the HTML element constructors.

`AllocateElement` selects the class by namespace and local name. It binds
element-specific state after insertion, including form validity, frame
loading and the parsed media query of an HTML source element. Ordinary
clones and SVG use instances enter through `AllocateClone` and follow the
same construction rules as new nodes. A clone retains its own element state.

### Optional state and ownership

`Supplementable<Host>` checks at compile time which services a host can
own. Nodes and documents share the same storage implementation. The first
service fits inline. Adding a second moves both references into a list
that can be reused after invalidation. A snapshot has its own membership
and shares the original owners. Removal releases the borrow before running
the service's destructor so it can safely consult the host.

The media element constructor installs its playback state on the element.
The document keeps a single flag for selecting media UA styles. A cloned
element receives its own state, and moving a node preserves its identity.

The root document's supplements hold the canvas paint owners and published
child records, the media source registry, and the picture-in-picture
controller state. Canvas snapshots iterate the registered owners directly.
Looking up a missing canvas owner or media source leaves the registry absent.
Each document in the arena, including secondary documents, owns its own
load delay counter. A lease keeps the same counter alive until release.

An element owns its image loader through a node supplement. Adoption keeps
the loader and releases the old document's load delay. Cloning creates a
separate loader for the new element.

SVG marker and filter region inputs are cached independently on first use.
Snapshots share immutable inputs and retain their values when the original
element invalidates a group. The root document creates its tree-scoped SVG
resource registry on first registration or invalidation. Looking up clients
or draining an empty queue leaves an absent registry unallocated.

## Node handles

Blink has one `Node` object (and its `Element` subclass), and every core,
input, editing and bindings class holds a `Node*` / `Member<Element>` to it.
Rechrom grew about a dozen per-engine handles for the same object, each with
its own conversions. The plan ("element is element") replaces them with the
one handle defined here, used by every engine and as the WebAPI IDL object.
`LayoutObject` and `ComputedStyle` stay separate objects reached from the
node, as in Blink. The goal is fewer concepts: a handle is deleted, never
wrapped or moved.

### Contract (`style_contracts/src/node_handle.rs`)

```rust
// Blink Node* (node.h). Copy + Eq + Hash; compares like a pointer.
pub struct dom::Node { arena_id, node_id }      // fields pub(crate)
impl Node {
    fn Id(self) -> u64                 // DOMNode::Id, stable, never reused
    fn ArenaId(self) -> u64            // owner: the Document arena
    fn Identity(self) -> u128          // (arena, id) as one key
    fn Index(self, &PersistentDocument) -> Option<usize> // live lookup
    fn IsElementNode(self, &PersistentDocument) -> bool  // node.h
    fn AsElement(self, &PersistentDocument) -> Option<Element> // DynamicTo<Element>
}
// Blink Element* (element.h): a Node checked to be an element.
pub struct dom::Element(Node);                  // Copy + Eq + Hash
impl Element { fn AsNode, Id, ArenaId, Identity, Index }
impl From<Element> for Node
impl PersistentDocument {
    fn ArenaId(&self) -> u64
    fn NodeHandle(&self, index) -> Node          // existing
    fn ElementHandle(&self, index) -> Option<Element>
    fn RootHandle / NodeDocumentHandle -> Node   // existing
}
```

- The owner is the arena id (`NEXT_ARENA_ID`, process-unique), the same key
  `DOMOwnerHandle`, the hit-test `Node::identity` and the event-target
  registry already use to tell Documents apart. It is a value, so the
  handle stays `Copy + Eq + Hash` and needs no `Rc` comparison. When the
  `DOM` owner swaps in a new document, old handles stop resolving
  (`Index` returns None), as a node of a detached Document would.
- The handle carries no data. Every fact (type, attributes, style,
  LayoutObject) is read from the live owner after `Index`.
- `dom::Node` is the former `DOMOwnerHandle` (same fields, same equality);
  `persistent_document::DOMOwnerHandle` is now a re-export alias and goes
  once its users are migrated.
- The old plain-data `dom::Element` struct (later `dom::ProjectedElement`)
  is deleted (see "Copies to delete").

### Inventory

Counts are textual occurrences (`grep -o`) at 107e2f9f, per crate; they
include imports and comments and are meant for sizing, not exactness.

#### Identity values (the handle in disguise)

| Handle | Defined | Carries | Uses | Replacement |
|---|---|---|---|---|
| `DOMOwnerHandle` | `dom/dom_node/src/persistent_document.rs` (now alias of `dom::Node`) | arena id + node id | 250 in 63 files: dom 150, browser 33, interaction_event_dispatch 10, interaction_default 10, webapi_events 9, style 8, document_loader 7, interaction 7, html 4, loader 3. R2-C3: none left in `crates/script/webapi` or Interaction's `EventListenerInterest` | `dom::Node` (rename only) |
| bare `u64` node id + arena lookup | `PersistentDocument::FindNodeById` (`persistent_document.rs` ~9725) | node id only; arena implied by whichever owner the caller holds | `FindNodeById` 602 in 188 files: dom 166, browser 86, interaction_editing 74, interaction_default 61, interaction_focus 43, webapi_dom 38, interaction 24, webapi_html 20, style 19, webapi 16 | `dom::Node` / `Element` + `Index(&doc)` at engine boundaries; arena-internal code keeps `usize` indices |
| `NodeHandle(index)` / `RootHandle()` / `NodeDocumentHandle(index)` | `persistent_document.rs` | produce `DOMOwnerHandle` | 91 / 260 / 30 (browser 71 `RootHandle`, interaction_editing 47, dom 43, style 19, interaction_event_dispatch 14, html 13) | stay; return `dom::Node` |
| `TargetIdentity { owner: DOMOwnerHandle, id }` | `interaction_event_dispatch/src/core/dom/events/node_event_targets.rs:39` | document root handle + node id (0 = Window) | 14, 1 file | `dom::Node` (window keyed separately) |
| `HostObjectId = u64` | `javascript/src/javascript_runtime.rs:9` | for nodes: the bare DOM node id; for other objects: a `WrapperStore` id | 445 in 58 files: webapi 166, webapi_events 87, javascript 65, webapi_webgl 29, webapi_dom 27, webapi_html 24, webapi_css 20 | node wrappers keyed by `dom::Node`; doors take `dom::Node` / `dom::Element`. R2-C3: done for `UpdateStyleForNode`, `ReadElementGeometry`, `ReadUsedMetric`, `WriteElementScroll`, `ReadInnerText`, `ObserverTargets` and `read_document_focus` (the areas unwrap once: `webapi_dom::geometry::ElementFor`, observers `NativeNode` / `NativeElement`); still wrapper ids: `AnimationHost::UpdateStyle`, the HTML focus / click / form / FormData doors, `TextControlSelectionHost`, `FramePropertyGetter`, `CloseWatcherHost`, `ViewportScrollState::target_node_id`, `resolve_event_target` |
| `layout::input::Node::InputId()` / `InputHitTestNodeOwner()` | `layout_base/src/internal/layout_node_metadata.rs:134` (`hit_test_node_owner_`) | the DOM node id a LayoutObject stands for | `InputId(` 147 (layout_base 112, browser 24, hit_testing 5); `InputHitTestNodeOwner` 5 | `LayoutObject::GetNode() -> Option<dom::Node>` (later round; layout's node metadata itself is not a DOM handle) |
| observer target `fn NodeId(&self) -> u64` | `webapi/intersection_observer/src/observer.rs:12`, `webapi/resize_observer/src/lib.rs:53` | node id | 2 traits, 4 impls (browser `local_frame_intersection.rs`) | `fn Target(&self) -> dom::Element` |

#### Per-engine node objects

| Handle | Defined | Carries | Uses | Replacement |
|---|---|---|---|---|
| `interaction_focus::core::dom::element::Element` (alias `FocusElementRef`) | `interaction_focus/src/core/dom/element.rs:31`, alias `core/page/focus_controller.rs:84` | `Rc<Document>` (DOM owner + host) + node id; equality by `Rc::ptr_eq` | 24 code lines in interaction_focus; `FocusElementRef` 30 (browser, interaction, interaction_focus) | `dom::Element`; the focus methods become free functions / `DocumentFocus` methods taking the element |
| `FocusElementIdentity` | `interaction_focus/src/core/dom/document_focus.rs:110` | node id + `DOMOwner` + interaction state `Rc` | 33, 1 crate | `dom::Element` (state stays on `DocumentFocus`) |
| `DOMOwner` / `InteractionDocument` = `Rc<RefCell<DOM>>` | 5 aliases: `interaction_focus/.../document.rs:28`, `default_actions/interaction_default/src/default_actions_unit.rs:54`, `interaction_editing/.../editing_owners.rs:16`, `interaction_event_dispatch/.../node_event_targets.rs:36`, `hit_testing/interaction_hit_testing_core/src/core/dom/node.rs:32` | the live owner | `InteractionDocument` 232 (interaction 105, editing 54, browser 33, default 20, hit_testing 9, event_dispatch 9); `DOMOwner` 42 | not a node handle: the live owner stays, one alias (not five) |
| `interaction_hit_testing::core::dom::node::Node` (+ `NodeRef = Rc<Node>`) | `hit_testing/interaction_hit_testing_core/src/core/dom/node.rs:113`, `:34` | owner `Rc`, node id, u128 identity, optional `Persistent<layout::input::Node>`, `Rc<NodeContext>` | `NodeRef` 304 (hit_testing 132, event_handling 104, interaction 64, browser 4); built by `Node::ForNative` / `Node::ForId` | `dom::Node`; the LayoutObject is reached through layout, the context passed by the caller |
| `interaction_hit_testing::...::ElementRef<'a>` / `DocumentRef<'a>` | `node.rs:412`, `:658` | borrowed `&Node` | 6 / 6 | `dom::Element` / the owner |
| `interaction_event_dispatch::core::dom::node::Node` | `interaction_event_dispatch/src/core/dom/node.rs:14` | unit struct: namespace for Node's dispatch statics | 4 imports | free functions over `EventTargetRef` (no type) |
| `interaction_default::core::dom::node::Node` + `NodeDefaultEnvironment` | `default_actions/interaction_default/src/core/dom/node.rs:47` | `Rc<dyn NodeDefaultEnvironment>` port (the node's frame, layout, event leaves) | 3 | `dom::Node` plus the frame services already passed to the default-event unit |
| element ports in interaction_default | `LabelNode` (`html_label_element.rs:36`, 23), `ClickableControlNode` (`core/dom/element.rs:148`, 13), `SelectElement` (10), `SearchShadowElement` (9), `TextControlInnerElement` (7), `SearchInputElement` (3), `EmailInputElement` (3) | trait objects over the live DOM | ~68 | `dom::Element` + `PersistentDocument` reads |
| ports in other interaction crates | `CursorNode` / `CursorInputElement` (`event_handler_cursor.rs:300/311`, 21 / 4), `ScrollNode` (`scroll_manager.rs:80`, 32 in interaction*), `SelectionStartNode` (`node_hit_test.rs:24`, 10), `CompositionNode` (`input_method_controller.rs:62`, 4) | trait objects over one node | ~71 | `dom::Node` / `dom::Element` |
| `EventTargetRef = Rc<dyn EventTarget>` | `interaction_event_dispatch/src/core/dom/events/event.rs:39` (trait `:145`, `fn NodeId() -> Option<u64>`) | Window or node target; identity by `Rc` pointer through `DomEventTargets` | 1290 in 121 files (event_handling 504, event_dispatch 313, default 154, interaction 135, editing 118, scrolling 24, browser 14, webapi_events 9, focus 9) | stays as Blink's `EventTarget` (Node is an EventTarget, Window is not a Node); its node targets become `dom::Node` so the node conversions go |

#### Conversions to delete

| Conversion | Where | Uses |
|---|---|---|
| `EventTargetForNode(&NodeRef)` / `NodeForEventTarget(&EventTargetRef)` | trait `event_handling/interaction_input_frame/src/core/input/event_handler.rs`; impls `interaction/src/event_dispatch_unit/dispatcher.rs:2066/2075`, `.../event_handler_binding/manager_dispatch.rs:74/77` | 29 / 13 |
| `TargetNodeId` (target → u64) | `node_event_targets.rs:189`, `interaction_default/.../default_event.rs:63` | 44 in 23 files |
| `DomEventTargets::ResolveTarget(u64)` / `Target(owner, id)` | `node_event_targets.rs` | 69 in 31 files |
| `DOMNodeId()` (hit-test node → u64) | interaction_hit_testing `Node` | 39 |
| `EventHandlerNodeForId(u64)` / hit-test `Node::ForId` / `Node::ForNative` | interaction, interaction_hit_testing | 3 / 2 / 4 |
| `DocumentOwner()` pointer comparisons between handles | interaction*, focus | 41 |
| `.NodeId()` on focus elements / identities / event targets | interaction_default 12, editing 10, browser 9, focus 7, webapi_events 6 | 53 |
| `FindNodeById(host_id)` treating a `HostObjectId` as a node | webapi, webapi_dom, webapi_html | ~75 |

#### Copies to delete

Done (R1, B5): the owned element copy `dom::ProjectedElement` (with
`dom::Child`), its `project_resource_element` builder, the synthetic
computed-style attributes it encoded for the SVG clip-path/mask resource
graph to parse back, the `ResourceElements` projection cache and the
`LayoutNodeView` trait are deleted. `layout_mapping/svg_clip_path_graph.rs`
reads the live `DOMNode` attributes and its stored `ComputedStyle` in place,
as `LayoutSVGResourceClipper` / `LayoutSVGResourceMasker` read `Element` +
`LayoutObject::StyleRef()`; the layout tree builder helpers take `&DOMNode`.

### Migration order

1. **dom** (this round): `dom::Node` / `dom::Element` exist;
   `DOMOwnerHandle` is an alias. Next: rename the 150 in-crate uses and
   make `NodeHandle` / `RootHandle` / `NodeDocumentHandle` /
   `OwnerDocumentNode` return `dom::Node` by name. `ProjectedElement` is
   deleted (B5).
2. **Event dispatch / EventTarget**: `DomEventTargets` keys node targets by
   `dom::Node` (drop `TargetIdentity`), `EventTarget::NodeId` returns
   `Option<dom::Node>`, delete `TargetNodeId`, `EventTargetForNode`,
   `NodeForEventTarget`; replace the unit `Node` namespace with functions.
   Done in R1/B1: `EventTarget::ToNode() -> Option<dom::Node>`,
   `DomEventTargets::Target(dom::Node)`, event paths hold `dom::Node`;
   `TargetIdentity`, `TargetNodeId`, `TargetFromBorrowedDocument`,
   `OwnerDocumentHandle` and the `EventTargetResolver` trait are gone. The
   `u64` seams left for later rounds are `ResolveTarget(u64)` and
   `HostTargetId(&EventTargetRef)`; `EventTargetForNode` /
   `NodeForEventTarget` stay as the seam to the hit-testing `NodeRef` (B2).
3. **Focus, hit testing, default actions**: `FocusElementRef`,
   `FocusElementIdentity`, hit-test `Node` / `NodeRef` / `ElementRef`,
   `interaction_default::Node` and the element ports become `dom::Node` /
   `dom::Element` plus `&PersistentDocument` reads; merge the five
   `Rc<RefCell<DOM>>` aliases into one; `HitTestResult` holds `dom::Node`
   and reaches the LayoutObject through layout.
4. **Editing and selection**: `SelectionStartNode`, `CompositionNode`,
   `CursorNode`, `ScrollNode` and the editing `u64` node ids
   (`InteractionDocument` + id pairs) become `dom::Node`; `DOMBoundaryPoint`
   keeps its node as `dom::Node`.
5. **WebAPI**: node wrappers are keyed by `dom::Node` (the IDL object for
   Node/Element); `HostObjectId` stays only for non-node wrappers; the
   doors and observer targets take `dom::Node` / `dom::Element`.
   Done in R2-C3: `DOMOwnerHandle` is gone from WebAPI;
   `NativeTargetId` became `webapi_events::bound_events::ToV8Identity`,
   the one EventTarget-to-wrapper mapping (`to_v8_traits.h`, shared with
   composedPath); the layout lifecycle doors, `ObserverTargets` and the
   document-focus door take `dom::Node` / `dom::Element`. A node
   wrapper's `HostObjectId` is still its node id in the Window's arena,
   so the unwrap (`FindNodeById(id)` then `NodeHandle` / `ElementHandle`)
   stays at each binding entry (87 `FindNodeById` in `crates/script/webapi`)
   until the runtime keys node wrappers by `dom::Node`.
6. **Layout / browser**: `LayoutObject::GetNode()` returns `dom::Node`
   instead of the `InputId` u64; browser call sites follow each engine.
