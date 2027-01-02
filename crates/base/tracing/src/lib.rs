//! Engine-independent, opt-in wall-clock tracing. Collection never calls Page.
#[cfg(feature = "allocation_diagnostics")]
pub mod allocation;
pub mod diagnostics;
pub use trace_event::profile_input;
use trace_event::EventData;
pub use recording::TracingProvider;
pub mod metrics;
#[cfg(feature = "reports")]
mod performance;
#[cfg(feature = "reports")]
mod smoothness;
#[cfg(feature = "reports")]
pub use performance::analyze_snapshot;
#[cfg(feature = "reports")]
pub use smoothness::analyze as analyze_smoothness;
pub mod timeline;
pub mod js_profile;
mod recording;
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    rc::Rc,
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::Instant,
};

/// Tasks belonging to the recording UI should not record themselves.
pub const UNTRACED_TARGET: u64 = u64::MAX;

/// Trace events and frame metadata share a process key. Each Wasm instance
/// owns one isolated recording and WASI has no operating system PID.
pub fn trace_process_id() -> u32 {
    #[cfg(target_arch = "wasm32")]
    { 1 }
    #[cfg(not(target_arch = "wasm32"))]
    { std::process::id() }
}

static ACTIVE: AtomicU64 = AtomicU64::new(0);
static IDS: AtomicU64 = AtomicU64::new(1);
static THREADS: AtomicU64 = AtomicU64::new(1);
static ORIGIN: OnceLock<Instant> = OnceLock::new();
fn origin() -> Instant {
    *ORIGIN.get_or_init(Instant::now)
}
pub fn instant_id(t: Instant) -> u64 {
    let o = origin();
    if let Some(d) = t.checked_duration_since(o) {
        (d.as_nanos().min(((1u64 << 63) - 2) as u128) as u64).saturating_add(1)
    } else {
        (1u64 << 63)
            | (o.duration_since(t)
                .as_nanos()
                .min(((1u64 << 63) - 1) as u128) as u64)
    }
}
pub fn next_id() -> u64 {
    IDS.fetch_add(1, Ordering::Relaxed)
}
/// One relaxed load. Every producer entry point returns here, before reading
/// a clock, allocating or formatting, while no recording is active (the
/// TRACE_EVENT category-enabled check, base/trace_event/trace_event.h).
#[inline(always)]
pub fn enabled() -> bool {
    ACTIVE.load(Ordering::Relaxed) != 0
}
/// A producer may retain this ID to keep asynchronous completions associated
/// with the recording in which their request was observed.
pub fn active_recording_id() -> u64 {
    ACTIVE.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
pub struct Context {
    pub target_id: u64,
    #[serde(default)]
    pub source_id: u64,
    pub frame_id: u64,
    pub input_id: u64,
    pub task_id: u64,
}
// Context propagation and durable diagnostics also work in a program
// that never starts a recording. Only a recorder needs the thread buffer.
thread_local! {
    static CONTEXT: Cell<Context> = Cell::new(Context::default());
}
pub fn context() -> Context {
    CONTEXT.get()
}
pub struct ScopeGuard(Context, std::marker::PhantomData<std::rc::Rc<()>>);
pub fn scope(mut c: Context) -> ScopeGuard {
    CONTEXT.with(|slot| {
        let old = slot.get();
        if c.target_id == 0 {
            c.target_id = old.target_id;
        }
        if c.source_id == 0 {
            c.source_id = old.source_id;
        }
        if c.frame_id == 0 {
            c.frame_id = old.frame_id;
        }
        if c.input_id == 0 {
            c.input_id = old.input_id;
        }
        if c.task_id == 0 {
            c.task_id = old.task_id;
        }
        slot.set(c);
        ScopeGuard(old, std::marker::PhantomData)
    })
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        CONTEXT.set(self.0);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct StartOptions {
    pub max_events: usize,
    pub target_id: u64,
    /// Category names or trailing-wildcard prefixes. Empty filters preserve full recording.
    /// Filtering happens on the producer, before allocating or copying events.
    pub included_categories: Vec<String>,
    pub excluded_categories: Vec<String>,
}
impl Default for StartOptions {
    fn default() -> Self {
        Self {
            max_events: 100_000,
            target_id: 0,
            included_categories: Vec::new(),
            excluded_categories: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Target {
    pub id: u64,
    pub title: String,
    pub url: String,
}
#[derive(Default)]
struct Service {
    recordings: VecDeque<Arc<Recording>>,
    targets: BTreeMap<u64, Target>,
}
fn service() -> &'static Mutex<Service> {
    static S: OnceLock<Mutex<Service>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Service::default()))
}
pub fn register_target(id: u64, title: &str, url: &str) {
    origin();
    service().lock().unwrap().targets.insert(
        id,
        Target {
            id,
            title: title.into(),
            url: url.into(),
        },
    );
}
struct Recording {
    id: u64,
    start: Instant,
    end: Mutex<Option<Instant>>,
    options: StartOptions,
    writers: AtomicUsize,
    count: AtomicUsize,
    dropped: AtomicU64,
    buffers: Mutex<Vec<Arc<ThreadBuffer>>>,
    archive: Mutex<Vec<Event>>,
}
pub fn start(mut options: StartOptions) -> Result<u64, String> {
    let _allocation = diagnostics::AllocationScope::trace();
    let mut s = service().lock().unwrap();
    if enabled() {
        return Err("A recording is already active".into());
    }
    origin();
    options.max_events = options.max_events.clamp(1024, 500_000);
    let id = IDS.fetch_add(1, Ordering::Relaxed);
    let r = Arc::new(Recording {
        id,
        start: Instant::now(),
        end: Mutex::new(None),
        options,
        writers: AtomicUsize::new(0),
        count: AtomicUsize::new(0),
        dropped: AtomicU64::new(0),
        buffers: Mutex::new(Vec::new()),
        archive: Mutex::new(Vec::new()),
    });
    while s.recordings.len() >= 3 {
        s.recordings.pop_front();
    }
    js_profile::configure(&r.options.included_categories);
    s.recordings.push_back(r);
    // Publish the process-wide producer interface before enabling probes.
    // Open spans keep their original thread writer across stop and restart.
    RECORDER.get_or_init(|| &recording::RecordingEngine);
    trace_event::install_process_provider(&TracingProvider);
    ACTIVE.store(id, Ordering::Release);
    Ok(id)
}
pub fn stop() -> Result<u64, String> {
    stop_recording(active_recording_id())
}

/// Check the owner and stop in one transaction. A late detach must never
/// stop another channel's recording. Wait only for individual sends, not
/// for the lifetime of open spans.
pub fn stop_recording(id: u64) -> Result<u64, String> {
    let s = service().lock().unwrap();
    let r = s.recordings.iter().find(|r| r.id == id).ok_or("No active recording")?;
    ACTIVE.compare_exchange(id, 0, Ordering::SeqCst, Ordering::Relaxed)
        .map_err(|_| "Recording is no longer active")?;
    js_profile::configure(&[]);
    let end = Instant::now();
    while r.writers.load(Ordering::SeqCst) != 0 {
        std::thread::yield_now();
    }
    *r.end.lock().unwrap() = Some(end);
    Ok(id)
}

/// Map CDP's requested buffer to the collector's bounded fixed-size slots.
/// Out-of-line text and the exported JSON are not part of this estimate.
pub fn event_capacity(kb: u64) -> usize {
    (kb.saturating_mul(1024) / std::mem::size_of::<Event>() as u64).clamp(1024,500_000) as usize
}
pub fn buffer_usage(id: u64) -> Option<(usize, usize)> {
    let service = service().lock().unwrap();
    let r = service.recordings.iter().find(|r| r.id == id)?;
    Some((r.count.load(Ordering::Relaxed), r.options.max_events))
}
pub fn status() -> serde_json::Value {
    let s = service().lock().unwrap();
    serde_json::json!({"active_recording":ACTIVE.load(Ordering::Acquire),"targets":s.targets.values().collect::<Vec<_>>(),"recordings":s.recordings.iter().map(|r|serde_json::json!({"id":r.id,"events":r.count.load(Ordering::Relaxed).min(r.options.max_events),"max_events":r.options.max_events,"target_id":r.options.target_id,"dropped_events":r.dropped.load(Ordering::Relaxed)})).collect::<Vec<_>>()})
}

// The begin already owns the origin of a span. Its end needs only the
// original ID, collected fields and payload, even across context changes.
#[derive(Clone, Copy, Default)]
struct Origin {
    thread: u64,
    category: &'static str,
    name: &'static str,
    context: Context,
}
#[derive(Clone, Copy)]
enum Kind {
    Begin(Origin),
    End { thread_cpu_ns: Option<u64> },
    Instant(Origin),
    Interval(Origin, u64),
    AsyncInterval(Origin, u64),
}
struct Event {
    data: EventData,
    at: u64,
    // The channel takes ownership. Only the recording backend knows the
    // concrete argument types and how to materialize them for a snapshot.
    payload: Option<Box<dyn recording::IEventPayload>>,
    kind: Kind,
}
fn timestamp(r: &Recording, t: Instant) -> u64 {
    t.checked_duration_since(r.start)
        .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}
// The channel is bounded by Recording.count's lifetime event allowance. A
// collector can drain/clone its archive without taking the producer's lock.
struct ThreadBuffer {
    profile: Mutex<Option<Box<js_profile::Profile>>>,
    sender: mpsc::Sender<Event>,
    receiver: Mutex<mpsc::Receiver<Event>>,
}
fn push(r: &Recording, b: &ThreadBuffer, e: Event) {
    write(r, || b.sender.send(e).is_ok());
}
fn write(r: &Recording, send: impl FnOnce() -> bool) {
    r.writers.fetch_add(1, Ordering::SeqCst);
    if ACTIVE.load(Ordering::SeqCst) != r.id {
        r.writers.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    if r.count
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < r.options.max_events).then_some(n + 1)
        })
        .is_err()
    {
        r.dropped.fetch_add(1, Ordering::Relaxed);
    } else if !send() {
        r.dropped.fetch_add(1, Ordering::Relaxed);
    }
    r.writers.fetch_sub(1, Ordering::SeqCst);
}
// Kept: trace_event.h producers can exist without a TraceLog collector.
// The first start installs the backend for all threads and later sessions.
trait IRecordingEngine: Sync {
    fn begin(&self, category: &'static str, name: &'static str) -> Option<AdmittedSpan>;
    fn frame_event(&self, name: &'static str, node: Option<u64>);
    fn emit(
        &self,
        category: &'static str,
        name: &'static str,
        at: Option<Instant>,
        end: Option<Instant>,
        fields: &[(&'static str, f64)],
        args: Option<EventArgs<'_>>,
    );
}

// The writer consumes these arguments synchronously. Only its owned
// payload crosses the recording channel.
enum EventArgs<'a> {
    Json(&'a dyn Fn() -> serde_json::Value),
    DataString(&'static str, &'a str),
    Text(&'a str),
}

type Payload = Box<dyn recording::IEventPayload>;
type AdmittedSpan = (Rc<dyn ISpanWriter>, EventData, Option<u64>);

// Kept: the browser writer also accepts structured timeline payloads.
// Numeric probes only need the base writer and retain the same Rc.
trait ISpanWriter: trace_event::ISpanWriter {
    fn capture(&self, args: EventArgs<'_>) -> Payload;
    fn finish_with_payload(&self, data: EventData, payload: Option<Payload>, cpu_start: Option<u64>);
}

static RECORDER: OnceLock<&'static dyn IRecordingEngine> = OnceLock::new();

#[inline]
fn recorder() -> Option<&'static dyn IRecordingEngine> {
    if ACTIVE.load(Ordering::Acquire) == 0 {
        return None;
    }
    RECORDER.get().copied()
}

pub struct Span {
    diagnostic: Option<diagnostics::PhaseGuard>,
    record: Option<AdmittedSpan>,
    payload: Option<Payload>,
    _same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
#[inline]
pub fn span(category: &'static str, name: &'static str) -> Span {
    Span {
        diagnostic: diagnostics::PhaseGuard::enter(category, name),
        record: recorder().and_then(|r| r.begin(category, name)),
        payload: None,
        _same_thread: std::marker::PhantomData,
    }
}
impl Span {
    /// Whether this span is being recorded; callers computing an expensive
    /// field value check this first.
    #[inline]
    pub fn is_recording(&self) -> bool {
        self.record.is_some()
    }
    #[inline]
    pub fn set_args(&mut self, write: &dyn Fn() -> serde_json::Value) {
        if let Some((writer, ..)) = &self.record {
            self.payload = Some(writer.capture(EventArgs::Json(write)));
        }
    }
    /// Replace the span's arguments with one string under Chrome's
    /// `args.data` object. The recording writer copies the value on this call.
    #[inline]
    pub fn set_data_string(&mut self, key: &'static str, value: &str) {
        if let Some((writer, ..)) = &self.record {
            self.payload = Some(writer.capture(EventArgs::DataString(key, value)));
        }
    }
    #[inline]
    pub fn set(&mut self, key: &'static str, value: f64) {
        if let Some((_, e, _)) = &mut self.record {
            e.set(key, value);
        }
    }
}
impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        if let Some((writer, event, cpu)) = self.record.take() {
            writer.finish_with_payload(event, self.payload.take(), cpu);
        }
        drop(self.diagnostic.take());
    }
}

// Opt-in diagnostic: wall-clock spans include descheduling and blocking. The
// current thread's CPU clock lets an investigator distinguish those pauses
// from work without attaching a sampling profiler. Unsupported clocks simply
// omit the field; this never substitutes CPU time for the normal duration.
fn thread_cpu_time() -> Option<u64> {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var_os("RECHROM_TRACE_THREAD_CPU").is_some()) {
        return None;
    }
    #[cfg(unix)]
    {
        let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, time.as_mut_ptr()) } != 0 {
            return None;
        }
        let time = unsafe { time.assume_init() };
        Some(
            (time.tv_sec as u64)
                .saturating_mul(1_000_000_000)
                .saturating_add(time.tv_nsec as u64),
        )
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        // base::ThreadTicks::Now on Windows (base/time/time_win.cc): the
        // thread's consumed TSC cycles, converted with the measured TSC rate.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn QueryThreadCycleTime(thread: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
        }
        static TSC_TICKS_PER_NS: OnceLock<f64> = OnceLock::new();
        let ticks_per_ns = *TSC_TICKS_PER_NS.get_or_init(|| {
            let start = Instant::now();
            let tsc_start = unsafe { core::arch::x86_64::_rdtsc() };
            while start.elapsed() < std::time::Duration::from_millis(10) {}
            let tsc_end = unsafe { core::arch::x86_64::_rdtsc() };
            (tsc_end - tsc_start) as f64 / start.elapsed().as_nanos() as f64
        });
        let mut cycles = 0u64;
        if unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } == 0 || ticks_per_ns <= 0.0
        {
            return None;
        }
        Some((cycles as f64 / ticks_per_ns) as u64)
    }
    #[cfg(not(any(unix, all(windows, target_arch = "x86_64"))))]
    None
}
#[inline]
pub fn instant(category: &'static str, name: &'static str, fields: &[(&'static str, f64)]) {
    emit(category, name, None, None, fields, None);
}
#[inline]
pub fn instant_at(
    category: &'static str,
    name: &'static str,
    at: Instant,
    fields: &[(&'static str, f64)],
) {
    emit(category, name, Some(at), None, fields, None);
}
#[inline]
pub fn interval(
    category: &'static str,
    name: &'static str,
    start: Instant,
    end: Instant,
    fields: &[(&'static str, f64)],
) {
    emit(category, name, Some(start), Some(end), fields, None);
}
/// Opt-in textual event metadata, such as a request URL. Text is copied only
/// while a recording is active; engine behavior must never depend on tracing.
pub fn instant_with_text(
    category: &'static str,
    name: &'static str,
    text: &str,
    fields: &[(&'static str, f64)],
) {
    emit(category, name, None, None, fields, Some(EventArgs::Text(text)));
}
// `at: None` reads the clock only after the recording admitted the category
// and target, so a filtered producer never touches the clock either.
#[inline]
fn emit(
    category: &'static str,
    name: &'static str,
    at: Option<Instant>,
    end: Option<Instant>,
    fields: &[(&'static str, f64)],
    args: Option<EventArgs<'_>>,
) {
    if let Some(recorder) = recorder() {
        recorder.emit(category, name, at, end, fields, args);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordedSpan {
    pub id: u64,
    pub parent_id: u64,
    pub thread_id: u64,
    pub category: String,
    pub name: String,
    pub start_ns: u64,
    pub duration_ns: u64,
    pub incomplete: bool,
    pub context: Context,
    pub fields: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub async_phase: Option<char>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u32,
    pub recording_id: u64,
    pub active: bool,
    pub duration_ns: u64,
    pub dropped_events: u64,
    pub spans: Vec<RecordedSpan>,
    pub instants: Vec<RecordedSpan>,
}
fn recorded(e: &Event, origin: &Origin, start: u64, end: u64, incomplete: bool) -> RecordedSpan {
    let mut span = RecordedSpan {
        id: e.data.id,
        parent_id: e.data.parent,
        thread_id: origin.thread,
        category: origin.category.into(),
        name: origin.name.into(),
        start_ns: start,
        duration_ns: end.saturating_sub(start),
        incomplete,
        context: origin.context,
        text: None,
        async_phase: None,
        args: None,
        fields: e.data.fields().map(|(key, value)| (key.into(), value)).collect(),
    };
    if let Kind::End { thread_cpu_ns: Some(cpu) } = e.kind {
        span.fields.insert("thread_cpu_ns".into(), cpu as f64);
    }
    if let Some(payload) = &e.payload {
        payload.write_to(&mut span);
    }
    span
}
pub fn snapshot(id: Option<u64>) -> Result<Snapshot, String> {
    let _allocation = diagnostics::AllocationScope::trace();
    let r = {
        let s = service().lock().unwrap();
        match id {
            Some(id) => s.recordings.iter().find(|r| r.id == id),
            None => s.recordings.back(),
        }
        .cloned()
        .ok_or("Recording not found")?
    };
    let stop = *r.end.lock().unwrap();
    let end = timestamp(&r, stop.unwrap_or_else(Instant::now));
    let buffers = r.buffers.lock().unwrap().clone();
    let (mut spans, mut instants) = {
        // Only collectors serialize here. Producers use independent channels.
        // Borrow archived records while pairing begins/ends: cloning every
        // full Event and moving those copies through two maps multiplies the
        // inspection peak without protecting any additional producer state.
        let mut archive = r.archive.lock().unwrap();
        for b in &buffers {
            archive.extend(b.receiver.lock().unwrap().try_iter());
        }
        let mut starts = HashMap::new();
        let mut ends = HashMap::new();
        let mut spans = Vec::new();
        let mut instants = Vec::new();
        for e in archive.iter().filter(|e| e.at <= end) {
            match &e.kind {
                Kind::Begin(origin) => {
                    starts.insert(e.data.id, (origin, e));
                }
                Kind::End { .. } => {
                    ends.insert(e.data.id, e);
                }
                Kind::Instant(origin) => instants.push(recorded(e, origin, e.at, e.at, false)),
                Kind::Interval(origin, t) => spans.push(recorded(e, origin, e.at, (*t).min(end), false)),
                Kind::AsyncInterval(origin, t) => {
                    // A completed asynchronous measurement occupies one slot.
                    // Sort both endpoints into the trace before batching.
                    let mut begin = recorded(e, origin, e.at, e.at, false);
                    begin.async_phase = Some('b');
                    let mut finish = recorded(e, origin, *t, *t, false);
                    finish.async_phase = Some('e');
                    finish.args = Some(serde_json::json!({}));
                    instants.push(begin);
                    instants.push(finish);
                }
            }
        }
        for (id, (origin, begin)) in starts {
            if let Some(finish) = ends.remove(&id) {
                spans.push(recorded(finish, origin, begin.at, finish.at.min(end), false));
            } else {
                spans.push(recorded(begin, origin, begin.at, end, true));
            }
        }
        (spans, instants)
    };
    for b in buffers {
        if let Some(profile) = b.profile.lock().unwrap().as_ref() {
            profile.append(&mut instants, end, stop.is_some());
        }
    }
    // End events whose Begin was dropped remain explicitly represented as loss.
    spans.sort_by_key(|e| (e.start_ns, e.id));
    instants.sort_by_key(|e| (e.start_ns, e.id));
    Ok(Snapshot {
        version: 1,
        recording_id: r.id,
        active: stop.is_none(),
        duration_ns: end,
        dropped_events: r.dropped.load(Ordering::Relaxed),
        spans,
        instants,
    })
}
/// Iterate once for both file export and bounded Tracing.dataCollected batches.
pub fn chrome_events(s: &Snapshot) -> impl Iterator<Item = serde_json::Value> + '_ {
    merge_events(s.spans.iter(), s.instants.iter())
}

/// Let an embedding pull bounded batches without retaining encoded copies
/// of the whole recording. Consumed spans and their arguments are dropped.
pub fn into_chrome_events(s: Snapshot) -> impl Iterator<Item = serde_json::Value> {
    merge_events(s.spans.into_iter(), s.instants.into_iter())
}

fn merge_events<E: std::borrow::Borrow<RecordedSpan>>(
    spans: impl Iterator<Item = E>,
    instants: impl Iterator<Item = E>,
) -> impl Iterator<Item = serde_json::Value> {
    // Both lists are already ordered. Merge without allocating a third list.
    let mut spans = spans.peekable();
    let mut instants = instants.peekable();
    std::iter::from_fn(move || {
        let instant = match (spans.peek(), instants.peek()) {
            (Some(a), Some(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                (b.start_ns, b.id) < (a.start_ns, a.id)
            }
            (None, _) => true,
            _ => false,
        };
        let e = if instant { instants.next()? } else { spans.next()? };
        let e = e.borrow();
        let phase = if let Some(phase) = e.async_phase { phase }
            else if !instant { 'X' } else if e.category == "__metadata" { 'M' }
            else if matches!(e.name.as_str(), "navigationStart" | "firstPaint" | "firstContentfulPaint") { 'R' }
            else if e.args.is_some() { 'I' } else { 'i' };
        let mut args = e.args.clone().unwrap_or_else(|| {
            let mut args = serde_json::to_value(&e.fields).unwrap();
            args["context"] = serde_json::to_value(e.context).unwrap();
            if let Some(text) = &e.text { args["text"] = serde_json::json!(text); }
            args
        });
        if e.args.is_none() || e.incomplete {
            args["incomplete"] = serde_json::json!(e.incomplete);
        }
        let mut event = serde_json::json!({"name":e.name,"cat":e.category,"ph":phase,
            "pid":trace_process_id(),"tid":e.thread_id,"ts":e.start_ns as f64/1000.});
        event["args"] = args;
        if e.async_phase.is_some() { event["id"] = format!("0x{:x}", e.id).into(); }
        if phase == 'i' { event["s"] = serde_json::json!("t"); }
        if !instant { event["dur"] = serde_json::json!(e.duration_ns as f64/1000.); }
        Some(event)
    })
}

pub fn chrome_trace(s: &Snapshot) -> serde_json::Value {
    let _allocation = diagnostics::AllocationScope::trace();
    let events: Vec<_> = chrome_events(s).collect();
    serde_json::json!({"traceEvents":events,"displayTimeUnit":"ms","metadata":{"recording_id":s.recording_id,"dropped_events":s.dropped_events,"clock":"monotonic wall","presentation":"present call return, not display scanout"}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_preserves_nesting_context_open_spans_and_boundaries() {
        assert!(!enabled());
        let id = start(StartOptions::default()).unwrap();
        let outer_context = scope(Context {
            target_id: 7,
            frame_id: 42,
            ..Default::default()
        });
        let mut outer = span("test", "outer");
        outer.set("tiles", 10.);
        for key in ["a", "b", "c", "d", "e", "f", "g"] {
            outer.set(key, 1.);
        }
        // A full payload must preserve the independently recorded CPU clock.
        let full = Event {
            kind: Kind::End { thread_cpu_ns: Some(1234) },
            payload: None,
            data: outer.record.as_ref().unwrap().1,
            at: 0,
        };
        assert_eq!(full.data.fields().len(), 8);
        let full = recorded(&full, &Origin::default(), full.at, full.at, false);
        assert_eq!(full.fields.len(), 9);
        assert_eq!(full.fields["tiles"], 10.);
        assert_eq!(full.fields["thread_cpu_ns"], 1234.);
        instant_with_text(
            "test",
            "request",
            "https://example.test/style.css",
            &[("request_id", 7.)],
        );
        trace_event::with_provider(Some(Rc::new(TracingProvider)), || {
            let mut nested = trace_event::span("test", "nested");
            nested.set("nodes", 3.);
            trace_event::with_provider(None, || {
                assert!(!trace_event::span("test", "disabled").is_recording());
            });
            assert!(trace_event::enabled());
            let _frame = timeline::enter(42, 7);
            trace_event::frame_event("InvalidateLayout", Some(u64::MAX));
        });
        let live = snapshot(Some(id)).unwrap();
        let open = live.spans.iter().find(|s| s.name == "outer").unwrap();
        assert!(open.incomplete);
        let child = live.spans.iter().find(|s| s.name == "nested").unwrap();
        assert_eq!(child.parent_id, open.id);
        assert_eq!(child.context.frame_id, 42);
        assert_eq!(child.fields["nodes"], 3.);
        let invalidation = live.instants.iter().find(|e| e.name == "InvalidateLayout").unwrap();
        assert_eq!(invalidation.parent_id, child.id);
        let data = &invalidation.args.as_ref().unwrap()["data"];
        assert_eq!(data["frame"], "42");
        assert_eq!(data["nodeId"], u64::MAX);
        drop(outer);
        drop(outer_context);
        assert_eq!(context().target_id, 0);
        let cross_stop = span("test", "cross-stop");
        stop().unwrap();
        drop(cross_stop);
        let done = snapshot(Some(id)).unwrap();
        assert!(!done.active);
        assert_eq!(done.dropped_events, 0);
        let request = done.instants.iter().find(|e| e.name == "request").unwrap();
        assert_eq!(
            request.text.as_deref(),
            Some("https://example.test/style.css")
        );
        assert_eq!(request.fields["request_id"], 7.);
        assert!(chrome_trace(&done)["traceEvents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["args"]["text"] == "https://example.test/style.css"));
        assert_eq!(
            done.spans
                .iter()
                .find(|s| s.name == "outer")
                .unwrap()
                .fields["tiles"],
            10.
        );
        assert!(
            done.spans
                .iter()
                .find(|s| s.name == "cross-stop")
                .unwrap()
                .incomplete
        );
        let export = chrome_trace(&done);
        assert!(export["traceEvents"].is_array());
        let _ = start(StartOptions {
            max_events: 1024,
            target_id: 8,
            ..Default::default()
        })
        .unwrap();
        {
            let _scope = scope(Context {
                target_id: 7,
                ..Default::default()
            });
            let _ = span("test", "excluded");
        }
        {
            let _scope = scope(Context {
                target_id: 8,
                ..Default::default()
            });
            for _ in 0..600 {
                let _ = span("test", "bounded");
            }
            let saturated = span("test", "saturated-fast-path");
            assert!(
                saturated.record.is_none(),
                "a full trace buffer must reject producer work before Event materialization"
            );
        }
        stop().unwrap();
        let loss = snapshot(None).unwrap();
        assert!(loss.dropped_events > 0);
        assert_eq!(loss.spans.len(), 512);
        assert!(loss.spans.iter().all(|span| !span.incomplete));
        assert!(loss.spans.iter().all(|s| s.name != "excluded"));
        // Live collectors must not lose events while copying earlier history.
        start(StartOptions {
            max_events: 20_000,
            target_id: 0,
            ..Default::default()
        })
        .unwrap();
        let ready = Arc::new(std::sync::Barrier::new(2));
        let worker_ready = ready.clone();
        let worker = std::thread::spawn(move || {
            worker_ready.wait();
            for index in 0..1000 {
                let mut s = span("test", "concurrent");
                s.set("index", index as f64);
            }
        });
        ready.wait();
        for _ in 0..8 {
            let _ = snapshot(None).unwrap();
            std::thread::yield_now();
        }
        worker.join().unwrap();
        stop().unwrap();
        let complete = snapshot(None).unwrap();
        assert_eq!(complete.dropped_events, 0);
        assert_eq!(complete.spans.len(), 1000);
        assert!(complete.spans.iter().all(|s| !s.incomplete));
        // Selection must suppress producer work, not discard events at export.
        // Excluded nesting keeps the nearest included parent and consumes no
        // event allowance, so a noisy category cannot truncate input records.
        start(StartOptions {
            max_events: 1024,
            included_categories: vec!["input".into()],
            ..Default::default()
        })
        .unwrap();
        {
            let _outer = span("input", "selected-outer");
            let excluded = span("style", "excluded-parent");
            assert!(excluded.record.is_none());
            let _inner = span("input", "selected-inner");
            instant_with_text("style", "excluded-text", "payload", &[]);
            for _ in 0..2000 {
                let _ = span("style", "excluded-noise");
                instant("style", "excluded-instant", &[]);
            }
        }
        instant("input", "selected-instant", &[]);
        let at = Instant::now();
        interval("input", "selected-interval", at, Instant::now(), &[]);
        stop().unwrap();
        let selected = snapshot(None).unwrap();
        assert_eq!(selected.dropped_events, 0);
        assert_eq!(selected.spans.len(), 3);
        assert_eq!(selected.instants.len(), 1);
        let outer = selected
            .spans
            .iter()
            .find(|s| s.name == "selected-outer")
            .unwrap();
        let inner = selected
            .spans
            .iter()
            .find(|s| s.name == "selected-inner")
            .unwrap();
        assert_eq!(inner.parent_id, outer.id);
        assert!(selected
            .spans
            .iter()
            .chain(&selected.instants)
            .all(|s| s.category == "input"));

        // All cases share the process-wide recorder, including late drops.
        recording_restart_keeps_the_new_parent_and_timeline_payload();
        typed_data_survives_the_borrow_and_round_trips_through_chrome_export();
    }

    fn recording_restart_keeps_the_new_parent_and_timeline_payload() {
        let disabled = timeline::span(timeline::TIMELINE, "EventDispatch", &|| {
            panic!("inactive probes must not materialize arguments")
        });
        assert!(!disabled.is_recording());
        let previous = start(StartOptions::default()).unwrap();
        let pending = span("test", "pending");
        stop_recording(previous).unwrap();

        let current = start(StartOptions {
            included_categories: vec![timeline::TIMELINE.into()],
            ..Default::default()
        }).unwrap();
        let outer = timeline::span(timeline::TIMELINE, "EventDispatch", &|| {
            serde_json::json!({"data": {"type": "pointerdown"}})
        });
        drop(pending);
        let filtered = timeline::span("excluded", "ignored", &|| panic!("filtered arguments"));
        assert!(!filtered.is_recording());
        timeline::instant(timeline::TIMELINE, "listener", &|| {
            assert!(timeline::timestamp_seconds(Instant::now()).is_some());
            serde_json::json!({"order": 1})
        });
        drop(outer);
        stop_recording(current).unwrap();

        let done = snapshot(Some(current)).unwrap();
        assert_eq!(done.spans.len(), 1);
        assert_eq!(done.instants.len(), 1);
        let dispatch = &done.spans[0];
        assert_eq!(dispatch.parent_id, 0);
        assert_eq!(dispatch.name, "EventDispatch");
        assert_eq!(dispatch.args.as_ref().unwrap()["data"]["type"], "pointerdown");
        assert_eq!(done.instants[0].parent_id, dispatch.id);
        assert!(snapshot(Some(previous)).unwrap().spans[0].incomplete);
    }

    fn typed_data_survives_the_borrow_and_round_trips_through_chrome_export() {
        let session = start(StartOptions {
            included_categories: vec![timeline::TIMELINE.into()],
            ..Default::default()
        }).unwrap();
        let mut event = span(timeline::TIMELINE, "EventDispatch");
        let mut name = String::from("按键\n\"x\"");
        event.set_data_string("type", &name);
        name.clear();
        let open = snapshot(Some(session)).unwrap();
        assert!(open.spans[0].incomplete);
        assert!(open.spans[0].args.is_none());
        let calls = Cell::new(0);
        {
            let mut child = span(timeline::TIMELINE, "child");
            child.set_data_string("url", "old");
            child.set_args(&|| {
                calls.set(calls.get() + 1);
                serde_json::json!({"count": 3})
            });
        }
        drop(event);
        assert_eq!(calls.get(), 1);
        let mut live = snapshot(Some(session)).unwrap();
        assert!(!live.spans[0].incomplete);
        assert_eq!(live.spans[0].args.as_ref().unwrap()["data"]["type"], "按键\n\"x\"");
        live.spans[0].args = None;
        live.spans[1].args = None;
        stop_recording(session).unwrap();

        let result = snapshot(Some(session)).unwrap();
        let exported: Vec<_> = chrome_events(&result).collect();
        assert_eq!(exported.len(), 2);
        assert_eq!(exported[0]["name"], "EventDispatch");
        assert_eq!(exported[0]["args"], serde_json::json!({"data": {"type": "按键\n\"x\""}}));
        assert_eq!(exported[1]["args"], serde_json::json!({"count": 3}));
        assert_eq!(result.spans[1].parent_id, result.spans[0].id);
        assert_eq!(calls.get(), 1);
    }
}
