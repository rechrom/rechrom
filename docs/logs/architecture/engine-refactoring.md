# How do we refactor an engine into replaceable subsystems?

**Give each level a small base that does real work.** To its parent, the
subsystem is one `IXxxEngine`. Inside, `XxxEngine` owns the decisions that
coordinate its children and accepts their instances through interfaces.
Apply the same design inside a child when it has independent choices of
its own. Stop at a cohesive concrete algorithm.

At `675f8f86`, Rechrom can replace a single quad walk, the entire render
pass calculation, or the draw engine that uses it. The compositor base
still assembles a host and starts scheduling. Its isolated Wasm probe
was 112,174 bytes. The full default probe shrank by only 6,664 bytes.
**Replaceability and shipped size need separate evidence.**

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
4. **Prove the replacement.** Inject an observable implementation through
   the public constructor. Drive it from the real parent. Check results,
   ordering, identity and release. Update the affected rows with evidence.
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

### Example target for Layerize

Read each indentation as one level of ownership. The two entries under
`shared/` are dependencies, outside the tree of selected engines.

```text
crates/layerize/
├── layerize/                          LayerizeEngine
├── main_paint/
│   ├── layerize_paint/                MainPaintEngine
│   ├── layerize_picture_recording/     IPictureRecordingEngine
│   └── layerize_scrollbar_raster/      IScrollbarRasterEngine
├── main_layer_tree_host/
│   ├── layerize_host/                 MainLayerTreeHostEngine
│   ├── layerize_layer_update/          ILayerUpdateEngine
│   └── layerize_commit_preparation/    ICommitPreparationEngine
├── paint_artifact_compositor/
│   └── layerize_compositing/           PaintArtifactCompositorEngine
└── shared/
    ├── layerize_layer_tree/            Resident cc layer and tree state
    └── layerize_commit/                Proxy messages and protected lease
```

For example, `MainPaintEngine::new(pictures, scrollbars)` binds the two
selected backends to one paint service owner. The next constructor,
`LayerizeEngine::new(paint, host, compositor)`, takes the assembled paint
engine. It binds services before attaching the host and lends the host's
layer context to PAC. The browser assembles the family engines through
their public entry points. A product can select a different recorder
through the family exports without importing its leaf package.

The same rule applies inside PAC. Follow `IPropertyTreeEngine` →
`IClipSynthesisEngine` → `IClipMaskEngine` into
`property_tree/clip_synthesis/clip_mask.rs`. Each parent owns the decisions
that coordinate its children. Chromium source paths and line references
still identify the implementation being translated.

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

### Audit existing engines

| Family | Start at | First ownership check |
| --- | --- | --- |
| Compositor | [CompositorEngine](../../../crates/compositor/compositor/src/engine.rs) | Follow host, draw and tile assembly into their nested children. Keep shared cc values below both threads. |
| Layout | [LayoutEngine](../../../crates/layout/layout/src/engine.rs) | Trace registry construction to the algorithm packages. Keep traversal and shared geometry with their owners. |
| Interaction | [InteractionEngine](../../../crates/interaction/interaction/src/engine.rs) | Follow the component constructor into input, focus, dispatch and editing. Check for direct calls across sibling implementations. |

These are review targets. Mark a row green only after checking the
current package graph and observing the selected implementation at work.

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

Use `new(...)` for the chosen **instances**. Let `Default` assemble the
normal set through the same path. Keep a required child replaceable. Use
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

Show the table **before editing, after each meaningful cut and at handoff**.
Keep row names stable. During a long refactor show changed rows frequently,
then roll them back into the full table. Give every yellow or red row a
specific next check. Reopen a green row when a bypass appears.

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
Show the ownership tree and a traffic-light table before editing.
Choose one coupled boundary. Preserve the local base's real assembly,
default behavior, object identity and teardown order. Inject instances.
Prove replacement through the real caller, including a second update.
Refresh the table after each cut. Link each green claim to evidence.
Compare the base, smallest working composition and all defaults in bytes.
End with the full table, open risks and the next boundary worth changing.
```
