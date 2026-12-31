# How do we refactor an engine into replaceable subsystems?

**Treat every package as a product.** Start with its caller. Describe in
one sentence what that caller can do with the package. Give it a clear
name, a small public API and a working example. Verify the promised
behavior through that API. This applies to internal packages too. Their
customers are the other packages that depend on them.

**Nest products through [package dependencies](#nest-engines-through-package-dependencies).
Keep the files inside each package flat.** A parent combines smaller
products into a capability that its own caller can use as a unit.

**Give each level a small base that does real work.** To its parent, the
subsystem is one `IXxxEngine`. Inside, `XxxEngine` owns the decisions that
coordinate its children and accepts their instances through interfaces.
Apply the same design inside a child when it has independent choices of
its own. Stop at a cohesive concrete algorithm.

**Design each crate like a small, polished JavaScript package.** A reader
should be able to tell what it owns from the directory tree, discover its
public API in `lib.rs` and find a responsibility by its filename. Apply
this [package design standard](#prefer-short-names-and-flat-rust-packages)
when drawing the engine tree and when reviewing the finished change.

At `675f8f86`, Rechrom can replace a single quad walk, the entire render
pass calculation, or the draw engine that uses it. The compositor base
still assembles a host and starts scheduling. Its isolated Wasm probe
was 112,174 bytes. The full default probe shrank by only 6,664 bytes.
**Replaceability and shipped size need separate evidence.**

## The assembly contract

**Prefer one `new(...)` per base wherever children can vary independently.**
Draw the ownership tree before moving files. At each branch, ask what a
caller should be able to replace and how long that choice should live.
Use the following defaults as far down the tree as those choices go.

1. **Build from the leaves up.** The embedding may choose all the concrete
   implementations in one place. A base normally receives its direct
   children as live instances and stores them for their intended lifetime.
   Pass the assembled base to its parent through its interface. Aim to
   replace a grandchild without changing the grandparent's workflow or API.
2. **Call the selected instances through their interfaces.** The local base
   owns the order, borrowed inputs, skip decisions, failure recovery and
   teardown. Fast paths and retries use the same selected instances. Keep
   default selection in assembly. Prefer routing `Default` through `new(...)`.
   A stateless leaf can be a unit value. Shared data and private helpers
   need no engine constructor.
3. **Trace the direction of each call.** A parent calls a child through a
   trait object or a generic trait bound. The nearest common parent routes
   work between siblings. For feedback, return a value or use a narrow
   output interface that the caller supplies. Keep each engine's internal
   state private and follow the [data-flow rules](../../../AGENTS.md#16-data-flow-rules)
   in both directions.

**Adapt the pattern to the actual lifetime.** For example, a display keeps
its window renderer across frames. To isolate thumbnail storage, the
[embedding](../../../crates/browser/browser/src/display_engines.rs) supplies
`create_copy_renderer` once. The [thumbnail path](../../../crates/browser/browser_app/src/display/tab_frames.rs)
calls it for each copy. The embedding still chooses the implementation.

When departing from the default, briefly explain why the design fits,
who controls the choice and how to verify it. If an intended replacement
is still blocked, record that gap in the status table.

### Trace three levels of renderer assembly

The [browser display](../../../crates/browser/browser/src/display_engines.rs)
chooses the defaults. Read the table from the bottom up for construction
and from the top down for execution.

| Base and constructor | Direct children | Decisions the base keeps |
| --- | --- | --- |
| [`RendererEngine::new`](../../../crates/renderer/renderer/src/engine.rs) | `IOcclusionEngine`, `IDirectRendererEngine<T>` | Validate the target before culling, then draw the same aggregate |
| [`DirectRendererEngine::new`](../../../crates/renderer/direct/direct_renderer/src/engine.rs) | `B: RendererBackend`, `IRenderPassPlanningEngine`, `IQuadOrderEngine` | Decide which passes need backings, when to skip and when to abort |
| [`SoftwareRenderer::new`](../../../crates/renderer/software/software_renderer/src/engine.rs) | `IPicturePlaybackEngine`, `IRenderPassFilterEngine`, `IVideoSamplingEngine` | Bind the target, flush the draw queue and invalidate retained pixels on failure |

During a draw, the direct renderer lends the quad walk a
[`QuadSink`](../../../crates/renderer/render_contracts/src/engines.rs).
The walk emits indices and optional fragments. The direct renderer's
closure applies the scissor and calls the selected backend. The walk
needs no reference to the backend or the direct renderer.

**Verify each level from the real caller.** Follow a constructor argument
to its stored field, then to a production call and an observable result.
The [display tests](../../../crates/browser/browser/src/display_engines/tests.rs)
replace the planner for a 4 × 2 pass and observe its 8 × 4 backing during
both retention and filtering. A filter failure triggers cache cleanup.
The retry uses the same Picture list and the next submission exercises a
backdrop filter. This checks that the supplied instances control execution
across levels and updates.

### Worked example — inject the widget's children

This reduced example shows the two-child design. The constructor call is
the dependency map. A box owns an instance and the trait defines the
operations the parent can use.

```rust
let handling = EventHandlingEngine::new(
    Box::new(PointerInputEngine),
    Box::new(MouseInputEngine),
);
```

The corresponding parent stores exactly those choices.

```rust
pub struct EventHandlingEngine {
    pointer: Box<dyn IPointerInputEngine>,
    mouse: Box<dyn IMouseInputEngine>,
}

impl EventHandlingEngine {
    pub fn new(
        pointer: Box<dyn IPointerInputEngine>,
        mouse: Box<dyn IMouseInputEngine>,
    ) -> Self {
        Self { pointer, mouse }
    }
}
```

Pass the assembled `handling` to the next parent as a
`Box<dyn IEventHandlingEngine>`. Only the local assembly needs to know how
many children it has. For example, extending the design to four children
changes the local constructor and its callers while the outer interface stays
the same. Here the caller supplies its own `mouse: Box<dyn IMouseInputEngine>`.

```rust
let handling = EventHandlingEngine::new(
    Box::new(PointerInputEngine),
    mouse,
    Box::new(KeyboardInputEngine),
    Box::new(GestureInputEngine),
);
let interaction = InteractionEngine::new(InteractionComponents {
    handling: Some(Box::new(handling)),
    ..InteractionComponents::default()
});
```

The examples illustrate successive designs. Each revision has **one**
constructor. A large set of named slots may travel in one typed value such
as `InteractionComponents`. Each slot still carries a live implementation.
`Default` chooses the full set and calls the same constructor. Avoid chains
of `with_*` calls, preset constructors, type selectors, factories or
registries that let a parent secretly choose a child's implementation.
Keep a registry when registration itself is the algorithm's responsibility.
Use `Rc<dyn …>` only when multiple owners need the same instance. Borrow
inputs for the call and move ownership when the consumer retains a value.

### Map each constructor slot to a package

The four-child example gives the following target layout. Read a row
across to find the interface, the concrete owner and its home.

| Parent slot | Interface | Default implementation | Path below `crates/interaction/` |
| --- | --- | --- | --- |
| Page interaction | `IInteractionEngine` | `InteractionEngine` | `interaction/` |
| └─ handling | `IEventHandlingEngine` | `EventHandlingEngine` | `event_handling/interaction_event_handling/` |
| 　 ├─ pointer | `IPointerInputEngine` | `PointerInputEngine` | `event_handling/interaction_pointer_input/` |
| 　 ├─ mouse | `IMouseInputEngine` | `MouseInputEngine` | `event_handling/interaction_mouse_input/` |
| 　 ├─ keyboard | `IKeyboardInputEngine` | `KeyboardInputEngine` | `event_handling/interaction_keyboard_input/` |
| 　 └─ gesture | `IGestureInputEngine` | `GestureInputEngine` | `event_handling/interaction_gesture_input/` |

- **Layer.** The parent owns coordination. A mouse move needs one view
  transform for its samples. The selected mouse engine owns delivery and
  the decision to send a context menu after a button event.
- **Package.** The family crate depends on the event-handling branch root.
  That root depends on its four direct child crates and exposes their
  public contracts. External callers use those exports. Check Cargo edges
  for a parent importing grandchildren or a leaf importing its parent.
- **Module.** Inside a crate, group modules by the state and behavior they
  own. Keep private algorithms there. When a module gains independently
  selected children, repeat the branch pattern with its own directory,
  main crate, child crates and `new(...)`. Rename, split or merge packages
  to keep this mapping accurate.

**Review the real call.** Substitute a mouse engine that forwards the move
to the original DOM target and changes the event result. Observe both at
the Page. Follow queued input, reentry and cleanup as well. A parameter
that is accepted but bypassed on a fast path leaves the row open. A crate
move alone proves only the new location.

## How to run a refactor

1. **Trace one real operation.** Start at the caller. Follow initialization,
   a normal update, a fast path and shutdown. Find who creates, mutates,
   borrows and finally releases each resident object. Compare those points
   with the [pinned Chromium revision](../../../AGENTS.md#4-build). Record
   file and line references for the behavior being moved.
2. **Publish the first status table.** Start with the
   [assembly tree](#map-the-assembly-tree-to-directories). Group rows by owner. Mark the first
   hard-coded dependency that prevents replacing a whole subsystem as P0.
   Prioritize the next row by measured cost or an actual coupling problem.
3. **Cut one boundary through to execution.** Change construction, stored
   state, normal and incremental calls, error handling and teardown together.
   Check for bypasses in callbacks, retries, caches and default constructors.
   Keep the default composition working throughout.
4. **Prove the replacement you claim.** Where both a branch and a nested
   child are replaceable, exercise them independently through the public
   API. Check results, ordering, identity and release from the real caller.
   Update the affected rows with [execution evidence](#trace-three-levels-of-renderer-assembly).
5. **Measure and hand off.** Compare equivalent builds and list the unresolved
   edges. Refresh the full table before a handoff or when asked for the big
   picture. Pick the next cut from the remaining red and yellow rows.

Use the [data-flow rules](../../../AGENTS.md#16-data-flow-rules) and
[crate boundaries](../../../AGENTS.md#17-crate-boundary-rules) throughout.
Batch checks at the end of a coherent change. Updating the table does not
require a build.

## Map the assembly tree to directories

**Draw the `I…Engine` tree first. Use it as the directory map.** Trace the
actual constructor calls from the product down to each selected instance.
Each directory can have a main crate that assembles its direct children
and exposes the resulting engine to its parent. Repeat at any depth.
A leaf crate implements one cohesive capability. Use the same shape for a
subtree of Rust modules when the algorithms share private state and cannot
form independent packages yet.

A typical family starts with a main crate and roughly one package per
second-level engine. When a child grows its own independently assembled
subsystems, turn that branch into a directory with its own main crate and
children. A path can be `family/branch/subbranch/leaf_package`. A grouping
directory needs no manifest of its own. Shared data and protocols belong
at the lowest common dependency of their consumers.

### Nest engines through package dependencies

**Put the hierarchy in the dependencies between packages.** Group related
packages in directories. Give each package its own `Cargo.toml` and a
short, readable `src/lib.rs`. The manifest shows which packages it uses.
The constructor shows which instances it owns. A reader can follow a
branch by opening the next package without descending through layers of
private modules.

For example, the [Loader](../../../crates/loader/README.md#package-composition)
builds a frame loader from smaller products. These are selected direct
Cargo dependencies in the default assembly.

```text
page
├── frame
│   ├── load_loop
│   ├── document_loader
│   └── document_parser
│       ├── html
│       │   └── tokenizer
│       └── xml_parser
├── fetcher
└── decoder
```

The runtime ownership tree can go deeper than the concrete package
dependencies. For example, `frame` chooses the default document loader
and passes it to `load_loop` as a `Box<dyn IDocumentLoaderEngine>`.
The loop depends on the interface in `document_state`. A caller can
therefore replace the document loader without pulling the default
implementation into the loop.

At review time, pick a package and name its caller, the operation it
offers and the result the caller observes. Trace the dependency in
`Cargo.toml`, the public entry in `lib.rs` and the call that exercises it.
For a contract package, show how a consumer can implement the interface
without depending on its default provider.

### Prefer short names and flat Rust packages

**Give every package the clarity of a standalone open-source library.**
Name directories after domains, packages after recognizable concepts
and files after the responsibilities they contain. Express hierarchy
through directories and composition. Read the whole path and drop words
that only repeat the surrounding context.

The example below shows the [frame package](../../../crates/loader/frame/src/lib.rs)
beside the same design expressed in JavaScript.

```text
JavaScript                 Rust
loader/frame/              loader/frame/
├── package.json           ├── Cargo.toml
├── index.js               └── src/
├── loader.js                  ├── lib.rs
├── navigation.js              ├── loader.rs
└── attachment.js              ├── navigation.rs
                               └── attachment.rs
```

Treat `lib.rs` like `index.js`. Show the public API and how the pieces
fit together. In this example, `lib.rs` exports `FrameAttachmentEngine`
from `attachment.rs` and `ChildFrameNavigation` from `navigation.rs`.
The type names stay precise at the call site. The filenames stay short
inside `frame/`.

**Avoid repeating the family name or adding `_base` by default.**
When clients need contracts without the default implementation, keep
that dependency boundary and name the package for what it provides.
For example, `frame_contracts` publishes `IFrameLoaderEngine` and
`IFrameAttachmentEngine` independently of `frame`.

Use lowercase `snake_case` for directory names, Cargo package names,
Rust module names and `.rs` file stems. Separate words with underscores.
Match the package directory to its Cargo name. Keep Rust types in
`UpperCamelCase`.

Prefer a **single word** for a Rust filename when the package or directory
already makes its meaning clear. This is a preference. Keep a descriptive
compound when it distinguishes siblings. For example, `entity_search.rs`
and `entity_table.rs` tell readers where to look for the lookup algorithm
and where to find its data.

Prefer one crate root (`src/lib.rs` for a library or `src/main.rs` for a
binary) and a few sibling `.rs` files directly in `src/`. Keep the engine
hierarchy visible in the package directories. If a package grows, look
for independently owned children to extract. Keep tightly coupled code
together and use judgment about the file count.

### Follow one constructor at a time

For a parent with two children, draw two sibling branches. If a child
assembles its own engines, repeat the pattern inside that branch. Follow
ownership even when the source directory in Chromium uses a different
grouping. Preserve the upstream path and line references in the code.

```text
family/
├── family/                 assembles A and B
├── a/
│   ├── a/                  assembles X and Y
│   ├── x/                  implements IXEngine
│   └── y/                  implements IYEngine
└── b/                      implements IBEngine
```

For example, `MainPaintEngine::new(pictures, scrollbars)` binds the two
backends to one service owner. `LayerizeEngine::new(paint, host, compositor)`
accepts that assembled engine and controls attachment order. The browser
can select a different recorder through the family exports without
importing a leaf crate. At each level ask who needs to know how the
children work together. That owner is the local composition root.

### Worked example with Style

**Label the directories, then follow the constructors.** [Style](../../../crates/style/README.md)
has 20 engine packages and nine shared packages. The tree marks grouping directories with 📁 and Cargo
packages with 📦. Each package has its own `Cargo.toml` and an entry in
the [workspace](../../../Cargo.toml). The right column identifies the
engine interface or shared capability.

```text
📁 crates/style/
├── 📦 style/                        IStyleEngine
├── 📁 sheets/
│   ├── 📦 sheet_update/             IStyleSheetEngine
│   ├── 📦 active_sheets/            IActiveStyleSheetsEngine
│   └── 📦 rule_sync/                IRuleSetSynchronizationEngine
├── 📁 invalidation/
│   ├── 📦 invalidator/              IStyleInvalidationEngine
│   ├── 📦 traversal/                IInvalidationTraversalEngine
│   └── 📦 rule_changes/             IRuleSetInvalidationEngine
├── 📦 recalc/                       IStyleRecalcEngine
├── 📁 matching/
│   ├── 📦 matching/                 IStyleRuleMatchingEngine
│   ├── 📦 easy_selector/            IEasySelectorEngine
│   ├── 📦 selector_checking/        ISelectorCheckingEngine
│   └── 📦 selector_core/            Shared selector state and DOM queries
├── 📁 container/
│   ├── 📦 container_query/          IContainerQueryEngine
│   ├── 📦 container_selection/      IContainerSelectionEngine
│   └── 📦 container_evaluation/     IContainerEvaluationEngine
├── 📁 resolve/
│   ├── 📦 resolver/                 IStyleResolverEngine
│   ├── 📁 cascade/
│   │   ├── 📦 cascade/              IStyleCascadeEngine
│   │   ├── 📦 substitution/         IVariableSubstitutionEngine
│   │   └── 📦 interpolation/        IInterpolationApplicationEngine
│   ├── 📁 adjustment/
│   │   ├── 📦 adjuster/             IStyleAdjusterEngine
│   │   └── 📦 appearance/           IControlAppearanceEngine
│   ├── 📦 style_builder/            Shared property application
│   └── 📦 style_computed/           Shared computed style operations
├── 📦 style_model/                  Shared CSS values
├── 📦 style_parser/                 Shared CSS parsing
├── 📦 style_sheets/                 Shared rule indexes
├── 📦 style_invalidation/           Shared invalidation data
├── 📦 style_variables/              Shared custom properties
└── 📦 style_computed_declaration/   Shared computed property reads
```

**Which package owns the branch?** The two packages in `adjustment/` are
siblings on disk. Only [`adjuster`](../../../crates/style/resolve/adjustment/adjuster/Cargo.toml)
depends directly on `appearance`. To change how a checkbox looks, assemble
the branch from the leaf up through the [Style exports](../../../crates/style/style/src/lib.rs).

| Assembly step | Decision the base keeps |
| --- | --- |
| [`StyleAdjusterEngine::new(appearance)`](../../../crates/style/resolve/adjustment/adjuster/src/engine.rs) | Skip the appearance call when there is no concrete element or its appearance is `none`. Otherwise lend the leaf the current builder. |
| [`StyleResolverEngine::new(cascade, adjuster)`](../../../crates/style/resolve/resolver/src/engine.rs) | Decide which work a cache hit can skip. Run uncacheable adjustment on the current element even on a hit. |
| [`StyleEngine::new(owner, components)`](../../../crates/style/style/src/engine.rs) | Accept the assembled resolver in `components.resolver`. Reuse the selected services across documents and give each document fresh state. |

**Which dependencies need a slot?** The resolver depends on `matching`,
but the [document](../../../crates/style/style/src/engine/assembly.rs)
selects one matcher for resolution, invalidation and rule queries. Each
[resolution request](../../../crates/style/style/src/engine/resolve.rs)
borrows it. Giving the resolver a second matcher would let two paths
disagree about the same rule.

The same rule applies to [container queries](../../../crates/style/container/container_query/src/engine.rs).
The document selects a shared query engine for matching and the cascade.
`ContainerQueryEngine::new(selection, evaluation)` chooses its direct
children. The caller lends current styles and container observations per
request. The [Page test](../../../crates/browser/browser/src/page/layout_output_tests/style_branches.rs)
replaces the query branch and each leaf in separate runs.

**Where does the split stop?** Inside [`adjuster/src/`](../../../crates/style/resolve/adjustment/adjuster/src/),
`lib.rs` exports the API, `engine.rs` coordinates the two passes and
`rules.rs` holds concrete adjustment rules. Only the appearance algorithm
has its own constructor slot.

The same distinction explains two paths named `recalc`. The
[`recalc` package](../../../crates/style/recalc/src/engine.rs) lets the
caller choose which elements need work. The private
[`style/src/engine/recalc.rs`](../../../crates/style/style/src/engine/recalc.rs)
walks the document and commits each result in order. Keep that work with
the owner of the live state.

**Check the two claims separately.** [`style_three_doors`](../../../tools/crate_ladder/tests/ladder.rs)
checks the package list and rejects a direct dependency from `resolver`
to `appearance`. The [browser test](../../../crates/browser/browser/src/page/layout_output_tests/engine_lifecycle.rs)
`injected_engines_drive_updates_after_navigation` supplies `FixtureAppearance`.
In two successive documents it checks the checkbox's committed width
(23 px) and effective appearance (`none`). It also verifies that the
selected engines receive detach notifications for the previous document.

### Revise the package list when the design changes

1. Record the current and proposed **directory, crate, owning interface,
   constructor, resident state, direct dependencies and public caller**.
   Trace a real operation through both maps, including the return path.
2. **Keep, rename, split, merge, add or retire crates as needed.** Names,
   counts and package lists can change. Split independently selected
   engines that share a large parent implementation. Merge a forwarding-only
   package into its owner. Keep helpers together when they share one invariant.
3. Move executable behavior with its owner. Let each local main crate
   assemble its own direct children. Keep shared contracts below their
   consumers to avoid cycles. Expose the types needed for customization
   through the parent. Keep external consumers on the family facade.
4. Update workspace members, manifests, lockfiles, exports, examples,
   architecture inventories and dependency checks in the same change.
   Check every nested package, reject reverse edges and verify that a
   parent cannot silently reach past a child to its concrete defaults.
5. Rate **package ownership** and **runtime replacement** separately.
   Inspect Cargo edges and the production call path. A successful
   injection test alone says nothing about where the implementation
   lives. Measure linked bytes separately.

## The base owns the workflow

**Choose the boundary by responsibility before looking at bytes.** The
base must still organize the real operation when every child is replaced.
It owns the order, the data passed between siblings, the decisions that
skip work, the handling of failure and the lifetime of shared state. At
each level, keep these decisions with the smallest parent that can make
them. Let the child own its algorithm and the state needed to run it.

For example, Layerize binds paint services before creating a host and
lends that host's layer context to PAC. On update it prepares the input,
attaches the root when needed and advances the previous artifact only
after success. On shutdown it waits for the commit lease, destroys PAC
while the tree is live and then detaches the root. The host itself owns
the protected allocation. PAC decides whether to reuse layers, repaint
or rebuild. Those decisions stay with their owners across configurations.

A constructor that stores three engines and forwards the whole frame to
an injected coordinator has moved the base into that coordinator. Reject
that cut even if the linked module becomes smaller. Likewise, keep a
required operation in the normal path. An empty implementation, a
measurement-only path or an omitted callback cannot stand in for it.
If moving a responsibility back to its proper owner costs bytes, accept
the cost and report it. A size target never changes the architecture.

## Where a base ends

| Decision | Owner | A useful review question |
| --- | --- | --- |
| Select implementations | Embedding or parent assembly | Can a caller supply a different instance through one constructor? |
| Order work, enforce invariants, handle early exits | Local base | What must still happen with every child replaced? |
| Implement an algorithm and maintain its cache | Child engine | Can it change without editing its parent or siblings? |
| Share identity across phases | Original state owner | Does the next phase see the same tree, record or lease? |
| Report results | Narrow return value, task or upstream delegate | Can the receiver act without reaching back into the sender? |

Name a replaceable engine interface `IXxxEngine` and its default
implementation `XxxEngine`. Keep a child's dependencies in its own
constructor. A caller that accepts `IDrawEngine` never needs a separate
quad parameter just because one implementation uses quads.

Prefer `new(...)` for the chosen **instances** and let `Default` assemble
the normal set through the same path. Keep a required child replaceable. Use
`Option` only where absence has defined behavior. For example, a compositor
without input still draws and returns an unhandled gesture disposition.
Replacing a required viewport and omitting input are different operations.

Borrow a phase context for synchronous work. Move a unique owner or a
commit lease when responsibility changes. Share the existing `Rc` on one
sequence or a thread-safe `Arc` where identity must survive the call. Copy
small independent values or a snapshot when the protocol requires it.
Keep a borrow out of a reentrant client call. Never clone the whole tree
to make a trait signature convenient.

Keep sibling coordination in their nearest common base. A leaf should
not need a Page, its parent's concrete host or a registry of unrelated
services. Keep ordinary data types and local helpers concrete. For a
single-implementation trait, check the repository's allowed boundaries
and cite the upstream contract. A new trait per private function would
make the system harder to change.

## Worked example — replace the quad walk

**Verified at `675f8f86`.** Each arrow points from a parent to a selected
child. The diagram shows the draw branch only. Indentation denotes
composition, not time.

```text
CompositorEngine
  -> IDrawEngine = DrawEngine
       -> TreeDrawEngines (shared by the trees)
       -> IRenderPassEngine = RenderPassEngine
            -> ISurfacePassEngine       = SurfacePassEngine
            -> IQuadEngine              = QuadEngine or CountedQuads
            -> IRenderPassPruningEngine = RenderPassPruningEngine
```

[DrawEngine](../../../crates/compositor/compositor_trees/src/cc/trees/layer_tree_host_impl/prepare_to_draw/draw_preparation.rs)
prepares the frame. Its child
[RenderPassEngine](../../../crates/compositor/compositor_trees/src/cc/trees/layer_tree_host_impl/prepare_to_draw/render_pass_pipeline.rs)
is itself a base. It handles an empty tree, checks damage, coordinates
pass construction and decides how missing tiles affect the draw result.
The quad engine only appends quads for this walk. A no-damage frame can
finish before the quad engine runs.

This Rust example uses the public compositor interfaces. Only the test
wrapper knows about the counter. The caller keeps a handle to the same
counter and supplies the returned draw instance in the
[normal compositor constructor](../../../crates/browser/README.md).

```rust
use compositor::frame::{
    passes, DrawEngine, IDrawEngine, IQuadEngine, QuadContext, QuadEngine, RenderPassEngine,
    RenderPassPruningEngine, SurfacePassEngine, TreeDrawEngines,
};
use std::{cell::Cell, rc::Rc};

struct CountedQuads {
    calls: Rc<Cell<u32>>,
    inner: Box<dyn IQuadEngine>,
}

impl IQuadEngine for CountedQuads {
    fn AppendRenderPassQuads(
        &self,
        input: &mut QuadContext<'_, '_>,
        options: passes::QuadOptions,
    ) -> passes::QuadResult {
        self.calls.set(self.calls.get() + 1);
        self.inner.AppendRenderPassQuads(input, options)
    }
}

fn assemble_draw(quads: Box<dyn IQuadEngine>) -> Rc<dyn IDrawEngine> {
    let passes = RenderPassEngine::new(
        Box::new(SurfacePassEngine),
        quads,
        Box::new(RenderPassPruningEngine),
    );
    Rc::new(DrawEngine::new(
        Rc::new(TreeDrawEngines::default()),
        Box::new(passes),
    ))
}

fn observed_draw(calls: Rc<Cell<u32>>) -> Rc<dyn IDrawEngine> {
    assemble_draw(Box::new(CountedQuads {
        calls,
        inner: Box::new(QuadEngine),
    }))
}
```

Use `assemble_draw(Box::new(QuadEngine))` for the normal walk. For the
test, pass `observed_draw(calls.clone())`, paint a nonempty damaged frame
and assert the counter advanced **and** the pixels match. Change the
document and repaint retained content. A constructor count alone would
miss a fast path that silently creates its own default engine.

The [integration test](../../../crates/browser/browser/src/page/synchronous_presenter/present.rs)
`synchronous_display_uses_supplied_renderer_across_commits` goes further.
Its `PassStage` checks surface, quad and pruning order. Its `ObservedHost`
rejects the first attachment. The test then exercises a successful start,
duplicate start, repeated shutdown and reattachment with and without
input. It checks manager destruction, reuse across commits and pixels.

## What real assembly looks like

**Verified.** [CompositorEngine::Initialize](../../../crates/compositor/compositor/src/engine.rs)
owns the order below. The arrows denote execution order on the impl
sequence. The [assembly interfaces](../../../crates/compositor/compositor/src/frame/assembly.rs)
separate the selected host engine, a prepared host and the running proxy.

```text
Initialize -> attach mutator -> create host with selected engines
  failure -> recover exclusive engines -> detach mutator -> ready to retry
  success -> bind optional input -> derive settings -> start scheduler
          -> publish active proxy

Shutdown  -> stop scheduling -> release frame sink -> tear down reporting
          -> destroy host before scheduler -> recover engines for reuse
```

Chromium's [ProxyImpl constructor and destructor](https://github.com/chromium/chromium/blob/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/cc/trees/proxy_impl.cc#L141-L182)
establish the host and scheduler order. Rechrom binds its optional input
instance before scheduler startup. The base enables
`main_frame_before_commit_enabled` on the host's settings. The
[default proxy](../../../crates/compositor/compositor/src/runtime/engine_assembly.rs)
and [host](../../../crates/compositor/compositor/src/runtime/engine_core.rs)
coordinate shutdown while the scheduler can still serve host callbacks.

A useful test is to remove every default implementation from the assembly
site. Can the remaining base still attach supplied instances, decide when
work may start, route it and recover from failure? A wrapper that forwards
`Initialize` to an already assembled system leaves that work elsewhere.

## Keep a traffic-light table

**Send the full traffic-light table to the user regularly, without waiting
for a request.** Start with the whole engine before the first cut. Update
affected rows after each meaningful change. During longer work, publish
the full table again after a group of related cuts, before switching to a
different branch, and at handoff. Show it immediately when requested.
Keep stable row names and include unchanged siblings and open dependencies.

**Show the directory design with every full table.** Include the
[preferred layout](#prefer-short-names-and-flat-rust-packages), the current
on-disk layout and the target design side by side. Use actual Cargo names,
directories and Rust filenames for the branch being changed. Mark completed
moves, pending moves and any deliberate exceptions. A working injection
path alone gives no evidence that a package or file moved.

Show the package dependencies behind each changed branch. Identify who
selects the implementation, how the parent receives it, how long it lives
and which interface the parent calls. Show any feedback path and what the
child can send through it. Include the capability each package gives its
caller. Label grouping directories, engine packages, shared packages and private
modules as in the [Style example](#worked-example-with-style).

Use one row per responsibility, indented by ownership. Track runtime
injection, package ownership and real execution independently. Give each
yellow or red cell a concrete next check. Reopen a green cell if a bypass
appears. Record measured bytes separately or mark them unmeasured.

Example progress report for a hypothetical widget refactor

| Engine / child | Injected via `new` | Crate boundary | Real caller | Evidence or next check | Wasm |
| --- | --- | --- | --- | --- | --- |
| Event handling | 🟢 | 🟢 | 🟡 | Check queued input after document replacement | Unmeasured |
| ├─ Pointer | 🟢 | 🟢 | 🟢 | Injected policy consumed pen input and preserved touch delivery | Unmeasured |
| ├─ Mouse | 🟢 | 🟢 | 🟡 | Verify the move result and DOM target together | Unmeasured |
| ├─ Keyboard | 🔴 | 🔴 | 🔴 | Move the hard-coded key path behind the keyboard slot | Unmeasured |
| ├─ Gesture | 🟡 | 🟢 | 🟡 | Trace highlight and dispatch through one adjusted target | Unmeasured |
| └─ Input packet | ⚪ | ⚪ | ⚪ | The queue owns the packet and lends it for the call | Shared |

- 🟢 **Verified** — the stated contract works through the real caller, with
  a test or trace that can distinguish the injected implementation.
- 🟡 **Partial** — a seam exists, but some paths still bypass it or evidence
  is missing. Name the gap.
- 🔴 **Coupled** — a concrete dependency prevents the stated replacement.
- ⚪ **Shared by design** — data, protocol or a local helper has no independent
  replacement requirement. Explain why it stays.

### Example review at `675f8f86`

The status applies to one responsibility at a time. A green parent can
have red children. Record size separately as measured bytes or *unmeasured*.
A counting wrapper delegates to the default and therefore keeps its code
linked. Use a separate substitution to test whether the default drops out.

The Layerize rows below describe **proposed cuts**. The names of proposed
interfaces do not imply that those interfaces already exist.

| Parent / responsibility | Status | Evidence or remaining dependency | Next action |
| --- | --- | --- | --- |
| Compositor / host attachment | 🟢 Verified | `ObservedHost` checks rejection and instance identity on retry | Retain the restart regression test |
| Draw / render passes / quads | 🟢 Verified | `PassStage` observes ordered calls and the test checks pixels | Preserve early exits |
| Layerize / overall assembly | 🟡 Partial | [ILayerizeEngine](../../../crates/layerize/layerize/src/layerize_engine/lifecycle.rs) exists, but [CreateThreaded](../../../crates/layerize/layerize/src/runtime/main_host_params.rs) selects the concrete internals | Trace startup through the first commit |
| Layerize / main host | 🔴 Coupled | [WithPaintServices](../../../crates/layerize/layerize/src/layerize_engine.rs) constructs `LayerTreeHost` directly | P0 — inject the main host and verify the commit lease |
| Layerize / PaintArtifactCompositor (PAC) | 🔴 Coupled | The same owner stores a concrete PAC | P0 — replace PAC across full update, repaint and destruction |
| Layerize / paint artifact | ⚪ Shared by design | The previous artifact shares identity with the producer's immutable record | Preserve identity on a frame without repaint |

### Follow-up on the Layerize review

[LayerizeEngine::new](../../../crates/layerize/layerize/src/layerize_engine/lifecycle.rs)
takes three [engine instances](../../../crates/layerize/layerize/src/layerize_engine/assembly.rs).
The widget selects them once. On each attachment the paint engine binds
the cc values, then the host creates a fresh tree and lends a layer
context to the new PAC. See the
[browser assembly example](../../../crates/browser/README.md).

| Responsibility | Status | Evidence |
| --- | --- | --- |
| Attachment and main host | 🟢 Verified | [Host test](../../../crates/layerize/layerize/src/layerize_engine/assembly_tests.rs) changes the committed color, retries after rejected initialization, exercises completed and abandoned leases, and attaches again. |
| PAC lifecycle | 🟢 Verified | [Presenter test](../../../crates/browser/browser/src/page/synchronous_presenter/present.rs) observes one root request, previous artifact identity, repaint, scroll input and destruction with the root still attached. It checks pixels with and without compositor input. |
| Commit data | ⚪ Shared by design | The main host still supplies the cc tree used by `LayerContext` and `ProtectedCommitLease`. A custom host must preserve the allocation and wait for release. |
| Paint services | 🟢 Verified | [RebindPaint](../../../crates/layerize/layerize/src/layerize_engine/assembly_tests.rs) rejects the first initialization, binds an existing value owner on retry and checks pointer identity in ProxyImpl initialization, recording and the commit lease. |
| Layer pictures | 🟢 Separated | The picture layer resolves live offsets. The solid-color layer selects its background. Both send a borrowed source or a color to [IPictureRecordingEngine](../../../crates/layerize/layerize_layer_tree/src/runtime/paint/picture_recording.rs). |
| Scrollbar rasterization | 🟢 Separated | [PaintedScrollbarLayer](../../../crates/layerize/layerize_layer_tree/src/cc/layers/painted_scrollbar_layer.rs) decides when to rasterize and owns UI resource replacement. The delegate clears its repaint flags and the selected canvas returns the finished bitmap. |
| Shared Skia code | 🟡 Partial | Both default backends reach Skia. Replacing only one saves much less than replacing both. |

#### First measurement with two engines

The link probe compared the Layerize sources at `bd931e29` and after the
change against identical cached dependencies. It exported `create` and
`destroy` for a boxed `dyn ILayerizeEngine` on `wasm32-wasip1-threads`
(Rust 1.98.0, opt-level 1, 16 codegen units, LTO off). The map retained
all seven layerizer methods. Each default host or PAC implementation
disappeared when its engine was supplied externally. The probe excludes
the caller's implementation. The tests above exercised the native path.

| Layerize composition | Raw bytes | Brotli 11 on raw bytes |
| --- | ---: | ---: |
| Before, both defaults | 2,692,650 | 694,696 |
| After, both defaults | 2,694,144 | 695,179 |
| Default host, external PAC | 2,078,309 | 555,162 |
| External host, default PAC | 2,610,775 | 673,317 |
| External host and PAC | 1,921,191 | 517,545 |

This isolated module includes shared dependencies. With both engines
external, the link map attributes 1,152,523 code bytes to Skia and 17,469
to the `layerize` crate. Measuring the browser's incremental cost requires
a separate browser link.

#### Second measurement after injecting main paint

[IMainPaintEngine](../../../crates/layerize/layerize/src/layerize_engine/main_paint.rs)
owns setup and standalone record conversion. The current
`MainPaintEngine::BindPaintValues` lets an implementation supply the existing cc value owner. Both recorders
and the main layer services obtain that owner from the same platform.

Both sides of this comparison rebuilt the four Layerize crates with the
flags above. The cached Wasm dependencies predate the animated image
metadata argument from `6516b7c1`. The probe used the matching older
signature and call in both temporary source trees. Native tests used
the current sources. Compare rows within this table only.

| Layerize composition | Raw bytes | Brotli 11 on raw bytes |
| --- | ---: | ---: |
| Before, external host and PAC | 1,924,361 | 520,462 |
| After, external host and PAC, default paint | 1,924,357 | 520,074 |
| After, all three engines external | 312,979 | 94,871 |
| After, external host and PAC, shared cc values and default conversion | 672,271 | 201,831 |
| After, external paint engine, default host and PAC | 2,645,297 | 687,010 |
| After, shared cc values and default conversion, default host and PAC | 2,648,981 | 687,537 |
| Before, all defaults | 2,722,796 | 704,459 |
| After, all defaults | 2,722,982 | 705,506 |

The smallest probe retains all seven `ILayerizeEngine` methods and
excludes the supplied implementations. It contains 3,651 code bytes
attributed to Skia. Adding only the default host brings Skia to 5,797
bytes. Adding only the default PAC instead brings it to 1,182,502 bytes.
The default paint engine alone brings it to 1,152,523 bytes. These paths
share code. Removing either one by itself from the full assembly frees
only the code the other path can do without.

#### Keep the default host and PAC in the comparison

The third measurement isolates two children of
[MainPaintEngine](../../../crates/layerize/layerize/src/layerize_engine/main_paint.rs).
A call from PAC into a cc layer can retain the layer's virtual methods.
Here, `GetPicture` reached the recording canvas and the scrollbar update
reached a raster target. That explains why removing the default cc paint
value owner alone had little effect.

The parent still prepares the input and controls frame order. PAC still
chooses full update, repaint or reuse. The children implement picture
recording and drawing into a scaled bitmap. They receive neither a host
nor a callback that can run the rest of the frame. The scrollbar canvas
moves its pixel buffer into the UI bitmap on completion.

The table uses the second measurement's toolchain and dependency versions.
All rows retain the default host, default PAC and Blink record conversion.
The first five rows share an externally supplied cc value owner. An
external implementation contributes no bytes to these isolated link
measurements. All required operations still have a receiver.

| cc values | Picture recording | Scrollbar rasterization | Raw bytes | Brotli 11 |
| --- | --- | --- | ---: | ---: |
| Shared, before | Built in | Built in | 2,648,981 | 687,537 |
| Shared | External | External | 1,481,751 | 399,535 |
| Shared | Default | External | 2,596,427 | 674,063 |
| Shared | External | Default | 2,599,868 | 677,322 |
| Shared | Default | Default | 2,647,727 | 687,625 |
| Default, before | Built in | Built in | 2,722,982 | 705,506 |
| Default, after | Default | Default | 2,721,295 | 704,551 |

The map still contains all seven Layerize methods, `UpdateCompositor`,
`TryFastPathUpdate` and the layer picture entry points. With both children
external, the map attributes 133,478 code bytes to Skia. With both defaults,
it attributes 1,182,502. The all-default raw module shrank by 1,687 bytes.
Report that change separately from the difference between configurations.

## Measure the base and the system separately

**Observed.** Controlled impl-compositor probes compared `25a715d5` and
`675f8f86` with the same dependencies. Values are bytes for one linked
module per case. The target was `wasm32-wasip1-threads`, Rust 1.98.0,
`opt-level=1`, LTO off, 16 codegen units, panic abort and tail calls enabled.
The last two columns use `wasm-opt -Oz --strip-debug --strip-producers`,
then Brotli quality 11 on that optimized module.

| Composition | Earlier raw | Current raw | Raw change | Current -Oz | Current Brotli |
| --- | ---: | ---: | ---: | ---: | ---: |
| Inject host and 10 required engines | unavailable | 112,174 | — | 79,687 | 27,719 |
| Default host, inject 10 required engines | 1,367,470 | 1,361,318 | −6,152 | 1,117,787 | 318,055 |
| Default host and 10 required defaults | 2,572,746 | 2,566,580 | −6,166 | 2,167,398 | 618,224 |
| All defaults | 2,961,302 | 2,954,638 | −6,664 | 2,518,020 | 720,619 |

The first three cases omit six optional engines. Selecting the default
host added **1,249,144 raw bytes** to the current injection probe. This
difference includes transitive dependencies. It measures the cost of a
choice within one revision. The comparable all-default result across
revisions saved **6,664 raw bytes** and **173 Brotli bytes**. Neither
measurement establishes the size of the shipped browser.

For the next engine, repeat the following comparison.

1. Hold the toolchain, target, exports, compiler flags and workload fixed.
   Link the base against externally supplied instances. Keep the production
   constructor and callable interface alive. Check the link map for missing
   methods and unexpectedly retained defaults.
2. Add one implementation at a time, then link the smallest working
   configuration and all defaults. Compare like for like across revisions.
   Count shared libraries only by their incremental contribution. Individual
   deltas can overlap.
3. Verify execution separately. Here the probe exported `create`, `poll`
   and `destroy` plus runtime entry points. The link map retained all eight
   `IImplCompositorEngine` methods through the trait object. A separate Wasm
   run supplied the default host and exercised two attachment cycles.
   The smallest link alone cannot prove that initialization runs.
4. Report raw, optimized and compressed bytes, the tests actually run and
   any unmeasured cases. If a green row saves no bytes, inspect remaining
   references from defaults, callback tables, destructors and shared code
   before adding a build flag.

## Brief for the next agent

```text
Work on <engine> at <revision>. Trace <operation> in Rechrom and Chromium.
Draw the nested I…Engine tree. Map each slot to its default implementation,
assembly site, directory, crate, modules and resident state.
Send the full traffic-light table before editing. Pick a concrete coupling.
Prefer bottom-up injection via one new(...) per base with replaceable children.
Explain exceptions in terms of ownership, lifetime and caller choice.
Trace calls through stored interfaces and identify narrow feedback paths.
Keep sibling coordination, failure handling and teardown with the local base.
Preserve default behavior and object identity. Verify the replacements
you claim from the real caller, including a second update where applicable.
Report changed rows after each cut. Send the full table periodically,
before changing branches, on request and at handoff. Give evidence and gaps.
Compare the base, smallest working composition and all defaults in bytes.
Identify the next boundary worth changing.
```
