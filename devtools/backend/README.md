# CDP sessions and agents

This crate owns message dispatch, subscriptions, protocol values and the
lifetime of session resources. The browser and backend share the
[inspection contract](../../crates/browser/inspection/src/lib.rs).
The host chooses the target, supplies engine operations and transports the
messages. There is no listener or UI in this crate.

## Standalone Web backend

Run these commands from the repository root to build only the backend.

```sh
rustup target add wasm32-wasip1
bash devtools/backend/build-web.sh
```

The resulting `target/web/devtools/backend.wasm` exports its own memory,
`_initialize` and `run_session`. It imports WASI and two synchronous byte
operations, `engine.request` and `engine.read`. The [adapter](src/wasm.rs)
constructs `CDPBackend` from those operations. A [private wire format](../../crates/browser/inspection/src/wire.rs)
passes typed `TargetAction` values, observations and opaque IDs. Picking
sends an enable flag because the picker belongs to the host. Build the
browser WASM and backend together when updating this contract, including
when migrating from individual input requests to `Request::Apply`.
A document task holds the live page on its owner sequence while the agent
reads or edits it. The host releases the task on completion or disconnect.
Both paths use the same [script result types](../../crates/browser/inspection/src/runtime.rs).
The WASI agent decodes each value ID into a reference-counted lease. Dropping
the last reference queues that ID for release before the document task ends.
Native agents keep local handles. The backend pulls trace
events in batches of up to 256. See [SDK packaging](../../apps/rechrom_web/README.md#on-demand-devtools)
for updating a deployed Web build.

## Native embedding

Keep one `Inspector` per target. Build a backend for each connection with
`CDPBackend::new(target)`. An application that supplies a backend factory can
call `factory().with_target(target)`. Pass a weak reference to the inspector
when attaching. Dropping the channel or the target ends the session. The
backend handles protocol dispatch and subscriptions on the session thread.

```rust
use devtools_backend::{
    CDPBackend, CdpChannel, CdpError, CdpEvent, CdpTarget,
    Inspector, Target, TargetInfo,
};
use std::sync::Arc;

fn connect(
    inspector: &Arc<Inspector>,
    page: Arc<TargetInfo>,
    target: impl Target,
    emit: impl FnMut(CdpEvent) + Send + 'static,
) -> Result<CdpChannel, CdpError> {
    let backend = CDPBackend::new(target);
    backend.attach(
        CdpTarget::Id(page.id),
        Arc::downgrade(inspector),
        move || Some(page.clone()),
        emit,
    )
}
```

For a changing target, return current metadata from the page callback and
return `None` when the target goes away. Send commands with `CdpChannel::send`.
Replies and notifications arrive as `CdpEvent::Message`.

Implement the [target contract](src/target.rs) once per embedding.
Embedders that used individual input, navigation or screenshot callback
fields should move those operations into this implementation.

- Route `TargetAction` through `apply` to the existing window queue. The
  backend resolves key, mouse and wheel names and validates native wheel
  timing as a unit. Preserve the supplied precision flag. Use `origin` for
  the embedding's URL origin rules.
- Implement `readback` with a `ScreenshotTarget` argument for the page,
  toolbar or window root. Return an owned RGBA frame. The backend encodes PNG after
  readback. The Web provider compresses the frame before crossing the WASI
  boundary and returns `Screenshot::Png` to avoid another raw pixel copy.
- Opt in to native file capture with `supports_screencast` and feed completed
  frames to `capture_frame`. The backend runs the writer.
- In `inspect`, forward `DocumentCommand` to the page queue. Keep a
  [`DocumentAgent<NodeHandle, JsHandle>`](src/agents/document.rs) on the
  document thread. For each dispatch, lend it a page adapter implementing
  `dom::Access`, `css::Access`, `runtime::Access` and `performance::Access`.
  The agent binds node and object IDs and encodes replies. Engine handles
  stay on that thread.
- Forward DOM mutations to `mutation`. Call `complete_promises` and
  `update_metrics` after page tasks. Call `document_updated` on document
  replacement to drop old bindings and pending evaluations.
- Return a `TraceBackend` from `tracing` for Tracing. Supply events via `TraceOutput::write`.
  The agent batches events, tracks the recording owner and handles disconnects.
  When `inspect` is installed, handle `TraceFrameTree` before start returns.
- Feed live notifications to the target's inspector. For example, a resource
  observer can supply transfer IDs and metadata to `NetworkAgent`.

See [Rechrom's wiring](../../crates/browser/browser_devtools/src/lib.rs),
[page adapter](../../crates/browser/browser_devtools/src/document.rs),
[script adapter](../../crates/browser/browser_devtools/src/runtime.rs)
and [tracing adapter](../../crates/browser/browser_devtools/src/tracing.rs).
