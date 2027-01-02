//! Recording side of the trace probes. A thread attaches once per session.
//! Spans share that binding and never allocate an individual writer.
use super::{
    diagnostics, push, service, thread_cpu_time, timestamp, AdmittedSpan, Context, Event,
    EventArgs, EventData, IRecordingEngine, ISpanWriter, Kind, Origin, RecordedSpan, Recording,
    ThreadBuffer, ACTIVE, IDS, THREADS, UNTRACED_TARGET,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{atomic::Ordering, mpsc, Arc, Mutex},
    time::Instant,
};

/// The browser's shared recorder. Each admitted span retains its own thread
/// writer, independent of subsequent provider changes or recording restarts.
pub struct TracingProvider;

impl trace_event::ITracingProvider for TracingProvider {
    fn enabled(&self) -> bool {
        super::enabled()
    }

    fn begin(&self, category: &'static str, name: &'static str) -> Option<trace_event::Recording> {
        let (writer, event, cpu_start) = super::recorder()?.begin(category, name)?;
        Some(trace_event::Recording {
            writer,
            event,
            cpu_start,
        })
    }

    fn instant(
        &self,
        category: &'static str,
        name: &'static str,
        fields: &[(&'static str, f64)],
        text: Option<&str>,
    ) {
        super::emit(
            category,
            name,
            None,
            None,
            fields,
            text.map(EventArgs::Text),
        )
    }

    fn style_resolved(&self) {
        super::timeline::style_resolved();
    }

    fn frame_event(&self, name: &'static str, node: Option<u64>) {
        if let Some(recorder) = super::recorder() {
            recorder.frame_event(name, node);
        }
    }
}

impl trace_event::ISpanWriter for ThreadWriter {
    fn finish(&self, data: EventData, cpu_start: Option<u64>) {
        self.finish_with_payload(data, None, cpu_start);
    }
}

pub(super) struct ThreadWriter {
    pub(super) recording: Arc<Recording>,
    pub(super) buffer: Arc<ThreadBuffer>,
}

struct Local {
    parent: u64,
    thread_id: u64,
    writer: Option<Rc<ThreadWriter>>,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            parent: 0,
            thread_id: THREADS.fetch_add(1, Ordering::Relaxed),
            writer: None,
        }
    }
}
thread_local! { static LOCAL: RefCell<Local> = RefCell::new(Local::default()); }

pub(super) fn timestamp_seconds(at: Instant) -> Option<f64> {
    LOCAL.with(|local| {
        let local = local.borrow();
        let writer = local.writer.as_ref()?;
        Some(timestamp(&writer.recording, at) as f64 / 1e9)
    })
}

pub(super) fn attach(category: &str) -> Option<(Rc<ThreadWriter>, Context, u64, u64)> {
    let id = ACTIVE.load(Ordering::Acquire);
    if id == 0 {
        return None;
    }
    let context = super::context();
    LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        if context.target_id == UNTRACED_TARGET {
            return None;
        }
        if l.writer.as_ref().map(|w| w.recording.id) != Some(id) {
            let r = service()
                .lock()
                .unwrap()
                .recordings
                .iter()
                .find(|r| r.id == id)
                .cloned()?;
            let mut buffers = r.buffers.lock().unwrap();
            if buffers.len() >= 64 {
                r.dropped.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            let (sender, receiver) = mpsc::channel();
            let b = Arc::new(ThreadBuffer {
                sender,
                receiver: Mutex::new(receiver),
                profile: Mutex::new(None),
            });
            buffers.push(b.clone());
            drop(buffers);
            l.parent = 0;
            l.writer = Some(Rc::new(ThreadWriter {
                recording: r,
                buffer: b,
            }));
        }
        let writer = l.writer.as_ref()?;
        let r = &writer.recording;
        let include = &r.options.included_categories;
        let exclude = &r.options.excluded_categories;
        if category != "__metadata"
            && !(include.is_empty() && exclude.is_empty())
            && !category.split(',').any(|name| {
                let matches = |pattern: &String| {
                    pattern
                        .strip_suffix('*')
                        .map_or(name == pattern, |prefix| name.starts_with(prefix))
                };
                let explicit = include.iter().any(|p| p != "*" && matches(p));
                explicit
                    || (!name.starts_with("disabled-by-default-")
                        && (include.is_empty() || include.iter().any(|p| p == "*"))
                        && !exclude.iter().any(matches))
            })
        {
            return None;
        }
        if r.options.target_id != 0 && r.options.target_id != context.target_id {
            return None;
        }
        // cpp: base/trace_event/trace_config.h:32-34
        // cpp: base/trace_event/trace_log.cc:241-257
        // Chromium's bounded mode records until full, and a disabled producer
        // returns before materializing TraceEvent. `push` remains the atomic authority
        // for races between producers, but this advisory check is the hot-path
        // backpressure: a page with deeply nested layout (for example a large
        // grid's intrinsic contribution walks) must not keep cloning Events,
        // reading clocks and mutating the parent stack for every event that is
        // already known to be unrecordable.
        if r.count.load(Ordering::Relaxed) >= r.options.max_events {
            r.dropped.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        Some((writer.clone(), context, l.parent, l.thread_id))
    })
}

pub(super) struct RecordingEngine;

impl IRecordingEngine for RecordingEngine {
    fn frame_event(&self, name: &'static str, node: Option<u64>) {
        use super::timeline as tl;
        tl::instant(tl::DETAIL, name, &|| {
            let frame = tl::frame().id.to_string();
            match node {
                Some(id) => tl::json!({"data":{"frame":frame,"nodeId":id}}),
                None => tl::json!({"data":{"frame":frame}}),
            }
        });
    }

    fn begin(&self, category: &'static str, name: &'static str) -> Option<AdmittedSpan> {
        let _allocation = diagnostics::AllocationScope::trace();
        let (writer, context, parent, thread) = attach(category)?;
        let id = IDS.fetch_add(1, Ordering::Relaxed);
        let event = EventData::new(id, parent);
        push(
            &writer.recording,
            &writer.buffer,
            Event {
                data: event,
                at: timestamp(&writer.recording, Instant::now()),
                payload: None,
                kind: Kind::Begin(Origin {
                    thread,
                    category,
                    name,
                    context,
                }),
            },
        );
        LOCAL.with(|l| l.borrow_mut().parent = id);
        Some((writer, event, thread_cpu_time()))
    }

    fn emit(
        &self,
        category: &'static str,
        name: &'static str,
        at: Option<Instant>,
        end: Option<Instant>,
        fields: &[(&'static str, f64)],
        args: Option<EventArgs<'_>>,
    ) {
        let _allocation = diagnostics::AllocationScope::trace();
        if let Some((writer, c, parent, thread)) = attach(category) {
            let origin = Origin {
                thread,
                category,
                name,
                context: c,
            };
            let mut e = Event {
                data: EventData::new(IDS.fetch_add(1, Ordering::Relaxed), parent),
                at: timestamp(&writer.recording, at.unwrap_or_else(Instant::now)),
                kind: end
                    .map(|t| {
                        if args.is_some() {
                            Kind::AsyncInterval(origin, timestamp(&writer.recording, t))
                        } else {
                            Kind::Interval(origin, timestamp(&writer.recording, t))
                        }
                    })
                    .unwrap_or(Kind::Instant(origin)),
                payload: args.map(EventArgs::capture),
            };
            for &(key, value) in fields.iter().take(8) {
                e.data.append(key, value);
            }
            push(&writer.recording, &writer.buffer, e);
        }
    }
}

// The archive is read repeatedly. Keep the original string until export
// instead of constructing a JSON object for each event during dispatch.
pub(super) trait IEventPayload: Send {
    fn write_to(&self, span: &mut RecordedSpan);
}

struct DataString {
    key: &'static str,
    value: String,
}

impl IEventPayload for DataString {
    fn write_to(&self, span: &mut RecordedSpan) {
        span.args = Some(serde_json::json!({"data": {(self.key): self.value}}));
    }
}

impl IEventPayload for String {
    fn write_to(&self, span: &mut RecordedSpan) {
        span.text = Some(self.clone());
    }
}

impl IEventPayload for serde_json::Value {
    fn write_to(&self, span: &mut RecordedSpan) {
        if let Some(text) = self.as_str() {
            span.text = Some(text.to_owned());
        } else if self.is_object() {
            span.args = Some(self.clone());
        }
    }
}

impl EventArgs<'_> {
    fn capture(self) -> Box<dyn IEventPayload> {
        match self {
            Self::Json(write) => Box::new(write()),
            Self::DataString(key, value) => Box::new(DataString {
                key,
                value: value.to_owned(),
            }),
            Self::Text(text) => Box::new(text.to_owned()),
        }
    }
}

impl ISpanWriter for ThreadWriter {
    fn capture(&self, args: EventArgs<'_>) -> super::Payload {
        args.capture()
    }

    fn finish_with_payload(
        &self,
        data: EventData,
        payload: Option<Box<dyn IEventPayload>>,
        cpu_start: Option<u64>,
    ) {
        let thread_cpu_ns =
            cpu_start.and_then(|start| thread_cpu_time().map(|end| end.saturating_sub(start)));
        let _allocation = diagnostics::AllocationScope::trace();
        LOCAL.with(|slot| {
            let mut local = slot.borrow_mut();
            if local
                .writer
                .as_ref()
                .is_some_and(|writer| std::ptr::eq(writer.as_ref(), self))
            {
                local.parent = data.parent;
            }
        });
        push(
            &self.recording,
            &self.buffer,
            Event {
                data,
                at: timestamp(&self.recording, Instant::now()),
                kind: Kind::End { thread_cpu_ns },
                payload,
            },
        );
    }
}
