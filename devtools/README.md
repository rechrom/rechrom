# Rechrom DevTools

This directory contains two independent packages.

| Package | Responsibility |
| --- | --- |
| [devtools_client](client/src/lib.rs) | Bundle HTML, CSS and JavaScript into a document. No dependencies. |
| [devtools_backend](backend/README.md) | `CDPBackend` owns the CDP attachment, session and domain agents. Each connection receives its own engine operations. |

[CDPBackend](backend/src/target.rs) binds one target per connection and
selects the available capabilities. It owns CDP dispatch, screenshot replies
and native screencasts. [BrowserWindow](../crates/browser/browser_window/src/controller/cdp.rs)
selects the active tab and supplies its existing queue. The
[tab target](../crates/browser/browser_devtools/src/lib.rs) translates
typed actions to window input, document tasks and frame reads. The desktop
`cdp` feature enables `browser_app/cdp-diagnostics` for Rechrom performance
reports. Embedders can use `browser_app/cdp` for standard Tracing alone.

Native probes stay with the engines. URLLoader and the Fetch/XHR transport
use the same transfer observer for Network and timeline events. With no
recording or subscriber, they skip allocating transfer records. Network
subscriptions share a bounded body store on their target. The last
subscription releases it. Runtime object handles are scoped to the attaching
session and the current document. Property previews skip accessors.
The [four-panel guide](../docs/devtools-panels.md) maps interactions to
engine hooks, CDP commands and events. The [trace mapping](../docs/devtools-tracing.md)
covers Performance probes and upstream references.

## Embedding

Enable `browser_app/cdp` and attach after the application has a window.
Keep the channel alive until the last event you need. Callbacks run serially
on the session thread and should forward messages to the host event loop.

```rust
use browser_app::{Application, CdpChannel, CdpError, CdpEvent, CdpTarget};

fn record(app: &Application) -> Result<CdpChannel, CdpError> {
    let cdp = app.get_cdp(CdpTarget::ActiveTab, |event| {
        if let CdpEvent::Message(json) = event {
            println!("{json}");
        }
    })?;
    cdp.send(r#"{"id":1,"method":"Tracing.start","params":{"transferMode":"ReportEvents"}}"#.into())?;
    Ok(cdp)
}
```

`send` queues a UTF-8 JSON message up to 1 MiB. The queue holds 64 messages.
Check the response with the matching `id` before exercising the page.
Send `{"id":2,"method":"Tracing.end"}` and collect the batches in
`Tracing.dataCollected` until `Tracing.tracingComplete`. Dropping the channel
requests cancellation including any recording it still owns. The collector
currently permits one recording per process. Page selection binds the active
tab at attachment. Switching tabs closes the old attachment. Browser targets
support one flattened child session for that page.

Hosts with blocking loops can receive a `CdpEndpoint` via `run_with_cdp` or
`run_headless_with_cdp`. Its `get_cdp` accepts the same arguments. No port or
UI callback is required in `Options`.

## Loading a backend

On a bound window, `Application::set_cdp_backend` selects a factory for
new connections. Each attachment gets fresh operations for its target.
Passing `None` causes new requests to return `CdpError::NotReady`.
Existing channels keep their own sessions.

The `browser_app/devtools-panel` feature includes the menu, local bridge
and mount. The desktop `devtools-ui` feature also embeds the client.

The [Web SDK](../apps/rechrom_web/README.md#on-demand-devtools) builds
the backend as an independent WASI reactor. The Web browser depends on
[the inspection contract](../crates/browser/inspection/src/lib.rs) for
engine operations, observations and the local channel. Its Cargo graph
excludes both DevTools packages. Tracing stays in the browser. The Web
host supplies `InspectionHost::new(run)` after loading the compiled module
and trusted HTML. Each session worker runs the same Rust CDP agents as
the native backend, with a separate heap and session-local object IDs.

## Browser UI messages

The toolbar's native controls script has a private `window.browserHost`
binding. Its `send` method posts a `BrowserMessage { kind, payload }` to
the owning UI sequence. Subscribe with `app.on_browser_message(|app, message| { … })`.
Use `app.send_browser_message(message)` to reach the toolbar's `on_message`
listeners. The host can install one handler per application. Registering
again replaces it. These messages never carry CDP commands or client code.

When either resource is missing, the menu and F12 both send `devtools.open`.
The payload is an opaque request ID. A deferred native host starts with
`app.set_cdp_backend(None)` on the bound window. When its assets are ready,
it calls `app.set_cdp_backend(Some(CDPBackend::default))` and
`app.set_devtools_client(html)` with trusted HTML, then replies with
`BrowserMessage { kind: "devtools.ready".into(), payload: message.payload }`.
On failure reply with `devtools.error` and the same payload to allow retry.
The toolbar reports `devtools.loading` with a string payload of `true` until
the first embedded frame, an error or cancellation, then `false`. Additional
toggles during startup are ignored. Switching tabs invalidates the request.
The [Web SDK](../apps/rechrom_web/README.md#browser-ui-messages) supplies a default handler.
The desktop build opens its embedded panel directly when both resources are available.

## Desktop features

| Feature on `rechrom_app` | Behavior |
| --- | --- |
| `--no-default-features` | No DevTools backend, panel, or listener |
| `cdp` | Local channel, browser agents and diagnostic reports |
| `devtools-ui` | Enables `cdp` and the F12 DevTools page |
| `devtools-remote` | Enables `cdp` and the desktop discovery and WebSocket transport |

The desktop CLI includes both features by default. The library defaults to
neither. F12 mounts a local HTML/CSS/JS document rendered by Rechrom outside
the tab strip. Hosts can open it directly and retain the DevTools handle
for the lifetime of the panel.

```rust
let mut tools = DevTools::new(&app)?;
tools.open()?;
tools.close();
```

The general mounting API also works without CDP. The browser document binds
`<web-contents id="sidebar" page="…">` to a PageId, independent of the
inspected tab's CDP target ID. Only the trusted tools page gets a CDP bridge.

```rust
let page = app.mount(PageOptions::new(html))?;
page.show_in("sidebar")?;
app.set_page("sidebar", None)?; // hide and keep state
drop(page);                    // release the document
```

## Adapter changes

The Rust `ConsoleSink` callback receives an optional source location after
the message arguments. `HTTPStreamEvent::Data` and `Finished` carry producer
timestamps. Completion also carries the optional encoded body length.
Resource observers forward those fields to `NetworkAgent`. Existing custom
URL stream providers can use the default `BodyProgress` when they lack a
producer timestamp.

## Agents and data sources

The mounted frontend and external clients use the same CDP messages.
The backend keeps one `Inspector` per target for shared events and one
`CDPBackend` per connection. Its `DocumentAgent` runs on the document
thread. The browser delivers typed commands over its existing page queue
and lends the agent access to DOM, CSS, JavaScript and performance data
for each operation. The backend owns protocol replies and notifications.
Engine handles stay on the page thread.

Runtime and Log replay up to 100 recent events each. DOM, Network and Page
deliver live events after enable. A slow reader can miss older events.

| Panel | Commands and events | Scope |
| --- | --- | --- |
| Elements | `DOM.getDocument`, `DOM.requestChildNodes`, `DOM.getBoxModel`, `Overlay.setInspectMode`, `Overlay.highlightNode`, `CSS.getMatchedStylesForNode`, `CSS.setStyleTexts` | Inspect the main document, highlight its content boxes and edit one top-level author rule at a time |
| Console | `Runtime.evaluate`, `Runtime.awaitPromise`, `Runtime.getProperties`, `Runtime.releaseObjectGroup`, `Runtime.consoleAPICalled`, `Runtime.exceptionThrown`, `Log.entryAdded` | Expand evaluated objects, inspect exceptions and clear messages |
| Network | `Network.enable`, `requestWillBeSent`, `responseReceived`, `dataReceived`, `loadingFinished`, `loadingFailed`, `getResponseBody`, `getRequestPostData` | Page loads, fetch and XHR. Enable before navigating to capture the document request |
| Performance | `PerformanceTimeline.enable`, `Performance.getMetrics`, `Tracing.start`, `Tracing.end`, `Tracing.dataCollected`, `Tracing.tracingComplete` | Buffered LCP and layout shifts, local INP estimate, thread and network tracks, insights and range summaries |

Use a returned element's `nodeId` for CSS queries. Replacing the document
invalidates old IDs. Same-document navigation preserves them. The panel
updates loaded branches from mutation events and refreshes unknown branches
as needed. Network and Performance use the same request IDs. Response
bodies and POST data share a bounded cache. The native HTTP transport counts
encoded body bytes before decompression. Transfer sizes exclude wire headers
and framing. Buffered responses use network EOF time. Streaming responses use
producer timestamps including decoding and backpressure, before polling
by the document thread. DNS, connect and TLS times remain unavailable on this path.

Listening is off by default. `--devtools-port 0` requests a free loopback
port. Read the actual base from `devtools-url`. Discover WebSocket URLs through
`/json/list` and `/json/version`. Each WebSocket owns a separate channel.
No remote HTML or HTTP command endpoint is served.

The Performance page selects Chromium timeline categories, including the
disabled-by-default detail and frame groups. A recording starts with a frame
tree query on the inspected document sequence. Engine probes write to
`browser_tracing` and share the existing per-thread buffers. Network probes
work during recording even without `Network.enable`. CDP also carries
thread metadata and paired EventTiming endpoints. The on-page overview
summarizes durations, instants and marks. The optional Rechrom
`PerformanceTimeline.enable` type `event` reuses ready Event Timing entries
for live interaction estimates. The standard types remain independently
selectable. The CPU overview bins recorded renderer activity by category.
Performance also requests `disabled-by-default-v8.cpu_profiler` through
`Tracing.start`. QuickJS samples live bytecode frames at interrupt polls,
up to 48 frames deep. The client joins `Profile` and `ProfileChunk` by
process and profile ID and merges the samples into Main, Call tree and
Bottom-up. Durations are estimates. Short calls can fall between polls.
`FunctionCall` records callback metadata independently of sampling.

Support covers a CDP subset. Tracing handles JSON ReportEvents in bounded
record-until-full mode. Buffer size is estimated in event slots. Rechrom
categories, `Performance.snapshot`, `Performance.export`, diagnostics and
some command responses are project-specific. Stream transfer, complete
Chromium event payloads and full domain compatibility remain outstanding.
