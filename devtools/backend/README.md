# CDP sessions and agents

This crate owns message dispatch, subscriptions, protocol values and the
lifetime of session resources. It depends on serde, serde_json and base64.
The host chooses the target, supplies engine operations and transports the
messages. There is no listener or UI in this crate.

Keep one `Inspector` per target. Build `CDPBackend` for each connection and
pass a weak reference to the inspector. Dropping the channel or the target
ends the session and releases its recording. Callbacks run on the session
thread. A domain does not need a separate thread.

```rust
use devtools_backend::{
    CDPBackend, CdpChannel, CdpError, CdpEvent, CdpTarget,
    Inspector, InspectHandler, TargetInfo,
};
use std::sync::Arc;

fn connect(
    inspector: &Arc<Inspector>,
    page: Arc<TargetInfo>,
    inspect: InspectHandler,
    emit: impl FnMut(CdpEvent) + Send + 'static,
) -> Result<CdpChannel, CdpError> {
    let backend = CDPBackend { inspect: Some(inspect), ..CDPBackend::default() };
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

- Forward `DocumentCommand` to the page queue. Keep a
  [`DocumentAgent<NodeHandle, JsHandle>`](src/agents/document.rs) on the
  document thread. For each dispatch, lend it a page adapter implementing
  `dom::Access`, `css::Access`, `runtime::Access` and `performance::Access`.
  The agent binds node and object IDs and encodes replies. Engine handles
  stay on that thread.
- Forward DOM mutations to `mutation`. Call `complete_promises` and
  `update_metrics` after page tasks. Call `document_updated` on document
  replacement to drop old bindings and pending evaluations.
- Install a `TraceBackend` for Tracing. Supply events via `TraceOutput::write`.
  The agent batches events, tracks the recording owner and handles disconnects.
  When `inspect` is installed, handle `TraceFrameTree` before start returns.
- Feed live notifications to the target's inspector. For example, a resource
  observer can supply transfer IDs and metadata to `NetworkAgent`.

See [Rechrom's wiring](../../crates/browser/browser_app/src/devtools_host.rs),
[page adapter](../../crates/browser/browser_app/src/devtools_host/document.rs),
[script adapter](../../crates/browser/browser_app/src/devtools_host/runtime.rs)
and [tracing adapter](../../crates/browser/browser_app/src/devtools_host/tracing.rs).
