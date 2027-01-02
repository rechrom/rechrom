# Repository instructions

> **Parallel agents: code only, one build.** When several agents work in
> parallel, a sub-agent never runs `cargo` (no check, build or test). It
> writes and commits its code changes on its branch, then hands off. The
> main (coordinating) agent merges every branch into main and runs the
> single check, build and validation, fixing what the merge reports. This
> keeps one compile on memory-constrained machines and verifies the
> combined result once.

Rechrom is a source-aligned Rust translation of Chromium (Blink, cc, Viz,
Skia) organised into small engines with typed boundaries. This file is the
contract for working in it: how the pipeline is structured, the rules every
change must follow, and how to validate work.

Contents:

1. [Architecture](#1-architecture): the pipeline, each boundary's interface,
   each stage's internal workflow, side engines, data-flow and crate
   boundary rules.
2. [Engineering rules](#2-engineering-rules): Chromium alignment, boundaries,
   integration gaps.
3. [Validation](#3-validation): check tiers, browser verification, pixels,
   performance, scrolling.
4. [Build](#4-build) and [commits](#5-commit-messages).

The type and method names below are examples of the current design, not a
frozen ABI. Small refinements to names, fields, ownership or where a stage is
split are allowed when evidence requires them, provided the main ideas hold:
clear responsibility, one-way dependencies, minimal typed interfaces,
platform-independent engines, and no backward reach through the pipeline.
Update this file when a justified refinement changes the durable contract
instead of preserving obsolete wording.

---

## 1. Architecture

### 1.1 Pipeline

```text
URL / input
  -> Loader      loader (facade) over network, fetch, decode, parsing and image codecs
  -> DOM         dom_node, dom, cssom, style_contracts
  -> Style       style_*
  -> Layout      layout (facade) over layout_base, layout_*
  -> Paint       prepaint, paint_*
  -> Layerize    layerize (facade) over layerize_paint, layerize_host and layerize_compositing
                                                  (cc main side: PaintArtifactCompositor, LayerTreeHost, commit)
  -> Compositor  main_compositor                (document side: LayerTreeView, snapshot and commit)
                 compositor, compositor_*        (cc impl side: layers, tiles, raster scheduling, draw)
  -> Viz         viz                 (surface aggregation, display scheduling)
  -> Renderer    renderer (facade) over occlusion and direct_renderer, with software_renderer
  -> host render target / display
```

`crates/` has one folder per row of this pipeline plus the side engines, so
the tree reads like the architecture. Moving a package between folders never
renames its crate. An engine folder holds only that engine's packages
(`tools/crate_ladder` checks `style`, `layout`, `paint`, `layerize`,
`compositor` and `interaction` this way). A folder is either a group of
packages or one package, never both: an engine's facade is a sibling of
its internal packages (`crates/paint/paint`, `crates/layout/layout`,
`crates/base/foundation`), never the folder that contains them
(`folders_are_groups_or_leaf_crates`).

| Folder | Packages |
|---|---|
| `base/` | `foundation` (wtf, heap and platform geometry and graphics values), `gfx`, the value roots `weborigin`, `style_values`, `display_values` and `dom_values`, `trace_event`, `browser_tracing`, `memory_allocator`, `discardable_memory`, `executor`, `skia`, `icu/{icu_text,icu_break,icu_bidi,text_codec,icu}`, `image_resource` (including `image_values`), `navigation_values`, `navigation_history`, `record_log` (the checksummed append log under the profile's IndexedDB and cookie files), `liburlpattern` (third_party/liburlpattern, under URLPattern) |
| `loader/` | `loader`, `frame_contracts`, `frame`, `loader_contracts`, `load_loop`, `document_state`, `document_loader`, `parser_contracts`, `document_parser`, `html_parser`, `dom_parser`, `html`, `html_scanner`, `tokenizer`, `html_input`, `html_tokens`, `xml_parser`, `resources`, `resource_load`, `document_fetch`, `fetcher`, `url_loader`, `data_url`, `file_url`, `cors`, `http_client`, `http_exchange`, `xhr_contracts`, `xhr`, `transport`, `websocket`, `native_websocket`, `cookies`, `filename`, `decode_contracts`, `decoder`, `bitmap`, `document_images`, `image_codec`, `avif_decoder`, `image_decoders` |
| `dom/` | `dom`, `dom_node`, `style_contracts`, `cssom`, `css_parser` |
| `style/`, `layout/`, `paint/`, `layerize/`, `compositor/` | that stage's packages and shared roots |
| `viz/` | `viz`, `surface_store`, `display_damage`, `aggregator`, `frame_resolution`, `display_scheduler`, `surface_data`, `viz_common` |
| `renderer/` | `renderer`, `render_contracts`, `occlusion`, `direct_renderer`, `render_pass_planning`, `quad_order`, `software_renderer`, `software_contracts`, `picture_playback`, `pass_filters`, `video_sampling` |
| `interaction/` | Interaction packages |
| `animation/` | `animation`, `document_timeline`, `web_animations`, `animation_data`, `css/{css_animation_update,css_animations,transitions,compositor_planning,playback}` |
| `text/` | `font_contracts`, `font_engine`, `text_properties`, `text_break`, `web_font_base`, `web_font` |
| `script/` | `javascript`, `script_runner`, `quickjs`, `quickjs_tools`, `wasm_engine`, `webapi/*` |
| `graphics/` | `raster/*` (`raster`, `raster_contracts`, `replay/*`, `drag/*`, `image_scaler`, `ui_surface`), `canvas/*`, `gpu/*` |
| `media/` | `webaudio` (Blink modules/webaudio + platform/audio), `media` (Chromium media/ playback + Blink platform/media WebMediaPlayerImpl) |
| `platform/` | `platform` (host contracts), `platform_system` (system defaults), `platform_desktop` (shared window backend), `platform_linux`, `platform_macos`, `platform_windows`, `platform_ios`, `platform_android` (native providers), `platform_web` (web canvas host) |
| `browser/` | the assembly: `browser`, `browser_app`, `browser_profile`, `browser_window`, `browser_ui`, `browser_devtools`, `browser_renderer`, `web_contents`, `browser_inspection`, `url_formatter`, `document`, `document_engines`, `document_contracts`, `document_mutations`, `document_animation`, `animation_events`, `document_scroll`, `scroll_events`, `document_resources`, `document_image`, `event_loop`, `task_queue` |

Engine owners write probes at the source. Style, DOM nodes and the GC use
`trace_event`. The browser supplies `browser_tracing::TracingProvider` to
Style at construction. Keep recording, JSON and timeline export in
`browser_tracing`. The
browser URLLoader shares a request ID with its optional resource observer.
At the workspace root, `devtools/` holds two independent crates. `devtools_backend`
owns CDP sessions and protocol agents. `devtools_client` bundles the HTML,
CSS and JS frontend. Neither crate depends on engines or transports.
With `browser_app/cdp`, `browser_window` supplies the active tab and one
command queue to `browser_devtools::InspectedWindow`. Bind one tab per
connection through `CDPBackend::with_target`. Keep CDP capability selection,
input parsing, screenshot replies and native screencasts in
`devtools_backend`. Send the same typed `TargetAction` to the local target
and across the Web provider boundary. Picker handles stay local. The target
translates actions to platform input and window commands and borrows services
on the existing Page queue. Where OS drag support is absent, the document
owner connects `LocalDrag` to the Page's drag source and target. Keep surface
assembly inside `window_compositor`. Check the tab before posting and
again at dequeue. Keep engine handles on the owner thread. Native and
standalone WASI backends implement the same `Target` contract through
local calls and the Web provider respectively. Bind one `DocumentTools` to
each inspected Page on its owner thread. The main frame client lends it as
a `DocumentObserver`. Keep frame IDs, document handle retirement, permission
overrides and chooser interception in `browser_devtools`. Both backends
share its resource observer, script result projection and performance
entry extraction. Native agents borrow response buffers and metric sources
directly. The Web provider owns bounded copies and binds VM handles to
session-local IDs. Keep the result types in `browser_inspection` and the
CDP encoding in `devtools_backend`.
Rechrom renders the optional `devtools-panel` page outside the tab strip.
Desktop `devtools-ui` embeds
the client. Web `--devtools-ui` uses the `browser_inspection` contract.
The browser links neither DevTools crate. On first request the SDK loads
the client and an independently built WASI backend with private memory.
Only typed engine calls and observations cross the worker adapter. The
trusted toolbar's private `window.browserHost` and the Application's
`on_browser_message` and `send_browser_message` exchange control messages.
The host installs both assets before replying to `devtools.open` with
`devtools.ready` and the same request ID. The trusted browser UI binds
mounted pages by PageId via the web-contents page attribute. Desktop
`devtools-remote` owns opt-in discovery and WebSocket connections.
Both clients use the same local `get_cdp` channel.

The independent `devtools/memory` client uses the browser's trusted sidebar
mount. Web `--memory-ui` loads it on demand without CDP. The host adapts
the per-browser allocation ledger to a platform-independent snapshot and
routes replies to the requesting mount. The compact header readout only
requests a live heap counter while the panel is closed.

`browser::Page` is the assembly root. It owns the document-side engines,
routes their mutations and effects in this order, and passes each engine's
typed resident output to the next boundary. Page contains lifecycle
orchestration only, never copied Style/Layout/Paint/tile/raster algorithms.
The rendering lifecycle has one home in `page/lifecycle.rs` and its step
modules. `PageConfig::rendering` supplies the loader and the initial
DocumentEngine, StyleEngine, LayoutEngine, PaintEngine and CompositorEngine
instances. The browser crate exports each engine interface as `I…Engine`
and its built-in implementation as `…Engine` (for example, `ILayoutEngine`
and `LayoutEngine`). Each LocalFrame owns its `IFrameLoaderEngine`.
Each LocalFrame holds its document, style, layout and animation interfaces directly.
Style binds fresh state to the new DOM. Layout assembly shares the selected
algorithms and creates an independent tree for each new Document.
Paint resets on the retained local root. Standalone HTML parsing needs no live Page. Loader turns
advance registered style resources even without a frame clock. The layout
target selects geometry or published fragments. The root PaintEngine owns
PrePaint and may record an artifact without a compositor. Layerize and
ProxyMain are installed together by the layered widget. The application's
Display shares Viz and Renderer across its Pages.
`WidgetInputHandler` borrows the widget input queue for dispatch.
`PageScheduler` selects per-Window tasks and deadlines. `PageAnimator` runs
the frame tree's animation steps. `PageLifecycle` borrows the
Page's state, frame scheduling and presentation for a pass and coordinates
Style, Layout, Paint and observer delivery. `FramePresentation` retains the
frame sequence across navigations and resets first-paint readiness at each
main Document commit. `FrameLifecycleHost` is the frame view each
bound Document's `DocumentLifecycle` reaches for
`Document::UpdateStyleAndLayout*`, so Interaction asks the Document as Blink
code does. `tools/crate_ladder`
(`browser_runs_rendering_updates_only_from_page_lifecycle`) enforces it.
The Page has three state concepts, as Blink's Page / LocalFrame / Document:
the Page's state (`PageState`, living for the Page: page-level engines,
the `ChromeClientImpl`, the local root's `WebFrameWidget` with its
`LayerTreeView` (`page/widget.rs`: cc's main half, the widget's
`LayerTreeHostClient` and the compositor task runners), the
`VisualViewport` (`page/visual_viewport.rs`), the `PageSettings`
(preferred color scheme, forced colors, editing text settings), the
main `LocalFrame` and a weak subframe index; it holds no loader, Window, script engine or frame client;
the Page's activation and focus are the Interaction FocusController's),
each frame (`LocalFrame`:
the main frame `PageState::MainFrame()` or an iframe; identity, tree links,
owner element, ordered child frames, its `LocalFrameView`, lifecycle scheduling,
`FrameLoader`, `LocalFrameClientImpl` and session-history match state)
and each frame's document, style, layout and animation slots. The frame
also owns the current Window and resource bindings. The main frame is the
tree root. `PageState::FindFrame` resolves IDs without owning descendants
or determining their order. Each `LocalFrame` updates its own document
before recursing into its children. The view retains viewport geometry
across commits. Each new Layout receives its initial constraints, even when
unchanged. The main frame and an iframe install every Document through the same
`LocalFrame::PrepareDocument` / `InstallPreparedDocument` path; a
navigation, in the main frame as in an iframe, replaces that frame's
document, style, layout and animation, and removes its old children. Their `LocalFrameClientImpl` differs only by its
`WebLocalFrameClient` binding (the host's for the main frame,
`SubframeWebClient` for a child). `page/session_history.rs` matches and
restores frame entries and publishes immutable snapshots. The browsing
context's `NavigationController` owns the joint history list and entry
selection across Pages. Frame code reaches upward through the frame
(`page/frame_api.rs`: `LocalFrame::Page`, `Parent`, `CurrentDocument`,
`Client`, `ScheduleAnimation`, `ScheduleVisualUpdate`), and the widget
through its local root (`WebFrameWidget::LocalRoot`, `Page`), not by
holding the `PageState`. Interaction reaches each frame through its doors, attached
per frame by `InteractionEngine::Attach`: `FrameHost` (Blink
LocalFrameView, `page/frame_view_host.rs`), `ChromeClient` (the Page's
`ChromeClientImpl`), `LocalFrameClient` (the frame's navigation client,
`page/anchor_navigation.rs`) and `FrameScheduler`
(`page/frame_scheduler.rs`: handle-only tasks whose bodies stay in the
frame's Interaction and run back as `InteractionMutation::RunTask`, the
form-submission task included); besides these the browser implements only
the `EditingMarkupHost` for scoped document, layout and style reads and the `HostInputClock` /
`EventClock` clocks. Its outputs return through one Page sink to
the frame that produced them. `InteractionEngine::Attach` routes the frame
services before the first component attaches. Keep the raw clients private
to that adapter. Do not expose a later frame binding that swaps them in.
`IInteractionOutput::Apply` receives frame, host, editing and Page changes.
A consumed output ends there, including when its synchronous reply remains
at the declined value. Frame queries, clocks, scheduled tasks and input
acknowledgements retain their own interfaces.
Use `WeakDocument` for delayed document callbacks. Its upgrade must check
the exact binding on the still-attached frame. A reader holding a previous
engine must never redirect work into a later document.
An `IsMainFrame()` branch exists only where
Blink branches, each cited with a `// Blink:` comment (Rechrom's Page is
the local root; local-root state branches on `IsLocalRoot()`).
`tools/crate_ladder` (`browser_frame_model_names_no_retired_concepts`,
`browser_adds_no_root_child_owner_split`,
`browser_reaches_main_frame_through_accessor`,
`browser_frame_code_names_no_page_state`,
`browser_main_frame_branches_are_cited`,
`browser_page_owns_no_loader_or_script`, `one_local_frame_client_impl`)
keeps retired frame names and Root/Child owner splits out, keeps the frame
tree behind `PageState::MainFrame()`, bans `PageState` from frame code
outside the Page core files (lifecycle, construction, frame API,
ChromeClientImpl), requires a Blink citation for each main-frame
branch, keeps loader, script and frame-client owners off the Page and
keeps one `loader::LocalFrameClient` implementation.
`crates/browser/browser_app` is the shared application library.
`browser_app::Application` manages one browser window on the UI sequence.
`BrowserSession` owns the `browser_profile::BrowserProfile` and a shared
`BrowserContext`. Profile storage, the cookie store and User-Agent metadata
belong to the profile. Check the offscreen viewport before opening it.
`browser_renderer::BrowserRenderer::new` takes a `PageThreadScheduler`,
a `CompositorThread` and a raster executor. The scheduler assigns a thread
to each Page. The renderer binds a separate event loop on that thread.
`browser_window::BrowserWindow::new` connects a context and renderer to one
window. Pass one `WindowTarget` prepared from the native binding or from
an offscreen surface. The window owns the target's event handling and IME
subscription. Its private controller owns tabs, Page runtimes, input and
presentation. Keep command senders, timing, frame mailboxes and output
devices inside the window. Forward application effects via `WindowAction`.
`web_contents::WebContents::new` takes a Page handle, status, navigation
controller and session storage namespace. The window chooses the Page
handle and navigation metadata types. Neither Page nor WebContents depends
on the other's package. The UI loop owns the BrowserWindow until shutdown.
`browser_ui::BrowserUI` owns the HTML controls, CSS, layout presets,
private WebIDL, native script registration and event handlers. Keep the
template and its Rust behavior in this component. The window supplies
read-only tab data, mounts the rendered HTML with its installer, and
receives typed actions. Only the trusted root gets the controls installer.
A mounted tool can opt into its own message port. Keep this capability
separate from the toolbar's browser host.
BrowserWindow binds Surface identities through typed patches. The root Page
embeds the active WebContents and popup Surfaces in layout boxes. Viz
can reuse the root frame when a child alone updates. Content-only windows
place their own roots directly. The window and application re-export
`browser_ui::layout`.
Concrete applications under `apps/` select a layout and inject platform
services. `apps/rechrom_desktop` (package `rechrom_app`) passes a live
`BrowserSession` and `BrowserRenderer` to `BrowserApp::new` before selecting
the native event loop or headless pump. Both use `BrowserApp::open_window`.
`apps/rechrom_ios` creates an `Application` for
a native host with its own event loop. The host supplies BeginFrame clocks
and render targets. The iOS target links its Rust library into the UIKit
scene entry in `apps/rechrom_ios/ios`. Keep UIKit event handling, display
links and output buffers in `platform_ios`. The shared Apple CoreText
adapter lives in `platform_system`. The Android application in
`apps/rechrom_android` links the same mobile application to a Kotlin Activity.
Keep JNI, SurfaceView, Choreographer and InputConnection in `platform_android`.
The Android font matcher lives alongside CoreText in `platform_system`.
`apps/rechrom_web` assembles the same `browser_app` for WebAssembly. Keep
Canvas, Fetch, Workers, WASI and animation frame requests in `platform_web`.
`examples/browser-in-browser` consumes the packaged ES module.
Keep standalone Page construction independent of `browser_app`,
`browser_profile`, `browser_window`, `browser_ui`, `web_contents` and `browser_renderer`.

The host injects the memory allocator through `Options::memory_allocator`.
`BrowserContext` provides each Page with a named child. Pass a child handle
to a module at construction so its allocations retain their owner across
threads. Only the host can group instances or install an optional global
counter. Never select a backend or infer an owner from the current thread.
Read system memory facts through `ContextOptions::memory`, outside allocation
hooks. Never add process or linear memory to an instance's live bytes.
The host can inject a pool through `Options::discardable_memory`. Without
one, the last task or draw releases its decoded pixels. BrowserContext
shares an injected discardable allocator across sinks through
CompositorServices. The independent `discardable_memory` package owns
budgeting, locking and reclamation. Its caller supplies the named
`MemoryAllocator` separately for each allocation. Decode and scale into
that storage. Keep backend selection and accounting in `memory_allocator`.
The pool may reclaim unlocked storage independently of the image cache's
entry count and its working-set budget for referenced tasks. Hosts drive
the pool deadline and supply explicit memory pressure when available.

### 1.2 Boundary interfaces

Boundaries 1–5 run on one Page document sequence and **borrow live
owners**. Boundary 6 is the only document → compositor thread crossing and
**moves** `CommitState` (cc's ProxyMain/ProxyImpl commit). Boundaries 7–9 can
cross threads and **move** each frame. Nothing is copied or snapshotted.

The main compositor runs the supplied `LayerizeEngine` and its `ProxyMain` on the
document thread and pushes its artifact inside `ProxyMain::BeginMainFrame`; no
`PaintArtifact` crosses to the compositor thread.

| # | Boundary | Interface | How data crosses |
|---|---|---|---|
| 1 | Loader → DOM | `transport` request/response bytes feed `loader`'s `HTMLDocumentParser` (`html_parser`); edits are `dom::DOMMutation`; navigation lifecycle is `loader::LoaderMutation` → `LoaderEffect`, with the installed pipeline implementing `loader::ScriptHost` for parser-blocking script. | The parser builds into the Page's shared `Rc<RefCell<DOM>>` owner. |
| 2 | DOM → Style | Bind the weak host and `IStyleEnvironment` at construction. `RecalcStyle()` pulls `GetDirtyTraverser()` and `GetDirty()` and publishes `StyleChangeSet`. `Query()` provides typed reads and on-demand resolution. | Style publishes computed styles on elements during recalc. `ClearDirty` acknowledges the completed style pass only. Document retains layout and paint work. The frame consumes font and animation work. |
| 3 | Style → Layout | `LayoutEngine::UpdateTree(document, LayoutTreeUpdate)` synchronizes the resident object tree. `UpdateFrame(FrameUpdate)` receives root constraints, environment, resource, selection and paint inputs. Both return `LifecycleInvalidation`. `UpdateScroll(ScrollUpdate)` returns `ScrollResult`. The frame consumes `IDocumentEngine::GetUpdate()` and routes changed inputs. Keep viewport and resource updates independent of document dirtiness. Cite the corresponding Blink call for each request. Keep frame facts in Layout's `FrameLayoutState`, updated individually by their writers (`SetLayoutSize`, `SetFrameEnvironment`). Do not diff a copy of the entire frame state each pass. Keep `ConstraintSpace` internal to LayoutNG (`constraint_space_is_layout_internal`). Under the document lease, always call `Layout()` to reach kLayoutClean. Only the engine decides whether geometry needs work. Read dimensions via `Query()`. `FrameUpdate::PreparePaint` publishes settled geometry. Retained paint and scroll updates may decline but never run layout. `Fragments()` lends the read-only fragment tree (boundary 4) and `Query()` lends a `LayoutQuery`. | Layout creates the document's LayoutView. DOM supplies child attachment order through the borrowed builder and shares ComputedStyle with Layout. |
| 4 | Layout → Paint | Two doors on `PaintEngine`: `Apply(PaintMutation) -> LifecycleInvalidation` for every outside input (resources, viewport, cc layers, deferred property updates, scroll offsets) and `Update(PaintUpdateInput { layout, dom, frames, editing, lifecycle, document }, Until) -> PaintUpdateResult` for the lifecycle (Blink `LocalFrameView::UpdateLifecyclePhases(target)`); Paint chooses how PrePaint starts from its own state. `Update` leases `dom` (and each child frame's `dom`) as Layout's `DocumentLease` for the call, so LayoutObjects read their nodes (Blink `LayoutObject::GetNode`); synchronous readers over `Query()` / `Fragments()` hold a `layout::lifecycle::DocumentLease` / `HeldDocumentLease` over the Document they borrow. `layout` is the borrowed root fragment `PaintInputScope::WithPaintInput` lends (`LayoutPaintOutput<'_>`, Blink `LayoutView::GetPhysicalFragment(0)`), walked with `PaintFragmentCursor`; nothing is taken out of Layout and returned. Paint writes FragmentData through that shared borrow (sequence-confined sidecar cells) and validates the painted clients in its own commit. | Paint walks the resident fragments and their attached Paint sidecars in place. |
| 5 | Paint → Layerize | Doors on `layerize::LayerizeEngine`: `Apply(LayerizeMutation) -> LifecycleInvalidation` for every outside input and `Update(LayerizeUpdateInput { artifact }) -> Result<LayerizeUpdateResult, LayerizeError>`, which runs Blink's `PaintArtifactCompositor::Update` over the `PaintArtifact`, viewport and scroll translations (Blink `LocalFrameView::PushPaintArtifactToCompositor`); cc's `UpdateLayers` / `WillCommit` run inside `ProxyMain::BeginMainFrame`; `Query()` is the borrowed read view. The Page names only `layerize::{LayerizeEngine, mutation, queries, host, commit}`. | Borrowed artifact on the document sequence. |
| 6 | Layerize → Compositor | `layerize::commit` (the ProxyMain side is `layerize::host`; commit deferral is `ProxyMain::Start/StopDeferringCommits`): impl → main `BeginMainFrame` with impl deltas as values; main → impl `ReadyToCommit(CommitState)` or `BeginMainFrameAborted`; impl `FinishCommit` pushes dirty main-layer and animation properties through the push-target traits. The impl side takes the ProxyMain → ProxyImpl tasks through one door, `compositor::CompositorEngine::RunMainThreadTask(MainToImplTask)` (`NotifyReadyToCommit`, `BeginMainFrameAborted`, ...), and posts `ImplToMainTask`s on the `to_main` queue it was built with. | `CommitState` moved (cc property trees as a value inside it); main layers stay on main and are borrowed through `ThreadUnsafeCommitState` while main is parked (`ProtectedCommitLease`, `CompletionEvent`); display lists and paint records share their existing `Arc`. `compositor` may use only `layerize_commit` (re-exported to the Page as `layerize::commit`); no Layerize package depends on `compositor`. |
| 7 | Compositor → Viz | `CompositorEngine::BeginFrame(BeginFrameArgs)` and `Poll()` return a `CompositorOutput` that may carry the moved `compositor::frame::CompositorFrameSubmission` (a `CompositorFrame { metadata, render_pass_list, resource_list }` with its `LocalSurfaceId`), plus frame-scoped raster read leases; Viz returns `FrameSubmission` with returned resources, and the frame's owner feeds acknowledgement, presentation feedback and returned resources back through `Apply(CompositorMutation::{DidReceiveCompositorFrameAck, DidPresentCompositorFrame, ReclaimResources})`. | Frame moved. |
| 8 | Viz → Renderer | `Aggregate(DeviceRect, &[SurfacePlacement]) -> VizOutput` (an `AggregatedFrame` of `AggregatedRenderPass`es). | Aggregate moved. |
| 9 | Renderer → display | `IRendererEngine<T>::Render(&mut VizOutput, T) -> io::Result<(RenderUpdate, T)>` with injected occlusion and direct renderer. | The host presents the returned target. |

Besides the Proxy tasks, the document thread posts input tasks to the
compositor thread: requests for the impl input handler (injected scrollbar
gestures, wheel DOM acknowledgements, main-thread hit-test replies) as
`compositor_values::input_to_impl::InputToImpl`, plus event
acknowledgements and document detach (`browser::page::CompositorThreadTask`).
The embedding injects the Page's `CompositorTaskRunner` over the same ordered
queue as ProxyMain's tasks (Blink's compositor-thread default task runner);
each task is posted where WidgetInputHandlerManager / WebFrameWidgetImpl post
it, never collected for a later drain. The main-thread hit-test reply alone
goes to the Page's `CompositorInputBlockingTaskRunner` (Blink's
compositor-thread input task runner, kHighestPriority): the impl runner keeps
it in a separate input-blocking queue selected before the default queue at
every task selection. The impl runner hands every input acknowledgement
it holds (InputHandlerProxy and fling dispositions, and the main-thread
acks posted to it) straight to the host's event sink, as Blink's compositor
thread runs the browser's DispatchEventCallback; none is relayed through
the document thread. The synchronous presenter (test builds only: the
`synchronous_presenter` feature) runs each message where the compositor
task runner would. Page-scale animations are
LayerTreeHost state carried by the commit, not input tasks. The document side
never builds a `CompositorMutation`.

Borrowing across boundaries 1–5 is deliberate: it is how Chromium's in-process
data flow keeps its performance. A boundary violation is code that goes
**around** an interface (reaching into another engine's private state, OS
calls inside an engine, copying an engine's tree), not code that borrows
through it.

### 1.3 Stage internals

Each stage is split into packages. The order below is execution order;
dependencies point toward the stage's shared model package and never back
into the stage facade. Each package boundary is also a performance-attribution
boundary: the package owns its hot algorithms, its typed per-frame metrics and
a trace category named after it, so profiles identify the stage before
lower-level investigation. A facade may aggregate those values but must not
collapse them into one opaque timer.

**Loader** (`crates/loader/`, forty-one packages). A page load follows
network → fetch → DocumentLoader → parser → DOM, with
`<script>` going to `script_runner` and `<link>`/`<img>` to the resource
clients.

```text
loader            public exports and standalone assembly
frame             FrameLoader and navigation
frame_contracts   IFrameLoaderEngine and LocalFrameClient
loading/
  loader_contracts    ILoaderEngine, FrameLoaderQueries and host commands
  load_loop           LoaderEngine, commit, script turns and completion
  document/
    document_state    IDocumentLoaderEngine, DocumentParserDriver, navigation,
                      history, timing, scroll and static commit policy
    document_loader   response stream, document policy and parser lifetime
    parser/
      parser_contracts  parser contracts, script borrows and scanner protocols
      html_parser       public DOM and fragment entry points
      dom_parser        detached documents built by DOMParser
      document_parser   DocumentParserEngine selects HTML or XML
      html              HTMLParserEngine, document parsing and tree building
      html_scanner      charset detection, preload and diagnostic scans
      tokenizer         incremental HTML state machine
      html_input        segmented input, preprocessing and character references
      html_tokens       token buffers, attribute ranges and tag lookup
      xml_parser        XMLParserEngine, XML reader and SVG documents
fetch/
  document_fetch  document request settings, references and font clients
  resources       IResourceFetchEngine, document context, raw policy and tracks
  resource_load   transfer handles, membership, timing and cancellation
  fetcher         ResourceFetcher, cache, raw quota and cancellation
decode/
  image_codec        ImageDecoder, bitmap data and video frame validation
  avif_decoder       optional AVIF signature check and still-image decoding
  decode_contracts   IDecodeEngine, typed requests, queries, effects and job handles
  decoder            Page routing, binding, video and font services
  bitmap             bitmap admission, frame jobs and regeneration policy
  document_images    live document images, timeline updates and snapshots
network/
  url_loader        URLLoader, requests, responses, streams and fetch security policy
  data_url          bounded data URL parsing and decoding
  cors              cross-origin rules, preflight checks and per-context cache
  http_client       host and pooled operations, retries and WebSocket selection
  http_exchange     admission, response metadata and policy across redirects
  file_url          buffered and streaming file reads
  xhr_contracts     script requests, responses and shared window transport
  xhr               HTTP and data URL adapters, script response filtering
  transport         default URL dispatcher, scheme loads and MIME selection
  websocket         WebSocket messages, service and channel lifetime
  native_websocket  handshake, framing and close on the network executor
  cookies           cookie validation, storage and access
  filename          Content-Disposition and suggested filenames
image_decoders    platform/image-decoders: codecs only
```

`PageRendering::new` accepts the initial `DocumentEngines`, parser,
fetcher, decoder, optional URL and XHR transports, paint, compositor and
`InteractionModule` instances.
Keep Page assembly in `browser/src/page/page_rendering.rs`. The application
and `PageRendering::default_in` use the same constructor. Each
`LocalFrame` directly owns the selected engine instances.
[DocumentEngines](crates/browser/browser/src/page/document_engines.rs) carries
constructor inputs or a temporary snapshot of handles during reentrant work.
Do not keep an `Rc<DocumentEngines>` on a frame. Borrow the single slot
for a hot query that needs only one engine.
The `document_engines` package assembles `document`, `style`, `layout` and
`animation`. Each replacement uses the selected animation implementation
with fresh per-document timelines.
Child frames and commits call the current group's `for_document` before
installing a replacement. Check the supplied DOM, style owner and independent
layout tree before retiring the previous group. Disconnect resource clients
first, then let the group detach layout before style. Keep font attachment,
frame services and rendering updates with Page. Select the desktop pinch
limit through `ContextOptions::desktop_maximum_page_scale` in the host.

[main_compositor](crates/compositor/main_compositor/src/lib.rs) owns
`ICompositorEngine`, main proxy startup, the layer tree, synchronous commit
reuse and snapshot submission. The application selects `CompositorFactories.main`
on the document sequence. It receives the live layerizer and raster engine
and defaults to `MainCompositor::new`. The browser package's `PageAssembly` passes it
and the children selected by `Options::page` through `PageRendering::new`.
Standalone Pages can use `PageRendering::with_compositor_in` for standard
document, loader and paint engines. Use `PageRendering::with_synchronous_engines`
for an injected in-process impl and display. External windows supply these
on their own threads. Window code calls `PageAssembly::rendering` and
`PageAssembly::presenter` on the respective sequences. Layered outputs
supply `ILayerTreeView` through `ICompositorEngine::Layers`. Keep the
concrete tree private to `main_compositor`. Keep the widget, presenter
and child surfaces in `browser`. Output borrows `LayerTreeViewDelegate` for the duration of the
operation. Stop the synchronous presenter before shutting down the main tree.

The packages under `browser/document/` assemble the resident document.
Window code uses `document_contracts::IDocumentEngine` without the default
owner. `DocumentEngine::new(dom, components)` adopts the exact arena. A new
frame or commit shares its mutation and animation services and asks the
selected scroll engine for empty queues. `DocumentMutationEngine::new(parser)`
lends its markup parser to DOM mutations. The fragment parser and DOMParser
are selected through `MarkupParserEngine::new(fragment, detached)` independently
of navigation. The markup parser returns one `dom::Node`. The DOM transaction
checks the handle in its own arena and chooses the insertion target, including
template contents. Check a detached document against its reserved ID, document
class and MIME type even when the whole markup parser is replaced.
`DOMParserEngine::new(html, xml)` fills a detached document
through the supplied inert HTML parser or optional XML engine. Check XML
availability before allocation. For XML only the root target installs the frame
parser. Static external SVG use resources follow the document's selected
detached parser after the fetcher validates the response.
A streaming stylesheet goes through the same selected mutation service
using the parser's mutable Document borrow. Never reborrow the swapped-out
facade.
`DocumentAnimationEngine::new(events)` filters missing targets before
asking `animation_events` to create each record. The frame owns the animation
timeline and effects. Document packages depend on `animation_data` for the
samples and events it delivers. The scroll engine shares its selected
`scroll_events` policy across documents. Ask `ShouldEnqueue(node_id)` before
borrowing the event queue. Only the scroll engine deduplicates and appends
targets in arrival order. Keep both queues
in `DocumentScrollEngine` and preserve the original scroller for paint
even when the event targets the Document. Layout reports clamping and
anchoring through `UpdateScroll(ScrollUpdate::TakeEvents(...))`. Release the Layout
borrow before calling `IDocumentEngine::DidLayoutScroll`. The document
retires published paint work and uses its selected event policy. Only the
document scroll service queues targets for dispatch by the Window.

`PageRendering` receives the parser selection and live fetch and decode
engines directly. `BrowserContext` resolves the URL transport with the
selected bitmap formats and moves the XHR transport into a scripted Page.
Page construction binds the decoder and initial fetch context once.
Reject reuse of a fetcher that already has a document. Each later
Document obtains a fresh instance from the selected engine's `ForDocument`.
Keep the stream, commit, parser, script and resource clients on that same
instance. The context owns URL and policy, memory accounts and the decode
wake slot. Page-wide services and image IDs survive document replacement.
Only the loader family names the default ResourceFetcher and DecodeEngine.
The loading loop and both document packages depend on `resources`.
The facade selects `fetcher`. Only the facade selects
`transport`. The dispatcher routes both buffered and streaming file requests
through the same selected `URLLoader`. The host and pool use `http_exchange`
with the network context's cookie store and preflight cache.
The Fetch packages and the document and loading engines use
`url_loader` for URL operations. Keep the default scheme dispatcher
and HTTP runtime out of those packages. A cache or loader-set handle
must not count as a client of a shared transfer. Keep the Fetch
packages independent of `decoder`. Only decode clients need `decode_contracts`.
`resource_load` receives the document's transport, response allocator and
wake target through `LoadContext`. It has no decode or DOM dependency.
The committed frame binds its own `BlobURLLoaderFactory` through
`LoadContext`. It resolves subresources through the Window's
`PublicURLManager`. Revocation calls `IResourceFetchEngine::RemoveURLFromMemoryCache`
while existing transfers keep their clients. `ForDocument` leaves the
new frame's factory slot empty until commit.
The standalone transport constructor lives in `loader::fetch`, where both
defaults are available.
The Page shares its selected decoder with each fetch context.
`IDecodeEngine::BindServices` fills open slots. Supply
codec instances, raster service and the optional executor in
`DecodeServices`. Use the context's typed operations. It guards ownership
of live document images, lends the per-document wake slot and validates
both binary and downloaded fonts through the same `web_font_base` checks.
Use `IDecodeEngine::Query` for capabilities and live state. Both changes
to a single image (`DecodeUpdate::Image`) and rendering opportunities
(`DecodeUpdate::AdvanceTimelines`) enter through `Update` and return
ordered `DecodeEffects`. Only the latter can advance time, scoped to the
calling Document. Keep release infallible during teardown. Image and video
requests return typed results or jobs. Synchronous and queued image paths
share `ImageDecodeRequest`.
`DecodeEngine::new` accepts `DecodeParts` with live `IBitmapDecodeEngine` and
`IDocumentImageEngine` children. Passing `DecodeServices` selects the default
pair. The document engine installs accepted images synchronously. The bitmap
engine selects deferred sources, explicit pixels and frame jobs. A factory
allows header publication even without an executor. For complete images
with usable headers, the selected bitmap engine creates one
`decode_contracts::DeferredImageDecoder` per resource. It carries the shared
encoded data, metadata, supported sizes and the selected codec factory.
An indexed codec can publish the frame durations, repetition count and
an `ImageFrameDecoder` for the resource. The context supplies the pixel
allocator when creating the `PaintImageGenerator`. The compositor's
animation controller chooses the frame index. Its decode cache keys
pixels by frame and size. Keep the Page codec on its owner thread.
The Fetch and decode contracts may depend on `image_codec` and
`web_font_base`. Keep bitmap codecs and the WOFF implementation out of their
dependency trees. `image_decoders` and `web_font` expose the existing public
names to embedders.

Each LocalFrame initializes its own `IFrameLoaderEngine`. The default
`FrameLoader::new` shares the selected parser implementation. Every frame
binds a fresh load loop to its own DOM, client and resource fetcher. The
parent loader is never invoked to construct a child. Keep frame contracts
in `frame_contracts` and loading contracts in `loader_contracts`. A custom
loader can bind its own `ILoaderEngine` with `InitWithEngine`.
The frame owns provisional navigation, client effect routing, parent load
delay and deferred stops. The selected engine handles
the child's initial empty document before publication, then replaces its
document-specific state on navigation. `loader_engine_with_document`
accepts the selected `Box<dyn IDocumentLoaderEngine>` with its initial
fetch context. The default is `default_document_loader_engine(fetcher)`.
The frame assembly in `frame` selects the default. Keep `load_loop`
independent of `document_loader`. Both depend on `document_state`
for navigation transitions, the retained owners and the parser driver.
Only the document implementation owns response bytes and parser lifetime.
The loading engine orders detach, replacement, policy and history transfer.
`document_loader_with_parser` supplies a frame's `IDocumentParserEngine`.
The frame assembly chooses the default parser. Both document packages use
`parser_contracts` for script turns, parser results and host notifications.
Keep the tokenizer, XML reader and diagnostic scanner out of their dependency
trees. Ask the installed parser for its scanning capabilities.
Carry the same engine across navigation and static commits. Each document
gets one fresh parser. The document loader supplies MIME and synchronization
policy, limits input and delivers preload candidates. `DocumentParserEngine`
selects between the installed HTML and XML engines by MIME. Assemble both
instances with `new`, or use `HTMLOnly` when XML is disabled. The HTML and
XML packages can depend on the parser contracts independently of each other.
Keep the [Loader assembly tree](crates/loader/README.md#assembly-tree)
aligned with the modules checked by `loader_assembly_matches_modules`.
The parser owns its decoder and pause state. Require the selected
`IXMLParserEngine` for SVG.
Pass the frame root to the navigation parser. The detached parser instead
receives the new document node in the same arena through the same contract.
For child `about:` navigations, `OpenAbout` hands the original request and
local body to `IDocumentLoaderEngine::StartLoadingAbout`. The engine owns
the bounded parser, resource turn and completion decision for local and
network responses. Reserve `ParseSuppliedDocument` for a host supplying
complete source. Callers report resource completions and pending images.
They cannot set readiness or force a frame's load event.
Keep concrete DocumentLoader creation out of the browser. The committed
document supplies `LoaderParserServices`. The services create exactly one
`LoaderDocumentPipeline`, including its synchronous `ScriptHost`. The
pipeline borrows only `DocumentParserDriver` from the document loader.
Keep its scheduler, script client and Window bindings in `script_runner`.
The script executor is a weak reference to the selected Window. Check the
same current Window at commit and lend the script client per step. Do not
downcast the parser services, pipeline or executor. The
`<link>`/`<img>`/preload resource clients are the assembly crate
`document_resources`. Outside `crates/loader` code names `loader` (its
`fetch` and `network` topics), `html_parser` for fragment and SVG-document
parsing, and the `image_decoders` codec root. `tools/crate_ladder`
(`loader_three_doors`) checks every package under `crates/loader`.
The value roots `image_resource` and `navigation_values` live in `base/`.
The `image_resource/image_values` leaf exposes only image metadata,
orientation, sizing and request identity. It has no engine dependencies.
The node arena stores immutable navigation metadata and form state contracts.
`navigation_history` re-exports those values and owns mutable HistoryItems,
sequences and UUID creation. The DOM facade binds `IDocumentToken::Token` to
the OS source. The arena keeps lazy token identity and commit observers.
Memory counters stay in `memory_allocator`. The browser serializes a borrowed
`MemoryReport::view()`, including the platform's pressure observation.
`ILoaderEngine` has three doors: `Apply(LoaderMutation) -> Vec<LoaderEffect>`
for every outside input (each variant cites its Blink call),
`Update(LoaderUpdate)` for the lifecycle steps that
may run script, and `Query()`, the borrowed `FrameLoaderQueries` read view.
It also brackets rendering opportunities and runs a bounded script task turn.
Only the installed pipeline runs module steps. The main Window supplies
`ModuleTaskClient` for flushing and microtask checkpoints. Child turns use
the same pipeline call directly. The browser never opens a concrete pipeline.
Capture the committed document's policy, nonce and parser disposition in
`document_resources::ScriptFetchOptions`. Consult them before dispatching
an external script to the selected fetch engine. Keep the requesting
module tree's options through compilation and descendant loads. A client
can explicitly withdraw without cancelling other clients of its transfer.
Cache entries and fetcher control handles are not resource clients.
After a JavaScript URL executes, the Window checks the source Document and
intervening navigations. A primitive string goes to the frame's
`CommitJavaScriptURL`. The loading engine creates a fresh DOM with the
original token and inherited policies, then commits through the ordinary
effect and reply. The client publishes replacement history locally and
keeps the browser navigation callback for ordinary commits. The inspector
observes document installation on both paths. Loader packages
never mutate Layout, Paint, tiles, Renderer or native windows.

**DOM**. The `style_contracts` package defines stable node handles, the borrowed
style document interface, dirty traversal and computed style publication.
The `dom_node` package owns the Document arena, mutations, event paths,
ranges and SVG shape geometry. It implements those queries over the live
tree. `LayoutObject::GetNode` uses this concrete tree. The `dom` package
re-exports `dom_node` unchanged (every `dom::...` path still resolves) and
hosts `LayoutTreeBuilder` (`dom::layout_mapping`, with the
`DOMLayoutMutations` methods that hand tree and frame updates to the
`LayoutEngine`) and the image completions that send Layout its image
catalog (`LayoutMutation::ImagesChanged`). Each text control's cached
selection is DOM state on its element (TextControlElement); Layout and
Interaction read it from the Document. Keep `dom_node` out of the entire
production Style dependency graph. Tests can use it as a dev-dependency.
Input is typed DOM/CSSOM mutation. Output is
retained document state plus the minimal invalidation/mutation facts consumed
by Page, Style, Layout and script bindings. DOM supplies event-path values
from its tree/slot owner (per-scope retargeting, closed-root
visibility); Interaction owns dispatch lifetime and Window routing; bindings
only project those values. DOM owns mutation-observer registration and
script-free interest selection; WebAPI owns JavaScript records, callback
delivery and its microtask queue. DOM hosts Chromium's `LayoutTreeBuilder`
through the boundary-3 transaction. It does not otherwise call downstream
engines and does not own computed layout or pixels.

**Style**: `style` is the facade and lifecycle orchestrator (Blink
StyleEngine and Document's style lifecycle: resolver setup and commit onto the
element). Its sheet branch under `crates/style/sheets/` has a local root
`sheet_update` and four children, `user_agent_sheets` (optional UA
resources and renderer cache), `sheet_sources` (optional source parsing
and live CSSOM edits), `active_sheets` (author collection and
UA prefix reuse) and `rule_sync` (RuleSet synchronization
and the per-document RuleSetCache). Under `crates/style/invalidation/`,
`invalidator` assembles `traversal`
(StyleInvalidator and pending-set traversal) and `rule_changes`
(changed RuleSets, media differences and tree-scope invalidation). In each
branch only the local root directly depends on its children.
The resolution branch under `crates/style/resolve/` has a local root,
`resolver`. It assembles `cascade` and the root of its
`adjustment/` branch, `adjuster`, which selects `appearance`.
Under `resolve/cascade/`, `cascade` assembles `substitution` and
`interpolation`. Preserve the same selection during reentrant property
lookup, animation recascade and single-value serialization. The cascade
owns priority, token recursion, locks and the temporary builder. Both
children must opt in before reusing matched properties.
`style_builder` contains property application and conversion for the
resolver and cascade. Shared element predicates, LayoutTheme system colors
and font staging belong to `style_computed`. Keep those concrete operations
below both the resolver and adjustment.

`style_computed_declaration` owns CSSComputedStyleDeclaration and the
computed-to-CSS property conversions for CSSOM, editing and serialization.
Only `style` imports it and exports `style::css_computed_style_declaration`.
The caller updates style and any required layout before lending the element's
computed style and property-specific layout facts. Both readback and
application use `style_model::properties::css_direction_aware_resolver` for
logical properties. Keep this mapping independent of the property writer.

`recalc` schedules recalc and flat-tree traversal, propagates
StyleRecalcChange and compares old and new ComputedStyles. The document
supplies `resolver` (StyleResolver and the matched-properties cache)
with the selected services. Only the document package imports that
resolution root. The resolver uses `cascade` (StyleCascade and the
temporary StyleResolverState) and `style_builder` to apply declarations.
Resolution, invalidation and document queries all borrow the shared
collector and retained signatures in `matching` (ElementRuleCollector,
StyleRuleMatchingEngine and element and pseudo requests). Under
`matching/`, `matching` assembles `easy_selector` and `selector_checking`.
Both use the live `selector_core` shared with DOM selector queries.
Under `container/`, `container_query` assembles `container_selection`
and `container_evaluation`. Lend the document's selection to each
container query and unit conversion. Keep current and committed maps
with the document. `style_variables` owns computed custom properties,
their persistent storage and typed substitutions shared with the cascade.
Both packages use `style_sheets` (Blink's style-sheet layer:
StyleSheetContents and the StyleRule classes, RuleSet and RuleFeatureSet,
CSSParserImpl, ActiveStyleSheets, MediaQueryEvaluator / MediaValues,
container-query parsing, PropertyRegistry, UA parsing, StyleScope,
@import) → `style_invalidation` (InvalidationSet, PendingInvalidations
and shared tree operations, below `style_sheets` because RuleFeatureSet
builds invalidation sets) → the value packages
`style_parser` (CSS syntax, CSSValue classes) and `style_model`.
The branches share these lower packages. The sheet branch does not
depend on matching, resolution or recalc. Internal packages never depend
on the facade. The kernels work on the concrete Document, Element, sheet,
rule and resolver types. A trait exists only for a Blink virtual class or
an embedder service.
`style_values::css_registry::CreateCSSRegistry` assembles the built-in CSS
capabilities at compile time. Style re-exports the registry through
`style_model`. Animation uses the same selection for CSS effects only.
Script animations keep their timeline, sampling and cascade.
`DocumentEngines` moves the selected `IAnimationEngine` into the first
Document. Commits, child frames and animated SVG images use `for_document`
to retain the selection with independent state. The animation base selects
the clock, CSS and Web Animations. CSS selects transitions and compositor
planning. The cc animation engine executes installed models. See
[`animation/README.md`](crates/animation/README.md).
The parser, rule sets, cascade, computed
values and CSSOM share that selection. Assign each canonical ID once in
`css_modules!` and group shorthands with the longhands they expand to.
Aliases follow their canonical ID. A capability can also own at-rules or
UA resources without owning any property IDs. Keep each consumer and its
state in the owning layer. Use `css_module_storage!` for module-specific
fields that should disappear from reduced builds. Derive shared value
storage from the union of its property consumers in `HasValueFamily`.
Keep parser and computed-value producers in sync with these dependencies.
Gate presentational hints by their target properties while preserving DOM
attributes and attribute selector matching in every build. Custom properties,
variable substitution and script registrations remain in the base.
The document's `PropertyRegistry` handles script registrations separately
from the optional stylesheet declarations supplied by `property-rules`.
The `css-functions` and `mixins` capabilities independently select custom
function rules and mixin expansion. Both use local bindings in the cascade.
Ordinary variable substitution must work when both are absent.
`cssom-editing` owns individual stylesheet rule edits, their source extents,
pending changes and WebIDL writers. Keep rule reads, inline declarations,
computed style and whole constructed sheet replacement in the base. Use
the parser's import policy for constructed sheets, even without editing.
The injected [IStyleEngine](crates/style/style/src/engine/lifecycle.rs)
has only `RecalcStyle()` and `Query()`. Supply the weak document reference
and a per-document `IStyleEnvironment` at construction. Read `GetDirty()`
for media, theme, font, focus, interaction and container changes. Acknowledge
the observed revision only after a successful pass. Keep newer inputs pending.
`Query()` lends a shared read view. Use `AsMut<dyn StyleQueries>` for
on-demand resolution that may populate caches. Edit declarations through CSSOM. Release retained
resolvers via `IStyleDocumentObserver::DidDetach` during document shutdown.
Check for work under a shared document borrow before taking exclusive access.
Keep traversal and element publication on
[IStyleDocument](crates/dom/style_contracts/src/style_document.rs).
Use the same contract for a standalone tree and the full browser pass.
`Root()` returns only the document node index. `Traverse` returns indices.
Read document data with `Query(document.Root()).DocumentInfo()` and
check the arena before resolving a handle. Use the `NodeId`, `FirstWithId`
and `AllWithId` traversal edges for identity and scoped ID lookups.
Keep sheet synchronization (`SetStyleSheet`), environmental invalidation
(`InvalidateStyle`) and pointer targets (`SetUserActionTargets`) explicit.
Count the data and behavior accessible through returned values when
reviewing dependencies. Keep document-specific effects inside the host.
Use the borrowed [style node view](crates/dom/style_contracts/src/style_document/node.rs)
for selector facts. Read live states on demand. Route node relationships
through `Traverse`, including control owners, UA shadow parts, focused
elements and SVG instances. Use `Iter()` for sparse registries.
Keep `Query` read-only for style state. Access per-node recalc bits through
`DirtyFlags`. Publish scrollbar font dependencies, picker appearance and
display lock transitions through explicit document methods. Compute
control styles in Style using facts borrowed from the host. Standalone
hosts can supply `StyleNodeData` without allocating DOM nodes.
Traverse `ActiveTreeScopes` from the root for connected scopes. Read media
and fullscreen presence from `DocumentInfo`. Keep image producers private.
Style borrows image metadata and publishes request and resource IDs, frame
revision and natural sizing. Keep the producer and PaintImage in the
document. Cursor selection acquires the current frame from the hit document
after verifying both IDs. Paint reads the existing resource catalog by ID.
Keep native arena access in the host implementations. Iterate
`GetDirtyTraverser()` directly for both incremental and full traversal.
Use `DrainStyleChanges()` for the sparse recalc queue. Leave unvisited
targets pending on early exit. Borrow `StyleSheets()` for collection metadata.
Enumerate `StyleSheets().Active()` on cache misses, preserving scope and
multiplicity. Use `Root` for the document, follow DOM and distribution
edges with `Traverse`, borrow nodes with
`Query` and publish or clear styles with `SetComputedStyle`. Publish parents
before their descendants. Keep borrows local, preserve sibling order, shadow
scopes and slot fallback. Call `ClearDirty` only after a successful pass.
The document retains changed layout IDs until layout consumes them. Only
the DOM host and its layout-tree implementation access raw `StyleState` in
production. Use `GetDirtyTraverser()` for pending style inputs. Ask the
document about pending layout work and scoped counter styles. Merge
animation changes across font retries before dispatch.
Outside `crates/style` code names only these doors, their values
and the `style::{embedder, mutation, queries}` and value topics (`style::testing` in
tests), and depends on no internal Style package; `tools/crate_ladder`
(`style_three_doors`) enforces it and lists the remaining allowances.
Assembly through `style::embedder` selects the required
`IStyleSheetEngine`, `IStyleInvalidationEngine`, `IStyleRecalcEngine`,
`IStyleResolverEngine`, `IStyleRuleMatchingEngine` and `IContainerQueryEngine`.
Each new document shares these implementations and starts with fresh
pending changes and caches. Pass the same StyleComponents to
`DocumentEngines::default_in` for the initial document and
`default_page_paint` for isolated SVG image documents.
Use one `StyleEngine::new(source, environment, components, metrics, measurement, tracing, unicode)` for defaults, selected
services and successor documents. Bind isolated SVG and staging documents
through the same weak reference. End document borrows before calling
`IStyleEngine::RecalcStyle()` and consume its `StyleChangeSet` directly.
Pass `None` for tracing in a standalone engine, or supply one
`Rc<dyn ITracingProvider>` for the synchronous pass and on-demand resolution.
Nested calls restore the previous provider when the call returns.
Inject an IUnicodeProvider for font-family folding. Style sheets retain
their IURLProvider with the base URL through CSSOM edits and substitution.
The browser supplies icu_text::UnicodeProvider and weborigin::URLProvider.
Reserve the stack-owned fixture helpers for tests.
Only `StyleComponents::default()` chooses the normal algorithms.
Inject optional `Rc<dyn IFontMetricsEngine>` and `Rc<dyn ITextMeasurementEngine>`
instances directly at construction. The browser binds its document cache
at frame attachment. `StyleEnvironment::FontsChanged` only signals invalidation.
The `sheet_update` package assembles `IUserAgentStyleSheetEngine`,
`IStyleSheetSourceEngine`, `IActiveStyleSheetsEngine` and
`IRuleSetSynchronizationEngine`. The document schedules CSSOM edits and
style element updates, retains the inline cache and publishes the owners.
The source engine parses text on demand. A typed-only assembly reports
an error when an update needs unavailable source parsing. Lazy rules
carry the parser selected when their shared state was created.
The invalidation engine computes selector dependencies on cache misses.
The resolver accepts borrowed animation samples and SVG length inputs.
The document manages the update order, input lifetimes and publication. The sheet engine reuses both committed
lists when the document revision and UA sheets match. On a miss the
collector selects live author candidates after the UA prefix. Each entry
keeps its own TreeScope, including repeated adoptions of one sheet.
Collection failure leaves the previous lists and rules intact. Style
translates `StyleSheetError` to `DocumentStyleError` at the boundary. Before
the finish phase the document retains old RuleSets for invalidation and
establishes typed contents. Media changes can require synchronization
without recollection. The selected synchronizer decides which rules to
rebuild. In `rule_sync`, RuleSetCache holds the primary and supplemental
UA indexes, weak sharing entries and last committed medium for one document.
Only synchronization changes those indexes. `ActiveRuleSets` in
`style_sheets` lends current primary rules by sheet identity and revision.
Invalidation borrows this view without depending on the sheet engine or
its cache. The document records physical builds
and commits the medium after the selected sheet engine returns. Detach
releases that cache while other documents keep their own. The document
detaches the resolver, recalc, invalidation, sheets, shared rule matcher
and container query engine in that order. The sheet engine detaches its
synchronizer before its collector.

`UpdateForStyleRequest` runs the selected invalidator after active sheets
are synchronized, including on retries and element queries. The document
calls `StyleInvalidationContext::Finish` once to restrict an element query
and mark the target nodes and their ancestors. The
[recalc root](crates/style/style_invalidation/src/style_recalc_root.rs)
selects the entry for the default recalc walk. Read retained inheritance
inputs directly. Resolve missing parents first. Clear skipped ancestors'
child marks without scheduling them. An injected scheduler that needs
ancestor callbacks can widen the walk. Recalc reads local and child flags
on the live node, allows the selected scheduler to propagate inherited
changes and clears the marks it consumes. Abort clears remaining marks
without acknowledging document changes. The
`invalidator` package assembles `StyleInvalidationEngine`
from two required instances. It schedules attribute, non-subject `:has()` and pseudo-state
batches for `IInvalidationTraversalEngine` and consumes the DOM marks once
per traversal, even for an empty pending map. On incremental updates it
dispatches document, media and shadow-scope rule changes together to
`IRuleSetInvalidationEngine` after DOM changes. The child borrows the old
and current sheet owners and adds subjects to the same dirty set. It
uses the document's selected matcher. Selector keys, collection and retained
signature values live together in `matching`. The
document releases its own state on detach. Both children receive the
detaching document handle. Keep RuleSets, selector caches and
writable DOM access private.

The document supplies the selected `IStyleRecalcEngine` to the
`recalc` walk on each update. The engine decides which visited
elements need resolution and which groups of children need traversal. The walk
keeps the original sibling order, slot assignment and parentless inactive
branches. A script query follows only the requested element's missing
ancestor chain. Normal scheduling cannot widen that query. Keep the
resolution inputs, per-element commit, animation and Layout handoff with
the document. An empty traversal requires no scheduling calls.

`ResolverRuleSets::ResolveStyle` binds the active rules to the selected
`IStyleResolverEngine` for ordinary and ensured elements, highlights,
generated pseudos, overscroll parents and uncached scrollbar parts.
`resolver` validates the request before dispatch and announces font
use on success. Preserve the resolver's builder and dependency facts
through document adjustments and one TakeStyle. Keep match-only editing
and inspector queries on their retained rule collection path.

For a viewport update, use the selected `IStyleResolverEngine::ResolveViewportStyle`
after committing element styles and on the empty-path fast return. The request
lends the document and media for that call. The built-in resolver handles
initial viewport values and root/body propagation in `style_resolver/viewport.rs`.
The document alone commits through `SetViewportStyle` and preserves the old
object when the returned style is equal.

The document owns one `DocumentResolverState` in `resolver`. Pass it
through `ResolverRuleSets::ResolveStyle` on every document path. Only the
selected built-in resolver binds the matched-properties and declaration
caches, on its first accepted request. A custom resolver returning an
inherited result leaves both caches uninitialized. Notify the state of
full and viewport-specific invalidations and weak processing even before
first use. These operations must not allocate either cache. On detach,
`Dispose` releases both owners before notifying the selected services.

The built-in `StyleResolverEngine` assembles an `IStyleCascadeEngine` and
an `IStyleAdjusterEngine`. Only `resolver` depends directly on
`cascade` and `adjuster`. Only `resolver` and
`cascade` use `style_builder` directly. Only the adjuster depends on `appearance`.
The resolver decides when to use a matched-properties cache entry, when to
apply independent inline changes, and when to run another pass for legacy
overlap or animation samples. Its child applies declarations to the temporary
builder. Restore the same MatchResult before handling success or failure.
Only reuse matched properties when the implementation opts in, and only
publish a complete variable dependency proof if every pass supplied one.
For single-value serialization, the document lends a cloned style to the
selected resolver's `ComputeValue`. For custom properties requiring
substitution, call the selected cascade's `ResolveSubstitutions` against
the clone before the declaration can shadow its original value. Apply
the single declaration in the same tree scope through the same engine.
The clone never replaces the live style. Never rematch for this query.

The resolver orders both adjustment passes around the cache. It selects
the style and layout parents and the concrete element, if any. The
adjuster works on the borrowed builder and controls display, overflow,
stacking, decoration propagation, touch action, forced colors and theme
appearance. Even on a cache hit the resolver schedules the uncacheable
pass. It also runs both passes after independent inline changes and
animated recascades. On detach the resolver notifies the adjuster, then
the cascade, for this document.

The default `StyleAdjusterEngine` owns one `IControlAppearanceEngine`. Keep the checks
for a concrete element and specified appearance on the adjuster. The
child handles native control type, author styling, effective appearance
and part-specific dimensions in the uncacheable pass. It borrows the same
builder, sees document detach and has no dependency on the resolver or
Page. System color resolution remains shared with the cascade.

The document handles `TextControlInnerEditorElement` and
`EditingViewPortElement` in `engine/controls.rs`.
Identify the part and its host once per element. Use that host for inheritance
when its computed style is available. Apply the part's custom style after
resolution and before pseudo processing. For an inner editor, adjust white
space after installing user-modify. This element-specific rule remains
available with every resolver and adjuster selection.

The document supplies the same `IStyleRuleMatchingEngine` to resolution,
pseudo rule collection, editing and inspector queries, and rule-set
invalidation. `ElementRuleCollector` keeps candidate order, rejection by
bucket filters, scope, dependency flags even on a miss, the early return
on the first invalidating match, container checks, sorting and transfer.
The matching service in `matching` checks each admitted selector.
The collector prepares one SelectorCheckingContext per request, including
the pseudo ancestor chain. Only the resolved scope, selector and visited
flag vary between candidates. Borrow the same session and a fresh result
for each check. Neither the collector nor the resolver constructs a
concrete matcher during resolution. Match against the same DOM and preserve the originating
element and the dynamic pseudo result.

Trace categories: `style_rules` (sheet and RuleSet work), `style_walk`
(recalc traversal), `style_diff` (style difference) and `style_commit`
(storing on the element) outlive their former packages so traces stay
comparable.

- Input borrows the live DOM/CSSOM facts, pending changes, page environment,
  stylesheet owners and the small font or container inputs it needs. Do not
  pass `&mut DOM`, a Layout engine or general callbacks.
- During element recalc: compare the old `ComputedStyle`, build the new one,
  store that same owner on the element, compute Chromium's diff and reattach
  result, then give Layout the same owner in the same order. Keep unchanged
  style identity.
- No Style-owned result store, no delayed document-wide publish step, no
  second layout-style model. Extra boundary values are only for facts that are
  not in `ComputedStyle`.

**Layout**: `layout` is the facade and the only Layout package other engines
may depend on (besides the shared roots below). `LayoutEngine` wraps the core
engine. Construct it with `new(&LayoutRegistry)`. Browser assembly supplies
the live instance and code to build independent replacements. Neither the
frame nor the layout interface needs an adapter to create a child engine.
`ILayoutEngine` exposes six methods. `UpdateTree` synchronizes document edits,
`UpdateFrame` accepts frame inputs and commands, `UpdateScroll` applies
scroll commands, `Layout()` settles geometry,
`Query()` borrows the read views, and `Fragments()` lends a read-only
`FragmentTree`. Keep writable sources inside Layout. Send commands with
borrowed reply slots when a caller needs their synchronous result. Boundary types are re-exported
explicitly by topic, never as whole packages or `internal` modules. Outside
`crates/layout` code names only those root items and the
`layout::{registry, mutation, lifecycle, result, queries, values, object}`
topics (`layout::testing` in tests), and no production manifest depends on
`layout_base`, a query package or an algorithm package. Inside, the shared roots and
`layout_base` name only shared roots; an algorithm names `layout_base`, the
shared roots and the cited algorithm edges (
`block_layout` → `block_flow`,
`inline_layout` → `inline_formatting` → `line_layout`,
`inline_formatting` and `line_layout` → `inline_runs`,
`multicol_layout` → `column_content` → `block_flow`,
`table_layout` → `table_row` and `table_section`,
`grid_layout` and `grid_lanes_layout` → `grid_tracks`,
SVG → text attributes and text layout). The service edge
`float_placement` → `shape_outside` belongs to the float branch.
The facade assembles that branch through `float_placement`. A query package such as `intersection_geometry` reads
`layout_base` and shared roots. Only the facade selects its implementation.
No internal package names the facade.
There is no adapter layer (`*Backend`, `*Adapter`, `*Collaborators`,
`Production*`, `adapter` modules). A trait stays only for a Blink virtual
class or template parameter with several implementations, an embedder
service or a documented upward facet, marked `// Kept:`. `tools/crate_ladder`
(`layout_three_doors`) enforces it and lists the allowances.
Layout applies `LayoutTreeUpdate` and `LayoutMutation` in `layout_base`.
Attachment and style binding → invalidation
(LayoutObject dirty bits and their container-chain walks) → cache reuse
(LayoutBox::CachedLayoutResult) → algorithms
(`block_layout`, `block_flow`, `inline_layout`, `inline_formatting`, `line_layout`,
`flex_layout`, `grid_layout`, `grid_lanes_layout`, `mathml_layout`,
`multicol_layout`, `column_content`,
`replaced_layout`, `_svg`, `fieldset_layout`,
`table_layout`, `table_row`, `table_section`) →
the resident fragment tree (base modules of `layout_base`;
published to Paint and Interaction through `layout::result`) →
publication. Invalidation, reuse and publication are base modules
(`layout_invalidation`, `layout_reuse`, `layout_commit`) over the concrete
LayoutObject, LayoutBox and LayoutResult, as Blink's are LayoutObject and
LayoutBox methods; they keep their trace names. Shared roots include
`layout_geometry` and `layout_style`. The latter owns `ComputedStyle`,
visited-dependent color resolution and viewport-unit scrollbar calculations.
Style publishes computed values and `StyleUpdateImpact`. Layout and Paint
use `layout_style_paint` to project those values into `paint_input_types`,
which also supplies glyph runs, SVG filter geometry, sticky and overscroll
values to Raster and Compositor. Keep both paint crates out of production
Style dependencies. `foundation` supplies shared base types in `crates/base`.
Everything under `crates/layout/` is one engine: its public surface is the
`layout` facade plus these shared roots; all other `crates/layout` packages are
internal.

- Output is a retained `LayoutResultHandle` and borrowed `LayoutOutput` access
  to resident geometry. Paint and Interaction traverse native
  `PhysicalFragment` / `FragmentItems` pointers through cursors; fragment-local
  Paint data stays attached to those owners.
- Synchronous geometry queries read the same resident fragments and must not
  materialize or cache a parallel document-wide tree.
  `LayoutOptions` supplies the optional pointer, selection, scroll and
  intersection services. Published geometry and live queries consult the
  same instances. `intersection_geometry` computes observer geometry
  from the current tree and borrows the observation's rectangle cache.
  For an implicit root in an embedded document, LocalFrame lends each
  ancestor's LayoutOutput under its document lease. The intersection
  engine clips through the frame owners and projects the result back
  into the target document.
  Query services have no slot in `LayoutAlgorithmSet`.
- Algorithm packages stay separate crates. Most register their slots
  through one function taking the mutable registry. `LayoutOptions.block`
  receives the required `IBlockLayoutEngine`. The default
  `BlockLayoutEngine::new(flow)` holds one `Box<BlockAlgorithm>` for
  intrinsic measurement and full layout. It tries simplified layout
  on the previous result when requested by BlockNode. If reuse declines,
  BlockNode selects the full algorithm by node kind. Block, TableRow and
  TableSection share the base's `BlockChildIterator`.
  Under `crates/layout/inline/`, `LayoutOptions.inline` selects one
  `IInlineLayoutEngine` for object construction and formatting. Both
  registry views must share the same instance. The default
  `InlineLayoutEngine::new(formatting, lines)` owns its item formatter and
  line algorithm directly. The formatter prepares items, maps offsets and
  tries retained edits before attachment. A declined edit leaves old items
  intact for normal invalidation. Block lends the paragraph callback through
  `IInlineContainer`. Inline owns paragraph state, line reuse, fitting and
  the `LineBreaker` for each attempt. Its `ILineLayoutEngine` measures
  intrinsic widths and selects the items that fit one line into a borrowed
  `LineInfo`. Inline builds the line box. Within a text item,
  `ShapingLineBreaker` uses the prepared shape and the selected font to
  reshape ranges at unsafe breaks. Both paths share UTF-16 range operations
  in `inline_runs`.
  `inline_layout` adjusts anonymous combined text during creation, style
  propagation and font rebinding through `UpdateAnonymousTextCombineStyle`.
  Derive its width from the resolved vertical parent font before switching
  to the horizontal font.
  FontEngine dispatches each uncached run through the selected font.
  `LayoutOptions.grid`
  and `LayoutOptions.flex` each accept one engine covering named and
  anonymous object creation, object operations, Measure and Layout.
  The defaults live in `grid_layout` and `flex_layout`. Both registry
  views of a family must share one instance. Grid owns two-dimensional
  placement, its sizing tree and its subgrid cache. Grid and Grid Lanes
  use `grid_tracks` for line resolution, item data, alignment, track
  geometry and sizing. Each algorithm owns its placement state.
  For CSSOM, LayoutBox lends the last completed result to its selected
  Grid or Grid Lanes engine. Only that engine interprets its algorithm
  data. Return one axis per request, including its sizes, explicit
  start, auto-repeat track count and valid subgrid span. Page releases
  the layout lease before Style serializes line names. Keep unzooming
  in Layout output and serialization in Style.
  `LayoutOptions.grid_lanes` and `LayoutOptions.mathml` each take one
  host engine for named and anonymous blocks, Measure and Layout.
  Both options default to `None`. Grid Lanes uses the `GridLanes` class.
  The Flex and Grid Lanes engines select the logical overflow sides
  through `OverflowSides` on the same instance that created the box.
  LayoutBox converts the pair to physical sides for the box's writing
  direction. The fragment builder, positioning and scrollable overflow
  calculation consume that choice. Grid Lanes applies any track reversal
  shift to the final collection before sharing it. Its inflow bounds
  include empty tracks and the occupied extent of the stacking axis.
  The opt-in `mathml_layout` engine uses `MathMLBlock` for rows, spaces,
  padded content, fractions, radicals, scripts and anonymous blocks.
  Block insertion calls the owning document's
  `IMathMLLayoutEngine::AddChild`. The bundled engine
  groups the children of each `msqrt` or `mpadded` in one anonymous
  math row. Style resolves the padded element's attributes. Layout
  measures the row and sets the box metrics independently of the
  content offsets. Indexed roots use the two in-flow children directly.
  On a math-style change the
  document's engine answers `NeedsLayoutOnMathStyleChange`. The bundled
  engine remeasures under/over elements so movable limits can change
  between stacked and side placement. Its `MathMLBlockFlow` tokens use the
  document's Inline engine for text-only content and Block for empty
  or mixed content. This includes ordinary operators. The enclosing
  math row applies spacing around the outermost embellished operator
  in both Measure and Layout. For stretchy and display-size operators,
  the row supplies stretch targets through ConstraintSpace. MathML
  owns sizing and alignment. FontEngine selects or assembles glyphs
  from the primary font. Paint consumes the fragment's MathMLPaintInfo.
  The selected font supplies token ink bounds and shared math metrics
  for Layout, Paint and Table.
  Grid Lanes remains independent of Grid. Style owns its CSS exposure gate.
  The opt-in `grid_lanes_layout` engine sizes tracks on one axis and
  stacks children on the other. Group items by span and baseline group
  for sizing. Share measured contributions across candidate positions.
  Keep these groups and virtual items local to the Grid Lanes sizing
  pass. Only ordinary Grid boxes enter Grid's recursive sizing tree.
  A Grid Lanes child of Grid resolves its own tracks, including implicit
  tracks when the child declares `subgrid`.
  Resolve intrinsic repeat sizes before computing the final repeat count.
  Keep running positions local to each pass. Only ordinary automatic
  placement advances the cursor. Dense packing reuses the measured
  child on an equal-sized span and leaves the cursor in place.
  Track skipped space only for dense packing or stacking-axis alignment.
  When an ordinary Grid child inherits the Grid Lanes track axis, pass
  its resolved span and the retained tracks through the constraint space.
  Ask the selected Grid engine for descendant spans and edge adjustments
  for intrinsic sizing and baseline alignment, including on fixed tracks.
  Keep their two-dimensional placement in Grid. Only the direct child
  advances the Grid Lanes cursor. Follow Blink's separate constraint
  paths for whole-container placement and individual fragments. Both
  use the resolved area. A child fragment gets its current offset and
  lays out without an inherited Grid subtree.
  Grid and Grid Lanes share track baseline calculations in `grid_tracks`.
  When collecting Grid Lanes baselines, place ordinary in-flow items on
  the final tracks. Skip subgrid containers and measure their contributing
  descendants separately. Include the shared baselines in the inherited
  track data and in child cache comparisons. Retain the assigned spans
  and start with fresh running positions for final placement. Only the
  final pass adds children to the container fragment.
  Grid and Grid Lanes share the centers of gaps between non-collapsed
  tracks in `grid_tracks`. For Grid Lanes with visible rules, record
  final in-flow spans and forward starts only in Layout. Publish gap
  geometry on the fragment after stacking-axis alignment. Use the
  fragment's intersection walker to identify segments blocked by spanners.
  Cross-gap value lists restart per lane. Flex keeps one list across
  lines. Paint applies the scrolling contents clip to gap rules.
  Grid and Grid Lanes resolve positioned edges in `grid_tracks` against
  existing tracks only. Grid Lanes retains its final track geometry,
  repetition count and implicit start offset in the layout result.
  Its installed engine supplies the containing rectangle to out-of-flow
  layout. Static alignment changes invalidate the parent that placed
  the child, which can differ from the child's containing block.
  The `replaced_layout` engine in
  `LayoutOptions.replaced` owns creation, image and video updates,
  natural sizing, Measure and Layout. BlockNode passes the intrinsic
  geometry to Measure before its general width cache. Only Layout
  constructs the fragment builder.
  Under `crates/layout/multicol/`, `LayoutOptions.multicol` accepts
  one engine for intrinsic sizing, layout and spanner invalidation.
  The two registry slots share that instance. The default
  `MulticolLayoutEngine::new(content)` owns one required column
  algorithm. It measures anonymous content and lays out real column
  fragments during balancing, retries and continuation. The default
  `ColumnContentEngine` owns block formatting inside each column.
  The shared block alignment calculation lives in `layout_base`.
  The private `multicol_layout/src/geometry.rs` resolves column widths,
  wrapping, row capacity and gap offsets once per Layout call. Wrapped
  lines restart inline progression with the outgoing column token.
  In a nested multicol the container's break token carries the inner
  column token. Only an unfinished row contributes private progress
  data. The same document selection handles both levels. The private
  `multicol_layout/src/parts.rs` walker resumes each split spanner before
  its siblings and the remaining column content. Earlier-break retries
  use the same injected column algorithm.
  The multicol parent measures spanners separately after combining the
  regular column widths. It follows the path and token returned by column
  layout, lays out each spanner through its own node, then resumes flow.
  The positioning service handles trial columns before the parent accepts
  a line and finalizes fragmented descendants before the next spanner.
  For positioned content beyond the last column, the installed multicol
  engine prepares the next column and lends its layout inputs to the
  positioning pass. The optional `LayoutOptions.paged` owns Measure,
  Layout and extra page creation through one `IPagedLayoutEngine`.
  The default registry assembled from `LayoutOptions::default()` installs
  `PagedLayoutEngine::new(container, area)`. A bare registry omits it.
  `PageContainerEngine` measures one window and wraps the accepted area.
  `PageAreaEngine` lays out document content in that window. The scheduler
  holds both algorithms, retries the same page when its name changes and
  lends the existing border box to the container on a total-count pass.
  The two children have no dependency on one another.
  LayoutEngine's `FragmentainerPass` holds the input break for one page
  or column sequence. Only `Advance` accepts the candidate continuation.
  Paged layout chooses when to retry a page name. Multicol chooses when
  to retry a line for balancing. The first accepted page area sizes the
  initial containing block for positioning.
  Table sections can repeat in columns without pagination.
  Both Table and positioning borrow the document's
  `LayoutOptions.repeater` through BlockNode. The default service in
  `fragment_repeater` uses ordinary layout for the first occurrence,
  then owns repeated copies and their break tokens. An omitted service
  rejects repetition only when requested.
  `LayoutOptions.out_of_flow` accepts an optional positioning service.
  `inline_layout` bundles the default in `out_of_flow`. The container
  lends its instance to `BoxFragmentBuilder` after final sizing and
  anchor propagation, including on simplified layout. A missing service
  rejects pending descendants. Child algorithms keep Measure and Layout.
  Under `crates/layout/floats/`, `LayoutOptions.floats` selects
  `FloatPlacementEngine::new(shapes)` in `float_placement`. The
  optional child in `shape_outside` computes exclusion contours.
  Block and Inline borrow placement from the float's object table.
  Width queries can lay out a child and reuse that result for placement.
  The float owns its shape cache. Style or reference geometry changes
  invalidate that cache and affected lines.
  Under `crates/layout/forms/`, `form_controls` supplies the optional
  `LayoutOptions.forms` object, editor and intrinsic sizing service.
  `fieldset_layout` supplies `LayoutOptions.fieldset`. One instance
  creates fieldsets, maintains the anonymous content box and handles
  Measure and Layout. A fieldset with ordinary children can run without
  the text control service.
  `list_markers` supplies the optional `LayoutOptions.list` object service
  for block and inline list items, marker text and geometry, and the
  ordinals read by editing. Both item classes dispatch style changes to
  that service. Retained items and ordered lists use `UpdateFromElement`
  for ordinal inputs. Resolve default marker text from the attached item's
  ordinal during measurement or inline collection. Block and Inline own
  Measure and Layout.
  Under `crates/layout/table/`,
  `table_layout` supplies `TableLayoutEngine::new(row, section)`. The host
  passes this engine in `LayoutOptions.table`. Its object and algorithm slots
  share one instance. BlockNode borrows each child from that instance on
  dispatch. All three algorithms implement both Layout and Measure. Table
  measures cells directly. Blink marks intrinsic row and section sizing
  unreachable. The common cell constraints live in `layout_base`.
  `LayoutOptions.svg`
  accepts a live `Arc<dyn ISvgLayoutEngine>`. Under `crates/layout/svg/`,
  `layout_algo_svg` exposes `SvgLayoutEngine::new(paths, attributes, text)`
  and the two text packages through the Layout facade. The embedding
  supplies the native path service. Only the SVG parent depends on the
  two child packages. InlineNode and FragmentItemsBuilder borrow the
  installed SVG engine from the owning object. The embedding registers
  each selected package once in a fixed order. `LayoutEngine::new` takes the
  registry. The engine freezes it once and shares the same registry with
  the resident tree and successor documents. Borrow the installed engines
  for each dispatch. Per-node algorithm state belongs to each invocation.
  `ILayoutAlgorithmEngine<L, M, R, S>` pairs Layout and Measure. The slot
  selects the two borrowed inputs and the two result types. Block and
  Inline use the default fragment result and intrinsic widths. A page
  container returns `PageGeometry` from Measure. Float positioning and
  out-of-flow processing have their own contracts.
  Object construction uses `ILayoutObjectFactory`
  and `IAnonymousLayoutBlockFactory`.
  The object engine for a family pairs its constructors with the virtual
  methods that depend on the returned subtype. Existing objects dispatch
  through the set retained by their tree, including during nested layout.
  Package-specific sizing and reuse belong on the installed algorithm.
  After a pass, use the object's construction table or its own LayoutView's
  registry for queries. Never retain the last pass's dispatch on a thread.
- `LayoutOptions.geometry` carries the embedding's `IShapeCoverageEngine`
  and `IPathMeasureEngine` instances. Bind them to the resident LayoutView
  and preserve them across document replacement. Layout passes neutral
  paths and borrowed A8 rows through these interfaces and owns CSS units,
  motion distance and exclusion policy.
- Keep target selection in Interaction's installed hit-testing engines.
  Layout supplies geometry and the borrowed fragment result. Paint supplies
  the committed layer order. Never route a point-to-target request through
  `LayoutQueryRequest` or make Layout choose a hit policy.
- Read published occurrences through `Fragments()`. Use `Root()?.GetChildren()`
  for immediate children and `Iter()` for depth-first preorder. Preserve physical
  order and inline occurrences without a parallel fragment index. A view
  must not expose an engine, native cursor, LayoutObject, lease or writer.
- Fragment reads and writes share the same publication-scoped `FragmentId`.
  For a single query use `LayoutQueryRequest::Fragment`. In a loop borrow
  the tree once, use `tree.Query(id)` and read the fields needed. Keep
  pre-publication focus and reading-flow queries keyed by DOM node.
- Use `WriteFragmentPaintData(id, edit)` for changes to a single published
  occurrence. Obtain a scoped `FragmentId` from `Id()`, `ChildIds()` or `Ids()`.
  A DOM ID cannot distinguish line breaks or repeated fragments. Reject stale
  or foreign publications before editing. Never retain a mutable reference in
  a Paint tree node or cast its read-only payload to a writable pointer.
- Use `PaintInputScope::WithPaintInput` for independent paint work and
  `WithChildPaintInputs` for the prepared child frames of one local root.
  No prior iteration is required. The native hit-test adapter opens
  `WithNativeFragments` internally. Keep this cursor out of public frame
  traversal and keep the full engine out of `FrameView` consumers.
- Where Chromium code outside `core/layout` reads a LayoutObject or PaintLayer
  directly (hit testing, cursor selection, LayoutTreeBuilder), the facade
  re-exports that type under a named topic with a citation; tests use the
  hidden `layout::testing` module.
- Layout owns the resident LayoutObject tree and the translated LayoutNG
  algorithms. It does not parse CSS, fetch resources, record final paint
  commands, raster or present.

**Paint**: [PrePaint](crates/paint/prepaint/README.md) (property trees,
coordinates, culling, invalidation and retained-state proofs) → `paint_walk`
(PaintLayerPainter, paint order, phases, culling; dispatch by object type) →
the painter family crates (`paint_painter_box`, `_inline`, `_text`, `_table`,
`_svg`, `_forms`, `_replaced`, `_mathml`), over `paint_painter_base` (core/paint painter infrastructure: PaintInfo,
`PaintObject`, the `PaintContext` around the platform `GraphicsContext`,
ScopedPaintState, ObjectPainter helpers, the `PaintRecordBuilder` and the
`PainterRegistry`) → records
into `paint_artifact`. `paint` is the facade and lifecycle orchestrator; it
also completes and publishes the `PaintArtifact` (`paint_commit` module) and
builds the cc::PaintRecord over it.
`PaintEngine::new` takes the allocator, boxed `IPrePaintEngine` and
`IPaintLayerPainter` instances and a `PainterRegistry`. The selected layer
painter enters once per recording root, including node and selection drag
images. The default `PaintLayerPainter` recurses directly within its borrowed
walk. A retained frame keeps the persistent subsequence index in place.
The registry owns optional boxed family implementations
(`IBoxPainter`, `IInlinePainter`, `ITextPainter`, `ITablePainter`, `ISVGPainter`, `IFormsPainter`,
`IReplacedPainter` and `IMathMLPainter`). Each family exposes
`registration::Register(&mut PainterRegistry)` to install its default instance.
The default `paint::registry::Full` calls them in a fixed order, respecting
the embedding's SVG selection. Restricted hosts supply their own registry.
A required family fails by name if reached while absent. Recordings borrow
the same instances through `PaintContext`. Document replacement resets
PrePaint and drops document caches while preserving the selected engines.
`PrePaintEngine::new` takes the allocator and boxed `IPaintPropertyTreeBuilder`,
`IPaintInvalidator` and `ICullRectUpdater` instances. The walk owns the Layout
leases and live property store. Its fragment visits borrow those components,
including retained updates and the special-paint cull override. Scroll
admission asks the same updater whether the scroll requires a new cull.
The `prepaint` package selects `paint_properties`, `culling` and `invalidation`.
Only `PaintInvalidator::new` assembles `IObjectInvalidationEngine`,
`IBoxInvalidationEngine` and `ICellInvalidationEngine`. It applies cell
ancestor changes through the selected object engine and resets all three
children in place. Shared visit data lives in `prepaint_data` and
`invalidation_data`.
The walk and cross-family calls dispatch through the registry. Calls
inside one Blink painter family stay direct. Box controls fragment traversal
and dispatches text, text-combine and forced-color backplates to Text.
Text owns glyphs, highlights, decorations and IME markers. Layout exposes
the line's position relative to a text item. Text snaps the line once
at its actual paint offset for the glyphs, ink and selection clip.
The selection background keeps the unrounded offset. Inline paints
inline boxes and line boxes. A family depends on
`paint_painter_base`, `paint_artifact`, `prepaint`, `layout` and value
roots, never on another family (a family's unit tests may name the
families they paint through as dev-dependencies); only the `paint` facade
names the families, and `paint_walk` names none. `tools/crate_ladder`
(`paint_painter_families_register_only`) enforces it. Each family keeps
the trace span names it records under.
Shared roots: `paint_artifact` (Blink platform/graphics/paint:
PaintController, DisplayItem / DisplayItemList and the recorded paint op
`DisplayItem` / `PaintOpType`, PaintChunker, the `PaintRecording` artifact,
the subsequence cache and recorder scopes, paint property trees,
GeometryMapper, CullRect, paths and filters; names no Layout crate — the
painted object reaches its recorders as a `DisplayItemClient`),
`paint_shape` (style-dependent shape builders over `paint_artifact`
geometry: BasicShape and border-shape paths, ContouredBorderGeometry from
ComputedStyle, path hit-test factories), `paint_skia` (Skia path values
for geometry services) and `paint_chunk_conversion` (Blink
platform/graphics/compositing's drawing half of PaintChunksToCcLayer:
ConversionContext switching a PaintChunkSubset's chunk states into a target
PropertyTreeState into a cc::PaintOpBuffer or DisplayItemList, with
ChunkToLayerMapper and the live property node handles, PropertyTreeState,
PaintChunkSubset and GeometryMapper context it runs on; Paint's
PaintArtifact::GetPaintRecord (whole-artifact records for document images
and PaintRecordBuilder's nested records such as SVG markers, written in
the artifact's own op vocabulary by `artifact_record`) and Layerize's
ConvertInto both call it, so
it is a value root naming only `paint_artifact`, `cc_paint` and the cc / gfx
value roots). core/paint code that reads Layout fragments
(PaintLayer classification, fragment border edges and radii) lives in
`prepaint`.
`PaintEngine` has two doors: `Apply(PaintMutation) -> LifecycleInvalidation`
(every outside input, changed in place, reporting the dirty phases) and
`Update(PaintUpdateInput, Until) -> PaintUpdateResult` (`Until::PrePaint`,
a read barrier; `Until::Paint`, the commit; `Until::PaintRecorded`, a
documented gap holding the PaintController open for document-image
containers). The caller only names the target; Paint decides how PrePaint
starts (pending deferred updates, retained walk, direct scroll update) and
returns direct-update outcomes in the result. Outputs are borrowed reads:
`Artifact()` (the committed `PaintArtifact`, for Layerize) and `Query()`
(a `paint::queries::PaintQuery` view over the live PaintLayers, for
Interaction hit testing). Outside `crates/paint` code names only these
doors and the `paint::{registry, mutation, artifact, queries}` topics.
The assembly root can supply a restricted table through `paint::registry`.
Document resets preserve the selected table and clear per-document state.
Tests may also name `paint::testing`. `tools/crate_ladder` (`paint_three_doors`)
enforces it.
Trace categories: `prepaint`, `paint_walk`, and for the recording counters
and spans `paint_reuse` (cache hits), `paint_record` (ops and items),
`paint_chunk` (chunking) and `paint_commit` (publication); these names
outlive their former packages so traces stay comparable.

- Output is the `PaintArtifact` (display items, paint chunks naming the live
  property nodes, resource-dependency indices), borrowed by Layerize. Paint owns no network,
  DOM/Layout mutation, tiles, raster resources or render target.
- PrePaint walks the Layout fragment cursor and writes each occurrence's
  FragmentData (`PrePaintFragmentData`: paint offset, ObjectPaintProperties,
  local border box state, cull rects) into its slot on the Layout-owned paint
  sidecar. PaintLayer state and stacking lists live on Layout's PaintLayer.
  There is no retained PrePaint tree; the builder's per-visit node is scratch
  output. Keep sidecar addresses and client identities stable across targeted
  updates; pass references plus an opaque lifetime owner. Do not clone
  `FragmentPaintData`, publish a second Paint-input snapshot, or run an extra
  whole-fragment validation walk.
- Paint walks the PaintLayer stacking lists and the fragment cursor's
  children, and reads only those owners: each painted `PaintObject` is a
  cursor, its FragmentData and the walk context.
- Retained PrePaint data is limited to Chromium's derived FragmentData,
  ObjectPaintProperties, PaintLayer, invalidation and cache state. It must
  never become another copy of Layout's geometry or fragment payload.
  FragmentData is Chromium's: PaintOffset LOCAL to its
  LocalBorderBoxProperties transform, the ObjectPaintProperties slots,
  LocalBorderBoxProperties and the cull rects; painters record in that
  local property space. A visit that needs no property update derives the
  context it hands its children from the FragmentData (PaintOffset,
  ContentsProperties, the stored cull rects), as Chromium's builder
  advances its context past the existing nodes; no child context is
  stored. Beside it, a small Rechrom-only sidecar (`RechromPaintData`)
  keeps only paint values Layout or the paint walk cannot yet provide: the
  inline continuation outline group, the resolved mask layers and MaskClip
  source rect, non-layer cull rects and the fixed-background flags.
- Paint property nodes belong to the document sequence that built them.
  Their mutable members (change markers, cc node ids), the GeometryMapper
  cache generations and the root sentinels are sequence-confined
  (`paint_artifact::property_cell`): node members are read and written through
  the `PropertyAccess` proof; other threads may only hold and drop the
  `Arc`s.
- A property node is one live object per ObjectPaintProperties slot, updated
  in place by PrePaint (Chromium `Node::Update`); its identity is its pointer.
  Artifacts, cached chunks and handles name these live nodes directly: no
  node snapshots, published trees, link resolvers or rebinding. Retained
  values that must stay old (raster invalidation, retained-scroll coverage)
  are captured as values. A property change that needs a full
  PaintArtifactCompositor update crosses to Layerize as the artifact's
  `property_tree_update_generation`, never by comparing nodes.

**Layerize** (`crates/layerize/`) is cc's main side. The `layerize` facade
owns the three doors, attachment, ProxyMain and the main-frame lifecycle.
Follow the selected instances down the directory tree.

- `main_paint/layerize_paint` assembles `layerize_picture_recording` and
  `layerize_scrollbar_raster`. It binds the geometry mapper, conversion
  services and raster diagnostics to the attachment's cc values.
- `main_layer_tree_host/layerize_host` assembles `layerize_layer_update`
  and `layerize_commit_preparation`. Update the property trees before
  selecting layer IDs. The resident tree dispatches PaintContent. Collect
  dirty rects before activation. Keep unwind, frame numbering and protected
  lease creation with the host.
- `paint_artifact_compositor/layerize_compositing` owns the Blink PAC,
  layerization, property tree conversion, the cc-layer part of
  PaintChunksToCcLayer, raster invalidation and canvas publication. It
  borrows services from `layerize_paint`. The drawing half of conversion
  lives in the shared `paint_chunk_conversion` value root.
- `shared/layerize_commit` owns proxy messages, task queues, the protected
  lease and ProxyMainState. `shared/layerize_layer_tree` owns resident cc
  layers, LayerTreeHost storage, CommitState, ThreadUnsafeCommitState,
  property trees, AnimationHost and the layer push contracts.

The layer tree sits below the commit vocabulary as
cc/layers and cc/trees/layer_tree_host sit below cc/trees/proxy_main:
`CommitState` holds the concrete `LayerRef` / `LayerBorrow`, layers push
concrete values, and `LayerTreeHost` reaches ProxyMain only through its
cc::Proxy (`ProxyMainSink`, marked `// Kept: cc::Proxy`), one call per
Proxy request. `layerize_commit` re-exports every `layerize_layer_tree`
module under its own path, so the impl side names the layer types through
the commit vocabulary only. The cc main layers name only the cc-side
`MainLayerServices`, never a Blink type.
`layerize::host::LayerizeEngine::new(paint, host, compositor)` takes three
engine instances from `layerize::host::assembly`. Each attachment asks
`IMainPaintEngine` for services before creating the main host, then lends
a layer context to the PaintArtifactCompositor (PAC). The same paint engine
converts drag and video records. Share one cc paint value owner across
recording, PAC, the commit lease and ProxyImpl.
`PaintArtifactCompositorEngine::new(layerization, property_trees)` selects the
paint chunk walk and the Blink-to-cc property tree conversion. PAC owns
fast path eligibility, old layer matching, transform decomposition and
publication. Use the same `IPropertyTreeEngine` for direct updates and
scroll queries. A full update borrows one `IPropertyTreeBuilder` until
the late anchor passes finish. Keep viewport registration, scroll node
ordering, sequence numbers and root child publication in PAC.
`PropertyTreeEngine::new(transforms, clips, effects, scrolls, surfaces, synthesis)`
selects the node converters, render surface policy and synthetic clip engine.
`ClipSynthesisEngine::new(masks)` selects the rounded corner or picture
mask policy. PAC owns the persistent clip cache. The manager owns parent
traversal, ID registration, cross-tree links, the effect stack, mask
publication after content and bottom-up propagation. Direct updates use
the same matrix, opacity and cull rectangle implementations as full updates.
`LayerizationEngine::new(merge)` owns effect
group traversal, nearest-first search and overlap barriers. Its merge
engine receives only a candidate, a guest and borrowed merge inputs.
A rejected merge must leave the candidate unchanged.
`MainPaintEngine::new(pictures, scrollbars)` selects the picture recorder
and scrollbar rasterizer. Keep scroll offset resolution on PictureLayer,
repaint and UI resource decisions on PaintedScrollbarLayer, and theme
selection and dirty flags on the scrollbar delegate. The host owns the
stable tree allocation and issues protected commit leases. The layerizer
attaches the root on the first prepared update and waits for commit
release before destroying PAC and detaching the root. Keep the selected
engines across reattachment.
`LayerizeEngine` has three doors: `Apply(LayerizeMutation) ->
LifecycleInvalidation` (every outside input), `Update(LayerizeUpdateInput {
artifact }) -> Result<LayerizeUpdateResult, LayerizeError>` (Blink
`LocalFrameView::PushPaintArtifactToCompositor` →
`PaintArtifactCompositor::Update`) and `Query()` (a
`layerize::queries::LayerizeQuery` view), plus construction, `Shutdown`
and the factory methods for video and embedded Surface layers. The other public topics are
`layerize::host` (`ProxyMain`, `ProxyMainState`, `ProxyMainClient`,
`MainFrameClient`, `MainFrameResult`, `MainHostParams`,
`CreateMainHostParams`; commit deferral is
`ProxyMain::Start/StopDeferringCommits`) and `layerize::commit`, the
commit vocabulary shared with the impl side (`CommitState`,
`ThreadUnsafeCommitState`, cc property trees, cc paint records and display
lists, proxy messages, `CompletionEvent`, push-target traits, the main
`MainPropertyTrees`, and the cc owners both hosts hold: the one
`AnimationHost` class for the main and the impl instance, `MutatorHost`,
`SwapPromise`, UI-resource and view-transition requests). There is no
adapter or backend layer and no type family on either side: CommitState
and the commit values name the concrete cc and Blink types (Skia values
are `SkRegion`). The push-target traits (`MainLayerImpl`,
`MainLayerImplTree`, `LayerImplFactory`, the `*ImplTarget` facets) remain,
marked `// Kept: boundary-6 push target`, because the impl LayerImpl
lives in a crate above. Blink
paint property nodes are read only here and, through their handles, in the
`paint_chunk_conversion` value root.
Outside `crates/layerize` code names only the doors and the
`layerize::{mutation, queries, host, commit}` topics (`layerize::testing`
in tests). The main compositor uses those public doors. The impl compositor
names only the commit vocabulary and may depend
on `layerize_commit` directly. Layerize packages depend only on the cc
shared roots (below), never on a Compositor impl package or the
`compositor` facade. `tools/crate_ladder` (`layerize_three_doors`) and
`crates/layerize/layerize/tests/layerize_boundary.rs` enforce it. Trace categories:
`layerize` (`Layerize.*` spans: ProxyMain, LayerTreeHost, PictureLayer and
RecordingSource updates) and `compositor.layerize` (PaintArtifactCompositor
full and fast-path updates, pending layers, property-tree conversion).

**Compositor**: cc's impl side, two loops driven by `compositor_scheduler`
(BeginFrame state machine; commit, activation and draw action selection),
with `ProxyImpl` receiving the commit.
`CompositorEngine::new(scheduler, tree_sync, input, animations, image_animations, scrollbars, controls, viewport, page_scale, image_decode, pools, shared_images, buffers, tiles, draw, frame, host)` receives
`Rc<dyn ISchedulerEngine>`, `Rc<dyn ITreeSyncEngine>`,
`Option<Box<dyn ICompositorInputEngine>>`, `Option<Box<dyn ICompositorAnimationEngine>>`,
`Option<Box<dyn IImageAnimationEngine>>`, `Option<Box<dyn IScrollbarAnimationEngine>>`,
`Option<Box<dyn IBrowserControlsEngine>>`, `Box<dyn IViewportEngine>`,
`Option<Box<dyn IPageScaleAnimationEngine>>`, `Rc<dyn IImageDecodeCacheEngine>`,
`Rc<dyn IResourcePoolEngine>`, `Rc<dyn ISharedImageEngine>`,
`Rc<dyn IRasterBufferProviderEngine>`, `Rc<dyn ITileEngine>`,
`Rc<dyn IDrawEngine>`, `Rc<dyn IFrameEngine>` and
`Box<dyn frame::assembly::ILayerTreeHostEngine>` on the impl sequence.
`Initialize` creates the host, derives scheduler settings and starts the
scheduler before publishing the active proxy (cc/trees/proxy_impl.cc:141-155).
The input engine attaches before scheduler startup and detaches after host
shutdown. The default instance owns the input proxy and its pending events.
`CompositorInputEngine::new` takes an `Rc<dyn ICompositorHitTestingEngine>`.
The active host borrows that engine for point, touch, wheel, scroll-layer
and frame attribution queries. Only current-tree identities cross back to
cc input. Interaction owns DOM and caret hit testing independently.
With `None` the host skips input handler creation and continues to process
committed property trees, scroll offsets, animations and frames.
The animation engine attaches independently. ProxyImplInit carries immutable
curve settings. Only the selected animation engine creates an impl AnimationHost.
The main animation owner is accessible during the protected commit through
`AnimationCommit`. Passing `None` skips the impl animation graph and events.
The image animation engine attaches independently and owns its delayed tasks
and per-image playback state. Picture layers borrow `IImageAnimationFrames`.
Passing `None` skips animation metadata collection in the discardable image
map and selects frame zero. The host still activates resident tiles.
The scrollbar animation engine creates one controller per overlay scroll
element and advances borrowed controllers. Passing `None` preserves scrollbar
layers and skips animation registration and flash tracking. The browser
controls engine consumes scroll deltas and publishes top and bottom offsets.
Without it, the viewport receives the full delta and reserves no controls inset.
The viewport engine owns pinch state and handles inner and outer scroll,
snap and scrollbar clamping. Nested input operations reborrow the same
viewport. The optional page-scale animation engine samples timed zoom.
With no engine the host applies the clamped endpoint on the next impl frame.
Shutdown returns the same host engines to the compositor after detaching them.
The scheduler engine borrows
`SchedulerContext` to choose actions, BeginFrame subscription and deadline mode.
The cc scheduler owns timers, state transitions and action execution.
The same tree sync instance handles Commit within the protected lease and
Activate on the scheduler's activation action. LayerTreeHostImpl owns the
active, pending and recycle slots. `TileEngine::new` receives a shared
`PictureLayerEngines` and boxed `ITileStoreEngine`,
`IImageControllerEngine`, `ITilePriorityEngine`, `ITileAssignmentEngine`
and `ITileTaskEngine` instances. `PictureLayerEngines::new` takes boxed
`IPictureLayerTilingSetEngine`, `IRasterScaleEngine` and `ITileSizeEngine`.
Each layer applies scale decisions and owns its tile size cache. Picture
layers use the same set engine for initial creation and resource recreation.
Each set shares its
`IPictureLayerTilingEngine` and `ITilingPriorityGeometryEngine` with
other sets while retaining its own tilings and visible rect history.
`PictureLayerTilingEngine::new` shares `ITileReuseEngine`,
`ITileInvalidationEngine`, `ITileRequirementEngine`, `ITileOcclusionEngine`,
`ITileRankingEngine` and `ITilePredecodeEngine` through one `Rc<TilingPolicies>`
per resolution. They borrow the live tilings, selected tile and invalidation
region. Queues own traversal order. Ranking classifies each tile, accepts
the iterator's region when known and computes the bin and screen distance.
The tiling writes activation and draw flags before computing priority.
Predecode consumes that priority and also handles checker image queries
during queue admission. Resource traversal uses the same occlusion engine with
a lazy twin lookup. Activation moves pending tiles into the active tiling
and rebinds their ids in the resident store.
The host retains the tile engine across attachments. Each attachment calls
`ITileEngine::CreateManager` once for its own `Box<dyn ITileManager>`. The
manager validates posted commands and reports accepted refills to the
engine. Each manager has one `ITileStore` mapping stable ids to the current
tile locations. Picture layers borrow `ResidentTiles` for id allocation,
twin transfers and release. It keeps the same index across frame sink
changes and clears the pool binding after task cleanup.
Each local frame sink calls `IResourcePoolEngine::CreatePool` once. The
host owns the resulting `Box<dyn IResourcePool>`. Tiles and raster providers
borrow that pool. The display returns exported resources through the same
frame sink and the original pool generation's weak callback. A live
`InUsePoolResource` moves back to its owner before the resource can be reused.
The host lazily creates one shared image interface through
`ISharedImageEngine`. Frame sink replacement preserves that interface and
its allocation ids. The default manager binds one `IRasterBufferProvider`
per sink through `IRasterBufferProviderEngine`. The provider borrows the
current pool and its leases. It controls readiness callbacks and can lend
a worker-safe command flush endpoint to the completion task.
For a manager with image bindings, `IImageDecodeCacheEngine::CreateCache`
receives the frame sink's raster capabilities, working set budget, failure
reporter and paint values. The host, image controller and raster playback
share the same `Arc<dyn IImageDecodeCache>`. Releasing a sink drains the
tile tasks before dropping the host reference.
The default manager keeps one `TileImages` binding across sinks.
`ImageControllerEngine::new` takes a decoded tracker engine and a checker
tracker engine. Each receives the same `IImageDecodeRequests` endpoint.
`Destroy` releases both trackers before the controller. A store-only manager returns `None` from `images()`. The default
manager binds raster resources in `SetResources`. The host dispatches queued
work after the manager call releases its borrows and the execution lock.
`DrawEngine::new` takes `Rc<TreeDrawEngines>` and a boxed `IRenderPassEngine`.
`RenderPassEngine::new` takes boxed `ISurfacePassEngine`, `IQuadEngine`
and `IRenderPassPruningEngine` instances. Dispatch once per applicable
phase over the same frame. Borrow transition tokens for both ordinary and
capture quads. Keep WillDraw paired with the host's DidDraw cleanup.
Bind `IDrawEngine::tree_engines()` once at compositor assembly. Active,
pending and replacement trees share the same `IDrawPropertiesEngine`,
`IOcclusionEngine` and `IDamageTrackingEngine`, including hit testing
and early damage checks. `DrawPropertiesEngine::new` receives a boxed
`IRenderSurfaceEngine` for the initial list, bottom-up content bounds,
surface pruning and contributor cleanup. Run whole-tree occlusion after
surface publication and before tile priorities. `ITileOcclusionEngine`
consumes the resulting occlusion at tiling time. The `frame` topic exposes
the engines and call-scoped contexts. The host owns the trees and submission.
`Initialize(services, init, to_main)` constructs ProxyImpl from the posted
`ProxyImplInit`. `Shutdown()` retains the selected engines for reattachment.
The command doors return `Result<CompositorOutput, CompositorError>`.
`RunMainThreadTask(MainToImplTask)` (every ProxyMain → ProxyImpl task,
including `NotifyReadyToCommit` and `BeginMainFrameAborted`);
`BeginFrame(BeginFrameArgs)` (the frame door); `Apply(CompositorMutation)`
for every other outside input (`Input`, `DidReceiveCompositorFrameAck`,
`DidPresentCompositorFrame`, `ReclaimResources`, `SetNeedsRedraw`); and
`Poll()` (one owner turn of the work cc posted to its task runner). Outside
`crates/compositor` only `browser` and `browser_window` own a
`CompositorEngine`. The separate window presentation package
`window_compositor` uses only `compositor::frame` and `compositor::slim`
to embed existing Surfaces in the display tree. The two engine owners
name only the engine and its construction values
(`CompositorEngine`, `CompositorConfig`, `CompositorServices`,
`CompositorExecutor`,
`CompositorViewportState`, `ProxyImplInit`, `MainToImplTask`,
`ImplToMainTask`, `BeginMainFrameState`, the `CompositorFrame*` /
resource aliases) and the
`compositor::{mutation, input, output, frame, resources, slim}` topics; the
translated cc classes (`cc`, `ui`, `runtime`, `engine`) are crate-private,
and no crate outside `crates/compositor` depends on an impl package. The
cc classes work on concrete types: there is no `adapter` module and no
compositor type family; each class keeps its facets in a child module, and
the remaining `*Backend` service traits are listed as allowances in
`tools/crate_ladder` (`compositor_three_doors`). That test enforces the
doors, the topics, the package order below and the cc shared-root rules; a
new adapter name or module fails it.

- Main-frame commit: `ProxyImpl` takes the moved `CommitState` and runs
  `FinishCommit` into the pending tree (`compositor_trees::tree_sync` over
  the shared `compositor_tree` property trees) while main is parked.
- Impl frame, each BeginFrame: `compositor_input` (impl scroll/pinch) and
  `compositor_animation` tick → `compositor_tile` (tilings, priority,
  occlusion, PrepareTiles) → `compositor_raster` (raster task graph and
  completion accounting) → `compositor_resource` (pooling, budget, export) →
  activation, then draw properties, occlusion, render surfaces, render
  passes and quads, throttling and the moved `CompositorFrame`
  (`compositor_trees`, over the damage tracking of `compositor_layers` and
  the draw/frame values of `compositor_draw`).
- Packages, top down; each names only packages below it:
  `compositor` (facade: `CompositorEngine`, `ProxyImpl`, the engine/host
  runtime, `CompositorOutput`) → `compositor_trees` (cc/trees:
  LayerTreeHostImpl, split into one module file per Chromium section,
  LayerTreeImpl, TreeSynchronizer, tree sync and activation, the
  draw-property walk, OcclusionTracker, ThrottleDecider and the
  PrepareToDraw / GenerateCompositorFrame phases, and LayerTreeHostImpl's
  implementation of cc's CompositorDelegateForInput for InputHandler; for
  now also the owner glue under `runtime`, which still reaches
  LayerTreeHostImpl directly) →
  `compositor_layers` (cc/layers: LayerImpl, PictureLayerImpl,
  TileBasedLayerImpl, scrollbar/surface/solid-color layers,
  RenderSurfaceImpl and the DamageTracker it owns, the `CompositorLayer`
  dispatch and the boundary-6 push targets; a LayerImpl reaches its tree only through small facets marked
  `// Kept: LayerImpl::layer_tree_impl() upward call`, which
  `compositor_trees` implements) → `compositor_draw` (draw and frame
  values: AppendQuadsData, DrawMode, DrawProperties, damage reasons,
  FrameData, SwapPromise, render-frame metadata, the unbounded frame-sink
  handler, and pure draw-property / render-surface policies) →
  `compositor_tile` →
  `compositor_resource` → `compositor_raster`; `compositor_input` (cc/input:
  InputHandler, which reaches LayerTreeHostImpl only through the
  `CompositorDelegateForInput` it defines, with the scrollbar, viewport,
  browser-controls and elasticity helpers) and `compositor_scheduler` (the
  leaves: they name no other impl package). The default TileManager and
  replaceable TileStore live in `compositor_tile`. The default manager
  reaches LayerTreeHostImpl only through its TileManagerClient traits and
  the injected raster, image and diagnostics services in
  `compositor_tile::tile_manager_services`.
- `compositor` is the Page-facing facade of the impl side. The cc shared
  roots `scroll_snap`, `scroll_animation`, `compositor_tree` (cc property
  trees and their nodes), `compositor_animation` (cc/animation: animations,
  timelines, keyframe models, target properties and scroll-offset animations) and
  `compositor_values` (cc input, settings, viz and gfx values named by both
  sides, including `gfx::Transform`, `gfx::ColorSpace` and the
  `InputToImpl` input-queue messages) and `cc_paint` (cc/paint: PaintRecord,
  DisplayItemList, image values, the SkRegion/SkPath value backend;
  re-exported as `layerize::commit::paint`) and `cc_raster` (RasterSource,
  playback parameters, image scaler and UI resource values) and `cc_base`
  (cc/base: MathUtil, Region; `compositor_tree` re-exports it) live under
  `crates/compositor/`. They
  carry only source-aligned values and algorithms used by both sides, depend
  only on each other and on value crates (`gfx` for ui/gfx geometry, colour
  spaces and SkColor4f, which `compositor_tree::geometry` and
  `compositor_values` re-export; `paint_artifact`, `foundation`, `skia`,
  `browser_tracing`, `image_resource`), and never own
  Page, facade or thread lifecycle. The `main_compositor` package owns the
  document-side compositor and uses the public Layerize facade. Dependencies
  between the main and impl compositors are forbidden in both directions.
  All remaining packages here are impl-only. Only the impl facade and its
  own internal packages may depend on the impl internals. Impl packages implement their own facets (occlusion,
  damage, scrollbar) for the shared values. Trace categories are
  `compositor.<package>`; packages report their own work counts.
- Each instance belongs to exactly one Page and consumes only that Page's
  commits, viewport, input, BeginFrame and resource completions.
  It has no toolbar/content roles, tab collection or other Page recordings.
  There is no separate `LayerTileEngine` or `FramePlan` lifecycle between
  Paint and Compositor.
- Active/pending layer and tile state stay private. Raster execution and pixel
  caches are injected services (`CompositorServices`, passed to
  `IImplCompositorEngine::Initialize` with the `ProxyImplInit` values and the `to_main`
  queue); the compositor owns their task selection, completion accounting and
  teardown policy. Viz/Renderer never take its layer or tile owners. It owns
  frame scheduling and compositor scrolling, not raster playback, surface
  aggregation or presentation: the embedding that owns the engine receives
  its move-only frames and returns acknowledgements and resources.
- `LayerizeEngine` (with its `ProxyMain`) and `CompositorEngine` are
  independent instances, each held directly by its owner (the Page domain
  on the document thread; the embedding's impl runner, or, in test builds,
  the Page's synchronous presenter: `browser`'s `synchronous_presenter`
  feature, which the browser and app tests and `RenderHtml` enable;
  production builds compile a presenter-less stand-in, so a production Page
  holds no compositor, Viz or Renderer), connected only by the Proxy task
  queues. No type
  or factory groups the two halves: the Page constructs `LayerizeEngine` and
  `ProxyMain` itself (cc `LayerTreeHost::CreateThreaded`) from the plain
  `layerize::host::MainHostParams` values (settings,
  shared with the impl through `GenerateLayerTreeSettings`, paint feature state, main
  `AnimationHost` instance, identity), and `ProxyMain::Start` posts the
  `ProxyImplInit` passed to `IImplCompositorEngine::Initialize`.
- `CompositorOutput` carries no main-thread effects. Impl → main
  notifications are ProxyImpl → ProxyMain tasks; only the synchronous
  InputHandlerProxy results of an input call (wheel/gesture disposition,
  DOM-acknowledgement and main-thread hit-test requests) return as typed
  `input_effects` to the input owner. Main-frame completion and pending-tree
  activation gate commits without blocking impl input/display or impl-only
  tile coverage.

**[Viz](crates/viz/README.md)** (`viz`) accepts a Surface engine and an
aggregation engine. Only `surface_store` selects `display_damage`. Only
`aggregator` selects `frame_resolution`. Both branches borrow live
frame data through `surface_data`. A copy uses the same selected resolver
with isolated aggregation history. The window presentation sequence
owns its `display_scheduler` instance independently of the display thread.
The frame values are the value root `viz_common`
(components/viz/common: quads, render passes, frame metadata, surface ids,
transferable/returned resources and shared-image values, CopyOutputRequest,
LatencyInfo); cc fills them, Viz and the renderer read them. The ui/gfx
values they carry (geometry, the gfx::Transform facets, colour spaces,
SkColor4f) come from the base root `gfx` (`crates/base/gfx`). Viz and
the renderer name no cc package except `cc_base` (cc/base MathUtil and
Region), as components/viz/service depends on //cc/base; viz values that
still sit in a cc shared root (surface ids, SharedImageFormat, SkBlendMode,
the SkRegion backend) are named through their `viz_common` re-export.
`viz_common` itself names cc/paint, as components/viz/common does, and,
until those viz values move below cc_paint, `compositor_tree` and
`compositor_values`. `tools/crate_ladder`
(`viz_renderer_and_raster_name_no_other_cc_package`) enforces it. Input is `CompositorFrame`, surface lifecycle, BeginFrame/deadline
and swap acknowledgements; output is a validated aggregate and swap decision.
Pure state and logic: no Skia, window, IOSurface, GPU or OS dependency.

**[Renderer](crates/renderer/README.md)**. The display supplies one
`IOcclusionEngine` and one `IDirectRendererEngine<T>` to `RendererEngine::new`.
Validate the target before culling the borrowed aggregate in place.
`DirectRendererEngine::new` takes settings, a `RendererBackend`, an
`IRenderPassPlanningEngine` and an `IQuadOrderEngine`. It decides which passes
need backings and when to skip, draw or abort. The planner computes each
backing requirement once and derives scissors from damage. The quad walk
owns sorting contexts and BSP traversal. The platform and backend share
`render_contracts`. Software-only inputs and bitmaps live in `software_contracts`.
`SoftwareRenderer::new` takes an `IPicturePlaybackEngine`, an
`IRenderPassFilterEngine` and an `IVideoSamplingEngine`. The backend owns
the output target, pass backings, draw queue and Canvas state. The display
gives Picture playback the same font settings as Raster and a separate
`IDisplayListEngine` for the outer and nested scrolling lists. The filter engine
retains backdrop pixels until eviction, visibility loss or abort. Both
ordinary and bypassed video draws lend the original lease to the sampler.
The management crates never depend on Skia, Raster or native windows
and never drive Page, DOM, Style, Layout or Paint backward. Each copy uses
its own renderer. Native surface allocation and presentation stay with the
host. No GPU playback backend exists yet.

### 1.4 Side engines

- **`event_loop`**: input is opaque `EventLoopMutation<Task, BeginFrame>` plus
  an injected `EventLoopExecutor`; output is `EventLoopEffect` and
  `WakeRequest`. The renderer binds one `IEventLoopEngine` per Page on its
  owner thread. The Page registers its own layout and JavaScript collection
  tasks through `Page::TaskSources`. Construct thread-affine `PageHostInput`
  values on that owner. The loop's `NextTurn` admits at most one task or
  rendering opportunity, incorporates the owner's deadline, discrete input
  response and registered task requests, and returns the next wake. Suspend and resume affect that
  loop only. The loop takes an `ITaskQueueEngine` from `task_queue` for ready
  and delayed tasks, priority, cancellation and context teardown. The renderer
  supplies time and waits. Both engines stay independent of Page, DOM, script
  and the OS message pump.
- **`interaction`**: input is host `InputEvent`, borrowed document
  interaction state and the live fragment cursor; output is
  `InteractionOutput` (`DOMMutation`, `InteractionStateMutation` or an
  interaction effect). Order: `interaction_input` (host input values,
  frame-aligned coalescing) → `interaction_hit_testing` (read-only target,
  cursor, caret, text-position queries over the borrowed fragment cursor) →
  `interaction_event_dispatch` (DOM Event values, paths, listener propagation) →
  `interaction_event_timing` (per-Window event timing and presentation feedback) →
  `focus/interaction_focus_controller` (FocusController and navigation) →
  `focus/interaction_focus` (Page and Document focus assembly) →
  `editing/interaction_editing_core` (Blink editing algorithms) →
  `editing/selection/interaction_selection` (FrameSelection and focus binding,
  assembling `editing/selection/dom_selection`,
  `editing/selection/pointer/pointer_selection` (assembles
  `pointer_selection_range` and `pointer_selection_commit`, sharing `pointer_selection_frame`),
  `editing/selection/selection_focus`,
  `editing/selection/selection_geometry`, `editing/selection/selection_handles`,
  `editing/selection/movement/selection_modifier` (assembles `word_navigation`,
  `sentence_navigation` and `line_navigation`),
  `editing/selection/selection_mutation`
  and `editing/selection/text_control_selection`),
  `editing/caret/interaction_caret` (appearance and scheduling, assembling
  `editing/caret/frame_caret`, `editing/caret/drag_caret` and
  `editing/caret/selection_paint`),
  `editing/commands/editor_commands` (command queries and execution,
  assembling `editing/commands/clipboard_commands`,
  `editing/commands/style_commands`, `editing/commands/block_formatting`,
  `editing/commands/list_commands`,
  `editing/commands/format_commands`, `editing/commands/fragment_commands`,
  `editing/commands/move_commands`, `editing/commands/selection_commands`
  `editing/commands/delete_commands`, `editing/commands/typing_commands`
  and `editing/commands/history/history_commands`, which in turn assembles
  `editing/commands/history/history_replay`),
  `editing/drag_editing` (drag command groups, move deletion and drop insertion),
  `editing/control_insertion` (text field and textarea insertion policy),
  `editing/selection_deletion` (structural range deletion in a composite edit),
  `editing/apply_style` (resolved range, paragraph and caret styles),
  `editing/markup_export` (node, range and staging document serialization),
  `editing/markup_import` (HTML parsing and sanitized fragment import),
  `editing/paragraph_move` (native nodes, cloned hierarchies and serialized fragments),
  `editing/whitespace_rebalance` (live insertion, boundary, split and deletion whitespace),
  `editing/paragraph_break` (line, paragraph, mail quote and empty list breaks),
  `editing/typing/interaction_typing` (assembles `text_insertion` and
  `typing_deletion` for runs, newlines and directional typing edits),
  `editing/replacement/selection_replacement` (assembles `fragment_preparation`
  and `insertion/fragment_insertion` for detached fragments and live
  selection mutations, with `insertion/smart_replace` and
  `insertion/nbsp_normalization` owned by the latter),
  `editing/ime/input_method` (widget composition, commit and focus changes,
  assembling `editing/ime/composition_markers` for span and marker updates),
  `editing/keyboard/editor_keyboard` (interpreted keys, assembling
  `key_bindings` and `character_input`),
  `editing/text_events/text_input` (DOM TextEvent defaults, assembling
  `text_entry`, `text_newline` and `text_paste`) and
  `editing/text_input_info` (keyboard target, widget snapshot and caret probe) →
  `editing/interaction_editing` (frame owners, IME and caret assembly) →
  `default_actions/interaction_default` (controls, forms and popups, with
  activation, form validation, submission, entry list, reset, history, temporal
  input, spin button, range input, keyboard default, anchor, picker, popup,
  select control and validation message children, plus shared
  input values and type-ahead matching. The activation branch assembles
  `activation/activation` with `activation/checkable_activation`,
  `activation/label_activation`, `activation/keyboard/keyboard_activation`
  and `activation/summary_activation`.
  The keyboard package assembles its sibling `radio_navigation`.
  The picker branch assembles
  `picker/picker` with `picker/file_picker` and `picker/color_picker`.
  The select branch assembles `select/select_control` with `select/select_popup`,
  `select/menu_list_selection`, `select/list_box_selection` and `select/option_selection`.
  The popup branch assembles `popup/popup` with `popup/close_watcher`, `popup/dialog`,
  `popup/popover`, `popup/popover_invoker`, `popup/interest`, `popup/menu_triangle` and `popup/details_toggle`
  over shared `popup/popup_context` contracts) /
  `interaction_scrolling` (blocking wheel regions, main-thread scroll update) →
  `event_handling/interaction_input_frame` (retained EventHandler managers
  and synchronous frame operations) → device and drag engines →
  `event_handling/interaction_event_handling` (widget assembly and routing).
  EventHandlingEngine shares one injected `IAutoscrollEngine` per Page with
  ScrollManager, Layout destruction and Page animation. Each input turn lends
  its frame services. A wheel-only widget can bind scroll owners independently.
  `IScrollingEngine::Attach` supplies the document's optional `IFrameScrollInput`.
  The native handler binds one `FrameScrollInput` for a viewport, including
  keyboard scrolling and the wheel latch. A child wheel dispatch must use
  the pair it latched. Do not cache separate scroll owners in the facade
  or resolve a completion against a replacement document by frame id.
  `interaction_output` provides chrome and frame client outputs.
  `interaction_query` declares the read-only frame, focus and selection interfaces.
  Use `FrameHostBinding::Query(QueryRequest)`. The binding supplies the
  frame ID to the single `IFrameQueryProvider::Query(frame, request)` method.
  Add top-level requests as typed enum variants. Initialize scalar replies
  to false or None. An unavailable provider leaves them untouched.
  Bind the document root at attachment. Only `ActiveDocument` looks up the
  root without an existing identity. Verify the original root before answering
  other requests. Use `FocusQuery` and `SelectionQuery` for ID-based reads.
  Pass document-local IDs under the bound root. Return values into caller
  storage. Prepare traversal once and keep sorting and navigation in Focus.
  Populate reading-order keys in one document query per nonempty candidate
  list. Keep the keys local to this traversal. Never query from a comparator.
  A selection command can request both visible endpoints and collapsed
  caret editability in the same call. Only walks use scoped visitors.
  Selection paint receives `ISelectionTextQuery` for node IDs and logical order.
  `SelectionQuery::Positions` lends `IEditingPositionQuery` for one
  read. Text range and context menu consumers can borrow the narrower
  `ITextRangeQuery` and `IContextMenuQuery` interfaces. Keep lifecycle
  preparation before the read and mutation delivery after it.
  `interaction` is the Page-facing facade and synchronous transaction owner.
  It holds the per-frame binding
  (`frame`) and one module per unit (`event_handling_unit`,
  `event_dispatch_unit`, `editing_unit`, `focus_unit`, `hit_testing_unit`,
  `scrolling_unit`, `default_actions_unit`), with no adapter layer;
  Page keeps lifecycle and compositor-route decisions. `InteractionModule`
  owns an `IInteractionEngine` before Page creation. Converting
  `interaction::embedder::components::InteractionComponents` constructs it
  immediately. Bind the widget clock and preferences before input. The caller
  supplies live engines for DOM event dispatch and optionally for input
  handling, hit testing, scrolling, focus, selection, editing and default
  actions. All frames and nested listener turns share these instances.
  Keep document-specific registrations scoped to attachment. The frame's
  `Interaction` has three doors: `Apply(InteractionMutation, TurnScope)` for
  every outside input (host input, timers, popup and drag tasks, page
  activity, user activation, focus removal, ...; each variant cites its
  Blink call), `Bind(InteractionBinding)` for the services the Page's
  LocalFrame, LocalFrameView and LocalDOMWindow hand it at creation, and
  `Query()` (an `interaction::queries::InteractionQuery` view);
  `InteractionEngine::Apply` runs the turn with the frame's script realm.
  `ApplyInTurn` delivers a callback within an existing turn without flushing
  its outer form submissions. Page-wide bindings, changes and reads use `Bind(PageBinding)`,
  `ApplyPage(PageInteractionMutation)` and `Query()`. The scheduler borrows
  `WidgetInput` from the engine to admit and dispatch frame-aligned events.
  Only `interaction_input` selects the admission and packet path. Do not
  return units or mutable manager owners, or add a deref to an inner frame.
  The attached document retains the EventHandler source. Frame views and
  listener scopes share frame state and hold only a weak link to that source.
  Outputs leave synchronously as `OutputMutation` through the current
  Page receiver. Its `Frame` variant carries `InteractionOutput`. Outside `crates/interaction` code names only
  `Interaction`, `InteractionEngine`, the Page topics
  `interaction::{mutation, queries, output, input_events, embedder}` and the
  WebAPI topics `interaction::{events, script, clipboard, fileapi, abort,
  navigation, forms, close_watcher, editor, pointer, performance}`, and
  depends on no internal Interaction package; the unit modules, `core` and
  `frame` are crate-private. Inside, packages depend one way in layers
  (`interaction_input`, `interaction_output` → `interaction_query` → `_hit_testing_core` →
  `_hit_test_traversal`, `_fragment_hit_testing`, `_touch_adjustment` →
  `_hit_testing` →
  `_event_dispatch` → `_focus_controller`, `_scrolling` → `_focus` →
  `_editing_core` → `pointer_selection_frame` → `pointer_selection_range`, `pointer_selection_commit` →
  `pointer_selection` → `_selection`,
  `_editing_core` → `dom_selection`, `selection_focus`, `selection_geometry`,
  `selection_handles`, `selection_mutation`, `text_control_selection`,
  `word_navigation`, `sentence_navigation`, `line_navigation` → `selection_modifier` → `_selection`,
  `frame_caret`, `drag_caret`, `selection_paint` → `_caret`,
  `composition_markers` → `input_method`,
  `key_bindings`, `character_input` → `editor_keyboard`,
  `text_entry`, `text_newline`, `text_paste` → `text_input` → `_editing` →
  `_type_ahead`, `input_values`, `navigation_request`, `close_watcher` →
  `popup_context`, `radio_navigation` →
  `keyboard_activation`, `checkable_activation`, `label_activation`, `summary_activation`,
  `select_popup`, `menu_list_selection`, `list_box_selection`, `option_selection`, `color_picker`, `file_picker`, `dialog`, `popover`, `popover_invoker`,
  `interest`, `menu_triangle`, `details_toggle` →
  `form_data`, `form_history`, `form_reset`, `activation`, `_form_submission`, `_form_validation`,
  `anchor`, `picker`, `popup`, `spin_button`, `range_input`, `keyboard_default`,
  `temporal_input`, `select_control`, `_validation_message` → `_default` →
  `_autoscroll`, `_cursor`, `_drag`, `_drag_source`, `_gesture_input`, `_hover`,
  `_keyboard_input`, `_mouse_input`, `_pointer_input`,
  `_wheel_input` → `_event_handling` → facade).
  Reach Hit Testing, Focus, Editing, Default Actions and Event Handling through
  their branch roots. Only the Hit Testing branch depends directly on
  `interaction_hit_testing_core`, `interaction_hit_test_traversal`,
  `interaction_fragment_hit_testing` or `interaction_touch_adjustment`.
  Only `interaction_focus` depends on
  `interaction_focus_controller`.
  Only the Editing branch depends directly on `interaction_editing_core`,
  `interaction_caret`, `frame_caret`, `drag_caret`, `selection_paint`,
  `interaction_selection`, `dom_selection`, `pointer_selection`, `pointer_selection_frame`,
  `pointer_selection_range`, `pointer_selection_commit`,
  `selection_focus`, `selection_geometry`,
  `selection_handles`, `selection_modifier`, `word_navigation`, `sentence_navigation`,
  `line_navigation`, `selection_mutation`,
  `text_control_selection`, `editor_commands`, `drag_editing`,
  `control_insertion`,
  `selection_deletion`, `apply_style`, `markup_export`, `markup_import`,
  `paragraph_move`, `whitespace_rebalance`,
  `paragraph_break`, `interaction_typing`, `text_insertion`, `typing_deletion`,
  `selection_replacement`,
  `fragment_preparation`, `fragment_insertion`,
  `smart_replace`, `nbsp_normalization`,
  `editor_keyboard`, `key_bindings`, `character_input`,
  `input_method`, `composition_markers`, `text_entry`, `text_newline`,
  `text_paste`, `text_input` or `text_input_info`.
  Only `interaction_editing` assembles `editor_keyboard`, `input_method`, `text_input` and
  `text_input_info`. Only `text_input` assembles the three TextEvent children.
  Only `input_method` assembles `composition_markers`. Keep the controller
  state per document and the installed marker engine per page. Reuse the
  document's registered composition range. Rebind its offset origin when
  the editable changes. Resolve rich text endpoints after layout through
  `WithEditingPositions`. Restore direction and offsets together. Controls
  count UTF-16 in the inner editor and exclude placeholder breaks. Borrow
  translated spans and `ICompositionMarkerQuery` for marker operations.
  Add one marker per rendered DOM text run under a shared group. Check
  spelling overlaps in the flat tree and finish suggestions in DOM order.
  Release Layout before publishing ranges or invalidating paint. Other editing clients ask only for the
  active EditContext through `EditingEventDispatch`.
  Send keyboard targeting, widget snapshots
  and the caret's presence check through the same `ITextInputInfoEngine`.
  Never read the field value just to test for an active selection.
  Only `interaction_selection` assembles
  `dom_selection`, `pointer_selection`, `selection_focus`, `selection_geometry`,
  `selection_handles`, `selection_modifier`, `selection_mutation` and `text_control_selection`.
  Only `selection_modifier` assembles `word_navigation`, `sentence_navigation`
  and `line_navigation`. Inject the three instances into `SelectionModifierEngine::new`.
  Resolve logical direction and platform space skipping in the modifier.
  Route word steps through `IWordNavigationEngine`, sentence steps and edges
  through `ISentenceNavigationEngine`. Keep shared text segmentation and
  range expansion independent of cursor movement. Use the same
  `ILineNavigationEngine` for logical edges, adjacent lines, paragraph walks
  and page keys.
  Use `IEditingPositionQuery::WithMovement` to lend one flat-tree
  `ISelectionMovementQuery` and one DOM `IDeletionQuery` from the same
  layout and borrowed text settings. Share `ITargetRangeQuery` and the
  installed modifier between beforeinput prediction and typing deletion.
  Lend only the flat query to the modifier. Narrow it
  to `IWordNavigationQuery`, `ISentenceNavigationQuery` or `ILineNavigationQuery`
  at each child. Keep UTF-16 runs borrowed and tree traversal synchronous.
  Keep the preferred coordinate, paragraph boundary and page distance in
  the modifier. The child borrows the position and geometry for one step.
  Preserve the distinction between a missing line and a line without
  a valid caret when resolving editable boundaries.
  Bind the installed `ISelectionModifierEngine` to each frame view. Use
  it for directional navigation, page keys, target range prediction and
  typing deletion. Pass the live geometry for one read. A paragraph exit
  can retain `SelectionMovement`, never a layout borrow. Recompute the
  deletion from current endpoints after cancelable `beforeinput`.
  Send widget and cursor-control handle edits through the same
  `ISelectionHandleEngine`. The selection parent skips hidden range handles
  and publishes an explicit selection change only to the still-live frame.
  Keep viewport mapping and the caret hit shared with drag caret placement.
  Only `pointer_selection` assembles `pointer_selection_range` and
  `pointer_selection_commit`. Pass one `IPointerSelectionRangeEngine` and
  one `IPointerSelectionCommitEngine` to `PointerSelectionEngine::new`.
  The range child computes user-select boundaries and extends the candidate
  for Shift-click and drag. Move disposable candidates and borrow live
  targets. Keep selectstart, cancellation, target validation and the decision
  to extend in the controller. Lend the frame and resulting selection to the
  commit child for placement, dragging and the end-typing writes on mouse
  release and subframe press. Only drag applies the bidi boundary adjustment.
  The parent and both children share `pointer_selection_frame`. Keep its
  per-call positions, flat selections and effects out of `interaction_editing_core`.
  Share document-bound anchors, selection focus and caret boundary reads
  there. Use `PageFrameSelection::WithFlatPositions` for pointer geometry.
  After `FrameSelectionView::WithEditingPositions` prepares layout and validates
  the document, `IEditingPositionQuery::WithFlatTree` borrows the locale and
  lends `IFlatTreeQuery`. Measure both Shift-click distances in one read.
  Traverse both sides of a user-select range in one read through
  `IFlatRangeQuery::VisitPositions`. Keep the iterator inside the provider
  and the stopping policy in the range child. Use `IMarkerGeometryQuery`
  for text spans and DOM order. Keep marker membership in the editor.
  Validate both endpoints together after selectstart. Keep a missing view
  distinct from an empty range. Release the view before calling any event
  listener. Keep pointer-specific geometry in pointer selection. Keep the live containment hit test
  in `selection_geometry`. For a node's eligibility
  alone, borrow the frame and focus through `CanStartSelectionForTarget`
  without binding controller state. Use the same `SelectionStartNode`
  policy as the cursor. Retry after releasing the view only when a locked
  ancestor requires a style update. Run context-menu selection
  only as the trusted raw target's uncanceled default action. Resolve a fresh
  read-only hit and use the hit frame's installed pointer engine. Release
  the native event borrow before hit testing or dispatching selectstart.
  Pair the installed `IPointerSelectionEngine`
  with the current frame's `IPointerSelection` client in `PointerSelectionBinding`.
  Pass that binding through the manager to the mouse context. Never look it
  up again inside the same operation. Nested dispatch obtains its own pair.
  Use the same child for mouse defaults, gestures, subframe press and selection
  autoscroll. Event handling lends `FrameMouseSelection` for one synchronous
  call and reports geometry errors afterwards. Retain the click flags,
  selection state and original bidi anchor on `SelectionControllerState`.
  Borrow these cells without holding a mutable borrow across listener reentry.
  Send FrameSelection changes, including script changes outside input, through
  the weak frame client. Check the active selection identity there before
  lending the controller state and value to the installed pointer child.
  During a synchronous DOM write, check the
  observer's Document identity and lend its Document directly to
  `ISelectionMutationEngine`. Never reborrow the DOM owner or run script.
  The child adjusts only anchor and focus. Keep the Range and control caches
  in `SelectionEditor`. Node removal adjusts positions before detachment.
  Only text changes with moved endpoints enqueue `selectionchange`.
  Check the frame's Document identity before asking `IDOMSelectionEngine` for endpoints
  or the primary range. Keep the cached UTF-16 offsets on the control. Only
  the focused control publishes to FrameSelection. Document focus callbacks
  hold one weak link to the installed control and focus engines. Bind frame
  effects once per Document. Leave `kNone` alone and restore a control's
  offsets before lending the target to `ISelectionFocusEngine`. Ordinary
  elements skip control restoration. Keep the reverse link from FrameSelection
  to the Document's focus actions weak.
  The selection parent prepares the local root before
  lending the current view to `ISelectionGeometryEngine`. Use the same instance
  for hit positions, caret boundaries, absolute bounds and point containment.
  Route whole-range reveal and external bounds queries through the same
  `SelectionGeometry` context. The weak frame client verifies the source
  selection before querying. Missing bounds skip the scroll. Only the
  native geometry child commits the pending range for its bounds read.
  Query `SelectionQuery::AbsoluteBounds` after releasing the commit
  borrow. Do not refresh layout between the commit and the read. An empty
  rectangle is valid and distinct from unavailable geometry.
  Mouse selection and drag must forward containment errors to the input owner.
  Keep the hit anchored to its original frame.
  Only `interaction_editing` assembles `interaction_caret`. Only
  `interaction_caret` assembles `frame_caret`, `drag_caret` and `selection_paint`.
  Route scheduler deadlines and appearance checks through the installed
  caret engine. Keep the previous appearance on the frame and reset it on
  Document replacement. Release fragment reads before applying selection
  paint invalidations. Preserve the direct opacity path for a blink.
  Only `interaction_editing` assembles `control_insertion`. Route typing, fragment replacement and committed text
  through the frame's `IControlInsertionEngine` for text controls. Preserve
  provisional IME text. Keep selection reads lazy and release DOM borrows
  before a fragment requests layout.
  Only `interaction_editing` assembles `interaction_typing`. Only
  `interaction_typing` assembles `text_insertion` and `typing_deletion`.
  Keep command routing and kill-ring commands in `IDeleteCommandEngine`.
  Let the open TypingCommand supply its undo and publication context to
  `ITypingEngine`. The typing engine sequences runs and returns. Route
  ordinary text, composition and empty replacements through its installed
  `ITextInsertionEngine`. Borrow each normalized UTF-16 slice, resolve the
  live target for each run and use the endpoints returned after styling.
  Route directional key edits through its `ITypingDeletionEngine`. Release
  the frame view before editing the DOM or publishing input. Move modifier
  state between reads and use the live selection after a paragraph exit.
  Only `interaction_editing` assembles `paragraph_break`. Typing, fragment
  insertion and backward deletion borrow the same `IParagraphBreakEngine`
  and the current composite command. Paste supplies its post-deletion caret.
  Keep the table check and open typing command in the typing owner.
  Only `interaction_editing` assembles `whitespace_rebalance`. Route live
  insertion, boundary adjustment, split preparation and downstream text
  cleanup through the installed `IWhitespaceRebalanceEngine`. Keep the
  composition range distinct from ordinary insertion edges and borrow
  the command's UTF-16 text. Serialization uses the shared string operation.
  Only `interaction_editing` assembles `markup_export`. Use the same
  `IMarkupExportEngine` for clipboard and drag output, paragraph transfers
  and the importer's staging passes. A node needs only its document. Lend
  the resident layout and style queries for range serialization inside
  the existing lifecycle callback. Keep the text-only range computation
  shared and keep both concrete markup engines outside the editing core.
  Only `interaction_editing` assembles `markup_import`. InsertHTML, paste,
  drop and serialized paragraph moves borrow the installed
  `IMarkupImportEngine`. Keep the source policy and fallback choice with
  the caller. A nonempty move requires a fragment before source deletion.
  Keep `interaction_editing_core` independent of `html_parser`, including
  through transitive dependencies. Async Clipboard uses the shared default
  parsing functions through the clipboard topic.
  Only `interaction_editing` assembles `paragraph_move`. Route native node
  moves, paragraph cloning and fragment transfers through the installed
  `IParagraphMoveEngine`. Keep the caller's composite command and range
  owners. Use the transfer host's command for serialized movement so nested
  deletion and insertion share its selection, input event and undo group.
  Only `interaction_editing` assembles `apply_style`. Use the same installed
  `IApplyStyleEngine` for range and paragraph styles, links, format removal,
  styled typing, fragment insertion and caret restoration. The structural
  command supplies the live document, resolved style queries and undo owner.
  Keep command policy in `style_commands` and `format_commands`. Use the
  typed `StructuralCommand` declaration methods for style application.
  Match CSSOM replies at the frame boundary. Read-only queries borrow
  the editing style, including its original HTML tag identities.
  Only `interaction_editing` assembles `selection_deletion`. Route structural
  range mutations through the installed `ISelectionDeletionEngine` using the
  caller's live command. Keep command policy, input events and undo grouping
  with the outer edit, including nested moves and fragment replacement.
  Only `interaction_editing` assembles `selection_replacement`. Its constructor
  takes the installed preparation and insertion engines. Pass both document
  commands and nested paragraph moves through the same replacement engine.
  Keep the original fragment nodes, input type and composite command. The
  outer edit publishes input and owns undo. A failed preparation must stop
  before insertion. Only `fragment_insertion` assembles `smart_replace` and
  `nbsp_normalization`. Keep the smart-spacing and password checks on
  the general insertion path. Both trivial and general paste/drop use the
  installed normalization engine. Each operation borrows the active command.
  Check the original document again after layout. Compute a selection's
  range, direction and offsets in the same read and release positions
  before any mutation. Read replacement geometry through the live command.
  Only `interaction_editing` assembles `drag_editing`. Route editable drops
  through the drop frame's installed `IDragEditEngine`. Keep DOM drag events
  and file inputs independent of that editor. Recheck the document, selection
  and target after cancelable `beforeinput` and before either mutation.
  Keep the pending widget commands and the final handled flag in the
  editing parent. Call `IEditorKeyboardEngine` only if no widget command
  succeeded. Only `editor_keyboard` assembles `key_bindings` and
  `character_input`. Use the shared command ID and lend the triggering key
  to the command through `EditorKeyboardContext::Execute`. Release event
  borrows before execution and check live focus before inserting text.
  Use the same `IEditorCommandEngine` for Document queries, execution,
  host command lists, interpreted bindings and middle-click paste. Only
  `editor_commands` depends directly on `clipboard_commands`, `style_commands`,
  `block_formatting`, `list_commands`, `format_commands`, `fragment_commands`, `move_commands`,
  `selection_commands`, `delete_commands`, `typing_commands` and `history_commands`.
  Keep command IDs and name lookup in `interaction_editing_core`. The
  default dispatch table belongs to `editor_commands`. Pass the original
  ID to the style child and only `FrameHostCommand` to the frame host.
  Keep the source and query rules of aliases separate from their edits.
  Route movement and extension bindings through
  `IMoveCommandEngine`. Use `ISelectionCommandEngine` for SelectAll, Unselect,
  granularity expansion, mark commands and transpose. Both borrow the frame's
  live selection. The frame lends resident positions, retains the installed
  selection modifier and dispatches selectstart. Let move_commands compute
  page steps and selection_commands compute expansion, mark and transpose
  ranges. Lend `ISelectionCommandQuery` through
  `SelectionQuery::CommandPositions` with the page's current text
  settings. Compare normalized marks in DOM order. The command walks
  `IVisibleCaretQuery` and supplies the two-unit UTF-16 buffer. Keep the
  cursor inside the read. End each layout borrow before dispatch. Recheck
  the bound document and recompute transpose text and range after
  cancelable beforeinput.
  Use `IDeleteCommandEngine` for directional deletion, Delete and both Yank
  commands. Preserve DOM caret deletion and the menu's range requirement.
  Keep the typed `beforeinput` payload for Yank in the child. Only
  YankAndSelect reads the native ring again after dispatch and layout.
  `ITypingCommandEngine` owns text, tab and newline command behavior. Use
  the same instance for InsertHTML's text-only branch through a synchronous
  UTF-16 insertion borrowed from the parent. Keep TextEvent defaults separate.
  `IHistoryCommandEngine` owns undo/redo availability and beforeinput targeting.
  Only `history_commands` depends directly on `history_replay`. Supply the
  injected `IHistoryReplayEngine` with the live frame after listeners run.
  A refusal before `WithStep` leaves the entry intact. Keep the original
  command order on the undo step and release stack and command borrows
  before callbacks. Re-register that same step on the opposite stack.
  Route CSS state, value and execution through one `IStyleCommandEngine`. Use one
  `IListCommandEngine` for list state, list toggles, indent and outdent.
  `IFormatCommandEngine` owns link edits, clear formatting, block tag selection
  and its value query. Keep list and `formatBlock` queries independent of CSS.
  Lend both children the same `IBlockFormattingEngine` through the paragraph
  context. It prepares and restores the selection and supplies the paragraph
  walk. Keep the per-range edit and whole-region outdent with their callers.
  Queries and rejected block names must skip the walk.
  Borrow structural positions through the command. Use the frame's
  `IEditingPositionQuery` to lend `IStructuralPositionQuery` for caret
  and edge reads, `IParagraphQuery` for paragraph transfer and visible
  indices, `IReplacementQuery` for fragment and placeholder facts and
  `IStyleRangeQuery` for style ranges. Share `interaction_query::position`
  with the command. Keep the document, elementary edits and undo state
  in their existing owners. Compute a paragraph
  or block edge from the original DOM position and compare both visible
  positions in one layout. Save both visible indices before mutation and
  resolve them against the updated layout. List edits can recover one
  detached endpoint independently. Keep paragraph transfer counts separate
  from visible indices. Use the shared text range functions for direct
  conversion. Borrow frame positions for keyboard, suggestion and menu
  geometry. Block styling counts shadow-root text and restores both
  endpoints in one walk. Share text run positions with plain text ranges
  while respecting each caller's editing boundary rule.
  Borrow the frame's paragraph transaction for nested edits so they share
  one undo step. Route HTML, image and rule insertion to `IFragmentCommandEngine`
  after value conversion. Keep HTML insertion into plain text controls
  eligible. The parent dispatches cancelable `beforeinput` where applicable
  and rechecks the live Document before calling the selected engine.
  Check clipboard permissions before calling `IClipboardCommandEngine` and
  recheck them for disabled-command execution. Borrow the live selection
  for SelectAll, focus and clipboard reads. Keep menu focus and clipboard
  target lookup in the same layout read. Release the borrow before dispatch
  and resolve the target again after listeners run. Keep the recursion guard
  and deferred value conversion in `EditingEngine`. Only interpreted
  bindings carry the triggering key. Route TextEvent defaults through
  `IEditingEngine::HandleTextEvent`. The default editor
  keeps drag and incremental insertion with their initiators and lends
  other events to `ITextInputEngine`. EventHandler sets `DefaultHandled`.
  `TextInputEngine` prepares the frame, checks its document and holds the
  command event queue scope. Release the event borrow before calling
  `ITextPasteEngine`, `ITextNewlineEngine` or `ITextEntryEngine`. Lend each
  child the live frame commands and only the payload for that operation.
  Route widget preedit, commit and the old frame's input method focus
  change through the same `IInputMethodEngine` installed in
  `EditingEngine::new`. Keep acknowledgement on the consuming frame and
  preserve listener cancellation.
  Share the frame's typing, history, selection and structural edits through
  `frame_editing`. Keep composition events, markers and the widget input
  flag in `ime`. Only the retained composition state crosses IME callbacks.
  The input method, TextEvent and editor command paths use the same live
  Editor and undo stack.
  Route mouse and label range queries, label selection eligibility and
  control value resets through the installed `ISelectionEngine`. A reset
  updates the control's cached offsets without taking focus. Neither
  selection binding nor these callbacks may initialize the native Editor.
  The frame routes typing and kill-ring notifications
  from the current FrameSelection to the installed `IEditingEngine`.
  Only `activation` depends directly on `checkable_activation`,
  `label_activation`, `keyboard_activation` and `summary_activation`.
  Inject all four through `ActivationEngine::new`. Check the raw target
  of DOMActivate against nested controls before toggling a main summary.
  Only `keyboard_activation` depends directly on
  `radio_navigation`. Pass its instance through `KeyboardActivationEngine::new`.
  Use the same keyboard child for buttons, main summaries, clickable inputs,
  checkboxes and radios. Preserve the distinction between a matching key
  and a default-handled event. Navigate radios using live DOM traversal
  and the frame's focusability query. Group membership has no iteration order.
  Only `interaction_default` depends directly on `activation`,
  `form_data`, `form_history`, `form_reset`, `interaction_form_submission`, `interaction_form_validation`,
  `anchor`, `picker`, `popup`, `spin_button`, `range_input`, `keyboard_default`,
  `temporal_input`, `select_control` or
  `interaction_validation_message`. Build constructor, submission and POST
  navigation entries through the installed `IFormDataEngine`. Release DOM
  and layout borrows before dispatching formdata and keep the form guard
  through the event. The submission engine owns scheduling, including
  the dialog branch, sandbox check and task version. Resolve submitter
  overrides after submit listeners return. Freeze navigation parameters
  before formdata and carry the form guard and version together across
  deferred entry-list construction.
  Route script and native form resets
  through the installed `IFormResetEngine`. Keep active forms with the
  Document and use the installed select engine to reset selects.
  Attach a fresh `IFormHistoryController` through the Page's
  `IFormHistoryEngine` for each Document. Use that same controller for
  lazy history snapshots, DOM notifications and restore tasks. Keep DOM
  attachments weak and preserve the installed select and temporal owners.
  Attach the installed `ITemporalInputEngine` once per frame. Route focus,
  keys, value changes, bad input and history through the same session.
  Keep the frame borrowed during callbacks. Default actions, temporal input,
  spin buttons and form validation share HTML conversion and step math in
  `input_values`.
  Route native, script and style validity queries through the installed
  `IFormValidationEngine`. Only the script-only path supplies its own
  evaluator. The frame commits validity and range flags to the live DOM
  after evaluation and releases the borrow before dispatching invalid.
  Route popup input, invoker commands,
  script mutations, CloseWatcher calls and deferred events through the
  installed popup engine. Only the popup branch depends on `dialog`, `popover`,
  `popover_invoker`, `interest`, `menu_triangle`, `details_toggle`, `popup_context`
  and `close_watcher` directly. Send picker requests and form control
  activation through the installed default action engine's popup input.
  Pass the raw DOMActivate target to `IPopoverInvokerEngine`. Release the
  document borrow before passing the result to `IPopoverEngine`.
  Route committed details open changes and queued events through
  `IDetailsToggleEngine`. Take the pending event before calling listeners
  so reentrant changes can queue a new event on the same element.
  Route dialog commands,
  attribute changes, dismissal, focus and watcher callbacks to the installed
  `IDialogEngine`. Route popover commands, interest changes, dismissal,
  dialog opening and menu stack queries through `IPopoverEngine`. The popup
  parent lends each child the live Document. Route interest scheduling
  and replay through `IInterestEngine`. Route menu geometry, expiry and
  deferral through `IMenuTriangleEngine`. Connect the children through
  the parent so a reentrant callback reaches the installed instances.
  Route native registration, script operations, Escape and platform close
  signals through the same injected `ICloseWatcherEngine`. DocumentTasks
  owns cancellable scheduler handles.
  Only `picker` depends directly on `file_picker` and `color_picker`.
  Route DOM activation, script picker requests, native replies and file
  drops through the same installed `IPickerEngine`. Pass replies to
  `Complete` and file drops to `ReceiveDroppedFiles`. Only the picker
  parent selects a child. Keep request and document identity checks at
  the Page and frame boundaries. Borrow the current selection host for
  one turn and preserve lazy File owners.
  Route anchor eligibility and the Node default through the same
  `IAnchorEngine`. Keep shared frame and resource requests in
  `navigation_request`, used by `anchor` and `interaction_default`.
  The browser's `IAnchorNavigationClient` resolves the actual target.
  Deferred work rechecks document and node identity and borrows no
  previous event or script invocation.
  Route the early text-field keyboard default and the ordinary Node tail
  through the same `IKeyboardDefaultEngine` once per event. Keep the
  scrolling key and weak scrollend target on the frame's keyboard manager.
  The installed `IRangeInputEngine` consumes recognized range keys even
  at a bound. Release its Document borrow before committing a new value.
  Default actions route spin timers, button mouse events and the owner's
  keyboard, wheel and focus events to the same `ISpinButtonEngine`.
  Keep number stepping in the spin engine and value changes on the live
  control. Share ApplyStep with script and dispatch cancelable beforeinput
  only on the user-edit path. Check the timer handle before rearming the
  repeat. Keep popup tasks with the popup child and lifecycle state on
  the live Document.
  Only `temporal_input` and `select_control`
  use `interaction_type_ahead` directly. The installed select engine handles
  both menu lists and list boxes, including blur, popup completion, reset
  and history. Keep retained select state with its frame and document.
  Only `select_control` depends directly on `select_popup`, `menu_list_selection`,
  `list_box_selection` and `option_selection`. Inject all four through
  `SelectControlEngine::new`. Route customizable option activation and
  focus navigation through the option child. Use the installed popup
  child for dismissal and the shared focus controller for focusability.
  Route menu opening, refresh, blur and Page replies through the popup child.
  The menu selection child handles navigation, selection events, label style
  and active-option notifications. The menu and list-box children use the parent’s
  shared option traversal. Keep DOM mutations on the live select owner.
  List-box navigation, selection ranges, Select All and mouse release use
  the list-box child. Retain only the current subtype and keep TypeAhead
  across subtype changes. Release DOM reads before calling the popup host.
  EventDispatcher owns target traversal
  and carries the activation child's click state across listeners. Activation
  reads the current input type at each hook, including after script reentry.
  The checkable child handles checkbox and radio transitions. The label child
  resolves the live control after listeners and checks the original event path.
  Keep its forwarding guard local to the Document and release event path,
  DOM and layout borrows before focus and simulated click dispatch.
  The dispatcher lends the installed form policies to script, button activation
  and implicit submission. HTMLFormElement owns the reentry guards across
  callbacks and deferred entry-list completion. Control constraints remain
  available to style and script. The validation message child reads them
  through `ValidationMessageSource` and owns the Page's overlay and accessibility
  notifications, including when no focus engine is installed.
  Only `interaction_event_handling` assembles the device, drag, wheel,
  scroll controls, hover, cursor and autoscroll engines. The widget, device,
  scroll controls and drag packages may borrow `interaction_input_frame`
  operations.
  The widget injects `interaction_scroll_controls` for per-document
  scrollbar activity and timers. Only a full widget requests capture and
  resize through the same registry. The frame package can name cursor,
  hover and autoscroll contracts. It cannot import
  the widget or any mouse, pointer, keyboard, gesture, wheel or drag engine
  implementation. Keep device dispatch in the selected child. A parent
  callback that runs default device handling retains it for every assembly.
  Synthetic hover moves enter the selected mouse engine in frame coordinates.
  Interaction packages declare no adapter layer (`*Backend`,
  `*Family`, `*Adapter`, `Production*`, `Persistent*`, `adapter`
  modules). `tools/crate_ladder` (`interaction_three_doors`) enforces it.
  The mouse state lives in MouseEventManager (last known position and
  hover dirty bit: the Page asks `InteractionEngine::LastKnownMousePosition`
  and reports content changes through
  `MayUpdateHoverWhenContentUnderMouseChanged`), and the local root's
  EventHandlerRegistry (owned by the local root `LocalFrame`, shared by
  every frame through `LocalFrame::GetEventHandlerRegistry`) owns the
  blocking wheel targets of all its frames, each recorded with its
  Document, updated on listener add/remove as
  EventTarget::AddedEventListener does and dropped per Document by
  `DocumentDetached`.
  Caret placement, visible selection, text overflow and selection paint
  use the frame query provider. The browser implementation runs the
  core/editing algorithms over resident Document and Layout values.
  For hit positions pass the arena-qualified node and local point or caret
  policy via `SelectionQuery::HitPosition`. Resolve the current attachment
  after the lifecycle barrier. Never pin the traversed box in a cached hit.
  Selection movement, deletion, input target ranges and IME markers
  use the same bound position query. If the provider declines a read,
  never retry through a direct layout read.
  Starting scroll-anchor suppression changes a counter. Route it through
  `FrameMutation::SuppressScrollAnchoring` with the original document root.
  Only a new typing deletion holds this guard. Drop it on every exit without
  looking up a scroller again or retaining a document or layout borrow.
  Hit testing and scrolling still use a borrowed
  `interaction::embedder::frame::FrameView` with the Document, Style,
  Layout and Paint queries. No read may cross dispatch.
  `FrameHost` owns the lifecycle door (Blink
  `Document::UpdateStyleAndLayout`). Interaction packages
  read those query views but never run a Style, Layout, Paint, Compositor
  or Renderer update, never retain a copied interaction tree, never buffer synchronous DOM effects past listener
  reentry, and never depend back on the facade.
- **`javascript` / `webapi`**: input is an explicit task, event or host
  binding call; output is script-visible values and typed DOM/CSSOM/resource
  effects. The runtime owns no rendering lifecycle, Layout, Paint or
  presentation, defines the host traits and names no `webapi` crate. WebAPI
  lives in `crates/script/webapi/` (see its README): the `webapi` facade
  (`WebApiEngine`, one per window, implements the runtime's host traits and
  takes `WebApiMutation` / emits `WebApiEffect`) over area packages,
  vertical slices by Blink module (`webapi_dom`, `_events`, `_html`,
  `_css`, `_window`, `_fetch`, `_canvas`, `_webgl`, `_webgpu`), all over
  `webapi_bindings` (the JS ↔ IDL runtime: conversion, wrappers, bootstrap
  IDL; no engine access). The application selects `WebFeatures` per profile.
  A browser `WebFeature` installs capabilities into the relevant engines at
  assembly time. An API-only `WebApiFeature` registers IDL and factories in
  the existing facade and composes directly. Keep engine registrations
  independent, platform services externally supplied and module lists out
  of the core registry, Page and script runner. Select a guest
  `WasmProvider` independently of the Web features and host build target.
  The JS runtime installs the bindings and connects imports for each realm.
  Select a shared `ScriptRuntimeProvider` per profile. The document
  agent and each dedicated worker ask it for a fresh runtime on their own
  thread. Frame realms stay with the agent. Without a provider the Page
  loads without a Window script agent. HTML validity checks still use
  the standalone ECMAScript matcher. The browser Page binds its own
  precompiled Rust controls script by element ID through
  `page.Apply(PageHostInput::RegisterNativeScript("controls", install))`.
  Register once for each trusted Document. The Document waits for the
  matching inline script and starts each element at most once. Use the
  WebAPI EventTarget table and typed WebIDL implementation. Markup alone
  cannot invoke native code.
  Unused installers and their separate IDL tables and bootstrap sources
  can drop at link time.
  An area borrows and mutates its upstream engines (`dom`,
  `cssom`, `style`, `interaction`, loader transports, `canvas`, `webgl`)
  directly through their public interfaces, as Blink bindings call core
  objects; it never names another area, the facade, Paint, Skia or a Layout
  internal package. Its `doors.rs` holds only the backward edges to Page
  (UpdateStyleAndLayoutForNode, navigation, tasks, focus, scroll), injected
  through the facade. File API values and native Intersection/Resize
  Observer mechanisms are dependency-root packages under `crates/script/webapi/`;
  DOM, Layout, Interaction and the facade may depend on their narrow values
  without depending on the `webapi` facade. Dedicated workers
  (core/workers) live in `webapi_fetch::workers`: the Worker object over
  the Window store, and a worker thread with its own runtime and
  DedicatedWorkerGlobalScope host. The DedicatedWorker feature registers
  both its Window supplement and the host's per-Page thread factory.
  Cross-thread Window task sources remain available without this feature.
  The Page injects the thread, runtime
  and transport factory (`WorkerThreadHost`, `PageThreads::workers`; its
  `CreateWorkerCanvasServices` gives each worker thread its own canvas
  raster backend and FontEngine for `workers::worker_canvas`'s
  OffscreenCanvas); only owned values (serialized messages, URLs, error
  records, MessagePort pipe ends, the shared Blob URL registry, the parent
  frame's BeginFrame times and the immutable `Arc` frames a worker's
  OffscreenCanvas pushes to its placeholder canvas through the canvas
  engine's `OffscreenCanvasPlaceholder`) cross threads. Module workers and
  import() fetch through the worker's own module map
  (`workers::worker_module_map`), never the Document's.
  The script-free context engines
  `canvas` (`crates/graphics/canvas/`) and GPU (`crates/graphics/gpu/`) are side engines below
  the areas.
- **GPU engines** (`crates/graphics/gpu/`, see its README): `webgl` (Blink
  modules/webgl context state and validation) over `gpu_webgl` (the
  GLES2Interface command-buffer client and its platform backends), and the
  reserved `webgpu` facade. They own context state, validation and backends,
  hold no JavaScript or IDL (never `webapi*` or `javascript`), and publish
  frames and shared images as values; `webapi_webgl` / `webapi_webgpu` bind
  them.
- **`font_engine`**: input is decoded faces or platform faces shared by `Arc`
  plus typed font-rule/loading and versioned system-query mutations. Output
  is retained ShapeResult/metrics or explicit host requests. Owns selection,
  lazy face admission, fallback and shaping caches (HarfRust, read-fonts).
  Platform discovery, file I/O and OS facts are supplied by the embedding through
  `SystemFontProvider` and completed outside compute; `font_engine` makes no
  OS calls. Style may announce the final FontDescription as a pure cache miss;
  Page completes it before Layout. The `font_contracts` package owns the
  descriptions, metrics, settings and two interfaces Style consumes.
  DOM FontFaceSet and FontEngine share CSS family and weight matching
  through `font_contracts::matching`. Each retains its own candidate lists
  and handles unicode ranges after selecting a style and weight group.
  Share immutable face catalogs and backing storage through
  `font_contracts::resources`. Canvas retains shaped glyph records and
  PrePaint borrows the injected outline service via `font_contracts::paint`.
  Keep shaping, font validation and outline extraction in FontEngine.
  Production Style crates depend on those contracts. The browser creates adapters over
  the same per-document font cache used by Layout. Adapters queue misses.
  Each CSSFontSelector tracks whether style consumed a provisional result.
  Use fresh bindings for child frames and document replacements.
  Keep the canonical ComputedStyle description-only during cascade and
  inheritance. Layout selects a Font on its resident copy. Read CSS values
  via GetFontDescription(). BoundFont() borrows IStyleFont for metrics and
  adjusted descriptions. Keep the concrete Font and its checked recovery
  inside native Layout. The layout_style crate uses only font_contracts.
  Style publishes CSSAnimationUpdate values from `css_animation_update`.
  The frame hands them to AnimationEngine. Keep playback, timeline sampling,
  compositor planning and drawing backends outside Style's dependency graph.
  Foundation uses `icu_text` for Unicode properties, case mapping and bidi
  classes. Only paragraph consumers need `icu_bidi`. Parsers, script and
  submission select `text_codec` directly. FormData receives a non-UTF-8
  encoder through `IFormEncoding` when the entry list is constructed.
  Keep ICU break iterators and word providers in `icu_break`. Layout supplies
  `icu_break::count_graphemes` when formatting counters. Style retains the
  counter description and fallback links independently of segmentation.
  Locale-aware search and the full Intl providers belong to `icu`.
  Style resolves `font-size: math` from the parent's description and
  `IFontMetricsEngine::MathScriptScales`. Layout binds that resolved size
  once, preserving inherited and author-specified sizes at every math depth.
  Pass one `font_engine::embedder::FontComponents` to `FontEngine::new` or
  `FromFaces`. Keep the same injected services across catalog mutations
  and include service identity in Layout environment reuse. Open a catalog
  entry once through `ITypefaceEngine`. Sized `ITypeface` instances retain
  their face identity and borrow variation coordinates and table data.
  Keep concrete OpenType access inside the default implementations. Matching
  compares borrowed candidates within one family and platform priority.
  Shaping borrows the full UTF-16 context and returns glyph clusters in
  that coordinate space. Raster creates a strike backend from a borrowed
  face. Only the built-in shaper interprets its per-face HarfRust cache.
  For SVG clips and patterns, publish the document's `IFontOutlineEngine`
  with the paint resources and borrow the catalog directly. Outline
  clusters are UTF-8 byte offsets into the SVG request. Include outline
  service identity in retained paint resource comparisons.
  Each document and worker owns its caches. Keep system discovery
  on `SystemFontProvider` and container decoding on the Loader side.
  Binary FontFace and downloaded fonts use the same `IWebFontEngine`
  instance and the admission checks in `web_font_base::DecodeWithEngine`.
  Select built-ins at assembly. Explicitly absent shapers and web font
  decoders remain absent. Keep concrete defaults out of the dispatch path,
  unbound layout state and explicit context constructors so the linker can
  discard unused implementations.
  The synchronous Layout adapter may collect
  glyph-specific fallback misses; Page completes them and retries privately
  through existing invalidation gates before publishing fragments. Inline
  layout still owns item analysis, bidi, line breaking and boundary
  reshaping.
  `FontEngine` (Blink platform/fonts: FontCache, FontFallbackList,
  HarfBuzzShaper and the shape caches) has these doors: `Apply(FontMutation)
  -> Result<LifecycleInvalidation, FontError>` for every outside input
  (faces, @font-face rules and load states, system-font responses,
  environment and device-scale changes, and the typed
  `SystemFontSettings` from WebViewImpl's renderer preferences: menu,
  small-caption and status font metrics, ANSI code page, antialiasing and
  LCD text; no global statics); `Query()` (a `FontEngineQuery` read view);
  the `&mut` compute calls `Shape`, `GetMetrics`, `MeasureTextForStyle`,
  `ResolveFont`, `ResolvedFaces` and `PrepareSystemQuery`, which return
  `FontCompute` / `FontPending` when a host lookup is needed;
  `CompleteSystemQueries(&mut dyn SystemFontProvider)`, through which the
  Page lends its platform font service so the engine completes the
  system-font misses it recorded (FontCache's platform half); and
  `TakeMetrics()`, the per-frame `FontEngineMetrics` the Page drains. A
  Blink call between platform/fonts and core is a direct call through these
  doors or an injected embedder service (FontSelector is a constructor
  argument), never a link-time `extern "Rust"` / `#[no_mangle]` symbol.
  Outside `crates/text/font_engine` code names only the root items (`FontEngine`,
  `FontEngineHandle`, `FontEngineQuery`, `FontEngineMetrics`,
  `FontCompute`, `FontPending`, `FontError`) and the topics
  `font_engine::{mutation, shaping, description, system, embedder}`
  (`font_engine::testing` in tests); per-platform modules
  (`font_cache_win`, ...) stay internal and are reached through `system`.
  Trace category: `font_engine` (shape, metrics, fallback and system-query
  counters). Below it, `text_properties` owns LayoutLocale, hyphenation
  services and first-strong direction lookup. DOM, Style and `font_contracts`
  share these primitives directly. The `text_break` platform root assembles
  them with bidi paragraphs and iterators for shaping, Layout and editing. `tools/crate_ladder`
  (`font_engine_three_doors`) enforces this direction.
- **`image_decoders`**: encoded bitmap bytes → bitmap frames shared by `Arc`.
  The optional profile `ImageProvider` creates local decoders for the
  loader, embedded SVG resources and Window/worker Blob decoding. The
  decoder supplies MIME types for source selection and HTTP negotiation.
  A missing decoder leaves SVG document rendering and existing pixels
  available. Owns no DOM, Style, Layout, Paint, timeline, tile or Renderer.
- **`document_image`**: input is `DocumentImageMutation` (container state,
  BeginFrame time); output is `DocumentImageEffect` with document-paint
  frames shared by `Arc`. Owns the isolated SVG Style/Layout/Paint lifecycle and
  converts its own engine failures at its boundary. Each resource binds the
  supplied StyleComponents to a fresh DOM, detaches layout before style on
  shutdown and releases style on failed preparation. Feed the committed
  CSSAnimationUpdate to the image's scriptless AnimationEngine. The loader
  supplies elapsed time. Never owns Renderer, Page, a timer or an OS thread.
- **`canvas`**: facade over `canvas_resource` (canvas frames:
  `CanvasPixelSnapshot`, `CanvasPaintResource`) → `canvas_record` (child
  paint-record leases and publication) → `canvas_element` (HTML and offscreen
  context ownership) → `canvas_2d` (2D and bitmaprenderer implementations).
  DOM and WebGL depend on `canvas_element`. Inject context factories, hosts
  and backends. Recover script handles from the selected context through
  `CanvasContextHandle`. Frames and child records are shared by `Arc`. Names no
  other engine (never `webapi` or `javascript`); see
  `crates/graphics/canvas/README.md`.
- **`webaudio`** (`crates/media/webaudio`): Blink modules/webaudio and
  platform/audio. Input is the control thread's typed calls on a
  `BaseAudioContext` (nodes, connections, AudioParam automation, state),
  queued as graph commands the render thread applies at each 128-frame
  quantum when the graph lock is free (DeferredTaskHandler); output is
  `Notification`s (ended, state, resume, offline completion, decode) on the
  ExecutionContext's queue, which `webapi_webaudio` runs as Window tasks.
  Output devices are the embedder's `platform::AudioDeviceFactory` (WASAPI
  in `apps/rechrom_desktop` on Windows; a timer-driven null device otherwise and in
  headless runs). Names no other engine and no script crate.
- **`media`** (`crates/media/media`): Chromium media/ playback and Blink
  platform/media's WebMediaPlayerImpl. The optional `MediaProvider` selects
  audio and video decoders per Page and creates a `WebMediaPlayer` per load.
  Without it, the bindings retain media elements and poster images, skip
  media requests and create no playback pipeline. Web Audio shares the
  audio decoder for decodeAudioData and can run its graph without one.
  MimeUtil parses codec names and container constraints. The selected
  audio and video decoders declare the codecs they can play.
  The element calls its `WebMediaPlayer` (load, play / pause, seek, rate,
  volume, pitch) on the document thread. Its loader writes response bytes
  into the `MultiBufferDataSource` (HTTP range requests through the frame's
  URL loader); output is `ClientCall`s (network / ready state, time and
  duration changes) the element runs, and `PipelineNotification`s the media
  thread posts on the ExecutionContext's `MediaNotificationQueue`, which the
  Window runs as tasks. Each player's PipelineImpl runs on its own media
  thread: the demuxer (Symphonia, probing the content) blocks in reads of the
  data source as FFmpegDemuxer's blocking thread does, decodes with the
  selected `webaudio::decode::AudioDecoderProvider`, and feeds
  `AudioRendererImpl`'s `AudioRendererAlgorithm` (WSOLA for playbackRate), which the output
  device's audio thread pulls and whose AudioClock gives currentTime; a
  MediaElementAudioSourceNode pulls the same renderer through the element's
  `WebAudioSourceProviderImpl` instead of the device. A `<video>` element's
  pipeline also decodes the video stream (H.264 / HEVC converted to Annex
  B) with the decoder `video_decoder::VideoDecoderSelection` picks: the
  embedder's platform `VideoDecoderService` (Media Foundation in
  `apps/rechrom_desktop` on Windows, headless included) when supplied,
  then the selected software decoder (rav1d for AV1 by default). `VideoRendererImpl`
  keeps the NV12 frames ahead of the AudioClock and its sink selects the
  current one (`VideoRendererAlgorithm`), which the document thread hands
  to the Page's VideoFrameSubmitter for the element (a child Surface and
  its cc::SurfaceLayer, the video ForeignLayer VideoPainter records)
  through `webapi_html::doors::PresentVideoFrame`. Names only `webaudio`
  (the platform audio half: devices and decoders) and value roots, and no
  script crate; HTMLMediaElement's algorithms are
  `webapi_html::html_media_element`.
- **`raster`**: input is raster work selected by Compositor (moved, records
  shared by `Arc`); output is raster resources and typed completions. Owns the
  raster-command vocabulary, replay and tile pixel resources.
  [RasterEngine](crates/graphics/raster/README.md) accepts tile playback,
  drag replay, decode scaling and UI surface instances in `RasterComponents`.
  The Page supplies its live Raster instance before widget attachment.
  Use `engine.Raster(request)` for tile allocation, writer acquisition,
  worker playback, UI resources, offscreen bitmaps, document records,
  resizing and drag images. Keep cc scheduling and completion in cc.
  `engine.Query()` checks readiness and partial playback support or supplies
  the independent scaler and image drag receivers. Immutable video export
  returns a transferable resource directly. The shared `raster_contracts`
  root contains the requests, results and interfaces. Only `compositor`
  and `compositor_trees` import it directly outside the raster family.
  The Page binds the selected instance to its image bitmap service. Pages
  without layers create a standalone raster only on the first draw.
  Tile and drag receivers share a Page's `ReplayFonts` through `paint_canvas`.
  `DragReplayEngine` selects `ILinkDragEngine` for shaped labels and
  `IRecordDragEngine` for frame records, then applies opacity and exports
  straight RGBA. Its `IImageDragEngine` draws bitmaps and SVG records.
  DataTransfer can retain that receiver independently of the Page.
  `PaintReplayEngine` owns the tile shader cache.
  Its `IRasterSourceEngine` prepares the borrowed canvas and selects
  opaque clear bands through `IOpaqueRasterEngine`. Its `IDisplayListEngine`
  handles top-level and nested scrolling lists. The decode cache retains
  only the selected scaler. RasterEngine owns write
  admission, partial replay selection, publication and sync tokens. Its
  children borrow unpublished pixels or return images. Replay uses CoreText on Apple, DirectWrite on Windows, a
  Canvas-backed SkTypeface for Web host fonts and Fontations elsewhere.
  On Windows it also uses Fontations for the CBDT/CBLC, COLRv1, sbix,
  CFF2 and avar2 faces Blink's WebFontTypefaceFactory sends to Fontations.
  Text gamma, contrast and LCD order reach every raster
  surface's SkSurfaceProps from the embedding's `FontRenderSettings`
  (skia::LegacyDisplayGlobals). Never
  owns layerization, layers, tilings, tile priority, activation, DOM, Style,
  Layout, Paint, Page, Viz or the native window. Among cc packages it names
  only `cc_raster` (playback and UI values) and `cc_paint` (records). Gfx
  values come from `gfx` and Viz values from `viz_common`.

### 1.5 Page domains and the embedding

- The embedder supplies a shared `browser::BrowserContext` with network
  options and cookie store, injected `platform::ContextOptions` and finite
  worker pools. The context supplies media factories, font preferences and
  an optional shared `icu::intl::IntlProvider`. Bind word breaking and
  collation to the Page's editing locale. Pass the same optional services
  to the script agent and dedicated workers. Without a provider keep Unicode
  boundaries, case folding and ECMA-262 built-ins. Install ECMA-402 only
  when configured. Keep provider selection per context, including when a
  thread reuses a text iterator. Construct directly with the supplied
  services to keep unused tables out of hosted builds. The platform supplies
  the host locale and default time zone independently. QuickJS Date uses
  its localtime boundary. ECMA-402 obtains named-zone offsets from the
  context's IntlProvider. Standalone presets use bundled IANA rules and
  the Web host preset uses the outer worker's Intl.DateTimeFormat.
  Each Page and worker creates its own system font provider on its owning
  sequence. Pass only the relevant services or values to each engine.
  Each Page binds its own loader, script runtime and wake callbacks.
  `Page::new(config)` consumes a `PageConfig` on the document sequence.
  The config borrows its context and optional platform services. A window
  host may capture `WindowServices::page_services()` on the UI sequence
  and supply it in `PageConfig::platform`. `PageConfig::new` takes the context,
  CSS size and live rendering instances. Set interaction and scripts explicitly.
  Keep the Document's
  lifecycle and the compositor independent of widget input. The module
  registers scheduled widget dispatch for task turns, BeginFrame and
  in-process impl requests, plus visual hit testing after a frame. The
  engine and each frame bind their operations at construction. Keep the
  implementations out of the static call graph of preview-only hosts.
  Scripted Documents register their Window services after the frame's
  interaction and form owners are attached. Both a navigation commit and
  lazy WindowProxy access use that Document's registration.
  Keep display properties and the frame source
  per view. The embedder supplies `PagePreferences` as a unit.
- `web_contents::WebContents<P, Host>` holds the primary and optional pending Page
  handles, a `NavigationController` and session storage across replacements.
  Only the current pending generation can attach or commit a new producer.
  The controller selects cancellation, in-place traversal or a new load for
  Back, Forward and Reload. The embedder executes that decision on its own
  sequence and owns the handle type, tab UI and window policy.
- Each `browser::Page` is an independent domain. Pages never reference or
  invoke each other or share mutable document/rendering state. The embedding
  owns their execution placement, lifetime, input routing and surface
  embedding.
- Everything before `CompositorFrame` stays in that Page's runtime: its
  document task scheduler and executor (DOM/JS/Style/Layout/Paint), compositor
  sequence and raster state. The embedding may inject shared finite worker
  pools (like Chromium's process worker pools), but Page state, sequencing,
  cancellation and outputs stay independent. In `browser_app`, inject the
  same `BrowserRenderer` into window controllers that share a renderer.
  Its compositor thread multiplexes independent Page impl sequences.
  The host selects shared, dedicated or fixed-pool main threads through
  `Options::main_thread_policy`. Construct, drive and drop each Page on its
  assigned thread. Only the outer dispatcher waits for messages or deadlines.
  Each document sequence yields after a task. Window presentation stays independent.
- The browser host owns only typed handles and policy values. It never calls
  a Page synchronously or waits for its JavaScript. Page outputs (frames,
  title, errors) reach the host as values; the host does not walk a Page's
  DOM.
- The window binds the current screen, display target and frame source
  independently. The UI sequence reads `DisplayProvider` and sends screen
  values to every widget. The presentation sequence owns the surface's
  `OutputDevice` across monitor changes. All output devices, including
  headless, acquire a single-use `OutputFrame` and report framebuffer damage
  in output pixels. Renderer combines it with Viz damage. The frame owns
  its device-specific `OutputDevice::Target` and submit operation. Only
  software output requires a `PixelBuffer` mapping. A platform
  `VSyncProvider` reports physical timing. The browser library's
  `ExternalBeginFrameSource` coalesces demand and assigns frame identities.
  The host enqueues input, compositor and display work in that order.
  Each visible Page schedules frames independently. A blocked Page cannot
  stall another Page or the window's Viz/Renderer deadlines.
- Returned errors and unwind panics from a Page's document, compositor or
  raster executor terminate only that Page's producer. Emit a typed PageError
  (view/document identity, URL, stage, kind, terminal state); native and
  headless hosts both write one-line structured `rechrom-page-error` JSON to
  stderr. Window/display failures stay on the separate global Fatal boundary.
- The window presentation sequence owns one compositor::slim::LayerTree.
  It references the existing top-level Page Surfaces, including the browser
  UI Page when present. Descendants stay embedded by their parent. The slim
  FrameSink owns its UI resources and submits a separate window root frame
  to the same Viz. A child-only update can reuse that root.
- Browser chrome and popups use the same Page presentation contract;
  window-level Viz/Renderer consume their frames without reaching back into
  Pages.
- `crates/platform/platform` defines the window, input, output and VSync
  contracts. Keep native provider selection at the embedding entry point.
  The normal dependency graphs of `browser` and `browser_app` stay independent of
  `platform_system`, `platform_desktop` and target crates. Standalone
  constructors use portable defaults. `platform_system` supplies font,
  input, color, video frame, priority and clock providers for the target.
  `platform_desktop` translates desktop events and binds
  clipboard, drag, dialogs, file access and presentation. Keep `winit`,
  `softbuffer` and raw window handles inside this backend.
- `platform_linux`, `platform_macos`, `platform_windows`, `platform_ios` and `platform_android` own native
  providers. Select these crates with target-specific Cargo dependencies.
  Keep platform packages independent of the browser assembly packages and concrete apps.
  Concrete apps select native providers and install media services.
  `browser_ui` owns the shared browser controls. `browser_window` owns
  accelerators, navigation, input routing and hit testing.
- The UI sequence consumes ordered `WindowEvent` values and issues commands
  through a borrowed `PlatformWindow`. A host with its own event pump uses
  `Application::handle_event` directly. Attach the surface once. Suspension
  hides the current widgets and pauses frame delivery. Resume with fresh
  window metrics and preserve all WebContents until final shutdown. The native window binding publishes
  caption regions and deadlines in per-window controls. Keep native hit testing independent
  of app callbacks. Key and character delivery share one shortcut decision.
  File and color choosers complete asynchronously through a one-shot reply.
- The platform reports wheel samples. Native input and replay share one
  `MouseWheelPhaseHandler` on the browser sequence. A window output device
  lends its buffer to Renderer. Swap acknowledgement and actual display
  feedback are independent notifications.
  Engines receive platform facts as typed values. Platform interfaces are
  declared directly against the OS API (as the Fontconfig, CoreText and
  DirectWrite hosts do) rather than through extra binding crates.

### 1.6 Data-flow rules

These apply to every boundary above.

- Keep engines independent. An engine may depend on shared input and output
  types, never on another engine's internal objects, storage, caches or crate
  internals. Once input has crossed an interface the receiver works from its
  own state. No broad `&mut` access to the sender, no large trait mirroring the
  sender's object model, no callbacks or getters that reach back into it. Each
  engine stays testable and replaceable on its own.
- An interface only separates packages; it must not replace Chromium's data
  flow. Keep the same owner, object identity, update order, lifetime,
  invalidation, caches and commit points. If an interface cannot carry that
  flow, change the interface, not the algorithm. Page may route values but
  never makes an engine's decisions.
- Borrow live data and pass the existing shared owner (1.7). Never copy
  whole trees or engine objects, build a second general model,
  reparse values, delay results, repeat work or add another full walk.
- Element and LayoutObject retain and read the same `ComputedStyle` owner. No
  Rechrom-only flattened layout style, no full style copy at a boundary. Keep
  Chromium's copy-on-write, anonymous-style adjustment, used-value calculation
  and derived layout data at the corresponding lifecycle points. Small
  sidecars are allowed only for document resource facts Chromium does not
  store in `ComputedStyle`.
- Keep Chromium's element-by-element work element-by-element unless there is
  evidence that a batch has the same order, result and cost. A small interface
  must preserve both Chromium's behaviour and its hot-path performance.
- Preserve each package's established input/output contract when replacing
  its internals. Never expose RuleSet, parser, cache, scheduler or renderer
  internals across a public boundary just to connect translated code. Small
  interface refinements are fine when they express Chromium's behaviour more
  directly; when a boundary lacks information, extend it with the smallest
  platform-neutral value that carries Chromium's semantics.
- **Live objects change only through their owner.** An engine that exposes
  objects others modify (DOM nodes, stylesheets, animations, scrollable
  areas, focus/selection, canvas contexts, font faces) changes them
  synchronously, in place, through its own typed Blink-named methods or
  small property setters (`SetAttribute`, `SetFocusedElement`,
  `SetScrollOffset`, …); the caller's next statement sees the new value.
  Nobody else writes the owner's fields. The owner records invalidation in
  its own dirty state, as Blink's Document, StyleEngine and ScrollableArea
  do, and reports to Page only a `LifecycleInvalidation`; derived data is
  computed at the next lifecycle, or immediately when a read needs it
  (`UpdateStyleAndLayoutForNode`). External inputs (resource completion,
  viewport, scroll, animation ticks) reach the owner through one
  `Apply(XMutation)` per engine that only calls those same methods.
- **One node handle.** `dom::Node` / `dom::Element` is the node identity
  for every engine and the WebAPI IDL object, as Blink has one `Element`;
  no engine defines its own node handle or converts between handles.
  `LayoutObject` and `ComputedStyle` stay separate and are reached from the
  node.

### 1.7 Crate boundary rules

- **Recursive assembly.** Follow the [engine refactoring guide](docs/logs/architecture/engine-refactoring.md#map-the-assembly-tree-to-directories).
  Match directory nesting to the selected engine tree. Each branch may
  have a main package that assembles its direct children. Revise names,
  membership and the number of packages when ownership changes. Keep
  package guards, manifests, public exports and documentation in sync.

- **One-way dependencies.** A crate depends only on value roots, its own
  engine's packages and its direct upstream stage. No reverse, skip or
  root-to-engine edges; a type needed further down moves to a value root.
- **Neighbours only.** A request for a stage further away goes through the
  neighbour's channel (the Proxy queue or the input queue), never a direct
  call. Post at the point Chromium posts, on the ordered task runner
  Chromium posts to (one default runner per target thread, plus a
  higher-priority runner only where Chromium has one); never buffer or batch
  where Chromium does not.
- **Live data, no copies.** Pass the live owner, as the paint property nodes
  are passed: borrow it (`&`, `&mut`, a lease) or share the existing `Arc`.
  Across threads, move it. No snapshots, frozen or immutable result copies,
  published second trees or rebuilt models.
- **Focused interfaces.** Each interface has one clear focus. It may have
  several methods, each serving that focus; unrelated concerns get their own
  interface. No callbacks or getters that reach back.
- `tools/crate_ladder` enforces them: every crate has one tier (base, platform
  and value roots; pipeline and side engines as facade plus internal
  packages; assembly), a pipeline stage names only its direct upstream, the
  Page document side names no `compositor::`, and the WebAPI rules of 1.4
  hold (`javascript` names no `webapi`, `webapi_bindings` no engine, areas
  no area, Paint, Skia or Layout internal; `canvas` / GPU no script crate).
  Known violations are listed there as cited exceptions or temporary
  allowances.
- **Concrete classes.** Where Blink or cc has a concrete class, Rechrom has a
  concrete type. A trait with zero or one implementation stays only for a
  Blink/cc virtual, client or delegate interface whose implementer lives in a
  higher crate, an embedder service or a boundary push target, with a
  `// Kept: <class>, impl in <crate>` line directly above it;
  `tools/crate_ladder` (`single_impl_traits_are_cited`) enforces it for
  Interaction and Compositor and lists the temporary allowances.

---

## 2. Engineering rules

### 2.1 Translate Chromium, do not invent

- Critical engines are source-aligned translations of Chromium, not
  greenfield code. For every fix, trace the corresponding Chromium path and
  align lifecycle, invalidation, ownership, scheduling and rendering
  semantics.
- Implement the reusable class of behaviour Chromium represents, not a
  plausible behaviour that passes one page. Treat a site-specific symptom as
  evidence of a missing general mechanism: fix the whole class through the
  Chromium implementation, then verify representative cases.
- No second algorithm, page-specific compensation or parallel compatibility
  path unless Chromium has the same architectural branch and the existing
  package interface requires it. No application-specific branches.
- Platform branches follow Chromium's own platform split (for example
  `layout_theme_font_provider_win.cc`, `font_platform_data_win.cc`). Every
  supported platform (Windows, macOS; x86-64, arm64) gets a real
  implementation, not a stub, when Chromium has one.

### 2.2 When behaviour differs, assume an integration gap first

When a translated mechanism exists but Rechrom still differs from Chromium:

1. Inspect the complete production call path before writing replacement
   logic. Verify that the application actually reaches the translated code
   with its original typed ownership and lifecycle. Translated source files do
   not prove the pipeline uses them.
2. Look for the usual gaps: a missing host input; a wrong value carried by an
   existing interface; a lifecycle or coordinate conversion at a boundary; an
   incomplete translated branch; string or CSSOM projections that discard
   compiled state; adapter loops that reimplement source behaviour;
   placeholder or `Unavailable` backends; compatibility paths that bypass the
   translated RuleSet, engine, cache or invalidation owner.
3. Repair the owning module or its existing minimal typed connection. Connect
   or complete the translated mechanism, remove the bypass where practical and
   fix the whole affected class. If the translation itself is wrong or
   incomplete, finish it inside its owning package while keeping that
   package's input/output contract.

### 2.3 Iteration speed

- Be aggressive about completing coherent changes once the owning Chromium
  mechanism and production call path are understood. Do not split work into
  tiny edits or keep seeking confirmation. Speed never justifies bypasses or
  parallel algorithms.
- Do not add tests during active implementation. Reuse existing regression
  tests and fixtures; add a test only when an uncovered, concrete failure needs
  a durable guard.
- Finish a coherent slice before validating it in one focused batch. Run only
  the checks that resolve a specific uncertainty; defer broad suites until a
  stable integration point.
- Do not over-validate: choose the smallest check that catches the real risk,
  and stop once it passes. Do not rerun the same coverage through several
  commands, run broad suites for a narrow change, or add tests that repeat what
  the compiler or an existing test already proves. Documentation-only changes
  need only a text or diff check unless they change executable examples or
  generated files.
- Do not build or check frequently. A `cargo check` takes minutes, a link
  longer, and a fat-LTO Release takes hours on small machines. Write the whole
  refactor first, then run one `cargo check` and fix what it reports, then
  build once for the final verification of the finished work. Never check or
  build just to look at an intermediate step, and never rebuild only to add a
  log line.
- When disk usage is high, stale `target/` caches may be evicted, but never
  artifacts used by an active build.

---

## 3. Validation

### 3.1 Check tiers

1. When the edit is complete (not after each file): `cargo check` once. Some
   crates only type-check correctly through the app because of feature
   unification (for example `raster` via `-p rechrom_app`).
2. When the whole change is finished (not after each intermediate step):
   build `rechrom_app` once with `--profile iteration` and reuse the same
   `target/iteration/rechrom` headless process for the full DevTools
   correctness matrix and performance measurement.
3. Only after that passes: fat-LTO Release.

Iteration artifacts are not evidence for performance, final experience or
release delivery. Keep input-pipeline diagnostics behind a runtime trace switch
and extend the shared trace before the slice build instead of relinking for
each new log.

### 3.2 Browser verification

- Use a headless Rechrom process for routine automated and regression checks.
  Drive it through its DevTools endpoint (navigation, input dispatch, traces,
  inspection). Do not open or automate a visible window for these checks; it
  costs resources and disturbs repeatable measurements.
- Rechrom implements a CDP subset. When reporting compatibility, identify
  which of the local channel, WebSocket transport,
  target discovery, session routing, event ordering and command semantics
  were verified. Include parameter and response shape where relevant.
- Open a visible Release window only for final user-facing verification, or
  when the behaviour specifically requires native window interaction.
- For a visible URL check, stop stale Rechrom processes, then launch the exact
  executable built in this workspace (the binary inside the macOS bundle, the
  Linux binary or the Windows `.exe`) through the command-line contract:

  ```text
  <rechrom-executable> --url https://example.com --devtools-port 0
  ```

  Never start it through an OS app-name lookup: that can pick a different
  installed build, drop the URL and silently fall back to `about:home`. After
  launch, confirm through DevTools that the Page target URL is the requested
  URL before handing the window over.

### 3.3 Pixel comparison

- Whenever visual correctness is involved, capture Rechrom and Chromium
  separately with `Page.captureScreenshot`, under the same CSS viewport,
  device-pixel ratio, URL, scroll position, loading state and animation state,
  then compare with `tools/pixel_diff.py`.
- `tools/pixel_diff.py` forms a union mask over every RGBA channel and reports
  `changed_pixels`. Never call `getbbox()` on an RGBA difference image: with
  opaque screenshots the alpha difference is zero and hides real RGB changes.
  Only `changed_pixels: 0` is a zero-pixel result, and it counts only when both
  browsers rendered the intended real page (not blank pages, error pages or
  mismatched states).
- An operating-system screenshot is never the primary visual-regression
  input (window chrome, shadows, occlusion, display scaling and WindowServer
  timing make it a different measurement). Use one only as a final check of
  native window and compositor integration.

### 3.4 Performance

- Record the exact interaction through the headless DevTools protocol,
  retrieve the Performance report or trace, and capture page screenshots when
  visual state matters. Base every optimization on recorded evidence.
- If the report cannot expose the relevant scheduling, input, lifecycle,
  raster, compositing or presentation cause, improve tracing and report
  generation first, and iterate until the tool can diagnose and verify the
  optimization.

### 3.5 Scrolling

- Reproduce scroll problems by replaying the recorded macOS trackpad stream in
  `apps/rechrom_desktop/fixtures/trackpad_scroll.jsonl`.
- Match the native page's CSS viewport and device-pixel ratio. Headless
  defaults to DPR 1; use `--force-device-scale-factor 2` for a DPR 2 display.
- Reaching the final scroll position verifies the result, not smoothness.
  Inspect frame publication/commit intervals and input latency during
  continuous motion. Headless publication does not establish physical display
  FPS.
- For strict input-to-first-visible-frame measurements: replay the fixture as
  native macOS scroll events through the normal AppKit/winit path, drive a
  high-contrast page marker directly from scroll offset, and timestamp input
  and ScreenCaptureKit frame PTS in the same monotonic clock. Randomize the
  event's VSync phase and collect enough runs to report min, p50, p95 and
  missed frames for Rechrom and Chromium under identical rendering settings.
  - SCK PTS measures WindowServer-visible presentation, not physical panel
    emission.
  - Keep the SCK callback under the frame budget: for the full-width color-row
    fixture, hash one dense vertical scanline instead of the whole page, record
    the callback's own processing time, and distinguish missing SCK samples
    from missing browser submissions.
  - A synchronous HTTP input driver can create false input gaps. Use native
    replay for visible-window measurements; treat background protocol
    injection as a downstream pipeline check only.

---

## 4. Build

- Builds set `RUSTC_BOOTSTRAP=1`: the translated Skia uses nightly language
  features on the pinned stable toolchain (`rust-toolchain.toml`).
- Requirements are the Rust toolchain plus the platform C/C++ build tools
  (Visual Studio Build Tools on Windows, Xcode command-line tools on macOS).
  Text, fonts and Unicode run on pure-Rust crates (HarfRust, read-fonts/skrifa,
  ICU4X); do not add system-library dependencies.
- Modules follow the file layout their path implies; no `#[path]`, no
  `include!` of source files; only build-script output via
  `include!(concat!(env!("OUT_DIR"), …))`. rustc resolves `#[path]` through
  the real filesystem on macOS/Linux but lexically on Windows;
  `crates/layout/layout/tests/source_layout.rs` guards the rule.
- Dependencies come from crates.io, pinned in `Cargo.lock`; no git
  dependencies. A third-party crate is vendored only when its local patch is
  necessary; `vendor/README.md` lists each one, and `vendor/patches/` holds
  its exact diff from upstream (regenerate with `tools/vendor_patches.sh`).
- Chromium and Skia sources are pinned: Chromium
  `6c1d401fcca5e1b0030563a90c2f2bba168e0c15`, Skia
  `cacf77bdba7ba7df8ea7236d7e14b08c658ff368`. Translate from these revisions
  and cite the source file and lines next to translated code.
- On memory-constrained machines build with `-j 1` and never run two cargo
  jobs at once.

---

## 5. Commit messages

All commits follow [Conventional Commits](https://www.conventionalcommits.org/)
so they stay compatible with conventional-changelog:

```text
<type>[optional scope][!]: <description>
```

- Types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`,
  `chore`, `revert`.
- Lowercase imperative description, no trailing period, subject of 72
  characters or fewer.
- Use a scope when it names the affected subsystem, such as `paint`,
  `layout`, `renderer` or `app`.
- Mark breaking changes with `!` and explain them in a `BREAKING CHANGE:`
  footer.

```text
perf(renderer): retain raster tiles across scroll frames
fix(layout): invalidate fragments after style mutation
feat!: rename the public crate to rechrom
```
