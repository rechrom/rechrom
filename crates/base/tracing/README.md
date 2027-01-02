# browser_tracing

Engines report work at its source. The host starts and stops a process-wide
recording and can export a snapshot for inspection.

```rust
use browser_tracing::{self as trace, timeline};

fn dispatch() {
    let mut event = trace::span(timeline::TIMELINE, "EventDispatch");
    if event.is_recording() {
        event.set_data_string("type", "wheel");
    }
    trace::instant("input", "listener", &[("order", 1.0)]);
}

let id = trace::start(Default::default()).unwrap();
dispatch();
trace::stop_recording(id).unwrap();
let data = trace::snapshot(Some(id)).unwrap();
assert_eq!(data.instants[0].parent_id, data.spans[0].id);
```

## Engine probes

For numeric spans and instant events use [trace_event](../trace_event/src/lib.rs).
It depends only on the standard library. Pass the browser's
`Some(Rc::new(browser_tracing::TracingProvider))` to `StyleEngine::new` to
record the existing Style probes. The provider delegates to the recorder
installed by `start`. The standalone engine can pass `None`, even if another
document on the same thread is being traced. Calls outside an engine scope
such as DOM scheduling and GC use the process provider installed at start.

A custom provider can count calls without opening a span. For example,
the following instance observes resolver calls without a browser recorder.

```rust
use std::cell::Cell;
use trace_event::{ITracingProvider, Recording};

#[derive(Default)]
struct ResolverCalls(Cell<u64>);

impl ITracingProvider for ResolverCalls {
    fn begin(&self, _: &'static str, name: &'static str) -> Option<Recording> {
        if name == "StyleResolver.ResolveStyle" {
            self.0.set(self.0.get() + 1);
        }
        None
    }
}
```

To collect timing and fields, return a `Recording` with a shared writer.
`ISpanWriter::finish` receives the numeric event when its scope closes.
The browser records the thread, frame context and category on entry.
It borrows that original metadata when pairing the start and end for export.

## Lifetime

- The first `start` installs the internal `IRecordingEngine` before publishing
  the recording ID. The process keeps this implementation across sessions.
  Producers can link without the recording backend when no control or profiling
  path reaches it. Caller APIs and probe locations stay the same.
- Each participating thread shares a writer across its spans for one session.
  A span holds that writer until it ends. An old span cannot reset the parent
  on a new writer. Stopping waits for writes in progress, and snapshots mark
  unmatched begins as incomplete.
- Argument callbacks run only after admission. The writer consumes borrowed
  strings synchronously. `Span::set_data_string` replaces the payload with
  a single string field under `args.data`. The writer saves the key and
  owned string and builds that object only when a snapshot reads the event.
  Use `timeline::span` or `Span::set_args` for arbitrary JSON objects. These
  callbacks run immediately and are never replayed by the collector.
- A begin record has no arguments. Its matching end moves the final payload
  through the thread channel to the archive. Snapshots borrow that payload
  through `IEventPayload` and own the exported values. Only end records
  carry a thread CPU duration. Context scopes and structural diagnostics
  also work without an active recording.
- Use `stop_recording(id)` when the caller owns a specific session. A late stop
  from an earlier session cannot stop a new one.

Run `cargo test -p browser_tracing --all-features --lib -- --test-threads=1`
to check session changes, category filters, concurrent snapshots, bounded
buffers and diagnostic scopes.
