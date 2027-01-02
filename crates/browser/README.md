# browser

[`BrowserApp`](browser_app/src/lib.rs) assembles the application.
[`browser::Page`](browser/src/page.rs) owns each Page's document-side
engines and routes external inputs. Its private `PageLifecycle`
coordinates rendering and observer delivery. `FramePresentation` tracks
the current Document's first paint and the Page's frame sequence. A standalone
Page can run independently of the history controller and `browser_app`.

## Browser, window and page lifetimes

The desktop Chromium [Browser](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/ui/browser.h#99)
represents one browser window. Its [BrowserWindow](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/chrome/browser/ui/browser_window.h#102)
is a view interface implemented by BrowserView. In Rechrom
[`BrowserWindow::new`](browser_window/src/lib.rs) starts the controller on
the browser sequence. The returned BrowserWindow owns shutdown. Dropping it
posts Stop even if DevTools retains a sender.
The UI event loop supplies a borrowed `PlatformWindow`.

### Window and tab state

The [desktop entry](../../apps/rechrom_desktop/src/main.rs) assembles
[`BrowserApp`](browser_app/src/lib.rs) before it selects the window loop.

```rust,ignore
let session = BrowserSession::new(options, context_options, headless)?;
let renderer = BrowserRenderer::new(
    session.page_thread_scheduler(),
    session.compositor_thread()?,
    session.raster_executor(),
);
let browser = BrowserApp::new(session, renderer);
```

Both native and offscreen hosts call `BrowserApp::open_window` with the
same session and renderer handles. An external UI loop binds its browser
with `Application::attach_browser(browser, notify)?`. The convenience entry
`Application::new` assembles the default pair for hosts that only supply
options and platform services. [`Application`](browser_app/src/app.rs)
manages one bound window today.

The constructor tree below follows the actual calls. The native binding
retains the window returned by `open_window`. The lifetime diagram below
it shows that separate ownership.

```text
BrowserApp::new(session, renderer)
├─ BrowserSession::new(options, platform, headless)
├─ BrowserRenderer::new(page_threads, compositor, raster)
└─ open_window(target)
   └─ BrowserWindow::new(context, renderer, options, target)
      └─ Connection::new
         ├─ Inbox::new                        one queue for commands and Page events
         ├─ frame_source.bind                 queue pulses behind input
         ├─ WindowCompositor::new
         │  ├─ compositor phase               visible PageFrameSinks
         │  └─ display phase                  DisplayScheduler → Display::New
         ├─ Tabs::new
         ├─ page::Host                        shared by this window's Pages
         ├─ BrowserRoot::new                  optional toolbar Page
         │  └─ BrowserUI::new(layout, tabs)
         │     └─ render(target)              HTML and native installer
         └─ Controller::new                   browser sequence
            └─ controller.run(address, inbox)
```

The [connection](browser_window/src/controller/assembly.rs) creates one
[inbox](browser_window/src/controller/protocol.rs) for the window. Native
input, DevTools commands, [frame pulses](window_compositor/src/source.rs)
and Page events post directly to it. The browser host thread consumes the
queue. On Web each Rust thread requires a host Worker, so a forwarding
thread would cost a Worker per window.

The inbox merges adjacent resize samples and preserves the first intervening
message for the next turn. A pulse follows previously queued input. When
the controller dispatches it, the compositor phase posts to visible Pages
before the display phase checks for outstanding damage.

The toolbar, tabs, overlays and mounted views all use the same
[Page host](browser_window/src/controller/page.rs). It connects each
new Page to the selected renderer, window compositor and
[document services](browser_window/src/controller/document.rs).

```text
page::Host::create(params, origin)
└─ BrowserRenderer::start_page
   ├─ connect(main, compositor)        one shared page::Endpoint
   │  └─ WindowCompositor::attach      PageFrameSink starts hidden until placement
   ├─ widget::run
   │  └─ Widget::new                   PageCompositor with the chosen impl
   └─ document::run
      └─ Page::new(PageConfig)         PageRendering with live children
```

All Pages follow the same main thread policy, frame input queue and
resize acknowledgement protocol. The profile selects the script runtime
for every Page. The embedder supplies the viewport and background for
each slot. A native script is registered on a specific document through
`PageHostInput::RegisterNativeScript`, independently of the VM.

The window handle, document and widget share one `Arc<page::Endpoint>`.
The renderer supplies both task runners when it connects the Page. The
event sink binds the document generation at creation, so late events from
an old Page keep their original identity. Dropping the handle interrupts
that Page's script and queues document shutdown. The renderer lets the last
document turn finish before stopping the compositor queue.

The [widget](browser_window/src/controller/widget.rs) posts owned
[compositor messages](browser/src/page/begin_frame.rs) to the document
sequence. `Page::Apply(PageHostInput::Compositor(message))` handles input
generation checks, scroll hit tests and presentation timing. The Page
returns acknowledgements through its bound compositor task runner.
The [Page compositor](browser/src/presenter.rs) drives the impl engine,
acknowledges submitted frames and holds new frames until their commit
metadata arrives.

[`BrowserSession`](browser_app/src/session.rs) validates the requested size
before opening its [profile](browser_profile/src/lib.rs). The profile owns
the storage paths and cookie store, and builds network settings using the
platform's transport and [User-Agent facts](browser_profile/src/agent.rs).
A session keeps its profile alive across window and document changes.

The application supplies a `WindowTarget` and window options. The
[native binding](browser_window/src/native.rs) owns the monitor, input
method, focus, caption regions and resize ordering. It connects input before
the application announces a ready DevTools endpoint. The
[offscreen binding](browser_window/src/headless.rs) owns its event receiver
and virtual display. Both use the same [private controller](browser_window/src/controller/mod.rs).
The controller's command sender, frame clock and readback mailbox stay in
the window package. If attachment fails after the controller has started,
dropping its connection posts Stop and releases the display target.

```text
Application
├─ BrowserApp
│  ├─ BrowserSession                    application settings
│  │  ├─ BrowserProfile                 storage and network configuration
│  │  └─ Arc<BrowserContext>            shared platform and page services
│  └─ BrowserRenderer
│     ├─ PageThreadScheduler            assigns each Page to a thread
│     ├─ CompositorThread               shared compositor thread
│     └─ Arc<dyn Executor>              raster pool
└─ BrowserWindow<Native>                native surface, geometry and IME
   └─ Connection                        commands and window shutdown
      └─ Controller                     window policy, input, placement
         ├─ page::Host                        shared connection for new Pages
         │  ├─ BrowserRenderer                shared by the application
         │  └─ WindowCompositor               owned by this window
         │     ├─ PageFrameSink               one per document
         │     └─ Display                     Viz, slim layer tree and output device
         ├─ Tabs → Tab                        selection, address bar, favicon
         │  └─ WebContents<Handle, Metadata>  stable across Page replacements
         │     ├─ NavigationController and session storage namespace
         │     ├─ primary Page handle         optional before the first commit
         │     └─ pending navigation          request followed by provisional Page
         ├─ BrowserRoot (when enabled)        BrowserUI and the HTML toolbar Page
         │  ├─ BrowserUI → #panel           menus, site information and tab picker
         │  ├─ InputRegions                   hit testing against published layout
         │  └─ sidebar::Divider               pointer and touch resizing
         ├─ Overlays                          form UI for the active document
         │  ├─ SelectPopup                    picker and its owning control
         │  └─ ValidationOverlay              non-interactive alert
         ├─ Mounts                            registered Pages and slot bindings
         ├─ InputSurfaceRouting               input sequences and cursor ownership
         └─ touch_selection::Capture          selection handle drag ownership
```

[`BrowserContext`](browser/src/browser_context.rs) supplies profile-scoped
services. Each window observes the same discardable memory deadline.
The context samples platform pressure when the pool is due for maintenance.
A [Tab](browser_window/src/controller/tab.rs) owns its
[`WebContents`](web_contents/src/lib.rs), which can also be embedded
without a tab strip. Each WebContents keeps the outgoing Page's state-save
token and the status of both the primary and pending Pages. It reserves each
new request with its visible address. After publishing that address, the
window supplies the content geometry as soon as layout is available. The Tab
takes the request once and creates the provisional Page through `page::Host`.
Cancelling or replacing a reservation also drops any request waiting for layout.

The toolbar and menus ask the selected Tab which history directions are
available. The Tab sends in-place traversals to its primary Page. The window
owns the system Back fallback when the tab has no earlier entry.
The [tab strip](browser_window/src/controller/tabs.rs) reserves auxiliary navigation targets by request ID and
source document. Closing either tab or replacing the source document
retires the reservation. A delayed continuation cannot open a second tab.

The [window controller](browser_window/src/controller/mod.rs) handles
provisional commits before routing ordinary Page events to the current
tab or browser controls. An outgoing Page can still save its history state
and report errors. Its failure updates the saved status for that Page
while the new address and loading indicator remain visible.

The [browser root](browser_window/src/controller/root.rs) hosts the HTML toolbar
and binds Page surfaces to its [`<web-contents>`](browser_ui/src/contents.rs)
slots. During a same-tab navigation it can keep the previous frame visible
until the new Page submits a frame or the paint holding deadline expires.
Hit testing skips the replacement while the old frame is held. A thumbnail
shares its tab's browsing context. Content-only windows place their child
surfaces directly in the scene.

The [BrowserUI component](browser_ui/src/lib.rs) renders read-only tab
properties and returns the [HTML](browser_ui/src/template.rs) together with
its Rust installer. The browser sequence supplies both when it creates the
toolbar Page.

```rust,ignore
let view = BrowserUI::new(layout, tabs);
let (html, script) = view.render(tabs.active.target());
```

On the document sequence, [Controls](browser_ui/src/controls.rs) registers
the [native script](browser_ui/src/script.rs) once the content element exists.
The matching `<script type="application/x-rechrom-rust" id="controls">`
installs the listeners. Tab changes and surface updates reuse the listeners.
The component emits typed actions. Navigation and address edits carry
the displayed document generation, and each tab keeps its draft and selection.
A [mounted tool](browser_ui/src/host.rs) gets its own message port only
when requested. The toolbar installer belongs to the trusted root alone.

The [Page host](browser_window/src/controller/page.rs) creates both tab
content and browser-owned HTML. Only a tab supplies its inspector and
session storage namespace.

[Mounts](browser_window/src/controller/mounts.rs) keeps registered Pages
alive across changes to the HTML slots in the toolbar. A binding becomes
visible when the root reports a layout for the matching slot and Page ID.
A press can focus the widget once its surface is embedded and the slot
accepts input. Detaching a slot releases its input routes and focus while
preserving the Page. Dropping the handle releases that Page.

Memory and DevTools register through the same `PageOptions::sidebar` interface.
The browser document owns one `<web-contents id="sidebar">` slot and one divider.
Replacing a tool ends its session. Each client keeps its own message channel.
Touch and wheel events reach the embedded document through the same input
router and compositor as the active tab.

The [sidebar divider](browser_window/src/controller/sidebar.rs) handles
drags before the window dispatches input to either Page. The window uses
the same focus owner for keyboard dispatch, selection handles and IME
feedback. A mounted editor reports its caret relative to its own widget.
The window translates it using the slot origin.

The trusted controls document owns a single [panel](browser_ui/src/panel.rs).
The top bar uses an absolutely positioned HTML menu. CSS constrains its
width and height, and long menus scroll inside the window. Only the visible
menu box intercepts page input. The bottom bar uses the same element for
actions and tab cards. The window routes keyboard input to the controls
document while the menu is open. HTML buttons handle activation and Tab
navigation. The menu uses the focused element for arrow keys and wrapping
at the first and last row. CSS draws the keyboard focus ring.

[Overlays](browser_window/src/controller/overlays.rs) keeps the select
picker and validation message available even in a content-only window.
Each has its own HTML Page. Only the picker receives input. Its reply
identifies the owning Page generation, document and control and preserves
the original list indices when skipping disabled options.

The [input router](browser_window/src/controller/routing.rs) keeps document
identities and surface origins across mouse capture, touch, gesture and
wheel sequences. Only the hovered document can change the cursor. When the
pointer crosses widgets or a live widget is hidden, the previous widget
receives a mouse leave. A drag across the select picker stays with the
widget where the press began. Coalesced and predicted samples use the same
origin. A character paired with a key down follows the original document
even if focus moved in between. The window resolves live Page
handles and sends the events. A replaced document cannot pass its pending
character to its successor.

### Inside one Page

The host holds a [Page handle](browser_window/src/controller/page.rs). The
document sequence owns [`browser::Page`](browser/src/page.rs), which plays
the role of a Blink Page. Its [frame tree](browser/src/page/local_frame.rs)
describes nested browsing contexts in that Page.

```text
Page / PageState
├─ MainFrame() → LocalFrame
│  ├─ LocalFrameView → size, viewport and geometry in the parent
│  ├─ current document → DOM, optional style, layout and Window
│  └─ child LocalFrame per local iframe, recursively
│     └─ its own view and current document
└─ WebFrameWidget → optional ICompositorEngine
   ├─ MainCompositor → LayerTreeView → cc main side
   └─ SnapshotCompositor → root picture → borrowed raster target
```

The Page owns the main frame directly. Each parent owns its children in
insertion order. `PageState::FindFrame` checks the main frame's identity,
then looks up a weak reference in the Page's subframe index. Each frame
owns its view across navigation.

For a normal rendering opportunity, `Page::UpdateRendering` coordinates
input, animation and the rendering lifecycle. A style and layout pass starts
at `MainFrame()`. Each [`LocalFrame`](browser/src/page/lifecycle/frame_step.rs)
calls its own `UpdateViewSize`, `UpdateStyle`, `UpdateScrollOffsets` and
`UpdateLayout` in order. Then it takes a snapshot of its children and
recurses, following Blink's
[`LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive`](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/third_party/blink/renderer/core/frame/local_frame_view.cc#3380).
The parent layout supplies the iframe's content size through `Query()`.
The child layout receives its viewport through `UpdateFrame`. Each layout
engine owns its own `LayoutObject` tree and decides how much to reflow.
Even when inputs are current, a layout pass calls `Layout()` and lets
the engine reuse clean geometry. A synchronous geometry query follows
`Parent()` to update the target frame's ancestors first.

For top-level navigations started by [Tab](browser_window/src/controller/tab.rs),
[WebContents](web_contents/src/lib.rs) keeps the primary Page while the
pending Page loads. [HistoryCommitted](browser_window/src/controller/mod.rs)
promotes the pending Page. Cancelling before commit leaves the primary Page
in place. A navigation within an existing frame, such as an iframe loading
another document, keeps the containing Page.

A `WeakDocument` callback checks the identity of the installed document
bindings before accessing a frame. Holding an old document handle across a
commit cannot redirect an old callback to the new document. Each frame lends
a reference to its view through `View()`. The view holds the layout size,
viewport, safe area, printing constraints and parent-relative geometry.
Layout revisions, render-blocking state and lifecycle tasks live on the frame.
A commit clears pending tasks for the retiring document before it publishes
the replacement. The new Layout receives the current view size even when the
window has stayed the same size.

The DOM `window` belongs to a frame's script environment. A child frame
can navigate independently inside the same Page. The local root's
[`WebFrameWidget`](browser/src/page/widget.rs) connects input and rendering
for the local frame tree. Adding a local iframe does not spawn a Page worker.

Chromium also has a browser-side [`content::Page`](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/public/browser/page.h#26)
whose lifetime follows the main document. One such Page can span several
renderer processes. Each browser-side [`FrameTreeNode`](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/browser/renderer_host/frame_tree_node.h#53)
tracks a frame position and its current `RenderFrameHost`. Rechrom's local
frame tree lives on the document sequence.

| Operation in Rechrom | What survives | What changes |
| --- | --- | --- |
| Switch tabs | The tabs, their WebContents and live Pages | Selection, visibility, input and embedded Surface |
| Same-document navigation | Page, frame and document | URL and history state |
| Commit a new document in an existing LocalFrame | Page, frame and root widget | That frame's document, style, layout, animation, Window bindings and child frames |
| Commit a pending Page in WebContents | Tab, WebContents, history controller and session storage namespace | The matching pending handle becomes primary. The host receives the previous handle |
| Suspend and resume the window | BrowserWindow and WebContents | Visibility, activation and display metrics |

### Frame production and presentation

```text
Page widget → cc main → cc impl → CompositorFrame → Viz Surface ─┐
WindowCompositor → slim root frame referencing Surfaces ─────────┴→ Viz aggregation → Renderer → OutputDevice
```

`BeginFrame` is a scheduling signal. A `CompositorFrame` is one submitted
rendering result. The [presentation module's `Document`](window_compositor/src/scene.rs)
is a routing key, typically (tab ID, navigation generation). Many frames
can use the same key.

Chromium's
[`RenderThreadImpl`](https://chromium.googlesource.com/chromium/src/+/6c1d401fcca5e1b0030563a90c2f2bba168e0c15/content/renderer/render_thread_impl.cc#802)
initializes the threaded compositor at renderer scope. Rechrom's
[`BrowserRenderer`](browser_renderer/src/lib.rs) runs one compositor
thread. Each [Page producer](browser_window/src/controller/page.rs) has its own
document queue, impl mailbox, input state and delayed tasks.

[`PageThreadScheduler`](browser_renderer/src/scheduler.rs) selects or
starts a thread and creates a mailbox for the Page. Pages can share a
thread, use dedicated threads or run on a fixed pool. Each Page keeps
its own event loop even when several Pages share a thread.

[`BrowserRenderer::start_page`](browser_renderer/src/lib.rs) registers the compositor
first. On the selected document thread it
creates an [`EventLoopEngine`](event_loop/src/lib.rs) and injects it into
`DocumentSequence`. Binding the Page moves the loop into the registered
callback along with the Page, its deadline query and its command handler.

```text
DocumentSequence::bind                 one callback per Page
└─ IEventLoopEngine                     NextTurn
   └─ ITaskQueueEngine                  RunOne
```

The callback drains received commands before calling `NextTurn`. The
window supplies the merge rules for viewport and toolbar updates.

`NextTurn` lets [TaskQueueEngine](task_queue/src/lib.rs) run one eligible
task or takes a pending rendering opportunity. The executor reports the
completion time, the earliest Page deadline and any discrete input awaiting
a frame. Each registered `TaskSource` can request one outstanding task.
[`Page::TaskSources`](browser/src/page/tasks.rs) registers the incremental
layout sweep at normal priority and JavaScript collection at background
priority. The Page starts the animation clock for a task, records input
dispatch timing and returns the presentation request IDs to the window.
Independent resource completions retain their own turns. The event loop
incorporates this feedback before returning its wake. The renderer continues, waits or retires the sequence accordingly.
Suspending a loop retains its queued work. Resuming it recomputes the wake
against current time.

A producer can register a typed handler on its
[TaskRunner](browser_renderer/src/sequence.rs). For example, the
[file chooser](browser_window/src/controller/file_chooser.rs) sends the
completion to the owning Page and calls `Page::Apply` during its turn.
Only the payload and handler cross threads. The window's
[Page handle](browser_window/src/controller/page.rs) uses the same queue
for host updates. It constructs the `PageHostInput`
on the document thread. Input and frame commands retain their own ordering
and acknowledgements.
[CompositorQueue](browser_renderer/src/compositor.rs) selects compositor
work and handles delayed tasks and raster wakeups.
The [widget input router](../interaction/interaction_input/src/host/frame.rs)
owns touch admission, gesture acknowledgements and the input deadline for a
deferred frame. The window connects those decisions to the Page and Viz.
The [`renderer`](../renderer/renderer) drawing engine remains a separate product.
The renderer runs one command per ready producer per round and sleeps until
a post or the earliest deadline. A slow command can delay the next turn,
so a producer waiting for input acknowledgement yields to the renderer.
Stopping a producer retires only its own sequence.

With `cdp`, [CdpEndpoint](browser_window/src/controller/cdp.rs) supplies
the active tab and one command queue to [InspectedWindow](browser_devtools/src/lib.rs).
Each attachment binds one tab to [CDPBackend](../../devtools/backend/src/target.rs).
The backend dispatches commands, prepares screenshot responses and controls
native screencasts. The tab [translates typed input](browser_devtools/src/input.rs)
and [requests readback](browser_devtools/src/capture.rs). The compositor's
[WindowFrame](window_compositor/src/output.rs) copies pixels from one completed
presentation. When OS drag support is absent, the document owner binds
[LocalDrag](browser/src/page/native_drag.rs) to the Page. It starts the target
after the initiating turn and drops at the last dragover position. Both the sender
and window check the tab ID. The window binds [`DocumentTools`](browser_devtools/src/page.rs)
once per inspected Page. The main frame client exposes it through the Page's
[`DocumentObserver`](browser/src/page/inspector.rs) interface. Frame installation
and removal cover the entire frame tree. Replacing the main document retires
its handles before the new execution context is published. Same-document
navigation preserves those handles. Inspection requests use the existing
Page queue. Web builds use the
[injected provider](browser_devtools/src/web.rs) with the inspection contract.

Both paths use the same [resource observer](browser_devtools/src/network.rs),
[script result conversion](browser_devtools/src/runtime.rs) and
[performance entry extraction](browser_devtools/src/page.rs). Native agents
borrow headers, body chunks and layout-shift sources during each call.
The Web feed takes bounded snapshots for the provider's next poll. Live
VM values stay on the document sequence and the Web provider receives
opaque IDs scoped to its connection.

With `cdp-diagnostics` the [DevTools tracing adapter](browser_devtools/src/tracing.rs)
connects DevTools to the optional [performance](../base/tracing/src/performance.rs)
and [smoothness](../base/tracing/src/smoothness.rs) reports in `browser_tracing`.
Both reports operate on a recorded snapshot independently of the window.

[`WindowCompositor`](window_compositor/src/lib.rs) accepts the window's Scene,
visibility changes, redraws and copy requests. Each Page receives a
`PageFrameSink` bound to its document. The sink records expected damage
before delivering a BeginFrame and returns frames and acknowledgements
to the [scheduler](window_compositor/src/scheduler.rs). Detaching a sink
stops delivery to that Page.

[Display](window_compositor/src/display.rs) owns Viz, the
[slim layer tree](window_compositor/src/layers.rs) and the output device.
It can reuse the root frame when only a child Surface changes.
Both display thread policies run the same code. Dropping the window
compositor stops the scheduler even if a Page is still unwinding.
Display releases its thumbnails and root and resolves outstanding copy
requests on its owner thread.

## Embedding an independent Page

Use `Page::new` on the document sequence. A shared `BrowserContext` supplies
network, platform and thread services. `BrowserContext::default()` selects
portable defaults. Each Page gets its own loader and image decoders.
Select scripting and interaction explicitly for a live browser.

```rust
fn open(
    context: &browser::BrowserContext,
    platform: &platform::host::PageServices,
    url: &str,
) -> std::io::Result<browser::Page> {
    let allocator = context.memory_allocator.child("Page");
    let rendering = browser::PageRendering::default_in(
        &allocator, context.options.fonts.render, Some(browser::InteractionModule::default()),
    );
    let config = browser::PageConfig {
        platform: Some(platform),
        allocator: Some(allocator),
        scripts: browser::ScriptConfig::Enabled,
        ..browser::PageConfig::new(context, 800.0, 600.0, rendering)
    };
    let mut page = browser::Page::new(config)?;
    page.Navigate(url)?;
    Ok(page)
}
```

Capture `window_services.page_services()?` on the UI sequence and send that
value to the document sequence. The config borrows both the context and the
platform value for construction. The returned Page owns its bindings. Omit
`platform` when the host has no window services.

For a preview-only embedder, select the script provider when creating the
profile. This lets the linker discard QuickJS if no other code references
it. A mixed host can use its existing context with the same preview config.

```rust
let context = browser::BrowserContext::with_script_provider(None);
let rendering = browser::PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None);
let mut page = browser::Page::new(browser::PageConfig::new(&context, 800.0, 600.0, rendering))?;
page.Navigate(url)?;
```

Drive loading, task turns and rendering as for other Pages. This static preview has
no script Window, widget input queue or frame interaction controllers.
`TouchInput()` returns `None`, hit testing returns no target, and direct
and queued input return `io::ErrorKind::Unsupported`. Pages that rely on
script or form validation to determine their appearance may render differently.

To run scripts without widget input, use a context with a script provider,
keep `rendering.interaction = None` and set `config.scripts = ScriptConfig::Enabled`.
The [scripted preview](../interaction/README.md#preview-with-and-without-script)
installs the Document's event targets and shares a dispatcher across frames.
The Page owns the dispatcher in both modes. The document and optional
interaction engine register their defaults in one scope on
`DocumentEventEngine`. Native input and script share the resulting event targets.
The last two arguments of `PageRendering::new` are the optional interaction
module and the optional `DocumentEventEngine`. An omitted dispatcher is
created on first use. See [the registration model](../interaction/README.md#preview-with-and-without-script).

### Assembling the engines

Pass [`PageRendering`](browser/src/page/page_rendering.rs) in
`PageConfig` to `Page::new`. Its fields hold live implementations of the
[pipeline boundaries](../../README.md#rendering-pipeline). The initial main
frame uses the supplied document, style, layout and animation instances
directly. Bind style to the same DOM as the document. A mismatch returns
`InvalidInput`.
Each LocalFrame holds its document, style, layout and animation instances
in separate fields. [DocumentEngines](browser/src/page/document_engines.rs)
carries the inputs at construction and holds handles for a synchronous
operation that might cross a commit. Layout borrows the installed slot
directly. A host DOM or layout read pins only the requested instance. [Child frame creation](browser/src/page/local_frame.rs) and
[navigation](browser/src/page/local_frame_client.rs) call the group's
`for_document` while the previous document is live. The group checks the
incoming DOM, the new style owner and the identity of the layout instance.
The selected animation engine creates a fresh timeline for each document.
A rejected group leaves the installed document attached. On shutdown the
frame disconnects resources, then the group detaches layout before style.
Paint and output survive commits. Release mutable borrows of shared engines
before calling Page methods.

#### Page engine tree

The two assembly values group live instances by lifetime. Each engine row
gives the contract and owner files relative to `crates/`. The public
`StyleEngine` name refers to `DocumentStyleEngine`. See the
[Loader subtree](../loader/README.md#assembly-tree) for frame, document
loader, parser, fetch, decode and transport slots.

| Constructor tree | Interface file | Owner file | Default owner |
| --- | --- | --- | --- |
| `PageRendering` | `—` | `browser/browser/src/page/page_rendering.rs` | `PageRendering` |
| `├─ DocumentEngines` | `—` | `browser/browser/src/page/document_engines.rs` | `DocumentEngines` |
| `│  ├─ IDocumentEngine` | `browser/document/document_contracts/src/lib.rs` | `browser/document/document/src/owner.rs` | `DocumentEngine` |
| `│  │  ├─ IDocumentMutationEngine` | `browser/document/document_mutations/src/lib.rs` | `browser/document/document_mutations/src/lib.rs` | `DocumentMutationEngine` |
| `│  │  │  └─ IMarkupParserEngine` | `loader/loading/document/parser/parser_contracts/src/markup.rs` | `loader/loading/document/parser/html_parser/src/markup.rs` | `MarkupParserEngine` |
| `│  │  │     ├─ IHTMLFragmentParserEngine` | `loader/loading/document/parser/parser_contracts/src/markup.rs` | `loader/loading/document/parser/html/src/fragment.rs` | `HTMLFragmentParserEngine` |
| `│  │  │     └─ IDOMParserEngine` | `loader/loading/document/parser/parser_contracts/src/markup.rs` | `loader/loading/document/parser/dom_parser/src/lib.rs` | `DOMParserEngine` |
| `│  │  │        ├─ IHTMLDocumentParserEngine` | `loader/loading/document/parser/parser_contracts/src/markup.rs` | `loader/loading/document/parser/html/src/document.rs` | `HTMLDocumentParserEngine` |
| `│  │  │        └─ IXMLParserEngine` | `loader/loading/document/parser/parser_contracts/src/lib.rs` | `loader/loading/document/parser/xml_parser/src/lib.rs` | `XMLParserEngine` |
| `│  │  ├─ IDocumentAnimationEngine` | `browser/document/animation/document_animation/src/lib.rs` | `browser/document/animation/document_animation/src/lib.rs` | `DocumentAnimationEngine` |
| `│  │  │  └─ ICSSAnimationEventEngine` | `browser/document/animation/animation_events/src/lib.rs` | `browser/document/animation/animation_events/src/lib.rs` | `CSSAnimationEventEngine` |
| `│  │  └─ IDocumentScrollEngine` | `browser/document/scroll/document_scroll/src/lib.rs` | `browser/document/scroll/document_scroll/src/lib.rs` | `DocumentScrollEngine` |
| `│  │     └─ IScrollEventEngine` | `browser/document/scroll/scroll_events/src/lib.rs` | `browser/document/scroll/scroll_events/src/lib.rs` | `ScrollEventEngine` |
| `│  ├─ IStyleEngine` | `style/style/src/engine/lifecycle.rs` | `style/style/src/engine.rs` | `DocumentStyleEngine` |
| `│  ├─ ILayoutEngine` | `layout/layout/src/engine_lifecycle.rs` | `layout/layout/src/engine.rs` | `LayoutEngine` |
| `│  └─ IAnimationEngine` | `animation/animation/src/engine.rs` | `animation/animation/src/engine.rs` | `AnimationEngine` |
| `│     ├─ IAnimationTimelineEngine` | `animation/animation_data/src/timeline.rs` | `animation/document_timeline/src/engine.rs` | `AnimationTimelineEngine` |
| `│     ├─ ICSSAnimationEngine` | `animation/css/css_animations/src/engine.rs` | `animation/css/css_animations/src/engine.rs` | `CSSAnimationEngine` |
| `│     │  ├─ ICSSTransitionEngine` | `animation/css/transitions/src/engine.rs` | `animation/css/transitions/src/engine.rs` | `CSSTransitionEngine` |
| `│     │  └─ ICompositorAnimationPlanningEngine` | `animation/css/compositor_planning/src/engine.rs` | `animation/css/compositor_planning/src/engine.rs` | `CompositorAnimationPlanningEngine` |
| `│     └─ IWebAnimationEngine` | `animation/web_animations/src/engine.rs` | `animation/web_animations/src/engine.rs` | `WebAnimationEngine` |
| `├─ IDocumentParserEngine` | `loader/loading/document/parser/parser_contracts/src/lib.rs` | `loader/loading/document/parser/document_parser/src/lib.rs` | `DocumentParserEngine` |
| `├─ IResourceFetchEngine` | `loader/fetch/resources/src/assembly.rs` | `loader/fetch/fetcher/src/engine.rs` | `ResourceFetcher` |
| `├─ IDecodeEngine` | `loader/decode/decode_contracts/src/engine.rs` | `loader/decode/decoder/src/engine.rs` | `DecodeEngine` |
| `├─ IPaintEngine` | `paint/paint/src/paint_engine/engine_lifecycle.rs` | `paint/paint/src/paint_engine.rs` | `PaintEngine` |
| `├─ ICompositorEngine` | `compositor/main_compositor/src/lib.rs` | `compositor/main_compositor/src/lib.rs` | `MainCompositor` |
| `├─ IInteractionEngine` | `interaction/interaction/src/engine/lifecycle.rs` | `interaction/interaction/src/engine.rs` | `InteractionEngine` |
| `└─ DocumentEventEngine` | `—` | `interaction/interaction/src/event_dispatch_unit.rs` | `DocumentEventEngine` |
| `   └─ IEventDispatchEngine` | `interaction/interaction/src/event_dispatch_unit.rs` | `interaction/interaction_event_dispatch/src/dispatch.rs` | `EventDispatchEngine` |

`page_engine_modules_follow_the_assembly_tree` checks these files and declarations.
`page_engine_slots_keep_supplied_instances` checks the constructor arguments
and field assignments. The [document client](browser_window/src/controller/document.rs)
passes the graph to `Page::new`. The [navigation test](browser/src/page/layout_output_tests/engine_lifecycle.rs)
observes the injected parser, style, layout, paint and compositor across two
commits. The [interaction tests](browser/src/page/layout_output_tests/interaction_components.rs)
exercise frame attachment, input, reentrant dispatch and detach.

`browser` depends on [document_engines](document_engines/Cargo.toml), which
assembles `document`, `style`, `layout` and `animation`. For output, `browser`
depends on [main_compositor](../compositor/main_compositor/Cargo.toml).
The [application options](browser_app/src/options.rs) bind `PageFactories`
and `CompositorFactories` in [`PageAssembly::new`](browser/src/page/page_rendering.rs).
On the document sequence, `PageAssembly::rendering` supplies the selected
style components to both the document and paint factories. It passes the
live layerizer and raster engine to `CompositorFactories.main`. All five
Page children enter `PageRendering::new` together. Standalone callers can
still use `PageRendering::with_compositor_in` for the standard Page children.
On the impl sequence the window calls [`PageAssembly::presenter`](browser/src/presenter.rs)
and binds the returned clock to the document. The application supplies the
same raster factory independently to the display and the Page assembly.
Each invocation creates a separate command buffer.

Window controls submit patches, embedded surfaces, text selection and queued
events through [`Page::Apply(PageHostInput)`](browser/src/page/host.rs).
[`Page::Query()`](browser/src/page/elements.rs) reads connected elements,
ancestor attributes and resident geometry on the document sequence. Window
controls own the button, tab and omnibox rules. The inspector keeps its
separate document inspection protocol.

The compositor-side widget sends touch, gesture, acknowledgement and frame
messages through [`WidgetInputRouter::input`](../interaction/interaction_input/src/host/frame.rs).
The message type selects the reply. For a fling, deliver generated events
before resuming the pending gesture. The router owns debounce and rejects
wheel acknowledgements from an older document.
The widget implements the short-lived `LayerTreeViewDelegate` callbacks in
[presentation.rs](browser/src/page/widget/presentation.rs).
The assembly test checks the Cargo edges and flat layout of both packages.
Neither depends on `browser` or the impl-side `compositor` package.

| File under `document_engines/src/` | Responsibility |
| --- | --- |
| [lib.rs](document_engines/src/lib.rs) | Construct the default engines and pass them to the host constructor. |
| [style.rs](document_engines/src/style.rs) | Bind the selected style implementation to each new DOM. |
| [layout.rs](document_engines/src/layout.rs) | Provide the factory for a resident layout tree per document. |
| [registry.rs](document_engines/src/registry.rs) | Select the default layout, SVG and geometry services. |

| File under `../compositor/main_compositor/src/` | Responsibility |
| --- | --- |
| [lib.rs](../compositor/main_compositor/src/lib.rs) | Own the main compositor, skip redundant synchronous commits and drive presentation. |
| [tree.rs](../compositor/main_compositor/src/tree.rs) | Start the main proxy, update the viewport and push artifacts to Layerize. |
| [frame.rs](../compositor/main_compositor/src/frame.rs) | Describe the borrowed target, viewport and frame submission contract. |
| [snapshot.rs](../compositor/main_compositor/src/snapshot.rs) | Build and submit one root picture to the target. |

```rust
use browser::{DecodeServices, DocumentEngines,
              DocumentParserEngine, InteractionEngine, InteractionModule,
              default_page_compositor, PageRendering, page_decode_engine, page_resource_fetch_engine};

let components = browser::StyleComponents::default();
let rendering = PageRendering::new(
    DocumentEngines::default_in(&allocator, components.clone()),
    std::rc::Rc::new(DocumentParserEngine::default()),
    page_resource_fetch_engine(),
    page_decode_engine(DecodeServices::default()),
    None,
    None,
    Some(browser::default_page_paint(&allocator, components)),
    Some(Box::new(default_page_compositor(&allocator, context.options.fonts.render))),
    Some(InteractionModule::new(Box::new(InteractionEngine::default()))),
    Some(browser::DocumentEventEngine::new(Box::new(browser::EventDispatchEngine))),
);
```

#### Document services

Use [DocumentEngine](document/document/src/owner.rs) to keep the frame's DOM
and replace one service. Pass the same arena to the style engine. An
empty document with the default services is `DocumentEngine::default()`.
For an existing DOM, pass its `Rc<RefCell<DOM>>` to `new` in place of the
former `FromHandle` or `FromDOM` constructors. Import `IDocumentEngine` for
document operations on a concrete owner. Custom document owners must
implement `AppendStyleSheetTo` for a document already borrowed by the
parser. The default `AppendStyleSheet` calls the same method for ordinary
updates.

```rust
use browser::{
    DocumentComponents, DocumentEngine, DocumentEngines, DocumentMutationEngine,
    IMarkupParserEngine, MarkupParserEngine,
};
use std::{cell::RefCell, rc::Rc};

fn navigation_document(parser: Box<dyn IMarkupParserEngine>) -> DocumentEngines {
    let components = DocumentComponents {
        mutations: Rc::new(DocumentMutationEngine::new(parser)),
        ..DocumentComponents::default()
    };
    let arena = Rc::new(RefCell::new(dom::DOM::new()));
    let document = Rc::new(DocumentEngine::new(arena, components));
    DocumentEngines::new(
        document, None, None, Box::new(browser::AnimationEngine::WithoutScript()),
    )
}

let initial = navigation_document(Box::new(MarkupParserEngine::default()));
assert!(!initial.document.HasRenderableRoot());
```

The [document package group](document/) has seven Cargo packages. Each
package exposes its API from `src/lib.rs`.

| Package | Direct selection or dependency | What the caller receives |
| --- | --- | --- |
| [document](document/document/Cargo.toml) | All three services below and the shared contract | The live arena, viewport changes, event ordering, lifecycle scheduling and invalidation |
| [document_mutations](document/document_mutations/src/lib.rs) | [html_parser](../loader/loading/document/parser/html_parser/src/markup.rs) | DOM and stylesheet effects, including resource requests and parse errors |
| [document_animation](document/animation/document_animation/src/lib.rs) | [animation_events](document/animation/animation_events/src/lib.rs) | Style samples, live target filtering and ordered event delivery |
| [animation_events](document/animation/animation_events/Cargo.toml) | `animation_data`, `dom` | A transition or animation event record for the target |
| [document_scroll](document/scroll/document_scroll/src/lib.rs) | [scroll_events](document/scroll/scroll_events/src/lib.rs), `document_contracts` | One event per target in arrival order and a separate batch of paint updates with their original offsets |
| [scroll_events](document/scroll/scroll_events/Cargo.toml) | `dom` | Viewport targeting and a per-notification admission decision |
| [document_contracts](document/document_contracts/src/lib.rs) | Shared DOM, animation and layout types | The frame and Window interface, also used directly by `script_runner` |

The frame owns the fourth constructor argument, `IAnimationEngine`. Its
clock and effects belong to one document. The frame sends sampled values
to `IDocumentEngine`, whose `IDocumentAnimationEngine` applies them to the
current DOM and queues CSS events. This service can be shared across
commits. Only the [animation values](../animation/animation_data/src/lib.rs)
cross this boundary.

The three branches accept their own children. Use the same constructors
for a custom parser, CSS event delegate or scroll event policy.

```rust
use browser::{
    DocumentAnimationEngine, DocumentComponents, DocumentMutationEngine, DocumentScrollEngine,
    ICSSAnimationEventEngine, IMarkupParserEngine, IScrollEventEngine,
};
use std::rc::Rc;

fn components(
    parser: Box<dyn IMarkupParserEngine>,
    css_events: Box<dyn ICSSAnimationEventEngine>,
    scroll_events: Rc<dyn IScrollEventEngine>,
) -> DocumentComponents {
    DocumentComponents {
        mutations: Rc::new(DocumentMutationEngine::new(parser)),
        animation: Rc::new(DocumentAnimationEngine::new(css_events)),
        scroll: Box::new(DocumentScrollEngine::new(scroll_events)),
    }
}
```

Main-frame commits and child frames adopt the loader's arena through
`for_document`. The mutation and animation services are shared. A fresh
scroll engine owns each document's queues. An unchanged main-thread offset
queues nothing. A compositor acknowledgement still reaches the paint
update queue. Draining events leaves that batch intact.

The frame owns the connection between Document and Layout. Document
keeps no Layout handle. `IDocumentEngine::GetUpdate()` returns the next
offset request first, leaving tree and frame changes pending. The frame
can apply an offset synchronously during input handling. It releases
the Layout borrow before reporting the result to `DidScrollOffset`.

```rust
let update = engines.document.GetUpdate();
if let Some(input) = update.scroll_changed {
    let changes = engines.ApplyScrollUpdate(input, is_local_root);
    // A request can be clamped to the current position.
    return changes;
}
```

During lifecycle synchronization the frame drains any remaining offsets,
then checks `fullscreen_scroll_block_changed` for root scrolling and `tree_changed`
for DOM and style updates. The view independently supplies root constraints
on document adoption and resize through `LocalFrame::InstallPreparedDocument` and
`LocalFrame::SetLayoutSize`.
Environment, font and image updates also reach `UpdateFrame` independently
of these flags. A clean DOM can still need new geometry.

After clamping or scroll anchoring, Layout reports the moved scrollers
through `UpdateScroll(ScrollUpdate::TakeEvents(...))`. The frame
releases that borrow before calling `IDocumentEngine::DidLayoutScroll`.
This replaces `ILayoutEngine::EnqueueScrollEvents` and the separate
`PersistentDocument` scroll queue. The document rejects missing nodes and
non-elements, retires paint work for the original scrollers and queues
events for the next Window dispatch.

Both `IDocumentScrollEngine::EventTarget` and `IScrollEventEngine::EventTarget`
now receive the borrowed `&DOMNode` and the document node ID. A policy can
return a different target or `None` to suppress a notification. Neither
choice changes the paint update. Unchanged offsets skip target selection.
For a resolved target or a direct notification, the document calls
`IScrollEventEngine::ShouldEnqueue(node_id)` before borrowing its queue.
This replaces `Enqueue(&mut Vec<u64>, node_id)`. The default admits all
targets. Only `DocumentScrollEngine` appends events, keeps the first
occurrence of each target and drains them in arrival order.
The [layout clamp test](browser/src/page/layout_output_tests/document_assembly.rs)
checks the event seen by script across two commits.

The markup parser selects the ShadowRoot or Range context. Its children
return a `dom::Node` in the borrowed arena. `IMarkupParserEngine::Parse`
also returns a single `dom::Node`. DOM chooses the insertion target from
the request, including the contents of a template. Before a focus callback
or a tree change it checks the returned fragment's identity, type and
detachment. For DOMParser it checks the reserved document ID, type and
MIME label. The same checks apply when the caller replaces the
[entire markup parser](document/document/tests/owner_changes.rs).
Navigation parsing remains independent.

```rust
use browser::{DOMParserEngine, IHTMLFragmentParserEngine, MarkupParserEngine};

fn replace_fragments(fragment: Box<dyn IHTMLFragmentParserEngine>) -> MarkupParserEngine {
    MarkupParserEngine::new(fragment, Box::new(DOMParserEngine::default()))
}
```

Use `MarkupParserEngine::default()` for both built-ins.
`DOMParserEngine::default()` replaces the former unit value. The caller
can also select the two backends independently.

```rust
use browser::{DOMParserEngine, HTMLDocumentParserEngine, IXMLParserEngine};

fn detached(xml: Option<Box<dyn IXMLParserEngine>>) -> DOMParserEngine {
    DOMParserEngine::new(Box::new(HTMLDocumentParserEngine), xml)
}
```

The HTML engine borrows UTF-16 input for one synchronous parse. XML engines
receive the target `dom::Node` in `CreateParser`. Only the frame root installs
a navigation lifecycle. The built-in `XML_PARSER` now holds an optional
engine instance. The former `XMLParserFactory` and standalone detached parsing
functions have been removed.

An absent XML engine rejects non-HTML input before allocating a node. The
Window reports `NotSupportedError`. External SVG `<use>` responses pass
through the same document mutation service after MIME and status checks.
The fetcher returns each URL and its optional decoded markup. Implement
`IDocumentEngine::DidLoadSVGResourceDocument` to publish success or failure
in the same arena and return the style invalidation for observers.
SVG image decoding retains its separate image document.

For standalone hosts, `browser::dom_mutation` re-exports the script runner's
exclusive-borrow helper. `DOM::ApplyMutationWithFragmentParser` now accepts
a parser returning `Result<dom::Node, DOMMutationError>`. Both borrowed and
frame-owned arenas use the same validation and tree transaction.

A streaming stylesheet reaches `IDocumentEngine::AppendStyleSheetTo`
with the parser's existing mutable borrow. The
[branch tests](browser/src/page/layout_output_tests/document_branches.rs)
replace the root, mutation service, animation application and scroll service
one at a time. They check the document chosen at commit, recovery from a
Window exception, sample and event order, queue replacement and teardown.
The [child tests](browser/src/page/layout_output_tests/document_assembly.rs)
vary the parsers and event delegates inside the default services.

| Selection | Parent retains | Child returns or writes |
| --- | --- | --- |
| `DocumentEngines::new` | One `Rc<dyn IDocumentEngine>` until replacement | The same arena for Frame and Window, plus effects and lifecycle invalidation |
| `DocumentEngine::new` | Shared mutation and animation services, one scroll service per document | DOM effects, style and event decisions, and independent event and paint batches |
| `DocumentMutationEngine::new` | One markup parser across commits | A fragment or detached document handle for DOM to validate before committing |
| `MarkupParserEngine::new` | One fragment parser and one DOMParser | Nodes belonging to the borrowed arena |
| `DOMParserEngine::new` | One HTML engine and an optional XML engine | Inert HTML written to the target, or a fresh XML parser bound to that target |
| `DocumentAnimationEngine::new` | One CSS event builder | An event record for each surviving target |
| `DocumentScrollEngine::new` | A shared policy and fresh queues after `for_document` | An optional event target and a decision for each candidate, independent of paint updates |

#### Isolated document links

The size probe exports `create`, `ready` and `destroy` for an
`Rc<dyn IDocumentEngine>`, plus WASI startup and shared memory. It takes
a live DOM handle and any external services from the caller. The first
row records the earlier monolithic document measurement. To isolate the
node and scroll interface changes, the probe also builds `1f6b1d788` and
the current revision with the same external package versions.
All 13 current link maps retain 23 document methods, including
`DidLoadSVGResourceDocument` for external SVG use responses.

Replacing just one leaf removes its default implementation and keeps its
parent in the link map. Supplying all three services removes all ten
default child implementations. The base still handles frame adoption,
viewport changes, scroll markers and lifecycle invalidation.

| Document composition | Raw bytes | Optimized bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| Defaults at `39f8e78c9` | 3,860,791 | 2,778,726 | 754,904 |
| Defaults at `1f6b1d788` | 3,856,067 | 2,778,960 | 756,706 |
| All services external at `1f6b1d788` | 544,835 | 306,752 | 70,532 |
| Current defaults | 3,839,985 | 2,771,395 | 756,199 |
| External markup parser only | 3,165,183 | 2,239,819 | 619,742 |
| External fragment parser only | 3,836,078 | 2,767,881 | 755,538 |
| External DOMParser only | 3,481,039 | 2,489,656 | 686,455 |
| External detached HTML parser only | 3,838,016 | 2,769,508 | 755,823 |
| External XML parser only | 3,498,913 | 2,503,740 | 689,745 |
| XML slot absent | 3,498,892 | 2,503,719 | 689,277 |
| External CSS event delegate only | 3,839,767 | 2,771,192 | 756,200 |
| External scroll event policy only | 3,839,796 | 2,770,581 | 756,155 |
| Built-in mutations and parser only | 3,775,348 | 2,722,713 | 744,072 |
| Built-in animation only | 622,980 | 399,104 | 98,711 |
| Built-in scroll only | 544,316 | 306,614 | 70,594 |
| All services external | 537,040 | 302,235 | 69,817 |

From `1f6b1d788`, the default changes are -16,082 raw bytes, -7,565
optimized bytes and -507 Brotli bytes. With all services supplied by the
caller, the corresponding changes are -7,795, -4,517 and -715 bytes.
Each row links separately. The costs of individual choices can overlap.

Rust 1.98.0 targeted `wasm32-wasip1-threads` with the WASI reactor,
a 16 MiB stack, 16 codegen units, LTO off, panic abort, tail calls,
stripped symbols and compressed relocations.
The probe, document packages, `html_parser` and the extracted `dom_parser`
used opt-level 1. Shared dependencies used opt-level 0. Binaryen 134 ran
`wasm-opt -Oz --strip-debug --strip-producers`, followed by Brotli quality
11 on the optimized output. Sizes exclude the caller and external services.

Nine separate Wasm execution probes ran two document replacements each
in Node 24.22.3. Eight cover the defaults, five individual parser
substitutions, an absent XML engine and a scroll policy redirecting viewport
events to the scroller while declining a direct notification. They check
arena identity, mutation results, SVG completion, post-layout event
targeting, coalescing and release.

The ninth passes all three services from the branch tests to the same
constructor. It checks rejection followed by a literal fragment, opacity
and event delivery, scroll isolation and release. Its link map retains
all 23 methods and none of the ten default child implementations.
The table excludes the execution harnesses. Full browser size and
performance remain unmeasured.

#### Instance lifetimes

| Field | Instance and lifetime |
| --- | --- |
| `parser` | Every frame uses the selected parser implementation with its own parse state. |
| `fetcher`, `decoder` | Page binds the initial request context and host decoding services once. |
| `transport`, `xhr` | Optional URL and script transports. |
| `interaction` | An optional `InteractionModule` owns one boxed engine and the widget and frame entry points. Page binds its output sinks to that engine before installing the initial document. |
| `initial.document` | `Rc<dyn IDocumentEngine>` owns the initial DOM. The result of `for_document` must adopt the exact arena committed by the loader. |
| `initial.animation` | A `Box<dyn IAnimationEngine>` owns one document's effects and clock. See [animation assembly](../animation/README.md) for the constructor and nested selections. |
| `initial.style` | `Rc<RefCell<T>>` holds the style engine. The Page supplies the document cache to the injected font adapters at attachment. |
| `initial.layout` | `Rc<RefCell<T>>` holds the layout engine and its resident tree. Each document gets an independent tree. |
| `paint` | The supplied engine records the local root and its descendants into a PaintArtifact. Its document state resets on navigation. |
| `compositor` | The widget owns a `Box<dyn ICompositorEngine>`. MainCompositor, SnapshotCompositor and custom outputs implement this interface. |
| `synchronous` | Optional impl and display engines for layered in-process output. The external runtime supplies its own engines on their respective threads. |

The `browser` crate pairs each engine interface with its built-in implementation.
The names below refer to the public exports of `browser`.

| Interface | Default implementation |
| --- | --- |
| `IFrameLoaderEngine` | `FrameLoaderEngine` |
| `IDecodeEngine` | `page_decode_engine(services)` returns a boxed instance |
| `ILoaderEngine` | `default_loader_engine(fetcher)` returns a boxed instance |
| `IDocumentLoaderEngine` | `default_document_loader_engine(fetcher)` returns a boxed instance |
| `IResourceFetchEngine` | `page_resource_fetch_engine()` for initial Page binding or `default_resource_fetch_engine(context)` for a standalone document |
| `IDocumentEngine` | `DocumentEngine` |
| `IDocumentMutationEngine` | `DocumentMutationEngine` |
| `IMarkupParserEngine` | `MarkupParserEngine` |
| `IHTMLFragmentParserEngine` | `HTMLFragmentParserEngine` |
| `IDOMParserEngine` | `DOMParserEngine` |
| `IHTMLDocumentParserEngine` | `HTMLDocumentParserEngine` |
| `IXMLParserEngine` | `XMLParserEngine` when XML is available |
| `IDocumentAnimationEngine` | `DocumentAnimationEngine` |
| `ICSSAnimationEventEngine` | `CSSAnimationEventEngine` |
| `IDocumentScrollEngine` | `DocumentScrollEngine` |
| `IScrollEventEngine` | `ScrollEventEngine` |
| `IAnimationEngine` | `AnimationEngine` |
| `IAnimationTimelineEngine` | `AnimationTimelineEngine` |
| `ICSSAnimationEngine` | `CSSAnimationEngine` |
| `ICSSTransitionEngine` | `CSSTransitionEngine` |
| `ICompositorAnimationPlanningEngine` | `CompositorAnimationPlanningEngine` |
| `IWebAnimationEngine` | `WebAnimationEngine` |
| `IStyleEngine` | `StyleEngine` |
| `IStyleSheetEngine` | `StyleSheetEngine` |
| `IActiveStyleSheetsEngine` | `ActiveStyleSheetsEngine` |
| `IRuleSetSynchronizationEngine` | `RuleSetSynchronizationEngine` |
| `IStyleInvalidationEngine` | `StyleInvalidationEngine` |
| `IInvalidationTraversalEngine` | `InvalidationTraversalEngine` |
| `IRuleSetInvalidationEngine` | `RuleSetInvalidationEngine` |
| `IStyleRecalcEngine` | `StyleRecalcEngine` |
| `IStyleResolverEngine` | `StyleResolverEngine` |
| `IStyleCascadeEngine` | `StyleCascadeEngine` |
| `IStyleAdjusterEngine` | `StyleAdjusterEngine` |
| `IControlAppearanceEngine` | `ControlAppearanceEngine` |
| `IStyleRuleMatchingEngine` | `StyleRuleMatchingEngine` |
| `IEasySelectorEngine` | `EasySelectorEngine` |
| `ISelectorCheckingEngine` | `SelectorCheckingEngine` |
| `IContainerQueryEngine` | `ContainerQueryEngine` |
| `IContainerSelectionEngine` | `ContainerSelectionEngine` |
| `IContainerEvaluationEngine` | `ContainerEvaluationEngine` |
| `IVariableSubstitutionEngine` | `VariableSubstitutionEngine` |
| `IInterpolationApplicationEngine` | `InterpolationApplicationEngine` |
| `ILayoutEngine` | `LayoutEngine` |
| `IPaintEngine` | `PaintEngine` |
| `IInteractionEngine` | `InteractionEngine` |
| `ICompositorEngine` | `MainCompositor` |
| `ILayerizeEngine` | `LayerizeEngine` |
| `IImplCompositorEngine` | `ImplCompositorEngine` |
| `IRasterEngine` | `RasterEngine` |
| `IVizEngine` | `VizEngine` |
| `IRendererEngine<T>` | [`RendererEngine<T>`](../renderer/README.md) with a culler and direct renderer |

Pass the parser, fetcher, decoder and optional transports directly
to `PageRendering::new`. Page construction binds platform services. The selected fetcher
receives the first context via `BindContext`. A previously bound fetcher
returns `InvalidInput`. The [fetch example](browser/src/page/layout_output_tests/loader_assembly/fetch.rs)
keeps its selection through `ForDocument`, observes both the navigation
stream and an external stylesheet, and checks the old context on detach.

Each frame binds its own loader with `IFrameLoaderEngine::Init`. A host
can supply an exclusive instance via `WebViewClient::TakeFrameLoader`.
To retain built-in navigation with a different loop, call `InitWithEngine`
in the custom loader's `Init` implementation. A decorator can wrap
`default_loader_engine(fetcher)`. The selected instance receives the child's
initial empty document, subsequent navigations, rendering scopes, script
turns and cancellation. A full `IFrameLoaderEngine` replacement implements
`InitializeLocalFrameDocument` before the child is published. See the
[Page example](browser/src/page/layout_output_tests/loader_assembly.rs).

To keep the default commit loop and change just the document load, pass
a `Box<dyn IDocumentLoaderEngine>` to `loader_engine_with_document`. Pass
the resulting `Box<dyn ILoaderEngine>` to `FrameLoaderEngine::InitWithEngine`. The
[document example](browser/src/page/layout_output_tests/loader_assembly/document.rs)
observes the initial empty document, request failure, fetch-context changes,
supplied input and parser progress from inside this boundary. The script
host borrows the document engine as `&mut dyn DocumentParserDriver`.

Pass the live style and layout instances together with constructors for
child frames and later documents. The built-in `browser::style_instances`
and `browser::layout_instances` provide the instances and constructors. The style assembly also returns the document’s environment. LocalFrame holds the
initial `Rc<RefCell<dyn IStyleEngine>>` and `Rc<RefCell<dyn ILayoutEngine>>`
directly. Animation creates a fresh timeline through `for_document`.
Paint receives `ResetForDocument` on the existing instance.

Style pulls document and environment changes during `RecalcStyle()`.
Layout receives `UpdateTree` and `UpdateFrame`. Advance layout through
`Layout()`, and paint through `Update`. Read the published layout via
`Fragments` and the current painting via `Artifact`. The three read interfaces are
`style::queries::StyleQueries`, `layout::queries::LayoutQueries` and
`paint::queries::PaintQueries`. Style `Query()` borrows shared state. Only on-demand resolution takes a mutable query view through `AsMut`.
An engine can lend itself or a separate object. Layout also lends focused
interfaces for scrolling, selection, pointer input, forms, resources and
the event registry. Exclusive access uses `&mut` for the duration of the call.

A custom backend can publish a borrowed tree through
`layout::result::LayoutGeometry` and the `from_resident` constructors.
`ResidentPaintHitTest::from_fragment` and `from_layer` borrow committed
fragment data for the lifetime of the cursor. A stale fragment yields `None`.

The [engine lifecycle test](browser/src/page/layout_output_tests/engine_lifecycle.rs)
supplies its own event registry and delegates the other reads. It checks
that Paint sees the resident layout handle and that Page returns the same
`Arc<PaintArtifact>` as the supplied engine across two document commits.
Implementations still have to supply compatible fragments, cursors and
other result types. Queries that compute lists can allocate, and mutating
an artifact shared with an older frame can trigger copy-on-write.

Construct each document with `StyleEngine::new(source, inputs, components, metrics, measurement, tracing, unicode)`.
The browser supplies `Some(Rc::new(browser_tracing::TracingProvider))` for
the main document, its replacements, isolated SVG and staging documents.
A standalone engine can pass `None` to suppress tracing for its own calls.
The [named fields](../style/style/src/engine/assembly.rs) of
`StyleComponents` hold the selected instances. Supply all fields to build
without constructing defaults. To replace only the stylesheet engine,
use the `style_sheets` field.

```rust
use std::rc::Rc;
use browser::{IDocumentEngine, IStyleSheetEngine, StyleComponents, StyleEngine};

fn with_sheets(
    document: &browser::DocumentEngine,
    inputs: Rc<dyn style::embedder::IStyleEnvironment>,
    sheets: Rc<dyn IStyleSheetEngine>,
) -> StyleEngine {
    let components = StyleComponents {
        style_sheets: sheets,
        ..StyleComponents::default()
    };
    let source = Rc::downgrade(document.arena());
    StyleEngine::new(source, inputs, components, None, None, None, Rc::new(icu_text::UnicodeProvider))
}
```

To keep the standard full rendering pipeline, pass your selected instances
when the main compositor creates the initial document. This path constructs
one style engine for the initial document. Navigation, child frames and
isolated SVG image documents reuse the algorithms with fresh document
caches. A change of image container or animation time reuses the same
isolated document.

```rust
fn rendering(
    allocator: &browser::MemoryAllocator,
    components: browser::StyleComponents,
    fonts: browser::raster_engines::FontRenderSettings,
) -> browser::PageRendering {
    browser::PageRendering::new(
        browser::DocumentEngines::default_in(allocator, components.clone()),
        std::rc::Rc::new(browser::DocumentParserEngine::default()),
        browser::page_resource_fetch_engine(),
        browser::page_decode_engine(Default::default()),
        None,
        None,
        Some(browser::default_page_paint(allocator, components)),
        Some(Box::new(browser::default_page_compositor(allocator, fonts))),
        None,
        None,
    )
}
```

For a hand-built `PageRendering`, use
`<dyn browser::PagePaint>::with_document_image_style(paint, components)`
to choose the image services independently. Passing `Rc<RefCell<T>>` as
the paint backend keeps the default image services. A standalone decoder
accepts the same choice through `browser::CreateSVGImageDecoderWithStyle`.
The image owns its style engine until the resource is released, including
when the first style update fails. Published frames can outlive it.
Style synchronizes the SVG's own `<style>` elements before the selected
collector sees the author sheets. The decoder supplies no synthetic
author rules. The image's scriptless timeline consumes the CSS animation updates
committed by that same style engine. Filtering a rule also removes its
animation from the image. All container sizes use one image clock.
Each published use compares its own sampled values before painting, so
a delayed animation cannot suppress another size's frame.

The [sheet engine](../style/sheets/sheet_update/src/engine.rs) assembles
the [UA engine](../style/sheets/user_agent_sheets/src/lib.rs),
[source parser](../style/sheets/sheet_sources/src/lib.rs),
[collector](../style/sheets/active_sheets/src/engine.rs) and
[rule synchronizer](../style/sheets/rule_sync/src/engine.rs).
Select these children through the browser exports. This example combines
a custom collector with the default synchronizer.

```rust
use browser::{IActiveStyleSheetsEngine, IStyleSheetEngine, RuleSetSynchronizationEngine, StyleSheetEngine, StyleSheetSourceEngine, UserAgentStyleSheetEngine};
use std::rc::Rc;

fn sheets(collection: Rc<dyn IActiveStyleSheetsEngine>) -> Rc<dyn IStyleSheetEngine> {
    Rc::new(StyleSheetEngine::new(
        Some(Rc::new(UserAgentStyleSheetEngine::default())),
        Some(Rc::new(StyleSheetSourceEngine)),
        collection,
        Rc::new(RuleSetSynchronizationEngine),
    ))
}
```

Style synchronizes style elements and keeps the UA prefix. On a cache miss,
`CollectActiveStyleSheets` receives the live document and its eligible author
sheets through `ActiveStyleSheetsContext`. Iterate `context.Candidates()`,
inspect `Scope()` and `Sheet()`, and call `context.Append(candidate)?` for
each selected entry in cascade order. A constructed sheet can occur several
times or in multiple scopes. The default keeps every occurrence. A failed
collection discards the pending entries. Return `browser::StyleSheetError`
from `CollectActiveStyleSheets` or `PrepareActiveStyleSheets` on failure.
The document reports the corresponding `DocumentStyleError` and retains
its prior sheet and scope lists for the retry.

The built-in sheet engine uses `request.Cached()` in `PrepareActiveStyleSheets`
while the document sheet revision and UA list stay unchanged. Keep the
selection valid for that interval. A viewport change can reuse the list and
still require `FinishActiveStyleSheets`. The document retains the previous
rules and synchronizes typed contents before calling this phase.

Supply an `Rc<dyn browser::IRuleSetSynchronizationEngine>` to control reuse.
`SynchronizeRuleSets` consumes a scoped context. Use `context.RebuildAll()`
to rebuild the current batch, or call `context.Evict(sheet)` for selected
entries from `context.Sheets()` before delegating to an incremental engine.
`RuleSetsBuilt()` counts actual builds after deduplication. The default
preserves unchanged media results on viewport changes. A clean update can
skip synchronization entirely. Each document owns its rule indexes and
committed media environment, even when two frames use the same synchronizer.
On document detach the sheet engine notifies the synchronizer first and
then the collector.

To select which elements need recalc, supply an
`Rc<dyn browser::IStyleInvalidationEngine>` in `StyleComponents::invalidation`.
The default slot contains `StyleInvalidationEngine`.

The same instance serves child frames and later navigations. Read pending
changes from `StyleInvalidationContext::GetDocument()` during the call.
Select elements with `SetNeedsStyleRecalc` or use `InvalidateAll` for a
conservative pass. An implementation can also run the default invalidator
first and add subjects. The document restricts element queries to missing
ancestors and constructs the traversal paths once. Key any retained state
by the document root handle and release it on `DidDetach`.

The [invalidation base](../style/invalidation/invalidator/src/engine.rs)
assembles the [pending traversal](../style/invalidation/traversal/src/engine.rs)
and [rule-set invalidator](../style/invalidation/rule_changes/src/engine.rs).
Select both through
`browser::StyleInvalidationEngine::new(traversal, rule_sets)`. Supply a
`Box<dyn browser::IInvalidationTraversalEngine>` and a
`Box<dyn browser::IRuleSetInvalidationEngine>`, then pass the result in an
`Rc` to the `invalidation` field. Keep either built-in implementation by
passing `Box::new(browser::InvalidationTraversalEngine)` or
`Box::new(browser::RuleSetInvalidationEngine)`. The base forwards
`DidDetach` to both. `StyleInvalidationEngine::default()` selects both
built-ins through the same constructor.

`InvalidationTraversalContext` borrows one live pending batch. Use
`PendingNodes()` to identify sources, `MatchesDescendant` to test a candidate
in its scope, and `SetNeedsStyleRecalc` or `SetNeedsSubtreeStyleRecalc` to
mark elements. A limited walker can delegate batches it cannot handle to
`InvalidationTraversalEngine` before marking elements. The parent collects
the DOM marks once per batch, including direct marks with no pending sets.

`RuleSetInvalidationContext` borrows the old and current sheet owners.
`ChangedSheetSlots()` pairs them by position. Check `DocumentRulesChanged()`,
`MediaRulesChanged()` and `ChangedTreeScopes()` even when no slot changed.
The base calls this engine after DOM changes, including for shadow-only
sheet changes. Use `SetNeedsStyleRecalc` for elements that gained or lost
a match. For unsupported changes delegate to `RuleSetInvalidationEngine`
or call `InvalidateAll()`. Earlier DOM marks survive either choice.

To change recalc scheduling independently of invalidation, pass an
`Rc<dyn browser::IStyleRecalcEngine>` in
`StyleComponents::recalc`. `Rc::new(browser::StyleRecalcEngine)`
selects the [default scheduler](../style/recalc/src/engine.rs).
`ShouldRecalcStyleFor` receives the visited element and the reasons it may
need fresh style. A replacement must account for missing styles, inherited
changes and explicit dependencies as well as invalidation marks.

`TraverseChildren` selects `RecalcTraversal::Marked`, `AllChildren` or
`RecalcSubtree` for a group of siblings. Use `Marked` to stay on paths to
invalidated elements. `AllChildren` visits every child in this group, so
even a hidden child with no cached style may need resolution. `RecalcSubtree`
also sets the children's `subtree` flag. Honor that flag in both decisions
to propagate a full recalc.

The [walk](../style/recalc/src/traversal.rs) schedules children before
the parent commits its new style. Use the change flags in the context for
this decision. The parent commits before the walk visits the children.
The walk preserves shadow and slot order, including fallback content
without a style parent. The document handles missing-ancestor queries
separately, so a conservative scheduler cannot widen a script query to
unrelated siblings.
The same scheduler serves subsequent documents and receives `DidDetach`
once per document.

Pass an `Rc<dyn browser::IStyleResolverEngine>` in
`StyleComponents::resolver` to select the [style resolver](../style/resolve/resolver/src/engine.rs).
The document calls `ResolveStyle` for ordinary elements, missing styles on
a query path, highlights, generated pseudos, overscroll parents and uncached
scrollbar parts. The request lends the document, element, media, parent,
originating style and pseudo information for one resolution.

A resolver can call `request.InheritedStyle()` to start from the initial and
inherited values without matching CSS rules. This leaves dependency proofs
incomplete. Report any matches, variable dependencies and metrics that the
new result relies on. For example, a highlight with zero matched property
sets is skipped and a scrollbar part with `had_no_matched_properties` has
no style. To keep normal CSS processing, store a
`browser::StyleResolverEngine::default()` and delegate `ResolveStyle`,
`ResolveViewportStyle`, `ComputeValue` and `DidDetach` to that same instance. Adjust the returned
builder directly. The document takes its style
after applying local adjustments. An error rejects this resolution.
Release per-document state on `DidDetach`. The
[Page fixture](browser/src/page/layout_output_tests/engine_lifecycle.rs)
uses both independent resolution and delegation across two navigations.

Custom resolvers must implement `ResolveViewportStyle`. It receives
`browser::ViewportStyleRequest<'_>` and returns `browser::ComputedStyleHandle`.
Delegate to the inner resolver to propagate root and body properties.
Use `request.InitialStyle()` for the initial viewport without propagation.
The document commits that result even on updates with no dirty elements,
retaining the old object when the values are equal.

The built-in resolver assembles [declaration application](../style/resolve/cascade/cascade/src/engine.rs)
and [style adjustment](../style/resolve/adjustment/adjuster/src/engine.rs).
Supply both instances to its constructor. To replace only one, use
`Box::new(StyleCascadeEngine::default())` or `Box::new(StyleAdjusterEngine::default())` for its sibling.

```rust
use browser::{IStyleAdjusterEngine, IStyleCascadeEngine, StyleComponents, StyleResolverEngine};
use std::rc::Rc;

fn select_resolver(
    components: &mut StyleComponents,
    cascade: Box<dyn IStyleCascadeEngine>,
    adjuster: Box<dyn IStyleAdjusterEngine>,
) {
    components.resolver = Rc::new(StyleResolverEngine::new(cascade, adjuster));
}
```

The resolver calls `Apply` for matched declarations, legacy overlap,
animation samples and single-value serialization. Inspect the pass filter
through `Accepts`, and use `ForEachDeclaration` and `ForEachInterpolation`
to read priorities and typed values. `ApplyInline` receives the eligible
inline properties and a builder cloned from the previous style. The
resolver retains the previous variable dependencies on this fast path.
Drop any `target.StyleBuilder()` borrow before delegating to another
implementation or calling `ApplyProperty`.

Implement `IStyleCascadeEngine::ResolveSubstitutions` for single-value
queries. The resolver invokes it for custom properties requiring variable
resolution before it calls `Apply`. Return `Some(CSSValueRef)` to substitute
a value or `None` to apply the original declaration. To use the built-in
algorithm, call `cascade.ResolveSubstitutions(request)` on your assembled cascade with
the same `&StyleValueRequest`. Each query works on a temporary clone.

Leave `CanReuseMatchedProperties` false if the algorithm reads anything
outside the existing cache key, such as the identity of the target.
`CascadeEffects::default()` leaves variable dependencies unproven.
Report complete dependencies only when the tracked reads and writes cover
the pass. A failure returns `CascadeFallback` and rejects the result.
`DidDetach` releases state for one document, including on navigation.

The resolver calls `AdjustComputedStyle` with the current builder and
separate inheritance and layout parents. The cached value can precede this
adjustment. `RunUncacheableStyleAdjustment` follows even on a cache hit
and handles native appearance. A generated pseudo can have no concrete
element. The two passes also run after an independent inline update or
animated recascade. Returning an error rejects that style. The resolver
forwards document detach to the adjuster before the cascade.

For a custom [control appearance](../style/resolve/adjustment/appearance/src/engine.rs),
construct `StyleAdjusterEngine::new(appearance)` with a
`Box<dyn IControlAppearanceEngine>`. The adjuster keeps the display and
overflow rules. It calls the child during the uncacheable pass only for
a concrete element with a specified appearance other than `none`.
`ControlAppearanceContext::GetElement()` identifies that element. Update
the borrowed builder's effective appearance and any control-specific
sizes, or delegate to `ControlAppearanceEngine.AdjustStyle(context)`.
The child receives the original document's `DidDetach` on navigation.
System colors remain part of the document environment.

Use `StyleCascadeEngine::new(substitution, interpolation)` to select
variable substitution and application of sampled animation stacks separately.
Use `StyleRuleMatchingEngine::new(easy, checking)` to select the fast and
full selector checks. The document's `container_query` field accepts
`Rc::new(ContainerQueryEngine::new(selection, evaluation))`. Each local
constructor takes its direct children in boxes. See the [independent
Page replacements](browser/src/page/layout_output_tests/style_branches.rs).

The [rule matcher](../style/matching/matching/src/engine.rs)
checks each selector that survives bucket, pseudo and starting-style
filters. The document shares this service across all collectors. Use
`context.Purpose()` to distinguish resolution, pseudo rule collection,
serialization and rule-set invalidation. Keep the same matching semantics
for these paths. A miss can still mark an element as sensitive to hover
or focus.

For example, this matcher runs the full selector checker on each candidate
instead of taking the bucket and simple-selector shortcuts.

```rust
use browser::{IStyleRuleMatchingEngine, RuleMatchingContext, SelectorCheckingEngine, StyleComponents};
use std::rc::Rc;

struct FullCheck(SelectorCheckingEngine);
impl IStyleRuleMatchingEngine for FullCheck {
    fn Match(&self, context: RuleMatchingContext<'_, '_>) -> bool {
        context.CheckSelector(&self.0)
    }
}

let components = StyleComponents {
    matching: Rc::new(FullCheck(SelectorCheckingEngine)),
    ..StyleComponents::default()
};
```

Each context borrows the candidate and the request's selector session
for one call. The full check retains scoped matching, pseudo results, visited-link
restrictions and dynamic dependency flags. To use the standard shortcuts
for selected candidates, pass their contexts to
the assembled matcher’s `Match(context)` method. A custom implementation
can reject a candidate directly. The collector owns ordering, container
queries, specificity, transfer and early exit on invalidation. On document
detach the shared matcher is released after its consumers.

Implement `ICompositorEngine::Composite` to consume the current artifact and the
borrowed `FrameTarget`. A picture compositor can call `target.submit(frame)`
or implement `SnapshotFrameBuilder` directly. Layered outputs implement the
[`ILayerTreeView`](../compositor/main_compositor/src/tree.rs) protocol returned by
`Layers`. The output retains its tree and controls startup and shutdown.
Send scale, insets, animation and commit requests through `Apply(LayerTreeInput)`.
The widget receives a drag replay capability and requests video resources
from the view. Only in-process startup supplies raster to the presenter.

`MainCompositor::new(layerize, raster)` takes the main-thread engines.
`PageRendering::with_synchronous_engines` supplies the in-process impl and
display. A snapshot or an external window rejects this combination.
Outputs borrow `&dyn LayerTreeViewDelegate` during a call. The browser keeps
the presenter and video surfaces, publishes canvas records to the current
document and shuts down the presenter before stopping the main proxy.

For standard rendering, `PageRendering::default_in(allocator, fonts, interaction)`
uses `default_page_compositor` to create the raster service in the Page's
allocation domain. Both paths give `MainCompositor::new` a live Raster
instance. Widget attachment sets the LCD flag and preserves this instance.
An external impl runner supplies its own instance to `page::CompositorServices`.
Page assembly passes its selected `Arc<dyn IRasterEngine>` to
`CompositorServices.raster_engine`. Tile workers and UI resource creation
both call `Raster` on that instance. The window gives
`compositor::slim::FrameSink::new` its own engine and allocation namespace.

The widget supplies task runners and visual properties. The main compositor
starts the proxy, applies viewport changes and requests a synchronous commit
when the recording or viewport changes. Explicit invalidation forces a new
commit. The delegate drives the in-process impl and renders into the target.
ProxyMain drives the same layerizer instance
through `LayerTreeCommit` and releases borrows before calling the client.
Tile raster, UI resources, drag images, image bitmaps and video share a
single raster engine for the synchronous presenter. The Page binds
`RasterImageBitmapService` before attaching the widget. Decode requests
current-frame pixels through that service and the downloader uses it for
resizing. Image providers keep a weak reference so they can outlive the
Page without retaining its command buffer. A Paint-only Page or detached
producer initializes a standalone engine on the first draw that needs it,
using the original font settings and allocator. [Raster assembly](../graphics/raster/README.md)
selects tile playback, drag replay, image scaling and UI surfaces. Supply
those instances to `NewPageRasterEngine` to keep the browser's unique
command-buffer identity when replacing a service. The `raster_engines`
module exposes the nested choices. Build `RasterSourceEngine` with an
`IOpaqueRasterEngine`, then pass it and an `IDisplayListEngine` to
`PaintReplayEngine::new`. Build `DragReplayEngine` separately with an
`ILinkDragEngine`, an `IRecordDragEngine` and an `Arc<dyn IImageDragEngine>`.
A Window can retain the image receiver and a live image resource for
DataTransfer without keeping the Page or the other receivers alive.
Pass clones of the same `ReplayFonts` to share the Page's typefaces
without retaining a tile source or shader cache in the drag receivers.

For a display, `software_renderer::PicturePlaybackEngine::new(fonts, lists)`
takes a separate `Box<dyn browser::raster_engines::IDisplayListEngine>`.
The visible display and each copy renderer own their pass state and lists.
The [Picture test](browser/src/display_engines/picture_tests.rs) verifies
nested calls, recovery from a rejected draw, pixels and copy isolation.

`LayerizeEngine::new` takes three engines. The example selects the same
implementations as `LayerizeEngine::default()`. Each widget attachment gets
fresh paint services, a main host and a paint artifact compositor. The host
owns the protected commit lease protocol. The compositor borrows the layer
context for each call.

Supply an `ILayerizationEngine` to replace the full update's paint chunk
walk. To change only which layers may merge, pass an `ILayerMergeEngine`
to `LayerizationEngine::new`. The default walk owns paint order, overlap
barriers and scroll bookkeeping. The compositor still decides when a
repaint can reuse the previous layers.

The second argument to `PaintArtifactCompositorEngine::new` selects an
`IPropertyTreeEngine`. Each full update calls `BeginUpdate` once to borrow
the main host, clip cache and layer list for the duration of the build.
The compositor controls viewport registration, layer order and publication.
Direct changes and scroll queries go to the same engine without starting
another build.

`PropertyTreeEngine::new` accepts four node converters, a render surface
policy and a synthetic clip engine. To change only how an aligned clip
uses rounded corners or a picture mask, pass your `IClipMaskEngine` to
`ClipSynthesisEngine::new`. The manager still creates parents first,
assigns IDs, links the trees and walks effects from descendants to parents.
The same converters handle local matrix, opacity and cull rectangle writes
during direct updates.

`MainLayerTreeHostEngine::new(updates, preparation)` selects two
document-thread instances. The host updates draw properties, asks for
layer IDs in paint order and dispatches content painting on the live
tree. During commit it collects damage before activation. The host owns
frame numbering, rollback and the protected lease. The same selected
instances serve the next attachment.

The layerizer keeps an `Rc<dyn IMainPaintEngine>` on the document thread.
It calls that engine for setup and for drag-image and video recording.
`MainPaintEngine::new` selects picture recording and scrollbar rasterization
independently. The layers still determine what to record, which offsets to
use and when to refresh a UI resource. To reuse existing cc values, keep
the selected `MainPaintEngine` in your implementation and call
`self.paint.BindPaintValues(init, values.clone())` from `CreatePaintServices`.
The supplied owner provides the allocator and document cache. Delegate
standalone record conversion to the same engine.

```rust
use std::{cell::RefCell, rc::Rc, sync::Arc};
use browser::layerization::{
    ClipMaskEngine, ClipNodeEngine, ClipSynthesisEngine, EffectNodeEngine,
    CommitPreparationEngine, LayerMergeEngine, LayerUpdateEngine, LayerizationEngine,
    MainLayerTreeHostEngine, MainPaintEngine, PaintArtifactCompositorEngine,
    PictureRecordingEngine, PropertyTreeEngine, RenderSurfaceReasonEngine,
    ScrollNodeEngine, ScrollbarRasterEngine, TransformNodeEngine,
};
let fonts = context.options.fonts.render;
let raster = browser::NewPageRasterEngine(
    browser::default_raster_components(fonts),
    context.memory_allocator.child("Raster"),
);
use browser::compositing::{
    assembly::LayerTreeHostEngine, BrowserControlsEngine, CompositorAnimationEngine, CompositorHitTestingEngine,
    CompositorInputEngine, DrawEngine, FrameEngine,
    ImageAnimationEngine, ImageDecodeCacheEngine, PageScaleAnimationEngine, RenderPassEngine,
    RasterBufferProviderEngine, ResourcePoolEngine, SchedulerEngine, ScrollbarAnimationEngine,
    SharedImageEngine, TileAssignmentEngine, ViewportEngine,
    ImageControllerEngine, PictureLayerEngines, PictureLayerTilingEngine,
    PictureLayerTilingSetEngine, RasterScaleEngine, TileSizeEngine,
    TileReuseEngine, TileInvalidationEngine, TileRequirementEngine, TileOcclusionEngine,
    TileRankingEngine, TilePredecodeEngine,
    TilingPriorityGeometryEngine, TileEngine, TilePriorityEngine, TileStoreEngine,
    TileTaskEngine, TreeSyncEngine, TreeDrawEngines,
    DrawPropertiesEngine, RenderSurfaceEngine, OcclusionEngine, DamageTrackingEngine,
    SurfacePassEngine, QuadEngine, RenderPassPruningEngine,
};
let tiles = TileEngine::new(
    Rc::new(PictureLayerEngines::new(
        Box::new(PictureLayerTilingSetEngine::new(
            Rc::new(PictureLayerTilingEngine::new(
                Rc::new(TileReuseEngine),
                Rc::new(TileInvalidationEngine),
                Rc::new(TileRequirementEngine),
                Rc::new(TileOcclusionEngine),
                Rc::new(TileRankingEngine),
                Rc::new(TilePredecodeEngine),
            )),
            Rc::new(TilingPriorityGeometryEngine),
        )),
        Box::new(RasterScaleEngine),
        Box::new(TileSizeEngine),
    )),
    Box::new(TileStoreEngine),
    Box::new(ImageControllerEngine::default()),
    Box::new(TilePriorityEngine),
    Box::new(TileAssignmentEngine),
    Box::new(TileTaskEngine),
);
let draw = DrawEngine::new(
    Rc::new(TreeDrawEngines::new(
        Box::new(DrawPropertiesEngine::new(Box::new(RenderSurfaceEngine))),
        Box::new(OcclusionEngine),
        Box::new(DamageTrackingEngine),
    )),
    Box::new(RenderPassEngine::new(
        Box::new(SurfacePassEngine),
        Box::new(QuadEngine),
        Box::new(RenderPassPruningEngine),
    )),
);
let compositor = browser::ImplCompositorEngine::new(
    Rc::new(SchedulerEngine),
    Rc::new(TreeSyncEngine),
    Some(Box::new(CompositorInputEngine::new(Rc::new(CompositorHitTestingEngine)))),
    Some(Box::new(CompositorAnimationEngine::default())),
    Some(Box::new(ImageAnimationEngine::default())),
    Some(Box::new(ScrollbarAnimationEngine)),
    Some(Box::new(BrowserControlsEngine::default())),
    Box::new(ViewportEngine::default()),
    Some(Box::new(PageScaleAnimationEngine::default())),
    Rc::new(ImageDecodeCacheEngine),
    Rc::new(ResourcePoolEngine),
    Rc::new(SharedImageEngine),
    Rc::new(RasterBufferProviderEngine),
    Rc::new(tiles),
    Rc::new(draw),
    Rc::new(FrameEngine),
    Box::new(LayerTreeHostEngine),
);
let main_paint = MainPaintEngine::new(
    Arc::new(PictureRecordingEngine),
    Arc::new(ScrollbarRasterEngine),
);
let layerization = LayerizationEngine::new(Box::new(LayerMergeEngine));
let property_trees = PropertyTreeEngine::new(
    Box::new(TransformNodeEngine),
    Box::new(ClipNodeEngine),
    Box::new(EffectNodeEngine),
    Box::new(ScrollNodeEngine),
    Box::new(RenderSurfaceReasonEngine),
    Box::new(ClipSynthesisEngine::new(Box::new(ClipMaskEngine))),
);
let layerize = browser::LayerizeEngine::new(
    Rc::new(main_paint),
    Box::new(MainLayerTreeHostEngine::new(
        Rc::new(LayerUpdateEngine),
        Rc::new(CommitPreparationEngine),
    )),
    Box::new(PaintArtifactCompositorEngine::new(
        Rc::new(layerization),
        Rc::new(property_trees),
    )),
);
let output = browser::MainCompositor::new(
    Rc::new(RefCell::new(layerize)),
    raster,
);
let components = browser::StyleComponents::default();
let rendering = browser::PageRendering::new(
    browser::DocumentEngines::default_in(&context.memory_allocator, components.clone()),
    std::rc::Rc::new(browser::DocumentParserEngine::default()),
    browser::page_resource_fetch_engine(),
    browser::page_decode_engine(Default::default()),
    None,
    None,
    Some(browser::default_page_paint(&context.memory_allocator, components)),
    Some(Box::new(output)),
    None,
    None,
).with_synchronous_engines(browser::SynchronousEngines {
    compositor: Box::new(compositor),
    display: browser::DisplayEngines::new(fonts),
});
```

`ImplCompositorEngine::default()` assembles the same set of implementations.
To customize scheduling, tree synchronization, input, animation, tiles or drawing, pass instances
that implement the following contracts from `browser::compositing`.

| Instance | Called by | Responsibilities |
|---|---|---|
| `assembly::ILayerTreeHostEngine` | Impl compositor | Create a host from the selected engines and per-attachment services. |
| `assembly::ILayerTreeHostImpl` | Impl compositor | Bind optional input and start the scheduler for that host. |
| `assembly::IProxyImpl` | Impl compositor | Process tasks, frames, input and feedback, then return host engines on shutdown. |
| `ISchedulerEngine` | Impl scheduler | Choose a ready action, BeginFrame subscription and deadline mode. |
| `ITreeSyncEngine` | Impl compositor | Apply a commit to the selected tree and activate the sync tree on a separate scheduler action. |
| `ICompositorInputEngine` | Impl input dispatch | Attach to a host, test touch listeners, dispatch events and release per-host state. |
| `ICompositorHitTestingEngine` | `CompositorInputEngine` | Find active layers, touch and wheel regions, ordered scroll candidates and frame attribution in device space. |
| `ICompositorAnimationEngine` | Impl mutator host | Receive animation commits, promote timelines, tick properties and drive impl scroll animations. |
| `IImageAnimationEngine` | Impl host and picture layers | Register animated images, advance pending frames and publish frame indices on activation. |
| `IScrollbarAnimationEngine` | Impl host | Create per-element overlay controllers and advance them on frame ticks. |
| `IScrollbarAnimationController` | Impl input, layers and host | Handle visibility, thickness, hover, scroll and delayed tasks. |
| `IBrowserControlsEngine` | Impl host and viewport | Consume scroll deltas, track top and bottom controls and publish their offsets. |
| `IViewportEngine` | Impl input, scrollbars and host | Distribute scroll between the inner and outer viewports, clamp deltas, snap and handle pinch gestures. |
| `IPageScaleAnimationEngine` | Impl host | Interpolate the scale and scroll offset of a zoom request. |
| `IImageDecodeCacheEngine` | Impl host | Create one cache per frame sink for managers with image bindings. |
| `IImageDecodeCache` | Host, image controller and raster tasks | Manage decode references, memory pressure and scoped pixel leases. |
| `IResourcePoolEngine` | Frame sink | Create a pool for each local sink using its identity, services and reuse settings. |
| `IResourcePool` | Host, tiles, raster and display returns | Acquire, reuse, export and release allocations within memory limits. |
| `ISharedImageEngine` | Impl host | Create a shared allocation interface on first use and retain it across sink changes. |
| `ISharedImageInterface` | Pool backing | Allocate the image used for playback and export. |
| `IRasterBufferProviderEngine` | Tile resource binding | Create the provider for the selected raster mode. |
| `IRasterBufferProvider` | Tile manager | Acquire playback buffers, report readiness, register callbacks and supply optional worker flushing. |
| `ITileEngine` | Impl host | Create a manager per attachment, prepare tiles, refill work and check readiness. |
| `ITileManager` | Impl host and tile engine | Own the resident store, bind frame resources, schedule work, handle commands and drain tasks. |
| `IPictureLayerTilingSetEngine` | Picture layer | Create the layer’s set of resolutions on attachment and resource recreation. |
| `IRasterScaleEngine` | Picture layer | Choose whether to reuse the current scale, composite an image directly or raster at new scales. |
| `ITileSizeEngine` | Picture layer | Calculate tile dimensions when the layer's sizing inputs change. |
| `IPictureLayerTilingEngine` | Tiling set | Create individual resolutions and determine the live tile area, including during activation. |
| `ITileReuseEngine` | Pending tiling | Decide whether to create a tile when the active tree has a matching resolution. |
| `ITileInvalidationEngine` | Tiling | Compute affected indices, detect intersections and clip damage for partial raster. |
| `ITileRequirementEngine` | Tiling | Decide which tiles are required for activation and which are required for drawing. |
| `ITileOcclusionEngine` | Tiling | Test local occlusion and resolve the opposite tree only when needed. |
| `ITileRankingEngine` | Tiling | Classify the tile and compute its priority bin and screen distance. |
| `ITilePredecodeEngine` | Tiling | Decide when to decode checker images and when prepaint should only process images. |
| `ITilingPriorityGeometryEngine` | Tiling set | Compute priority areas once per update from the viewport and recent scroll history. |
| `ITileStoreEngine` | Tile engine | Create an empty index for the attached manager. |
| `IImageControllerEngine` | Tile engine | Create the controller and both trackers once per manager attachment. |
| `IDecodedImageTrackerEngine` | Image controller engine | Track decoded image locks through draws, commits and expiry. |
| `ICheckerImageTrackerEngine` | Image controller engine | Apply decoding hints and invalidate tiles when images become available. |
| `ITileStore` | Resident tiles and raster completions | Track tile locations across creation, twin transfers and release. |
| `ITilePriorityEngine` | Host and tile manager | Build raster and eviction queues over the selected trees. |
| `ITileAssignmentEngine` | Tile manager | Select candidates within the memory and raster task limits. |
| `ITileTaskEngine` | Tile manager | Schedule raster and decode batches with their completion dependencies. |
| `IDrawEngine` | Impl compositor | Prepare draw properties, resident tiles and viewport damage. Return the draw result to the scheduler. |
| `IDrawPropertiesEngine` | Active and pending trees | Update properties, compute visible layers and assemble the render surface list. |
| `IRenderSurfaceEngine` | `DrawPropertiesEngine` | Build the initial list, propagate content bounds and plan surface and contributor pruning. |
| `IOcclusionEngine` | Active and pending trees | Update layer and surface occlusion and return the visible screen region before tile priorities. |
| `IDamageTrackingEngine` | Early damage checks and render passes | Update damage for the current tree before testing or drawing it. |
| `IRenderPassEngine` | `DrawEngine` | Check damage, construct passes and decide how missing tiles affect this draw. |
| `ISurfacePassEngine` | `RenderPassEngine` | Emit surface and capture passes and collect known transition resources. |
| `IQuadEngine` | `RenderPassEngine` | Traverse layers and surfaces, append quads and report dependencies and missing tiles. |
| `IRenderPassPruningEngine` | `RenderPassEngine` | Remove invalid references and unreachable passes while preserving the root, copy requests and transition dependencies. |
| `IFrameEngine` | Frame submission | Handle admitted draws and generate the owned `CompositorFrame` on damage. |

For a layered display without compositor gestures, pass `None` as the third
argument. The page can still commit scroll offsets and repaint. Document
interaction is selected separately. To customize event routing, wrap the
default input engine and forward `Attach`, `NonBlockingTouchActionAt`, `Dispatch`
and `Detach`. Return the allowed `browser::compositing::TouchAction` for a
contact that can be acknowledged on the compositor. Return `None` when the
document must decide. Use `CompositorInputResult::Unhandled(event)` to decline an event
before passing it to the default engine.

Pass `None` as the fourth argument to omit impl-side
animation timelines and events. This is independent of the input engine.
With input enabled, wheel deltas apply immediately and animated scrollbar
autoscroll is unavailable. Main-thread and image animations are separate.
Custom animation engines can import the call types from
`browser::compositing::animation`.

Pass `None` as the fifth argument to display the first frame of animated
images. Custom image animation engines
can import the frame interface, metadata and task types from
`browser::compositing::image_animation`.

Pass `None` as the sixth argument to retain scrollbar layers without
overlay animation. Pass `None` as the seventh to omit browser controls
and give the viewport the entire scroll delta. The custom implementation
types are in `browser::compositing::scrollbar_animation` and
`browser::compositing::browser_controls`. These two engines can be selected
independently of gestures, timelines and animated images.

Supply a viewport as the eighth argument, including for a layered preview
without gestures. Pass `None` as the ninth argument for one-frame zoom.
Pinch updates remain direct and the final snap or double-tap zoom retains
its anchor and bounds. The public types are in `browser::compositing::viewport`
and `browser::compositing::page_scale`.

Each `ISchedulerEngine` method borrows the live scheduler state through
`SchedulerContext`. Return `SchedulerAction::NONE` to yield. The scheduler
queries the engine again after each action. Keep decisions free of side
effects and delegate to `SchedulerEngine.NextAction(context)` or the
corresponding subscription and deadline methods to reuse Chromium policy.

Use `TileEngine::default()` for standard tile behavior. An `ITileEngine`
implementation can delegate `CreateManager(init)` to an existing `TileEngine`
or supply its own index via `init.into_resident_tiles(store)`. Keep the returned
`ResidentTiles` in the manager and lend it through `resident()` and
`resident_mut()` across frame sink changes. The host calls `FinishTasksAndCleanUp` on sink
release and `Destroy` when the host shuts down.

When wrapping the default manager, forward `images()` to borrow its
`TileImages`. A manager with its own resident tiles can return `None`
to omit the controller, both trackers and the frame sink's decode cache.
Explicit decode requests then complete asynchronously with failure. Animated
images still contribute their own invalidations.

Forward `SetResources(resources, context)` when delegating raster work to
the default manager. A manager with its own raster path can inspect
`resources.use_gpu_rasterization()` and bind its own resources. The host
still binds the resident tile pool and calls the same cleanup methods.

A custom `ITileAssignmentEngine` can adjust the task limit for the current walk and
pass the borrowed queue and adjusted config to
`TileAssignmentEngine.AssignTileWork(queue, config)`. Both the initial
prepare and subsequent refills use that instance.

The same `ITreeSyncEngine` receives `Commit` and `Activate`. During commit,
`CommitContext::IsActiveTree` identifies a direct commit. During activation,
`ActivationContext::HasPendingTree` reports whether the host has a pending
tree to synchronize. An implementation that observes either stage can pass
the context directly to `TreeSyncEngine.Commit(context)` or
`TreeSyncEngine.Activate(context)` to run the standard sequence.

The drawing contexts borrow the active host and frame for one call.
`IFrameEngine::DrawLayers` delegates to `FrameSubmissionContext::Submit`
by default, including draws without damage. On damage the same instance
receives `GenerateCompositorFrame`. Call `FrameContext::Finish` once to
export resources and move the prepared passes into the frame. The host
keeps ownership of the frame sink, acknowledgements and resource return.
The same components survive shutdown and reinitialization.

Pass `None` for an externally driven window. Set
`browser_app::Options::compositor` to choose the layerizer, impl and
raster services. These factories run on the corresponding owner threads.
Each thread can have its own command buffer. The impl instance receives
its queues through `IImplCompositorEngine::Initialize` and can be initialized
again after shutdown.

Each window shares its display across Pages. Set `browser_app::Options::display`
to create a `DisplayEngines` on the display thread. Supply a
`browser::IVizEngine` and a `browser::IRendererEngine<renderer::PixelTarget>`.
Set `DisplayEngines::readback` to select the conversion from completed
pixel rows to packed RGBA.
The [renderer assembly](../renderer/README.md#assembly) selects a culler
and a direct renderer. The direct renderer receives a backend, a pass
planner and a quad walk. A separate copy renderer keeps thumbnail draws
from evicting visible passes.
The host owns the OutputDevice. The default engines use Viz and Skia.

Use [Viz assembly](../viz/README.md#select-the-engines) to replace a whole
Surface or aggregation engine, or only its damage tracker or frame resolver.
The window owns the scheduler. Set `browser_app::Options::display_scheduler`
to supply a live instance before the presentation thread starts. Native and
headless hosts call `BrowserApp::open_window`. It transfers the scheduler in
`WindowOptions` to `BrowserWindow::new`, then the controller moves it onto
the presentation thread. An additional attachment gets its own scheduler.
The window selects capture regions and tracks which documents owe frames.
Viz applies the acknowledgement rules. Immediate and deferred copies use
the same readback function as the window's diagnostic capture.

Construct only the instances needed by the binary so the linker can discard
unused implementations. A struct update that eagerly constructs a full browser
can retain all those dependencies.

A live Page requires a loader. Layout requires style, paint requires layout,
and a compositor requires paint. Interaction requires an output that supports input,
and scripted Windows require a compositor. Scripted and interactive Pages
accept a custom `document_events` engine. Invalid combinations return
`InvalidInput`. `PageRendering::default_in(&allocator, fonts, None)` creates a preview with
the standard visual engines.

```rust
let document = browser::parse_html("<title>Example</title>");
assert_eq!(document.borrow().GetDocument().Title(), "Example");

let context = browser::BrowserContext::with_script_provider(None);
use std::{cell::RefCell, rc::Rc};
let document = Rc::new(browser::DocumentEngine::default());
use browser::IDocumentEngine as _;
let style = browser::style_instances(document.arena(), Default::default());
let layout = browser::layout_instances(browser::CreateLayoutRegistry(), Default::default());
let rendering = browser::PageRendering::new(
    browser::DocumentEngines::new(
        document,
        Some(style),
        Some(layout),
        Box::new(browser::AnimationEngine::WithoutScript()),
    ),
    std::rc::Rc::new(browser::DocumentParserEngine::default()),
    browser::page_resource_fetch_engine(),
    browser::page_decode_engine(Default::default()),
    None,
    None,
    None,
    None,
    None,
    None,
);
let config = browser::PageConfig::new(&context, 800.0, 600.0, rendering);
let mut page = browser::Page::new(config)?;
page.Navigate("data:text/html,<title>Next</title><div>Hello</div>")?;
while page.IsLoading() {
    page.RunTask()?;
}
page.UpdateLayout(layout::lifecycle::LayoutUpdateKind::Layout)?;
let _lease = page.LeaseLayoutDocument().unwrap();
let engine = page.TryGetLayoutEngine().unwrap();
assert!(engine.Query().Output().is_some());
```

Pass
`LayoutUpdateKind::Paint` to `UpdateLayout` to publish fragments for
`Fragments()`. Both targets stop before PrePaint. Keep the document
lease alive during reads and release the borrows before the next update.

Supply a PaintEngine in the `paint` field to read
`CurrentPaintArtifact()` without creating a compositor. In this configuration
`CurrentFrame()` is empty and `PaintInto` requires a compositor.

For parsing alone, `browser::parse_html` creates no BrowserContext
or frame tree. A Page with only `document` and `loader` keeps the streaming DocumentLoader,
history and child frames, skips parser subresource discovery, and returns
`Unsupported` for style and layout requests. Hosts with a shared Page
allocation owner can pass it in `PageConfig::allocator`.

### Loading a document without visual output

Providing StyleEngine adds CSS and font selection to navigation. The viewport
still supplies media query inputs.

```rust
use std::{cell::RefCell, rc::Rc, sync::Arc};
let fonts = browser::FontServices::new(
    browser::FontComponents {
        typefaces: Some(Arc::new(browser::TypefaceMetricsEngine)),
        matching: Some(Arc::new(browser::FontMatchingEngine)),
        shaping: None,
        raster: None,
        outlines: None,
    },
    None,
);
let context = browser::BrowserContext::new(None, browser::ContextOptions::new(fonts.into()));
let document = Rc::new(browser::DocumentEngine::default());
use browser::IDocumentEngine as _;
let style = browser::assemble_style(document.arena(), Rc::new(|owner, bindings| {
    let metrics = Rc::new(browser::FontMetricsEngine::new(bindings.fonts.clone()));
    let source = Rc::downgrade(owner);
    Rc::new(RefCell::new(browser::StyleEngine::new(
        source,
        bindings.environment.clone(),
        browser::StyleComponents::default(),
        Some(metrics),
        None,
        None,
        Rc::new(icu_text::UnicodeProvider),
    )))
}));
let rendering = browser::PageRendering::new(
    browser::DocumentEngines::new(
        document,
        Some(style),
        None,
        Box::new(browser::AnimationEngine::WithoutScript()),
    ),
    std::rc::Rc::new(browser::DocumentParserEngine::default()),
    browser::page_resource_fetch_engine(),
    browser::page_decode_engine(Default::default()),
    None,
    None,
    None,
    None,
    None,
    None,
);
let config = browser::PageConfig::new(&context, 800.0, 600.0, rendering);
let mut page = browser::Page::new(config)?;
page.Navigate("data:text/html,<title>Example</title><style>body{width:42px}</style>")?;
while page.IsLoading() {
    page.RunTask()?;
}
page.UpdateStyle()?;
let document = page.Document();
assert_eq!(document.GetDocument().Title(), "Example");
```

This example keeps primary font metrics for CSS units such as `ch` and
`ex`. It omits text measurement, so the native date/time editor keeps its
cascaded size without measuring its fields. The context also omits web font
decoding and shaping. Setting both font arguments to `None` keeps CSS font
descriptions and uses fallback lengths for units that require face metrics.
For rendered pages use the default font services and
`browser::style_instances(document.arena(), Default::default())` to enable both computations.
Layout and Canvas have their own shaping callers.

The default `IFontMetricsEngine` and `ITextMeasurementEngine` adapters share
one document cache. They queue outstanding queries for completion by the Page.
Child frames and replacement documents run the supplied constructor with
fresh bindings. Each selector tracks its own pending work.

Use the host event loop for asynchronous transports. Loader turns advance
stylesheets and style resolution across local frames without a frame clock.
`UpdateStyle` flushes the main document's pending style changes synchronously.
Read resolved styles from `page.Document()` via `ResolvedStyleFor`. CSS values
that require layout geometry have no used-value measurements in this mode.

This mode requires scripts and interaction to be disabled. It omits each
document's LayoutEngine, the page PaintEngine, image rasterization and the
compositor. `TryGetLayoutEngine`, `CurrentFrame` and `CurrentPaintArtifact`
return `None`. `UpdateRendering` and `PaintInto` return
`io::ErrorKind::Unsupported`. Empty algorithm tables are still a rendering
configuration and can fail on unsupported content.

### Choosing font implementations

The full browser selects built-in services in `FontServices::default()`.
For explicit assembly, pass `FontServices::new(engines, web_fonts)` through
`ContextOptions::new` as above. Each document and worker owns its font cache
and shares the selected implementations. Standalone caches take
`FontComponents` as the second argument to `FontEngine::new` or
`FontEngine::FromFaces`.

| Field | Interface | Full default | Explicit `None` |
| --- | --- | --- | --- |
| `engines.typefaces` | `ITypefaceEngine` | OpenType via `TypefaceEngine` | No face resolution or metrics |
| `engines.matching` | `IFontMatchingEngine` | CSS style and weight | Catalog order within a family and host priority |
| `engines.shaping` | `IFontShapingEngine` | HarfRust | Metrics only, no text layout |
| `engines.raster` | `IFontRasterEngine` | Platform strike when provided | Metrics and advances from the admitted face |
| `engines.outlines` | `IFontOutlineEngine` | `FontOutlineEngine` for SVG builds | SVG clip and pattern text contribute no paths |
| `web_fonts` | `IWebFontEngine` | WOFF, WOFF2 and SFNT | Font downloads and binary FontFace decoding unsupported |

`ITypefaceEngine::Open` borrows an admitted catalog face on first use.
It returns an immutable `ITypeface`. Sized instances retain the same face
identity, share the backing storage and expose borrowed tables and axes.
The built-in `TypefaceMetricsEngine` reads font metrics and advances without
glyph ink bounds. Use it for CSS-only documents. For description-only
clients omit both the typeface engine and Style metrics.

The matcher borrows two faces. The cache keeps family order and coverage
checks. The shaper borrows a `FontRun` with the full UTF-16 context, active
range, source, size, axes and optional strike. Its glyph clusters use
offsets into that full text. Caret and form control measurements call
`IFontShapingEngine::TextWidth` on the resolved font's shaper. The default
implementation segments the text and calls the selected run shaper for
each face. A host can override the whole measurement.
The raster service borrows the selected face
to create a strike backend. The loader moves downloaded or script-supplied
bytes into the decoder and validates the returned SFNT before admission.

Use the explicit constructors when minimizing a binary. Calling a default
constructor and then replacing fields can retain the built-in implementations.
Disabling Style text measurement alone leaves all context services installed.
A Page with Layout requires a typeface engine and a shaper. A metrics-only
cache reports `FontError::ShapingUnavailable` on direct shaping requests.
The default shaper reuses a native OpenType instance or lazily opens the
source of a custom face. Pair an opaque host face with its own shaper.
Only the built-in shaper interprets its per-face HarfRust cache.

SVG clip paths and patterns use `IFontOutlineEngine::Shape`. PrePaint passes
a borrowed `ClipTextRequest` and the original `&[FontFace]` from the document.
Return paths in glyph-local CSS pixels with Y increasing downwards, advances
for spaces and UTF-8 byte clusters in the request text. The default engine
opens OpenType faces lazily. Hosts with opaque fonts can supply their own
outline service independently of the raster and paragraph shapers. A clip
with several paths still requires path union or a mask. Web font admission
continues to validate decoded data separately.

### Rendering a passive Page

For a custom synchronous compositor, implement `SnapshotFrameBuilder` and
move the instance into `compositor: Some(Box::new(my_compositor))`. Its
frame must contain a single full-damage root picture for the synchronous
sink. The instance may hold host state and needs no `Default` implementation.

A binary that only constructs snapshot Pages can discard the in-process
compositor and layer tree commit path at link time.

```rust
let context = browser::BrowserContext::with_script_provider(None);
use std::{cell::RefCell, rc::Rc};
let document = Rc::new(browser::DocumentEngine::default());
use browser::IDocumentEngine as _;
let style = browser::style_instances(document.arena(), Default::default());
let layout = browser::layout_instances(browser::CreateLayoutRegistry(), Default::default());
let paint = browser::PaintEngine::default();
let rendering = browser::PageRendering::new(
    browser::DocumentEngines::new(
        document,
        Some(style),
        Some(layout),
        Box::new(browser::AnimationEngine::WithoutScript()),
    ),
    std::rc::Rc::new(browser::DocumentParserEngine::default()),
    browser::page_resource_fetch_engine(),
    browser::page_decode_engine(Default::default()),
    None,
    None,
    Some(Rc::new(RefCell::new(paint))),
    Some(Box::new(browser::SnapshotCompositor)),
    None,
    None,
);
let config = browser::PageConfig::new(&context, 800.0, 600.0, rendering);
let mut page = browser::Page::new(config)?;
page.Navigate(url)?;
// Drive the usual loading and task loop, then publish a frame.
page.UpdateRendering(begin_frame_args)?;
let mut pixels = vec![0u32; 800 * 600];
page.PaintInto(800, 600, 1.0, &mut pixels, browser::page::PixelFormat::Rgba8888, 800)?;
```

Each `PaintInto` replays the root paint record over opaque white in the
caller's buffer and reports the whole target as damaged. Width, height
and stride are in physical pixels. Supply the usual host font provider
for text on Web. Snapshots require a passive Page without interaction or
scripts and cannot use an external compositor or delegated video surfaces.
Use composited output for incremental presentation.

### Assembling SVG layout

Supply the SVG object engine once when building the registry. For example,
the browser's SVG-enabled configuration uses the following instances.

```rust
use layout::registry::{
    LayoutGeometry, PathMeasureEngine, SvgLayoutEngine, SvgTextAttributesEngine,
    SvgTextLayoutEngine,
};
use std::sync::Arc;

let svg = SvgLayoutEngine::new(
    Box::new(paint_skia::svg_shape_path::CreateSvgShapePath),
    Box::new(SvgTextAttributesEngine),
    Box::new(SvgTextLayoutEngine),
);
let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
    paint: Some(Arc::new(layout::registry::LayoutPaintEngine::default())),
    svg: Some(Arc::new(svg)),
    geometry: LayoutGeometry {
        shape_coverage: Some(Arc::new(paint_skia::shape_coverage::ShapeCoverageEngine)),
        path_measure: Some(Arc::new(PathMeasureEngine)),
    },
});
let layout = browser::LayoutEngine::new(&registry);
```

Replace any argument with a boxed implementation of `ISvgShapePathEngine`,
`ISvgTextAttributesEngine` or `ISvgTextLayoutEngine`. A closure that takes
`&SvgShapeData` and returns an `Arc<dyn NativePath>` can also supply paths.
The browser gates construction on `WEB_MODULES.svg`. Passing `svg: None`
leaves SVG absent. This replaces the old `LayoutOptions::RegisterSVG`
callback. Custom SVG engines return owned attribute buffers and receive
a borrowed `SvgTextLayoutInput` plus a mutable fragment item slice.

The browser supplies Layout's PrePaint producer independently of the Paint
engine that records display items. Use [the Layout publication constructor](../layout/README.md#prepaint-publication)
to replace resource projection, retained style updates or scroll properties.
For geometry-only consumers set `LayoutOptions.paint` to `None`.

### Restricting layout and paint for known documents

`PageRendering::default_in` uses the full layout and paint registries.
An embedder with a fixed input vocabulary can select smaller tables when
assembling the Page. For example, this snapshot configuration can paint
a plain background on an empty body.

```rust
let context = browser::BrowserContext::with_script_provider(None);
let mut layout = layout::LayoutRegistry::default();
layout::registry::RegisterBlock(&mut layout, std::sync::Arc::new(layout::registry::BlockLayoutEngine::default()));
layout::registry::RegisterInline(&mut layout, std::sync::Arc::new(layout::registry::InlineLayoutEngine::default()));
layout.paint = Some(std::sync::Arc::new(layout::registry::LayoutPaintEngine::default()));
let mut painters = paint::registry::PainterRegistry::default();
paint::registry::RegisterBox(&mut painters);
let owner = context.memory_allocator.child("Paint");
use paint::registry::pre_paint::{CullRectUpdater, PaintInvalidator, PaintPropertyTreeBuilder};
let pre_paint = paint::registry::PrePaintEngine::new(
    owner.child("PrePaint"),
    Box::new(PaintPropertyTreeBuilder),
    Box::new(PaintInvalidator::default()),
    Box::new(CullRectUpdater),
);
let paint = paint::PaintEngine::new(
    owner,
    Box::new(pre_paint),
    Box::new(paint::registry::PaintLayerPainter),
    painters,
);
use std::{cell::RefCell, rc::Rc};
let document = Rc::new(browser::DocumentEngine::default());
use browser::IDocumentEngine as _;
let style = browser::style_instances(document.arena(), Default::default());
let layout = browser::layout_instances(layout, Default::default());
let rendering = browser::PageRendering::new(
    browser::DocumentEngines::new(
        document,
        Some(style),
        Some(layout),
        Box::new(browser::AnimationEngine::WithoutScript()),
    ),
    std::rc::Rc::new(browser::DocumentParserEngine::default()),
    browser::page_resource_fetch_engine(),
    browser::page_decode_engine(Default::default()),
    None,
    None,
    Some(Rc::new(RefCell::new(paint))),
    Some(Box::new(browser::SnapshotCompositor)),
    None,
    None,
);
let page = browser::Page::new(browser::PageConfig::new(&context, 96.0, 64.0, rendering))?;
```

Inline layout includes the block algorithm's inline child bridge and
requires the existing `inline_layout` feature. To paint ordinary text with
the configuration above, register both families before constructing the engine.

```rust
paint::registry::RegisterInline(&mut painters);
paint::registry::RegisterText(&mut painters);
```

Inline paints the line and inline boxes. Text paints glyphs, highlights,
decorations, composition underlines, combined text and forced-color backplates.
The `ITextPainter` instance in `painters.text` handles text clips and selection
drag images through the same `PaintText` entry. Custom `IInlinePainter`
implementations only need the two box methods.

For arbitrary HTML, start from `paint::registry::Full()`. Replace
one family by assigning an instance, for example
`painters.box_painter = Some(Box::new(painter))` for an `IBoxPainter`.
A required family panics by name when reached while absent. Only families
unreachable from every entry point can be eliminated by the linker.

Each local document binds a fresh layout tree. The paint engine retains
the supplied `IPrePaintEngine`, `IPaintLayerPainter` and painter families
across document resets. Each fresh recording calls the selected layer
painter once with its root cursor, recording context, embedded frame lookup
and paint flags. This includes node and selection drag images. The default
`PaintLayerPainter` handles child layers, embedded frames and SVG resource
subtrees within the walk. A retained frame skips the walk and keeps its
subsequence index. The context borrows the painter families. Custom painters
should keep document-local state in the recording. PrePaint receives
`ResetForDocument` to release the previous document's leases and caches.
Page and standalone Paint use `PrePaintEngine::default_in` for the default
selection. `PrePaintEngine::new` accepts three instances from
`paint::registry::pre_paint`. An `IPaintPropertyTreeBuilder` updates the
current object's property slots through a borrowed `PaintPropertyUpdate`
and classifies fixed backgrounds and flex or grid children.
An `IPaintInvalidator` compares geometry and manages delayed invalidations.
[PaintInvalidator::new](../paint/prepaint/README.md#select-the-engines)
accepts the selected object, box and table cell engines. It keeps those
three instances across documents.
An `ICullRectUpdater` decides infinite coverage and maps rects between
property spaces, including for clean visits, direct transforms and drag images.
Scroll admission uses the same updater's `HasScrolledEnough` decision.
The walk owns the Layout leases, property store and visit order. It lends
the updater a `FragmentCullRects` to write the two layer rectangles and
restores the saved pair after special paint. It resets all three instances
before dropping the old document. Between walks Paint supplies scroll and
sticky values through [`UpdateScrollTranslations`](../paint/prepaint/README.md#update-properties-between-walks).
PrePaint validates them and updates the existing nodes in place.
Isolated SVG image documents have their own assembly.

### Frame submission

Both in-process paths submit a move-only `CompositorFrame` through
[`FrameSink`](browser/src/page/widget.rs). The pass type binds the frame to
its consumer. The layered presenter forwards the cc frame and surface
generation to Viz and returns resources to cc. The
[`snapshot sink`](../compositor/main_compositor/src/snapshot.rs) consumes one root
`PictureDrawQuad` carrying the document's `PaintRecord`. It needs no
transferable resources or surface generation. The snapshot pass and the
Viz pass use different picture types, so Rust rejects swapping the sinks.

`PageConfig::new` keeps the supplied rendering and starts with script disabled. Set
`config.rendering.interaction = Some(browser::InteractionModule::default())` to enable
native interaction. To supply a live engine, use
`Some(browser::InteractionModule::new(Box::new(engine)))`. The engine
implements `IInteractionEngine` and lends `PageInteractionQueries` across
frames and navigation. To supply individual engines, pass
`config.rendering.interaction = Some(components.into())` using the
[interaction components](../interaction/README.md#assembling-the-interaction-engine).
This keeps the widget's input clock and platform preferences. Set `config.scripts = browser::ScriptConfig::Enabled`
to run scripts. Scripted Windows require the attached frame's interaction
and form services. The script configuration supplies the Window
bindings alongside the runtime. Each Document receives them after its
interaction and form services are attached. This lets the linker omit
Window initialization when the caller always disables scripting. A host
that can also create scripted Pages retains those entry points.

The viewport uses CSS pixels. A host can supply complete groups at creation
time, as `browser_app` does for both desktop and mobile layouts.

```rust
let config = browser::PageConfig {
    scale: 2.0,
    display: Some(display),
    preferences,
    platform: Some(platform),
    ..browser::PageConfig::new(context, 800.0, 600.0, rendering)
};
let mut page = browser::Page::new(config)?;
```

| Property | Value | Supplied by |
| --- | --- | --- |
| `rendering` | `browser::PageRendering` | Engine instances supplied by the host |
| `allocator` | `Option<browser::MemoryAllocator>` | Shared Page owner or a new child of the context |
| `context` | `browser::BrowserContext` | Shared profile, network, executors and platform providers |
| `platform` | `platform::host::PageServices` | Window services for locale, input and native factories |
| `display` | `platform::display::DisplayProperties` | View's screen and content safe area |
| `preferences` | `browser::PagePreferences` | Host policy for reduced motion, smooth scrolling and scrollbar overrides |

For desktop pinch zoom, the host sets
`ContextOptions::desktop_maximum_page_scale`. The portable default is 4.0.
The native macOS provider selects 3.0. A desktop Page with touch zoom enabled
rejects a non-finite limit or one below 1.0. A mobile viewport starts at 5.0
and resolves the document's viewport constraints separately.

`browser_app` also provides its worker host, session storage, Page client and
event-loop wake callback.
`BrowserContext.script` and `browser_app::Options.script` select a shared
`Arc<dyn ScriptRuntimeProvider>`. The default is `QuickJsProvider`. Each
Page and dedicated worker calls `create_runtime(RuntimeOptions)` on its
own thread. The options carry the stack budget, host time zone, optional
Intl services and guest Wasm binding. Child frames use the Page agent.
A custom VM can obtain the guest engine factory from `Wasm::provider()`.

`script: None` omits the profile's runtime. `ScriptConfig::Disabled` opts
out for one Page. `ScriptConfig::WithStackSize` selects a stack budget
without choosing a backend. `ScriptConfig::Custom` supplies an already
created runtime and optional worker host directly.

A trusted embedder can also bind a compiled Rust function to an inert HTML
data block in a document it owns. For example, include
`<script type="application/x-rechrom-rust" id="controls"></script>` in the
built-in page. Once that document has committed, register the function
through the same Page input as other host operations.

```rust
use browser::page::PageHostInput;

page.Apply(PageHostInput::RegisterNativeScript("controls", move |window| {
    let button = window.document().get_element_by_id("back")
        .ok_or_else(|| std::io::Error::other("missing back button"))?;
    button.add_event_listener("click", move |event| {
        if event.is_trusted() && !event.default_prevented() {
            event.prevent_default();
            go_back();
        }
    })
}))?;
```

The function runs immediately if the element is present. Otherwise the
Document holds the first registration for that ID and checks for the
element as parsing and DOM changes progress. The element must be a
`script` of type `application/x-rechrom-rust` without `src`. Each element
starts at most once. The host supplies the function and its capabilities
explicitly. Only register for documents the embedder trusts. A new
Document needs a new registration, even when it contains the same ID.
Normal websites cannot request the toolbar's private commands.

`Navigate` starts loading. `NavigateRequest` accepts a complete request.
Both use the loader's default task budget. The host drives `RunTask` on
wakes and at `NextTaskDeadline`, supplies input and presents the result.
A host with an external frame source also delivers `UpdateRendering`.
Internally, `PageScheduler` selects Window tasks, `WidgetInputHandler`
dispatches immediate and frame-aligned input, and `PageAnimator` advances
animations in frame-tree order. These are borrowed views of the existing
queues and engines.

For a custom view environment use `BrowserContext::page_environment` and
`BrowserContext::create_page` with explicit scripting. Custom loaders or
decoders can use `Page::CreateWithThreads`. All paths assemble the same
engines.

## Heap accounting

Inject a `MemoryAllocator` with `browser_app::Options::memory_allocator` or
the corresponding field on a standalone `BrowserContext`. Both defaults
leave tracking off. A host can give each browser an independent tree with
`MemoryAllocator::new("Browser")` or group several windows explicitly.
Neither approach requires installing a global allocator.

```rust
use browser_app::{MemoryAllocator, Options};
use std::alloc::System;

let group = MemoryAllocator::new("Windows");
let first = Options {
    memory_allocator: group.child("Browser"),
    ..Options::default()
};
let second = Options {
    memory_allocator: group.child_with_backend("Browser", System),
    ..Options::default()
};
```

Only the host retains the group handle. Its `stats()` includes both instances.
The handles in `first` and `second` can sample only their own descendants.
IDs are unique within one tree. Use distinct children for distinct windows.
Cloning a handle shares its owner and counters. A child inherits its parent's
allocator unless the host supplies a different one. Pass a raw allocator to
`with_backend` or `child_with_backend` so a request traverses the counters
only once. The iOS and Android factories accept a handle through
`create_application_with_allocator`.

A host can independently set `Options::discardable_memory` to
`Some(DiscardableMemoryAllocator::new(limit_bytes))`. Clone the pool handle
to share its reclamation budget across windows, even when their allocation
backends differ. With `None`, overlapping draws and tasks still share a
decode, and the last reference releases it. With a pool, that release unlocks
the block. A subsequent request can lock it again until the pool reclaims it.
The image task working-set budget is separate from the pool limit.

Each `BrowserContext::page_environment` creates a new Page node. When
assembling a module, pass it a named child of the Page allocator. For
example, a module can construct its backing buffer with
`Vec::<u8, _>::new_in(page.memory_allocator().child("Buffers"))` on the
project's toolchain with `allocator_api` enabled. A collection holds the same
allocator until its storage is released. Parents hold weak references to
children, so sampling does not keep a closed Page alive.

The app shares one Page node with the external compositor. `DOM` owns the
node arena, child lists and character data index of the main frame and its children. Each new navigation creates
fresh storage with that allocator, which moves with the Document when a
parser hands it to script. Its `CharacterData` child accounts for the shared
UTF-16 units (including earlier revisions held by editing records) and the
rendering text. The browser has no consumer for the optional editing mutation
queue. It disables that queue on initial and subsequent documents so old
text revisions and child changes do not accumulate. Standalone DOM clients
using `TakeEditingMutations` still receive each edit. The document parser, fragment parsers and speculative
scanners use its `HTMLParser` child for character and attribute buffers.
Moving a token transfers its existing allocation. Reusing the tokenizer
keeps the original allocator.

The document also provides these owners.

- `Attributes` owns the attribute arrays, synchronized snapshots and exact
  UTF-16 values. Clones, event handlers and mutation notifications keep
  the original allocation until the last reference drops. Attribute readers
  can borrow a slice. The separate UTF-8 projection and copies crossing
  other API boundaries can still use the global heap. Tag and attribute
  names reuse the UTF-16 units of their qualified name atoms.
- `StyleInputs` owns pending stylesheet, attribute and child changes.
  `LayoutUpdates` owns ordered editing and layout work lists, attachment
  roots and geometry inputs. `PaintUpdates` owns the frame's paint clients.
- `SelectorCache` owns the selector matcher's per-node arrays, bloom filters
  and attribute atom index. A reader can retain the old document's cache
  after another document is bound.
- `MatchedProperties` owns the document's style cache table, weak lookup
  keys, entry lists and shared entry records. Referenced styles and rule
  data keep their original owners through cache hits and eviction.
  Its `PresentationAttributes` child accounts for cached HTML and SVG
  presentation hints, their key strings and attribute vectors, shared cell
  padding, and synthesized direction and forced-color declarations.
- `ResolvedStyle` owns shared element and pseudo-element style snapshots.
  Readers can retain a snapshot across invalidation until their last drop.
- `Bindings` owns the document's prototype and method tables, live collection
  indexes, and DOM-side queues and indexes for publishing changes to the
  collector. The engine's own copy of the graph lives in `QuickJS / HostGraph`.
  A mutation record roots its nodes only while the document graph exists.
  Neither a record in the Window store nor a queued port message keeps its
  owning execution context alive.

Each Document supplies its `DOM / StyleSheets` allocators to
the stylesheet parser, resource clients and CSSOM. The renderer injects
`UserAgentStyleSheets` into its shared default sheet cache before Page
creation. The document owns its matching indexes even when they refer
to shared UA sheets. The shared cache keeps the parsed rules and any
indexes retained by the sheets themselves. Each branch has three children.

- `ParsedRules` owns the shared rule and selector list headers, style rules,
  immutable property sets, their rule handles, the main selector arrays, typed property vectors,
  sheet rule lists, projection indexes, declaration snapshots, selector ranges, source extents,
  diagnostics, rule map storage, vector buckets, attribute invalidation
  indexes and selector invalidation sets. CSS declarations pass this owner
  to their token stream for non-pooled numbers, colors, strings, lists,
  function arguments and other typed values. Shorthand longhands can share
  a single value. Editing a rule and freezing a new snapshot preserve the
  declaration allocator. Match results share the rule handle. A weak cache
  key can retain its allocation after the last strong reference drops, while
  the declaration data can already be freed. The keyword and small-number pools
  are independent of every document and stay outside this branch.
  A document's matching index
  uses its own allocator even when matching a shared user-agent sheet.
- `BlinkString` owns shared string headers, UTF-16 units and projections for
  sheet sources, materialized ranges, and parser base URLs. Resolved URLs
  inherit the input string owner or fall back to the base URL owner.
  CSS variable token vectors
  inherit the source owner. Views share one string allocation even across
  threads. The process-wide AtomicString table has no individual Page owner.

  The Web host binds the table once before first use to `Browser / AtomicStrings`.
  Workers in one linear memory share this table, including its retained
  bucket capacity. Native embedders sharing the table across Browsers can
  configure a common owner or leave it unbound. No Page can rebind it.
- `CSSOM` owns projected rule and declaration vectors, the selector and
  declaration text of ordinary style rules, their property names and values
  and retained UTF-8 source. Projection clones share the immutable source
  and parsed backing.

`Resources` owns the fetcher's cached response bodies and prepared module
source text. `ResourceRequests` accounts for pending lists and resource lookup
tables. `EncodedImages` owns the retained response buffer shared by the
image resource, decode job and paint generator until their last reference
drops. `ImagePixels` adopts decoded RGBA buffers at publication,
including animation frames and video fallback images. Converted software
frames and scaled bitmaps inherit the original pixel allocator. For a
discardable block, the pool reserves its budget and allocates the destination
through this allocator. The Web still-image decoder and scaler can write
directly into it. For already owned buffers the default backend adopts
existing capacity in place and an injected backend moves the bytes into
its own allocation. The buffer keeps its owner until the storage is freed. Temporary decoder storage, independent canvas and
Skia conversions, CSS value objects and plain URL or script copies can
still fall outside these branches.

A frame's LayoutEngine receives the Page's `Layout` allocator.
`ObjectTree` covers managed records, attachment maps and input indexes.
The renderer's GC arena remains under `LayoutHeap`. `FragmentPaint` owns the
fragment sidecars, their pre-paint state and reference-counted paint
properties. A new publication can share the payload. A copy-on-write edit
charges only the new backing to the same owner. Retiring a tab also schedules
low-priority collection on the controls document's own layout heap once
the corresponding frame commits. Its reusable DOM shell stays mounted.

The Page supplies a separate `Paint` allocator for replay operations. Its
`PrePaint` child tracks the client directory, property slot maps and walk
buffers. Paint artifacts, moved records and
compositor leases share the same operation buffer. The allocator survives
a document reset and follows the actual buffer through copy-on-write.

`CompositorPaint` owns the converted CPU operation vectors and shared
record allocations for that Page. Releasing a recording moves the vector
to the record. Reuse allocates a new vector under the same owner. A source
paint item referenced from the converted record stays under `Paint`.
The Page's paint services cache weak references to converted SVG image
buffers. Draws and pattern shaders can reuse a live buffer across commits.
Closing a tab releases its cache even when the renderer thread handles
other tabs.

The Page's `EventLoop` owns ready and delayed task storage and scheduling
indexes. Decoded font backing can outlive the loading Page through the font
cache, so the embedder passes `DecodedFonts` from the browser. Window output
uses `WindowRaster` separately from individual Page rasters.

`QuickJS / ModuleLoader` owns source copies retained in the runtime's
resolver, separately from the fetcher's prepared module. `HostFunctions`
owns the callback, its holder, constant captures, reusable callback arguments,
host function handles and the context's weak registry. `HostGraph` owns the
agent's wrapper and namespace indexes, release callbacks, retained graph
edges, root sets and traced JS references. A traced cell keeps its allocator
until QuickJS finalizes it, including after namespace adoption. The
profile's generated DOM bootstrap source lives under `WebIDL`. Hosts
owning the entire runtime can bind the shared interface and declaration
indexes once through `webapi::dom_bindings::set_binding_table_allocator`
before any realm uses them. The WASM host assigns them to `WebIDLRegistry`.
Each renderer binds the existing shared QuickJS bytecode call frame arena to
`QuickJSCallFrames` at startup. It reserves its buffer on first use and
retains it between calls and across Pages. Oversize frames still use the
fallible temporary allocation path.

`Raster` and `CompositorRaster` retain the allocator in their pixel storage, including
scratch buffers and leases held by readers after publication. The script
compiler takes a separate `ScriptCompiler` child. The compiler and each
`QuickJS` runtime inject a `SourceMetadata` child for diagnostic source
buffers, positions and lookup tables. Metadata transfers across threads
with its owner, including when rebuilt on a cache hit. Serialized cache
entries use the profile's `CodeCache` allocator so a hit on another Page
does not change the charged owner. The product injects this cache through
`BrowserContext`. Standalone Pages can still use `InitializeCodeCache`.

Renderer initialization supplies `LayoutHeap` once to each document arena.
All Pages using the arena share its `Pages`, `LargeObjects` and `Metadata`
children. Closing a Page can reclaim individual GC objects while the arena
retains regular pages, reusable slots and index capacity. Releasing a large
object returns its allocation directly to the injected backend.

The allocator handle is one pointer wide. An allocation, resize or free
updates only that node's direct counters in O(1) with respect to tree depth.
There is no per-block ownership header. The default path calls Rust Global
directly. Only an injected backend needs dynamic dispatch. Use
`allocator.adopt_vec(buffer)` to retain an incoming Global vector. It moves
the existing allocation into the owner and charges its capacity. A custom
backend gets a new allocation and the incoming vector releases its own
storage through Global.

`application.memory_stats()` visits the injected subtree once. Each node's
live bytes are its direct bytes plus the returned children's live bytes.
Workers keep running during a snapshot, so nodes can represent slightly
different instants. A leaf records its peak on allocation. A parent retains
the largest sampled total, direct peak or individual child peak it has seen.
Short-lived children and overlapping peaks between samples can be missed.
The optional global observer still records its peak on allocation.

The application publishes a Page's display title alongside its stable
`name` and `id`. The document sequence supplies title changes. System pages
have a fixed name from creation, including `Browser controls`, `Memory panel`
and `DevTools`. Embedders can name their own trusted pages with
`PageOptions::new(html).with_title("Downloads")`. Memory sampling reads
only the published string and holds no reference to the document.

### Host observations

`application.memory_report()` and `BrowserContext::memory_report()` pair the
same subtree with measurements supplied by `ContextOptions::memory`. The
provider runs on demand, outside the allocation path. A portable host returns
unknown fields by default. Embedders can install their own callback.

```rust
use platform::memory::{MemoryInfo, MemoryPressure};
let mut options = platform::ContextOptions::default();
options.memory = std::sync::Arc::new(|| MemoryInfo {
    pressure: Some(MemoryPressure::Warning),
    ..Default::default()
});
```

Native providers report process resident bytes and physical RAM when the OS
exposes them. Linux and Android also read available RAM and the 10-second
memory stall percentage from procfs when accessible. Windows reads the OS
low-memory flag. Apple targets query the kernel pressure level when available.
A system measurement is neither a process budget nor a per-window cost.
The Web provider reports the size and growth limit of one shared memory.
These observations do not trigger eviction or impose allocation limits.

A final product can install `memory_allocator::GlobalHeap` around its existing
Rust allocator and call `usage()` to count ordinary Rust requests across the
linked program. The observer has no owner registry. It never selects a
browser or changes a backend. Libraries can omit it entirely. Mobile product
build scripts enable the optional `global_heap_stats` feature. The desktop
app emits a JSON sample every second when `RECHROM_MEMORY_DIAGNOSTICS` is set.

### Optional enclosing heap capture

A host can attach a read-only counter to the allocator it already injects.
Use a dedicated root when the counter covers a single browser, as in one
WebAssembly memory. The callback returns requested heap bytes in the same
units as the owner tree. It can read any compatible counter.

```rust
let options = browser_app::Options {
    memory_allocator: browser_app::MemoryAllocator::with_heap_capture(
        "Browser", || HEAP.usage(),
    ),
    ..browser_app::Options::default()
};
```

`application.memory_report()` reads the counter once before building the
tree. `report.heap` still contains only explicitly routed requests.
`report.captured_heap` holds the enclosing live and peak values. Only
`other_bytes` is additional. It includes unassigned allocations in the
host scope, which may also contain host code. When present, the identity is
`heap.live_bytes + other_bytes == captured_heap.live_bytes`. Peaks can occur
at different times and have no analogous subtraction.

`MemoryAllocator::new` has no capture. A shared process should attach its
counter once to a host group and pass a different child to each browser.
Only the group can see the capture via `stats_with_capture()`. A child's
report has no access to sibling or process totals. Never supply the same
process-wide total to multiple independent browser roots.

`other_bytes` is unknown if a custom backend may bypass the counter or the
owner tree exceeds the sampled total. Pure tree reads via `memory_stats()`
never call the provider. This hook never runs during allocation, never
changes allocation policy and never consumes resident or linear capacity
as a heap total. See the Web SDK's [accounting rules](../../apps/rechrom_web/README.md#heap-statistics).

## Selecting providers

An embedder that wants system discovery adds `platform_system` at its entry
point. The normal dependency graph of `browser` reaches only the `platform`
contracts. A host can replace one capability
while keeping the others. For example, a displayless host can keep the
system fonts and use its own thread initializer.

```rust
fn context(start_thread: platform::ThreadInitializer) -> browser::BrowserContext {
    let mut options = platform_system::options();
    options.presentation_thread = start_thread;
    browser::BrowserContext {
        options,
        ..Default::default()
    }
}
```

A standalone `BrowserContext::default()` has `intl: None`. It keeps Unicode
word boundaries, case-insensitive form type-ahead and basic JavaScript
date, number and string operations. The platform supplies the default time
zone independently. To enable ECMA-402, set `intl` to
`Some(std::sync::Arc::new(browser::IntlProvider::full()))` before creating Pages.
The application also passes that provider to dedicated workers. The
`minimal()` preset and individual provider overrides allow smaller data sets. See the
[web embedding example](../../apps/rechrom_web/README.md#internationalization)
for a custom combination.

Create the view through the same context that creates the Page. That step
samples pointer capabilities and system colors. Audio output and video decoder
factories belong to the context and reach each Window through its Page.
Each Page and worker calls `fonts.create_provider` on its own sequence.
Pass the context's `fonts` to `CreateWorkerCanvasServicesWithFonts` and
`fonts.render` to `default_raster_components` and the window renderer. The
standalone constructors use `platform::ContextOptions::default()`. This
keeps bundled and document fonts, a fine hover pointer and silent media
defaults without querying the OS. To opt into native services use
`CreatePageHostEnvironmentWithOptions` or `BrowserContext::page_environment`.

The host supplies the UA string and matching client hints in
`BrowserContext::network`. The standalone transport uses the Rechrom
product token and omits client hints. The app samples the platform once
when constructing a context. Page, worker and XHR share that context.
Set `context.options.user_agent.navigator` for the legacy `navigator.platform`
value. A dedicated worker inherits this value and the UA string from its
creating Window. The thread provider only needs to start the thread and
supply its runtime services.
The widget receives `input` preferences when it is built. Each frame uses
them across navigation, independently of live editing behavior and locale.
`media.first_frame` accepts bytes and a MIME type and returns owned
software pixels and the compositor frame. DecodeEngine schedules the job,
validates the result and retains no native decoder handles.

## Keeping history across Page replacements

The `web_contents` package owns one browsing context. Pass it the history
controller and storage namespace that will survive Page replacement.
Each local frame owns its [unique name](browser/src/page/unique_name.rs).
The frame generates it using live ancestor and sibling information.
The shared `navigation_history` values carry the resulting name for matching
on restore.

```rust,ignore
use web_contents::{NavigationController, PageStatus, SessionStorageNamespace, WebContents};

let contents: WebContents<_> = WebContents::new(
    Some(page_handle),
    PageStatus::default(),
    NavigationController::default(),
    SessionStorageNamespace::new(),
);
```

The host chooses the Page handle `P` and any auxiliary navigation metadata
`Host` in `WebContents<P, Host>`. The window supplies
`browser::page::NavigationHostMetadata`. A standalone host may use the
default `()`. The controller is private to WebContents. Read committed
snapshots through `contents.history()`. For Back and Forward call
`contents.go_to_offset(-1)` or `contents.go_to_offset(1)`. An unavailable
destination returns `None`. Use `contents.reload()` to reload the committed
entry or, before the first commit, the visible address. Execute the
returned `HistoryNavigation` on the host sequence.

- `CancelPending` keeps the current Page and drops the provisional load.
- `Traverse` delivers the entry snapshot and position to the current Page.
- `Load` supplies the request and indicates whether to cancel a pending load.

Pass saved snapshots to `contents.update_history_state`. Once the
outgoing Page has saved its state, call `contents.prepare_request` to
refresh the destination and neighbouring entries. Bind the same session storage
namespace to the replacement. Keep the primary Page visible while the new
one loads. Use the generation from `begin_navigation` to attach the pending
handle and commit or discard it. Report main and child commits through
`commit_history` and `commit_child_history` and send the returned entry to
the primary Page. See [Tab](browser_window/src/controller/tab.rs) for
an asynchronous host and the [navigation tests](web_contents/tests/navigation.rs)
for a standalone host.

## Driving animation

For animation, connect `browser::begin_frame_source::ExternalBeginFrameSource`
to `platform_system::vsync::display`, `platform_system::vsync::timer` or an injected
`VSyncProvider`. The provider reports timestamps and intervals. The browser
assigns one frame identity per pulse and coalesces requests. Its callback
only posts work to the host queue. The desktop host uses CoreVideo on macOS
and a timer at the monitor's nominal rate on Linux and Windows. Offscreen
windows use a 60 Hz timer.

## Native window boundary

The application entry point supplies a `WindowEventLoop` for desktop or
a clock and window services for headless. The app consumes one ordered
stream of `WindowEvent` values on the UI sequence. During each event it can
issue commands through a borrowed `PlatformWindow`. The application publishes
caption regions after presentation and clears stale geometry on resize or
changes to the controls. Each active window has its own `WindowControls` for
these regions and its deadline. Keyboard input keeps a physical key and its
optional character together so an accelerator consumes both.

`WindowServices` accepts stateful device, locale, clipboard, file access and
chooser implementations. A chooser receives parameters and a one-shot
`Reply`. The platform chooses the execution sequence. Completing or abandoning
the reply posts a result or cancellation back to the document queue. The app
retains the document and chooser identities.

| Boundary | Platform supplies | Common code owns |
| --- | --- | --- |
| `WindowBinding` | Initial metrics, display clock connection, output device, text input provider and window services | Starting the browser host, resizing the viewport and preserving it across suspension |
| `WindowEvent` | Focus, resize, pointer, keyboard, touch, wheel, drag and lifecycle events | Target selection, editing, scrolling and navigation |
| `TextInputProvider` | Native IME commands, preedit and candidate selection | The focused Page edits text and reports selection, composition and caret geometry |
| `WindowServices` | Clipboard, input preferences and cursor observer, dialogs, file reader factory, clock zone and theme metrics | Page bindings and dispatch of asynchronous results to the originating document |
| `OutputDevice` | A host pixel buffer with format, stride and retention, followed by independent swap and presentation callbacks | Viz aggregation, rendering, screenshots and presentation routing |

The packages under `crates/platform/` share the `platform` contracts.
`platform_system` selects the target's providers and keeps font identities,
caches and timer fallback independent of the window loop. `platform_desktop`
binds the desktop event loop and software output. Both select the relevant
`platform_linux`, `platform_macos` or `platform_windows` provider through
Cargo. The native Objective-C and C++ bridges build only with the desktop
feature. None of those providers depends on the browser library.

An embedder can supply a different `WindowBinding` and send `WindowEvent`
values to the application. Browser policy still assigns frame IDs,
handles wheel phases and routes chooser results to the originating Page.
The browser library has no dependency on the desktop backend. The headless
launcher uses the same Page services with an in-memory clipboard, no dialogs
or native drag session, a timer and a memory target. It never starts the
desktop window event loop.

## Lifecycle invalidation: dissolving `page_mutation`

`crates/page_mutation` was an umbrella enum (`PageMutation { DOMMutation,
ResourceMutation(8 kinds), InteractionStateMutation, CSSOMMutation,
ViewportMutation, ScrollMutation, AnimationTick }`) that every producer sent
back to Page, where `PageState::ApplyMutation` (page.rs:3876) and
`PageState::ApplyResourceMutation` (page.rs:4067) did each owner's work and
then set Page's own flags. It is deleted (C4, below); the ladder test
`no_page_mutation_crate` keeps it out. The replacement:

- The owner changes its objects synchronously, in place, through its own
  Blink-named method or small property setter (`SetAttribute`,
  `SetFocusedElement`, `SetScrollOffset`, `ImageNotifyFinished`, ...). Nobody
  else writes its fields.
- Invalidation detail stays in the owner's own dirty state, as Blink's
  Document / StyleEngine / LayoutObject / ScrollableArea mark it.
- The only value returned to Page is `foundation::LifecycleInvalidation`
  (crates/base/foundation/src/lifecycle_invalidation.rs). Page merges it into its
  lifecycle flags; it never re-derives the owner's decision.
- An `Apply(XMutation)` exists per engine only at the Page boundary for
  external inputs (resources, viewport, scroll, animation tick), as a thin
  match over the same owner methods. No generic Apply trait.

Line numbers below are at commit 107e2f9f.

### Page flags and `LifecycleInvalidation`

| Page state (PageState, page.rs:993-1094) | What Page does with it | `LifecycleInvalidation` field | Blink concept |
|---|---|---|---|
| `dirty` | `UpdateFrameIfNeededInternal` returns early when clear (page.rs:7501) | any field except a bare `animation_frame` (`needs_lifecycle()`) | Document::ScheduleLayoutTreeUpdate / LocalFrameView::ScheduleAnimation |
| `styles_resolved = false` + `DocumentLifecycle::ScheduleVisualUpdate` | re-run `ResolveStyles`; blocks the retained fast path (page.rs:7587) | `style` | Node::SetNeedsStyleRecalc, document_lifecycle.h kVisualUpdatePending |
| `layout_revision = None` + `DocumentLifecycle::ScheduleLayout` (`InvalidateLayoutOutput`, page.rs:2321) | layout geometry not current (page.rs:7661) | `layout` | LocalFrameView::SetNeedsLayout / ScheduleRelayout, kStyleClean |
| `scroll_only = false` | revokes the retained offset-only update | `style \| layout \| paint` (`invalidates_retained_paint()`) | n/a (Rechrom fast path) |
| `scroll_only = true` if Page was clean | retained scroll publication (`ApplyPendingScrollUpdates`, page.rs:3229) | `scroll_offset` alone | PaintLayerScrollableArea::UpdateScrollOffset (paint properties only) |
| `paint_resources_dirty` | resource-only `PublishPaintResources` (page.rs:2344) | `paint_resources` | ImageResourceObserver::ImageChanged -> SetShouldDoFullPaintInvalidationWithoutLayoutChange |
| `document.InvalidatePaint()` + dirty | full Paint over current geometry | `paint` (the `InvalidatePaint` call itself moves to the owner) | LayoutObject::SetShouldDoFullPaintInvalidation |
| `dirty` only, scroll proof kept | targeted owner-marked repaint (caret, scrollbar, selection endpoint, child frame) | `visual_update` | LocalFrameView::ScheduleAnimation |
| `animation_begin_frame_requested` | BeginFrame request without lifecycle | `animation_frame` | PageAnimator::ScheduleVisualUpdate |
| `resource_references_dirty` (`ResourceReferenceDirty::{STYLE_SHEETS, IMAGES}`, page.rs:676) | document resource discovery walks | `active_style_sheets`, `image_sources` (qualify `style`) | StyleEngine::SetNeedsActiveStyleUpdate, ImageLoader::UpdateFromElement |

`PageState::ApplyInvalidation` (page.rs) is the merge. The two
`DocumentLifecycle` rewinds in the first rows are the Document's own
scheduling (Document::ScheduleLayoutTreeUpdate), done by the DOM owner before
it returns (`dom::document_mutation::ScheduleDocumentLifecycle`); Page sets
only its flags.

Not fields, because they are owner state Page should stop holding:
`scroll_updates` / `scroll_event_targets` / `compositor_scroll_updates`
(the ScrollableArea's pending offsets and scroll-event targets),
`pending_paint_mutations` (Paint's pending image revisions; removed: image
frames now reach Paint synchronously through `PaintEngine::Apply`),
`video_frame_resources` (the video element's producer resource),
`document_fonts` (FontFaceCache), `constraints.images/fonts` (the resource
memory cache and font catalog that Layout reads).

### Use-site counts

`PageMutation` / `ResourceMutation` names outside `crates/page_mutation`:

- Production (crates/browser, crates/browser/document_resources, apps):
  `DOMMutation` 8, `ScrollMutation` 6, `InteractionStateMutation` 2,
  `CSSOMMutation` 2, `ViewportMutation` 2, `AnimationTick` 2,
  `ResourceMutation::*` 33 (ImageResourceReady 3, PlatformImageResourceReady
  3, VideoFrameChanged 3, DocumentImageFrameChanged 5,
  DocumentImageIntrinsicSizeChanged 4, FontResourceReady 2,
  FontFaceResourceChanged 4, ResourceLoadFailed 7, plus 2 wrapper uses).
- Tests: 21 files (crates/browser/browser/src/{page_tests, page_resource_tests,
  streaming_page_tests, page/layout_output_tests}.rs,
  crates/browser/browser/tests/*.rs x16, document_resources loading_tests.rs), about
  95 names, mostly `page.Apply(PageMutation::DOMMutation(..))`.
- Cargo dependents include browser, document_resources and browser_window.
- Name clashes that are not this enum and stay: `cssom::CSSOMMutation`
  (cssom.rs:9), `layout::mutation::ScrollMutation` (layout_engine.rs:205),
  `interaction_scrolling::ScrollMutation` (scrollable_area.rs:57),
  `paint_artifact::PaintRecording::ApplyResourceMutation` (artifact.rs,
  takes a `PaintMutation`).

### (B3) DOM and interaction state

Done in R1: `dom::DocumentEffects` carries a `LifecycleInvalidation`
(the `StyleMutation` / `LayoutMutation` effect enums are gone) and the DOM
mutation, style sheet receiver and animation sample paths merge it through
`ApplyInvalidation`; the interaction-state arm and its interaction_services.rs
copy call `DOM::SetUserInteractionState` (dom/dom_node/src/user_interaction_state.rs),
which validates, replaces the state, records `paint_style_nodes` and returns
the invalidation. Still open in this table: the resource requests the DOM
path routes (image loader, connected subtree), the parser, drag, caret,
selection, focus and layout-task rows.

| Site | Writes today | Blink owner / method | Target engine and typed method | Invalidation |
|---|---|---|---|---|
| page.rs:3889 `ApplyMutation` DOMMutation arm -> `ApplyDOMMutation` (2522) / `TryApplyDOMMutationInTurn` (2398) | `DocumentEngine::ApplyDOMMutationInTurn`, then Page drains attribute lifecycle, popup lifecycle, image-loader updates (`UpdateHTMLImageLoader`, `LoadDeferredHTMLImage`), connected-subtree `PrepareNode/PrepareSubtree`, then `ApplyDocumentLifecycleEffectsWithResources` (2531) | Element::SetAttribute / ContainerNode::AppendChild etc.; ImageLoader::UpdateFromElement from Element::ParseAttribute; HTMLLinkElement / HTMLScriptElement insertion steps | `dom`/`document` DOM methods return `LifecycleInvalidation`; image-loader and connected-resource steps become the element's own insertion/attribute steps in `document_resources` / `script_runner` | `style` (+`active_style_sheets`,`image_sources` unless inline style: STYLE_ONLY), `layout` when `DocumentLayoutMutation::InvalidateGeometry` |
| scripting.rs:727 `PageScripts::ApplyMutation` | DOM arm runs popup mutation + `TryApplyDOMMutationInTurn` in a script turn; other arms forward to `PageState::ApplyMutation` | same | same DOM methods; the turn stays the caller's | same |
| scripting/owners.rs:132 WebApiEffect::DocumentMutation | `PageMutation::DOMMutation` (active doc) or `DocumentEngine::ApplyDOMMutation` (detached doc) | bindings call core DOM directly | `webapi` areas call DOM methods directly (already the detached-document path) | from DOM method |
| page.rs:2669 `ApplyInteractionOutput` DocumentMutation / StateMutation | `PageMutation::DOMMutation`, `PageMutation::InteractionStateMutation` | EventHandler default actions write DOM; Document::SetFocusedElement / SetHoverElement / SetActiveElement | interaction default actions call DOM methods; state via the setters below | from DOM / setters |
| pointer_scroll_controls.rs:496 `ApplyDOMMutation` | root: `PageMutation::DOMMutation`; child: `DocumentEngine::ApplyDOMMutation` + `MarkNavigationDirty` | scrollbar/control default action | DOM method directly for both frames | from DOM method |
| window embedder before migration (now [document.rs](browser_window/src/controller/document.rs) and [patch.rs](browser_ui/src/patch.rs)) | `Page::Apply(PageMutation::DOMMutation(kParseDocument ..))` | n/a (embedder) | `Page::ParseDocument`-style typed public entry (external input) | n/a |
| page.rs:5779 `Page::Apply` | public entry: kParseDocument special case, then scripts or state `ApplyMutation`, then `UpdateFrameIfNeeded` | n/a | removed; tests/apps call the typed entries | n/a |
| page.rs:3901-3977 InteractionStateMutation arm | validates node ids, compares old/new `UserInteractionState`, writes `self.interaction`, `bindings.SetFocusedNode`, `document.InvalidatePaint()`, queues the affected paint clients, sets flags | Document::SetFocusedElement, SetHoverElement, SetActiveElement, `:focus-visible` (Element::SetNeedsStyleRecalc for user-action pseudo classes; LayoutTheme appearance repaint) | `dom` Document setters `SetFocusedElement`/`SetHoveredElement`/`SetActiveElement`/`SetFocusVisible`/`SetMultiSelectFocusedOption` record pseudo-class invalidation and paint nodes themselves; Interaction owns `UserInteractionState` | `style` if selector state changed; `paint` if `InteractionStateNeedsPaint` |
| interaction_services.rs:872 `ApplyInteractionStateMutation` (called 304, 770) | second copy of the same arm for the interaction frame owner: writes state, bindings, paint invalidation, `styles_resolved`, `dirty` | same | same setters; delete this copy | same |
| Standalone WindowInteraction::Install, InteractionOutput::DocumentMutation | `script_runner::dom_mutation::ApplyDOMTreeMutation` + `styles_resolved=false`, `dirty=true` | same as DOM | DOM method | from DOM method |
| page.rs:614 `DidPumpParser` | `InvalidateLayoutOutput`, `InvalidateStyle`, drains attribute + popup lifecycle | HTMLDocumentParser appends nodes; each insertion marks its own style | parser's DOM insertions return invalidation; attribute/popup drains are DOM's own post-insertion steps | `style`+resources, `layout` |
| page.rs:640 `DidApplyStyleSheet`, 2889 `SetStyleSheetReceiver` | `InvalidateStylePreservingGeometry`; receiver appends to the parser-lent Document then sets `layout_revision`, `styles_resolved`, resource dirty, `dirty` | StyleEngine::AddPendingBlockingSheet / SetNeedsActiveStyleUpdate | `IDocumentEngine::AppendStyleSheetTo` returns invalidation | `style`+`active_style_sheets`+`image_sources`, `layout` if geometry |
| page.rs:1240 `DragTargetStateChanged`, drag_image.rs:119 | `InvalidateStylePreservingGeometry` | DragController sets drag-over state on Element (`:-webkit-drag`) -> SetNeedsStyleRecalc | DOM setter for drag state | `style` |
| page.rs:6373 `UpdateCaret` (6570-6585) | `LayoutMutation::SelectionPaint`, `document.InvalidatePaint()`, `editing_paint_dirty`, flags | FrameCaret / LayoutSelection::SetHasPendingSelection -> SetShouldDoFullPaintInvalidation | interaction editing owner marks Layout selection paint itself | `paint` |
| `FrameSelection::UpdateAppearance` | Marks LayoutSelection pending and schedules a visual update | FrameSelection → FrameCaret and LayoutSelection | Interaction updates the selection owners directly and asks the frame scheduler for a visual update | `visual_update` |
| local_frame_focus.rs:488, 529 | `page.dirty` / `MarkNavigationDirty` on focus change | FocusController::SetFocusedElement | Document focus setter | `visual_update` (style via setter) |
| opening.rs:161 focus effect emitter | `dirty` for custom-scrollbar active-state | FocusController::FocusedFrameChanged -> scrollbar invalidation | Layout scrollbar owner marks paint | `visual_update` |
| select_control_host.rs:170 | `LayoutMutation::FormControl(SetInputModifiedStyleOutsideStyleRecalc)`, `dirty`, `scroll_only=false` | LayoutObject::SetModifiedStyleOutsideStyleRecalc | Layout method returns invalidation | `paint` |
| `SelectionEditor::SetContainsSelectionFocus` | `LayoutMutation::Selection(InvalidateTextOverflowLayoutForNode)` | SelectionEditor posted task → SetNeedsLayout | The Document runner delivers the task to Interaction. Layout resolves the block and returns the invalidation to LocalFrame. | `layout` |

### (B4) Resources

All producers are `document_resources` (`DocumentResourceFetcherClient::
ApplyResourceMutation`, resource_fetcher.rs:34), implemented four times in
page.rs (8468 LayoutFontResourceClient, 8486 ResourceClient, 8528
ScopedResourceClient, 8563 JavaScriptResourceClient) all forwarding to
`PageState::ApplyResourceMutation`, and once more for child frames in
local_frame_navigation.rs:1214 `FrameResourceClient`, a second copy of the
same owner work with different (partly missing) invalidation. Both copies
collapse into the owner methods below; the client trait keeps only event
dispatch.

Status (R1 B4): done. `ResourceMutation` and its payload types are gone from
`page_mutation`. `DocumentResourceFetcher` calls the owners itself
(`dom::image_resource::{ImageNotifyFinished, ImageNotifyFailed,
UpdateImageFrame, ImageSizeChanged, SetCurrentVideoFrame}`,
`FontEngine::FontFaceCacheChanged` + `DOM::FontsNeedUpdate`, the broken-image
catalog insert in `PrepareBrokenImageResources`) and reports to the frame's
one `DocumentResourceHost` (`PageState` for the local root,
`FrameDocumentLoader` for a child): `InvalidateLifecycle`,
`PresentVideoFrame`, `DocumentImageFrameChanged`, `DidFailResource`.
`DocumentResourceFetcherClient` keeps event dispatch plus `Host()`. The
`FontResourceReady` and font `ResourceLoadFailed` arms had no producer and
were dropped with Page's `document_fonts` copy.

| Producer | Page site (root / child) | Writes today | Blink owner / method | Target engine and typed method | Invalidation |
|---|---|---|---|---|---|
| html_image_loader.rs:773 (broken-image placeholders; `SetPlatformImageResourcePublisher` has no caller) | page.rs:4069 / navigation.rs:1216 | `constraints.PushImage`, `dirty` | ImageResourceContent::CreateLoaded for the UA broken image | resource memory cache: `ResourceFetcher` owns the image list Layout reads (`AddImageResource`) | `visual_update` |
| resource_fetcher.rs:608 image finished | page.rs:4073 / navigation.rs:1219 | `dom::image_resource::AddImageResourceWithContent` (DOM + `constraints`), `InvalidateLayoutOutput`, `styles_resolved=false`, flags | ImageResourceContent::UpdateImage -> NotifyObservers -> ImageLoader::ImageNotifyFinished, LayoutImage::ImageChanged, StyleFetchedImage clients | `DOMImageResourceContent::ImageNotifyFinished` (dom) updating its observers; the cache insert moves with the cache owner | `style`, `layout` |
| resource_fetcher.rs:1575 video frame | page.rs:4090 / navigation.rs:1333 (panics) | validation, `Document::SetVideoFrameMetadata`, `PublishVideoFrame` (compositor surface), `paint_engine.SetForeignLayer`, `video_frame_resources`, `constraints` image upsert, flags | HTMLVideoElement / WebMediaPlayer::Repaint -> VideoFrameCompositor; LayoutVideo::IntrinsicSizeChanged | `dom` `HTMLVideoElement::SetCurrentFrame` (metadata, returns geometry change); Paint `SetForeignLayer` stays a Page route to the compositor publication | `paint_resources`, `layout` if geometry changed |
| resource_fetcher.rs:1995, 2047 document-image frame | page.rs:4175 / navigation.rs:1277 | mutates the `PaintImage` in `constraints` (revision, metadata, container variant), `ImageResourceContent.SetImageSnapshot`, pushes `PaintMutation::ImageChanged`, flags; root skips `InvalidatePaintBatch` (page.rs:3884) | SVGImage animation frame -> ImageResourceContent::UpdateImage -> ImageChanged | `DOMImageResourceContent::UpdateImageFrame` (dom) owns snapshot+revision; Paint's `PaintMutation::ImageChanged` is the Paint-boundary `Apply` | `paint_resources` |
| resource_fetcher.rs:2005, 2063 document-image intrinsic size | page.rs:4221 / navigation.rs:1307 | `constraints` image size/revision, `Document::UpdateImageResourceIntrinsicSize`, `InvalidateLayoutOutput`, `styles_resolved=false`, `document.InvalidateLayout()` | ImageResourceContent::UpdateImage(size changed) -> LayoutImage::IntrinsicSizeChanged, StyleImage clients | same dom content owner: `ImageSizeChanged` | `style`, `layout` |
| font_face_resources.rs:606, 622 (FontFaceCache owner) | page.rs:4270 / navigation.rs:1228 | `font_engine` UpsertRule/RemoveRule, `constraints.fonts = ResolvedFaces`, `InvalidateLayoutOutput`, `styles_resolved=false`, `InvalidateLayoutGeometry` | FontFaceCache::Add/Remove -> CSSFontSelector::FontFaceInvalidated -> StyleEngine::FontsNeedUpdate | `font_engine` FontFaceCache method; style font-invalidation via StyleEngine::FontsNeedUpdate | `style`, `layout` |
| resource_fetcher.rs:2239 font ready | page.rs:4295 / navigation.rs:1248 | `document_fonts.push`, `font_engine SetFaces`, `constraints.fonts`, same flags | FontResource::NotifyFinished -> CSSFontFace::FontLoaded -> FontsNeedUpdate (style_engine.cc:1353-1383) | `font_engine` catalog `FontLoaded`; Page's `document_fonts` copy disappears | `style`, `layout` |
| resource_fetcher.rs:967, 1013, 1046, 1535, 1608 load failed | page.rs:4322 / navigation.rs:1262 | font: flags; image: `Document::SetImageResourceFailed` + flags; always `client.DidFailResource` | ResourceFetcher error -> ImageLoader::ImageNotifyFinished(error) / CSSFontFace::FontLoaded(error) | owner methods above with an error; `DidFailResource` stays a client notification | font: `style`,`layout`; image (if changed): `style`,`layout` |
| page.rs:2930 `SetHTMLImageLoaderLayoutUpdate` | Page closure | `layout.Resources().UpdateHTMLImageResource`, `InvalidateLayoutOutput` or `ScheduleVisualUpdate`, flags | ImageLoader::UpdateLayoutObject -> LayoutImageResource::SetImageResource | Layout method returns invalidation | `layout` or `visual_update` |
| canvas_2d.rs:88 `DidDraw` | Page | `paint_resources_dirty`, `dirty` | CanvasRenderingContext::DidDraw -> HTMLCanvasElement::DidDraw | canvas engine returns invalidation | `paint_resources` |
| local_frame_navigation.rs:1180 child resource delivery, 1200 DidFinishLoad, 562 `MarkNavigationDirty` | child frame | domain/page `dirty`, `scroll_only=false`, child `ScheduleVisualUpdate` | Document::ScheduleVisualUpdate on the child | child owner returns invalidation, Page merges | `paint` |

### (C2) CSSOM, viewport, scroll, animation tick

Done. The payload types live with their owners (`document_resources::
CSSOMMutation`, `document::{ViewportMutation, ScrollMutation}`,
`animation::AnimationTick`); `page_mutation` only names `PageMutation` and
re-exports them. Each Page arm is one owner call plus `ApplyInvalidation`:
`DocumentResourceFetcher::AddParsedStyleSheet` returns
`STYLE_AND_RESOURCES`; `DocumentEngine::ResizeViewport` runs
`ConstraintSpace::SetLayoutSize` (LocalFrameView::SetLayoutSizeInternal) and
the Document's LayoutViewportWasResized half; `DocumentEngine::
SetScrollOffset` / `DidCompositorScroll` own the pending scroll offsets, their
compositor ownership and the scroll event queue
(Document::EnqueueScrollEventForNode), so Page's `scroll_updates`,
`compositor_scroll_updates` and `scroll_event_targets` are gone along with the
duplicated compositor upsert in scroll.rs. `scroll_offset` now also drops the
published layout revision in `ApplyInvalidation`. The animation engine's
`RequestBeginFrame` effect merges as `ANIMATION_FRAME`. Still open (Layout
should own the offset itself, with the DOM scalar a read of it):
`ApplyNativeScrollResult`, the pointer/scrollbar rows and VisualViewport.
The rows below describe the state before C2.

| Site | Writes today | Blink owner / method | Target engine and typed method | Invalidation |
|---|---|---|---|---|
| page.rs:3056 `emit_style_sheet` -> page.rs:3978 CSSOMMutation arm | `resources.AddParsedStyleSheet`, `InvalidateStylePreservingGeometry` | Document.adoptedStyleSheets / CSSStyleSheet insert -> StyleEngine::SetNeedsActiveStyleUpdate | `cssom`/StyleEngine `AddParsedStyleSheet` returns invalidation | `style`+`active_style_sheets`+`image_sources` |
| page.rs:3070 `invalidate_style` | `InvalidateStylePreservingGeometry` | CSSStyleSheet::DidMutate -> StyleEngine | same | same |
| page.rs:6011 `ResizeViewport` -> 6073 ViewportMutation -> 3987 arm | `constraints.device_pixel_ratio/layout_zoom_factor/available_size/viewport`, font-engine DSF, `InvalidateLayoutGeometry`, `InvalidateLayoutOutput`, style + VIEWPORT resources | WebFrameWidgetImpl::SetVisualProperties -> LocalFrameView::SetLayoutSize / Resize -> Document::MediaQueryAffectingValueChanged | `layout` LocalFrameView-owned `SetLayoutSize`/`SetDeviceScaleFactor`; media-query evaluation in Style. Boundary `Apply(ViewportMutation)` stays as the external input | `layout`, `style`, `image_sources` if changed |
| page.rs:5282 `SetPreferredColorScheme`, 5303 `SetForcedColors` | `constraints.preferred_color_scheme`, `layout.Resources().NotifyDocumentImageEnvironmentChanged`, `InvalidateStyle` | Page::SetMediaFeatureOverride -> Document::ColorSchemeChanged / MediaQueryAffectingValueChanged | Style media-value setters | `style`, `layout` |
| page.rs:5154-5310 `SetBaseBackgroundColor`, `SetRegionCaptureCropId`, `SetTrackedElementSubRect`, `ClearTrackedElementSubRect`, `RecoverRetainedRaster` | `document.InvalidatePaint` or DOM setters, `paint_resources_dirty`, flags, `InvalidatePreparedArtifact` | LocalFrameView::SetBaseBackgroundColor; Element::SetRegionCaptureCropId | owner setters return invalidation | `paint` (+`paint_resources`) |
| page.rs:5249 `SetSystemFontProvider`, 5265 `SystemFontsChanged` | `system_fonts` + `constraints`, `InvalidateLayoutOutput`, `InvalidateLayoutGeometry` | FontCache::Invalidate -> Page::AllVisitedStateChanged / FontsNeedUpdate | `font_engine` methods | `layout` |
| page.rs:3028 `write_scroll` (Element.scrollTop), local_frame_scroll.rs:242/352 `ApplyScroll` (ScrollEffect::SetOffset), scroll.rs:628 `ApplyCompositorScrollDelta`, -> page.rs:4021 ScrollMutation arm | `document.ApplyScrollOffset` (DOM scalar), `InvalidateLayoutOutput`, `scroll_updates` queue, `scroll_event_targets`, `compositor_scroll_updates=false`, scroll-only flags | ScrollableArea::SetScrollOffset -> PaintLayerScrollableArea::UpdateScrollOffset (offset, paint properties, EnqueueScrollEvent) | Layout `ScrollableArea::SetScrollOffset(offset, ScrollType)` owns the offset, pending property update and scroll-event target; the DOM scalar becomes a read of it. Boundary `Apply(ScrollMutation)` only for compositor deltas | `scroll_offset` |
| scroll.rs:250 `ApplyCompositorScrollOffset` (293) | `layout.ScrollMut().DidCompositorScroll`, then `PageMutation::ScrollMutation`, then duplicates the `scroll_updates` upsert, `compositor_scroll_updates=true`, flags | ScrollableArea::DidCompositorScroll | same Layout owner; delete the duplicated queue upsert | `scroll_offset` |
| page.rs:2251 `ApplyNativeScrollResult` | `document.ApplyScrollOffset` per offset, `scroll_event_targets`, `InvalidatePaint`, `dirty` | ScrollRectToVisible -> ScrollableArea::SetScrollOffset | same Layout owner | `scroll_offset` (`paint` today) |
| pointer_scroll_controls.rs:21, 179, 199, 246, 250, 504 | Layout pointer/scrollbar mutations, `InvalidatePaintForNode`, `dirty` | ScrollbarTheme / ScrollAnimatorMac timers -> Scrollbar::SetNeedsPaintInvalidation | Layout scrollbar owner returns invalidation | `visual_update` |
| local_frame_scroll.rs:142 blocking-wheel invalidation | `blocking_wheel_registry_dirty`, `InvalidatePaint`, flags | EventHandlerRegistry::DidAdd/RemoveEventHandler -> ScrollingCoordinator | Layout event-registry owner | `paint` |
| scroll.rs:405 ViewportScaleChanged, page_scale.rs:89 | `web_view_zoom`, `SyncVisualViewportPaintState`, `dirty` | VisualViewport::SetScaleAndLocation -> SetNeedsPaintPropertyUpdate | VisualViewport owner (Page-held `web_view_zoom` stays until it has an engine) | `scroll_offset` |
| page.rs:4060 AnimationTick arm, layout_output_tests.rs:99/198, tests local_svg_masks.rs:545, svg_clip_resource_lifecycle.rs:226 | `ApplyAnimationMutation(Tick)` -> `ApplyAnimationOutput` (2546): document style batches through `DocumentEngine::ApplyAnimationMutation`, Paint `ApplyAnimationMutation`, `animation_begin_frame_requested` | DocumentAnimations::UpdateAnimationTimingForAnimationFrame -> Element::SetNeedsAnimationStyleRecalc | `animation` engine boundary `Apply(AnimationTick)`; DOM/Paint calls stay its outputs routed by Page | `style` (STYLE_ONLY), `animation_frame` |
| page.rs:3881 `InvalidatePaintBatch` before every non-animation mutation | `AnimationMutation::InvalidatePaintBatch` | n/a (Rechrom animation paint batch proof) | C4: one `PageState::EndAnimationPaintBatch`, called where an input arrives | n/a |

### (C4) Page is a router; `page_mutation` deleted

Done. `crates/page_mutation`, `PageState::ApplyMutation`,
`PageScripts::ApplyMutation` and the public `Page::Apply(PageMutation)` are
gone. Each former arm is a typed `PageState` entry that calls its owner and
merges the returned invalidation: `ApplyDOMMutationWithoutScript`,
`SetUserInteractionState`, `AddParsedStyleSheet` (CSSOM `emit_style_sheet`),
`ResizeLayoutViewport`, `SetScrollOffset` (Element.scrollTop writes,
`LocalFrameScrollOwner::ApplyScroll`, compositor scroll deltas) and
`TickAnimations`. Public entries named after what they do replace
`Page::Apply`: `ApplyDOMMutation` (script turn when a runtime exists;
`kParseDocument` goes to `ParseDocumentSource`), `SetUserInteractionState`,
`AddParsedStyleSheet`, `SetScrollOffset`, `TickAnimations`, with
`ResizeViewport` calling `ResizeLayoutViewport`; each ends with
`FinishInputTask` (custom-element backup reactions, queued tasks,
`UpdateFrameIfNeeded`).

`LocalFrame::EndAnimationPaintBatch` revokes the assumption that only
animation samples changed in the current frame. Both scripted and host DOM
changes do this in `DOMWindowFrame::ApplyDOMMutation`. This keeps ordinary
paint invalidations in the same frame as deferred opacity and transform
updates. Blink walks dirty objects before executing pending property
updates (`pre_paint_tree_walk.cc:106-109`). Rechrom can skip that walk only
while the animation batch accounts for all pending changes.

Still open: `Page::ResizeViewport` writes `constraints.device_pixel_ratio` /
`layout_zoom_factor` and the font engine's device scale itself (should be a
LocalFrameView-owned `SetDeviceScaleFactor`); `SetUserInteractionState` still
forwards the focused node to the bindings; and the remaining rows of the B3
and C2 tables (parser, drag, caret, selection, layout tasks, native scroll
results, scrollbar/pointer invalidation, VisualViewport).

### What remains in Page

- External-input routing: navigation/loader, host input, viewport/DSF,
  BeginFrame, compositor effects (`ApplyCompositorWheelEffects`), resource
  completions -> the owning engine's boundary `Apply`, script tasks.
- Merging each returned `LifecycleInvalidation` into `dirty` /
  `styles_resolved` / layout revision / `scroll_only` /
  `paint_resources_dirty` and requesting the BeginFrame; the lifecycle
  itself (`UpdateFrameIfNeededInternal`, `ResolveStyles`,
  `LayoutWithContainerQueries`, `EnsureLayoutOutput`, PrePaint/Paint,
  `PublishPaintResources`, `PushPaintArtifactAfterLifecycle`), including
  its internal re-dirtying: page.rs:3627 (SVG resource changes), 3777
  (container queries), 3872, 7203 (ResizeObserver loop limit), 7788 /
  7935 / 8113 / 8340 (clearing), begin_frame.rs:92, 349 (stale presented
  frame), local_frame_intersection.rs:127, 579 and navigation_api.rs:1646
  (ScheduleAnimation requests), local_frame.rs:1079, 1331, 1403 (frame
  attach/detach).
- Cross-engine routes Chromium also performs outside the owners: video
  surface publication (`PublishVideoFrame`), `DidFailResource` /
  `DidDispatchClick` client notifications, posting compositor tasks.
- Removed from Page: every `constraints.*` write for images/fonts, the
  interaction-state arm and its interaction_services.rs copy, the child
  `FrameResourceClient` copy, the `scroll_updates` queue upserts, the
  `document_fonts` and `video_frame_resources` copies, and the
  `page_mutation` crate with `Page::Apply`.
