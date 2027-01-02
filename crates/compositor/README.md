# Compositor

## Main compositor

[`main_compositor`](main_compositor/src/lib.rs) implements the widget's
`ICompositorEngine` on the document sequence. `MainCompositor::new` takes a
live `ILayerizeEngine` and `IRasterEngine`. The [layer tree](main_compositor/src/tree.rs)
starts ProxyMain, applies visual properties and pushes the local root's
paint artifact. An external window posts ProxyImpl initialization through
the embedder's queue. An in-process presenter receives the same initialization
values directly.

The last successful layerization and the last successful synchronous commit
are separate. Each uses the recording's identity, revision and viewport.
Invalidation forgets the synchronous commit. A [snapshot](main_compositor/src/snapshot.rs)
submits one root picture to a [borrowed target](main_compositor/src/frame.rs)
without allocating a resident layer tree. The embedding owns window policy,
display services and callbacks for the current document.

## Impl compositor

This crate is the source-aligned, platform-independent compositor core. Its
outer boundary is `CompositorEngine` (AGENTS.md 1.3 Compositor).

- `new(scheduler, tree_sync, input, animations, image_animations, scrollbars, controls, viewport, page_scale, image_decode, pools, shared_images, buffers, tiles, draw, frame, host)` selects the impl components.
  The default engine supplies `SchedulerEngine`, `TreeSyncEngine`,
  `Some(Box::new(CompositorInputEngine::default()))`,
  `Some(Box::new(CompositorAnimationEngine::default()))`,
  `Some(Box::new(ImageAnimationEngine::default()))`,
  `Some(Box::new(ScrollbarAnimationEngine))`,
  `Some(Box::new(BrowserControlsEngine::default()))`,
  `Box::new(ViewportEngine::default())`,
  `Some(Box::new(PageScaleAnimationEngine::default()))`,
  `Rc::new(ImageDecodeCacheEngine)`, `Rc::new(ResourcePoolEngine)`,
  `Rc::new(SharedImageEngine)`, `Rc::new(RasterBufferProviderEngine)`,
  `Rc::new(TileEngine::default())`,
  `DrawEngine::new(Rc::new(TreeDrawEngines::default()), Box::new(RenderPassEngine::default()))`, `FrameEngine` and
  `Box::new(frame::assembly::LayerTreeHostEngine)`.
- `Initialize(services, init, to_main)` consumes the posted `ProxyImplInit`.
  It attaches the mutator and passes the selected components to
  `ILayerTreeHostEngine::CreateLayerTreeHostImpl` (see
  `cc/trees/layer_tree_host.cc:668-714`). Rechrom binds optional input
  here so the first scheduler action sees the selected handler. The base
  obtains `ToSchedulerSettings()` from that host, enables
  `main_frame_before_commit_enabled` and calls `CreateScheduler` once.
  Only then can tasks reach the active `IProxyImpl`. A rejected attachment
  returns the exclusive engines.
- `Shutdown()` consumes the active proxy and recovers the engines for reuse.
  The default proxy stops scheduling, releases the frame sink, tears down
  reporting and destroys the host before the scheduler. See
  `cc/trees/proxy_main.cc:80-96` and `cc/trees/proxy_impl.cc:141-182`.
- `RunMainThreadTask(MainToImplTask)`: every ProxyMain -> ProxyImpl task
  (boundary 6), including `NotifyReadyToCommit` and
  `BeginMainFrameAborted`; ProxyImpl -> ProxyMain tasks go out as
  `ImplToMainTask` on `to_main`.
- `BeginFrame(BeginFrameArgs)`: the frame door.
- `Apply(CompositorMutation)`: `Input`, `DidReceiveCompositorFrameAck`,
  `DidPresentCompositorFrame`, `ReclaimResources`, `SetNeedsRedraw`.
- `Poll()`: one owner turn of the work cc posted to its task runner.

The `input` topic exposes `ICompositorInputEngine`. The same boxed engine
receives `Attach` before scheduler startup and `Detach` after host shutdown.
The default engine creates cc's input handler and binds it to a fresh
client on each attachment. The host owns that single box through
`IInputHandler`. Frame notifications see only `IInputDelegateForCompositor`.
The handler borrows the live trees through `CompositorDelegateForInput`.
Picture registration borrows `IScrollbarRegistration` alongside the read-only
input view, so it cannot drive a gesture or retain the controller.

`CompositorInputEngine::new` accepts a sequence-local
`Rc<dyn ICompositorHitTestingEngine>`. Attachment binds it alongside the
input handler. Each query refreshes draw properties before borrowing
the active tree. Layer queries use device coordinates and return current
tree IDs. Scroll candidates are ordered front to back within their 3D
sorting context. Frame attribution rejects ambiguous ancestry and masks.
The input handler decides when the main thread must resolve a scroll.
The geometry checks used by selection remain available without cc input.
DOM and caret queries remain in Interaction.

The engine retains wheel acknowledgements, hit-test continuations
and gesture state until completion or detach. `Dispatch` borrows the live
impl sequence and collects ordered effects for the original event and
any resumed events. It flushes lifecycle notifications before returning.
Only the scheduler drives drawing.

Passing `None` skips the input proxy, queued client, cc input handler and
elastic overscroll helper. The impl still processes commits and frames.
Wheel events return an unclaimed disposition. Scroll and pinch gestures
return their original dispatch ID with `handled: false`. Touch queries
conservatively return false when no handler can perform the hit test.

The fourth argument selects `ICompositorAnimationEngine` independently of
input. The same instance receives `Attach` with immutable scroll curve settings
and `Detach` after the host releases its services. The default engine creates
a fresh impl AnimationHost on each attachment. `AnimationCommit` lends the
main graph and property trees for one protected push. Activation, ticking,
worklet updates, property queries and impl-only scroll animation share that
one impl graph. The scheduler still owns frame requests and event delivery.

Passing `None` skips the impl AnimationHost, its timelines and event buffers.
Wheel scrolling applies deltas directly. Animated scrollbar autoscroll is
unavailable. The main thread, image animation controller, browser controls
and input elasticity keep their own lifecycles.

The fifth argument selects `IImageAnimationEngine`. On attachment the host
lends picture layers the `IImageAnimationFrames` interface for registration
and frame selection. The default engine shares immutable frame durations
with the paint record. It advances the sync tree, publishes active indices
on activation and cancels outstanding delayed tasks on detach.

Passing `None` skips image animation scheduling, driver collection and the
animation entries in the discardable image map. Raster uses frame zero.
Image decoding hints, paint worklets and tile activation remain available.

The sixth argument selects `IScrollbarAnimationEngine`. The engine creates
an `IScrollbarAnimationController` for each animated scroll element. The
host lends those controllers to the engine for a tick and routes delayed
tasks by element and generation. Passing `None` disables overlay animations
and flash tracking. The tree still registers scrollbar layers for input.

The seventh argument selects `IBrowserControlsEngine`. It borrows the host
client to consume scroll deltas, update shown ratios and publish controls
geometry for frame metadata. Passing `None` omits top and bottom insets,
leaves the scroll delta intact and preserves page scale and viewport data.
These choices are independent of the input and timeline engines.

The eighth argument supplies the required `IViewportEngine`. Input, scrollbar
clamping, browser controls and page-scale updates borrow the same viewport.
`ViewportContext` lends the runtime for one call, including reentrant scroll
operations. The default viewport clears its pinch anchor on detach.

The ninth argument selects `IPageScaleAnimationEngine`. Both pending zoom
requests and pinch-end snapping use the active tree geometry. The engine
starts its clock on the first tick and returns one scale and offset sample
per tick. Passing `None` resolves the same clamped endpoint without creating
a timing curve. The host applies it in one impl frame, updates the inner
viewport first and delivers the usual completion notification.

The tenth argument supplies `IImageDecodeCacheEngine`. The host calls
`CreateCache` when it binds a frame sink to a manager with image bindings.
The engine borrows raster capabilities and receives the decoded image budget,
the failure reporter, shared paint values and the raster provider’s image scaler.
The software cache selects frames and mip sizes, owns the destination allocation
and shares the provider’s `IImageScaler` across workers. The scaler borrows
the source and destination only during resampling.
The host, image controller and playback tasks share one
`Arc<dyn IImageDecodeCache>`. A task can retain a pixel lease after the
cache drops its entry. A store-only manager skips cache creation.

The eleventh argument supplies `IResourcePoolEngine`. Each local frame
sink provides a fresh identity, raster services, context availability,
expiration delay and size reuse policy to `CreatePool`. The host owns the
returned `Box<dyn IResourcePool>` and lends it to the tile manager, raster
provider and display return path. The default `ResourcePoolEngine` creates
the Chromium `ResourcePool`.

A pool issues a single `InUsePoolResource` lease for a resident allocation.
`ReturnToPool` consumes the lease. An exported resource remains busy until
the release callback arrives. The pool calls `FinishExport` before reusing
it. Delayed eviction and release callbacks carry a weak generation identity
so they can expire when the sink detaches.

The next two arguments select shared image allocation and raster buffers.
`ISharedImageEngine::CreateSharedImages` runs on first use. All sinks
attached to the same impl host share that allocation namespace, including
while a previous sink still has outstanding exports. The allocator returns
the actual image. Its allocation id identifies the backing for playback.

`IRasterBufferProviderEngine::CreateProvider` runs when the default tile
manager binds a sink. It receives the selected raster mode, shared image
interface, pixel provider and failure reporter. The default implementation
supports software zero-copy playback. It writes into the pool's backing and
publishes the result before completing the task. A provider with deferred
work can register a readiness callback over borrowed resources and supply
a command flush endpoint for the worker. The host drains tasks before
releasing the provider. A manager that skips binding creates neither
service.

The `frame` topic exposes `ISchedulerEngine`. Each decision borrows a
read-only `SchedulerContext`. The engine chooses the next action, whether
to subscribe to BeginFrames and the deadline mode. The cc scheduler owns
state transitions, timers, tracing and dispatch to the client. The default
`SchedulerEngine` preserves the Headless, WebView, Slim and Classic selection
order. Slim records issued actions per host. Tracing reads the selected
action without calling the engine again.

The `frame` topic also exposes `ITreeSyncEngine` and its borrowed contexts.
The same instance handles two independent scheduler actions.

- `Commit` runs within ProxyImpl's protected main-thread lease and the
  batched resource release scope. The host selects the pending or active
  destination. The standard order is `BeginSync`, `SynchronizeLayers`,
  `PullProperties`, then `FinishSync`.
- `Activate` runs `SynchronizeActiveTree`, `UpdateViewportAndPriorities`
  and `FinishActivation`. A pending tree moves to the recycle slot after
  pushing its properties. The active-only path still processes UI resources.
  ProxyImpl releases any waiting commit after activation returns.

The impl compositor retains the selected `ITileEngine` across host attachments.
Each attachment calls `CreateManager` once and owns the returned
`Box<dyn ITileManager>`. The default manager owns its task graph, completion
fences, notifiers and worker generations. The host binds the frame sink's
pool before calling `SetResources`. It drains tasks before clearing that
binding.

The first argument to `TileEngine::new` is an `Rc<PictureLayerEngines>`.
`ITileEngine::picture_layers()` shares it with the host on attachment.
`PictureLayerEngines::new` accepts three boxed engines in order.

- `IPictureLayerTilingSetEngine` creates the set when a layer is created
  or its resources are recreated.
- `IRasterScaleEngine` borrows the layer's ideal and current scales.
  It can query animation and tiling state on demand. The layer applies
  the returned decision before updating its tilings.
- `ITileSizeEngine` chooses tile dimensions on a per-layer cache miss.
  Equal inputs must produce the same size. Backdrop masks use the full
  content bounds and bypass the cache and engine.

The default `PictureLayerTilingSetEngine` takes two shared engines.

- `ITilingPriorityGeometryEngine` borrows up to two previous visible
  rectangles and the raster source. Its result gives every resolution
  the same visible, predicted scroll, near and eventual priority areas
  in layer coordinates. The set owns its history and clears it when the
  visible area becomes empty.
- `IPictureLayerTilingEngine` creates a resolution for both a normal
  addition and a missing active tiling during activation. It also selects
  the live area in raster coordinates under the current memory policy.
  Each tiling clips this area to its bounds and updates the resident tiles.

`PictureLayerTilingEngine::new(reuse, invalidation, requirements, occlusion, ranking, predecode)`
shares one `Rc<TilingPolicies>` with each resolution at creation.

- `ITileReuseEngine` decides whether a pending tile with an active twin
  needs to be created. The default checks the grid, LCD text mode, raster
  transform and source coverage before querying pending damage. A missing
  visible active tile requires a new tile even with no damage.
- `ITileInvalidationEngine` borrows the layer region and maps it to content
  coordinates. A reuse query can stop at the first intersection. Partial
  raster takes the union clipped to the new tile. Removal includes borders
  and keeps the full damage for each affected index.
- `ITileRequirementEngine` decides whether activation or drawing needs a
  tile. The queue supplies its visibility result. Direct queries use the
  current tile bounds. When a pending tiling relies on an active tile, the
  pending engine checks visibility again against its own viewport.
- `ITileOcclusionEngine` tests the visible part of a tile in layer space.
  Drawing and checker image decoding can query a single tree. Raster and
  eviction queues and resource traversal can also query the opposite tree.
  The default resolves that twin only for an occluded active tile.
- `ITileRankingEngine` classifies each candidate and computes its priority
  bin and screen distance. Raster and eviction iterators pass their current
  region. Required queues and tracing supply no region, so the default
  classifies from the live bounds. The traversal stage and tile priority
  can differ. A pending-visible tile can be visited in the SOON stage and
  still have NOW priority and zero distance.
- `ITilePredecodeEngine` checks whether a checker image should be decoded
  both during queue admission and when building the prioritized tile.
  It also uses the computed distance and preraster limits to decide whether
  prepaint should process images only. The manager retains task ownership.

The tiling applies removals and replacements. Activation moves pending
tiles and updates their manager identities before releasing replaced tiles.

The third argument to `TileEngine::new` is an `IImageControllerEngine`.
Each manager attachment calls `CreateImages` once outside the execution
lock. The default `ImageControllerEngine::new(decoded, checker)` gives
both tracker engines the same `IImageDecodeRequests` endpoint. They can
check the memory limit, queue decodes and unlock requests. The manager
uses its `TileImages` binding to borrow the three objects from the host.
Changing frame sinks replaces the cache and preserves the trackers.
`Destroy` releases the checker tracker, decoded tracker and controller
in that order. A manager built with `into_resident_tiles` can skip all
three by returning `None` from `images()`.

`TileResources` describes the current sink. The default manager's
`SetResources` binds its raster buffer provider and any GPU query queue.
A synchronous sink uses its own runner. Threaded raster creates the worker
graph on first binding and reuses it across sink changes. Zero-copy providers
share the same image allocation namespace across those changes. A custom
manager can accept the sink without constructing any of these resources.
After each manager call the host releases the execution lock before waking
workers with queued work.

The second argument to `TileEngine::new` is an `ITileStoreEngine`. Each
attachment gets a fresh `ITileStore`. The default `TileStore` maps a stable
tile id to its current tiling and index using a hash map. The tiling owns
the tile allocation. Raster completion resolves its location once, then
uses that location to validate the task and publish the result.

Picture-layer operations borrow `ResidentTiles` for the entire walk. It
allocates ids, checks the previous location on twin transfers, moves pending
GPU work to the new location and tracks resource usage. The same store
remains bound for the manager's lifetime across frame sink changes.
The first tiling or tiling-set lookup in a manager call indexes the active,
pending and recycle trees together. The index expires with the borrow.
Calls that only handle signals or bindings skip this traversal.

`ITileEngine` receives the initial prepare, posted refills and the pre-draw
readiness check. The host borrows its priority engine for raster and
eviction queues, including checks outside the prepare cycle. After validating
a posted command's owner and generation, the default manager can return
`TileEventResult::Refill`. Dispatch re-enters the selected engine after the
event borrow ends, so a replacement manager sees the refill as well.

- `ITilePriorityEngine` builds queues over borrowed active and pending layers.
- `ITileAssignmentEngine` selects work under the current memory and task
  limits. The engine is called once per walk. The per-tile operations use
  the concrete queue and live tile state.
- `ITileTaskEngine` inserts raster tasks followed by standalone decode tasks.
  Each batch carries its dependency counts back to the manager. An empty
  initial prepare still submits the completion graph. An empty refill
  finishes directly, preserving the normal out-of-memory handling.

The `frame` topic also exposes `IDrawEngine`, `IRenderPassEngine` and
`IFrameEngine` and their borrowed contexts. ProxyImpl checks CanDraw and
enters PrepareToDraw for both ordinary and forced draws. The selected pass
engine writes into that same FrameData. `IFrameEngine::DrawLayers` receives
a `FrameSubmissionContext` for each admitted draw. Its `Submit` method handles
no-damage cleanup or calls the same engine’s `GenerateCompositorFrame` and
submits the result. The scheduler receives SubmitInfo only after submission.
The host still runs DidDrawAllLayers and animation updates on aborted draws.
Component dispatch is outside layer and quad loops.

`RenderPassEngine::new` receives three engines. The empty-tree and
no-damage paths return before all three. `ISurfacePassEngine` builds
passes in reverse surface order and reports known transition resources.
`IQuadEngine` walks the live effect tree and uses `QuadContext::prepare_layer`
to register successful draws for completion. Ordinary and capture draws
borrow one token set. After background fill, `IRenderPassPruningEngine`
removes broken references and unreachable passes from frames that emit
pass data. The phase values are available through `frame::passes`.

At assembly, `IDrawEngine::tree_engines()` supplies one `Rc<TreeDrawEngines>`.
The host shares it with every tree it creates. Hit tests, pending tree
updates and draws use the same `IDrawPropertiesEngine` on dirty trees.
The default engine updates property trees, finds visible layers and
computes their draw properties. `IRenderSurfaceEngine` selects layers
for the initial surface list, propagates content bounds in reverse
order and plans surface and contributor pruning. The tree applies the
plans and publishes view-transition rectangles after pruning.

`IOcclusionEngine` runs once on the updated tree before tile priorities.
`OcclusionContext::Walk` borrows the same resident layers and property
trees as the render pass iterator. The engine writes each layer and
contributing surface's occlusion in content space and returns the visible
screen region. `ITileOcclusionEngine` handles subsequent tile queries.
Early damage checks and render pass preparation call the same `IDamageTrackingEngine`.
Per-surface histories stay on the surfaces through draw completion.

Outside code (only `browser` and `browser_app`) names the engine and its
construction values at the crate root (`CompositorConfig`,
`CompositorServices`, `CompositorExecutor`,
`CompositorViewportState`, `ProxyImplInit`, `MainToImplTask`,
`ImplToMainTask`, `BeginMainFrameState`, the `CompositorFrame*` /
resource aliases) and the topics `mutation`, `input`, `output`, `frame` and
`resources`. Everything else (`cc`, `ui`, `runtime`, `engine`) is
crate-private; `performance` is public only for
trace attribution and is not a door. `tools/crate_ladder`
(`compositor_three_doors`) enforces this, the package order and the
remaining `*Backend` allowances; there is no `adapter` module and no
compositor type family. The source-aligned core is the production
implementation; the previous compositor and separate layer/tile package
have been removed.

Each same-stem Chromium `.h`/`.cc` pair maps to one Rust file with the same
relative directory and stem. Every translated declaration and implementation
block records the original relative path and line interval.

This directory holds the main compositor, the impl side and the shared
cc roots. The main compositor uses the public `layerize` facade for Blink
PaintArtifact layerization, cc main layers, `LayerTreeHost` and `ProxyMain`.
The impl side receives commits only through the `layerize_commit` vocabulary.
The impl side owns impl layer
trees, picture-layer tilings, tile priority and lifecycle, raster-task
selection and playback orchestration, scheduling, tree activation, damage,
draw-property calculation, and impl scrolling. It does not own PaintArtifact
production or layerization, a concrete pixel backend, Viz aggregation, render
targets, presentation, platform graphics APIs, or OS threads.

Package classes (guarded by `crates/layerize/layerize/tests/layerize_boundary.rs`
and `tools/crate_ladder` `compositor_three_doors`):

- `main_compositor` is the main-thread facade. It depends on the public
  Layerize API and shared roots. Neither compositor links the other.
- cc shared roots: `scroll_snap`, `scroll_animation`, `compositor_tree` (cc
  property trees; the ui/gfx geometry it re-exports lives in `gfx`), `compositor_animation` (cc/animation, main and impl
  AnimationHost instances), `compositor_values` (cc input, settings, viz and
  gfx values, including `gfx::Transform` and `gfx::ColorSpace`, and the
  `input_to_impl` input-queue messages the document thread moves to the impl
  input handler), `cc_paint` (cc/paint: PaintRecord, DisplayItemList, image
  and worklet values, cc/base/rtree and the SkRegion/SkPath value backend;
  `layerize::commit::paint` re-exports it; records are built from the
  PaintArtifact on the producer side), `cc_raster` (RasterSource, playback
  parameters, image scaler and UI resource values), `cc_base` (cc/base: MathUtil, Region,
  the subnormal-float scope; `compositor_tree` re-exports it). They depend
  only on each other and on value crates (including `gfx`, the ui/gfx values
  under `crates/base/gfx`, and `viz_common`, the components/viz/common
  frame values under `crates/viz/`); Layerize and crates outside this family
  may use them. Viz and the renderer name only `cc_base` among them, as
  components/viz/service depends on //cc/base; the raster service names
  `cc_raster` and `cc_paint` for playback and recording values.

`CompositorServices.raster_engine` holds the selected `IRasterEngine`.
The impl and tree packages use the shared `raster_contracts` interfaces.
ResourcePool allocates a backing through `Raster(AllocateTile)`. The
zero-copy provider reserves its writer through `Raster(AcquireTile)`.
The worker calls `Raster(Tile)` with that writer and its borrowed cc inputs.
Tasks share one `TileRasterContext` containing the engine and the failure
queue. The decode cache retains only its scaler and a queue handle.
UI resource creation and the slim window sink use the same `Raster` method.
- impl packages: every other package here. Only the `compositor` facade and
  other impl packages may depend on them.

## Responsibility packages and performance attribution

The compositor is partitioned by measurable production responsibility. A
package boundary is valid only when work can be timed and counted at that
boundary without reaching backward into another owner. The `compositor`
package remains the Page-facing facade and assembly root; it does not absorb
algorithmic work from the packages below.

Legacy source-aligned paths in the facade become compatibility re-exports or
concrete type/service adapters after an algorithm moves. They may translate
resident Chromium objects into package trait calls, but do not own the
iteration, selection, phase-order, or fallback policy. This keeps downstream
imports stable while making Cargo ownership and package-level compilation
expose accidental reverse dependencies. The `*Backend` service traits among them are leftovers being
dissolved (listed as allowances in `compositor_three_doors`); the doors and
their topic values, including `CompositorFrameSubmission`, remain
facade-owned boundary names.

| Package | Owns | Primary performance evidence |
| --- | --- | --- |
| `compositor_tree` (shared) | cc property trees, nodes, ids and their shared update helpers | property-tree update duration |
| `compositor_trees` | LayerTreeHostImpl (split by Chromium section), LayerTreeImpl, TreeSynchronizer, the draw-property walk of draw_property_utils, OcclusionTracker, ThrottleDecider, the PrepareToDraw / CalculateRenderPasses / GenerateCompositorFrame phases and pending/active synchronization (`tree_sync`: commit into the sync tree, activation, property pushes, impl property-tree, clip and render-target updates); LayerTreeHostImpl implements `compositor_input`'s CompositorDelegateForInput for InputHandler. It implements the tree facets the LayerImpl classes call and re-exports `compositor_layers` at the source-relative paths | nodes synchronized, changed nodes, activation wait, duration |
| `compositor_layers` | cc/layers on the impl side: LayerImpl, PictureLayerImpl, TileBasedLayerImpl, the scrollbar, solid-color and surface LayerImpls, RenderSurfaceImpl and the DamageTracker it owns, the `CompositorLayer` most-derived dispatch and the boundary-6 push targets, with the per-layer draw_property_utils queries, ImageAnimationController and AnimatedPaintWorkletTracker; a LayerImpl reaches its tree only through the facets marked `Kept: LayerImpl::layer_tree_impl() upward call` | quads appended, tiles updated, raster-scale changes, duration |
| `compositor_tile` | tilings, tile size/lifecycle/coverage/priority, cc::Occlusion, raster-work selection and the injectable TileStore and default TileManager (raster, image and pixel-cache services injected through `tile_manager_services`) | visible/required tiles, selection queue depth, reuse/drop counts, duration |
| `compositor_raster` | raster capabilities, task graphs, paint-op playback execution and completion | graph nodes/edges, queued/running/completed tasks, pixels/bytes, wait and worker duration |
| `compositor_draw` | draw and frame values below the LayerImpl classes: AppendQuadsData, DrawMode, DrawProperties, damage reasons, FrameData, frame token/metadata values, SwapPromise/presentation callbacks, the unbounded frame-sink handler and pure draw-property / render-surface policies (the algorithms walking LayerImpl / LayerTreeImpl live in `compositor_layers` and `compositor_trees`, keeping their `compositor.draw` spans) | visited/culled layers, damage area, surfaces/quads, passes/resources, frame bytes, build/submit/presentation duration |
| `compositor_resource` | resource IDs, budgets, pools, leases, allocation/reuse, export/return and actual reclamation | live/available bytes, allocation/reuse/reclamation/return counts, duration |
| `compositor_scheduler` | BeginFrame/deadline state machine, action selection and compositor throttling | actions, deadline misses, throttling/defer reasons, duration |
| `compositor_input` | cc::InputHandler over CompositorDelegateForInput, hit testing/routing, scroll latching/snap, browser controls and interaction-driven viewport changes | event route/disposition, scroll/pinch/snap work, main-thread fallback, input-to-mutation duration |
| `compositor_animation` (shared) | animation target properties, timelines/keyframes and tick-time property evaluation | active/ticked animations, property evaluations, promoted/fallback counts, duration |
| `compositor_values` (shared) | cc values named by both sides; no hot algorithm | none (values only) |

Trace categories use the exact package names (`compositor.tree`,
`compositor.tree_sync`, and so on; the moved `compositor_layerize` keeps
`compositor.layerize`). Cross-package calls are nested, so a trace can
separate inclusive facade latency from the exclusive cost of each owner. Work
counts must be recorded by the package that owns the underlying collection;
the facade may aggregate those values but must not reconstruct them by walking
private state. Asynchronous raster spans retain frame/task context and report
queueing separately from worker execution, preventing executor delay from
being misdiagnosed as tile-selection cost.

The translated core is the compositor's decision and control plane. It owns the
resident main/impl layer trees and tile metadata because those are compositor
state, replacing the separate `LayerTileEngine` and its `FramePlan` model.
It emits immutable raster work to an injected executor and consumes typed
completion/resource facts, but never opens a graphics device or presents
pixels. Clocks, task runners, raster execution, frame sinks, and platform
capabilities enter through typed live interfaces; the core does not cache
snapshots of their owner state.

The default raster execution adapter is `raster::RasterEngine`.
Its immutable read leases travel with actual transferable frame resources;
Page/Viz do not consume raster jobs, provider state or a pixel lookup map.
Paint supplies the source-aligned `clear_for_opaque_raster` helper outside this
crate's core source set.

Paint's canonical playback folding, solid-color analysis, discardable-image map,
and selected PaintOpBuffer metadata are external value dependencies. Paint
analysis uses a real no-pixels Skia canvas for analysis and retains per-op alpha
and the actual nested record resource owner.
