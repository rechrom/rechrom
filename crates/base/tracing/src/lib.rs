//! Engine-independent, opt-in wall-clock tracing. Collection never calls Page.
#[cfg(feature = "allocation_diagnostics")]
pub mod allocation;
pub mod diagnostics;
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
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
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
/// The `BROWSER_PROFILE_INPUT` diagnostic switch, read from the process
/// environment once instead of on every frame.
pub fn profile_input() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BROWSER_PROFILE_INPUT").is_some())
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
struct Local {
    context: Context,
    parent: u64,
    thread_id: u64,
    session: Option<Arc<Recording>>,
    buffer: Option<Arc<ThreadBuffer>>,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            context: Context::default(),
            parent: 0,
            thread_id: THREADS.fetch_add(1, Ordering::Relaxed),
            session: None,
            buffer: None,
        }
    }
}
thread_local! { static LOCAL: RefCell<Local> = RefCell::new(Local::default()); }
pub fn context() -> Context {
    LOCAL.with(|l| l.borrow().context)
}
pub struct ScopeGuard(Context, std::marker::PhantomData<std::rc::Rc<()>>);
pub fn scope(mut c: Context) -> ScopeGuard {
    LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        let old = l.context;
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
        l.context = c;
        ScopeGuard(old, std::marker::PhantomData)
    })
}
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        LOCAL.with(|l| l.borrow_mut().context = self.0);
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

#[derive(Clone, Copy, Default)]
struct Field {
    key: &'static str,
    value: f64,
}
#[derive(Clone, Copy)]
enum Kind {
    Begin,
    End,
    Instant,
    Interval(u64),
    AsyncInterval(u64),
}
#[derive(Clone)]
struct Event {
    id: u64,
    parent: u64,
    thread: u64,
    at: u64,
    category: &'static str,
    name: &'static str,
    context: Context,
    fields: [Field; 8],
    len: usize,
    // Clock metadata cannot compete with the bounded caller field slots.
    thread_cpu_ns: Option<u64>,
    // Share structured arguments between producers and the archive. Legacy
    // single-text probes use the same slot. No extra space per event.
    payload: Option<Arc<serde_json::Value>>,
    kind: Kind,
}
fn timestamp(r: &Recording, t: Instant) -> u64 {
    t.checked_duration_since(r.start)
        .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}
fn attach(category: &str) -> Option<(Arc<Recording>, Arc<ThreadBuffer>, Context, u64, u64)> {
    let id = ACTIVE.load(Ordering::Acquire);
    if id == 0 {
        return None;
    }
    LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        if l.context.target_id == UNTRACED_TARGET { return None; }
        if l.session.as_ref().map(|r| r.id) != Some(id) {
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
            l.session = Some(r);
            l.buffer = Some(b);
        }
        let r = l.session.as_ref()?;
        let include = &r.options.included_categories;
        let exclude = &r.options.excluded_categories;
        if category != "__metadata" && !(include.is_empty() && exclude.is_empty())
            && !category.split(',').any(|name| {
                let matches = |pattern: &String| pattern.strip_suffix('*')
                    .map_or(name == pattern, |prefix| name.starts_with(prefix));
                let explicit = include.iter().any(|p| p != "*" && matches(p));
                explicit || (!name.starts_with("disabled-by-default-")
                    && (include.is_empty() || include.iter().any(|p| p == "*"))
                    && !exclude.iter().any(matches))
            })
        {
            return None;
        }
        if r.options.target_id != 0 && r.options.target_id != l.context.target_id {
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
        Some((
            r.clone(),
            l.buffer.as_ref()?.clone(),
            l.context,
            l.parent,
            l.thread_id,
        ))
    })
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
pub struct Span {
    diagnostic: Option<diagnostics::PhaseGuard>,
    record: Option<(Arc<Recording>, Arc<ThreadBuffer>, Event)>,
    previous: u64,
    thread_cpu_start: Option<u64>,
    _same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
#[inline]
pub fn span(category: &'static str, name: &'static str) -> Span {
    let span = Span {
        diagnostic: diagnostics::PhaseGuard::enter(category, name),
        record: None,
        previous: 0,
        thread_cpu_start: None,
        _same_thread: std::marker::PhantomData,
    };
    if !enabled() {
        return span;
    }
    begin_span(span, category, name)
}
#[inline(never)]
fn begin_span(mut span: Span, category: &'static str, name: &'static str) -> Span {
    let _allocation = diagnostics::AllocationScope::trace();
    if let Some((r, b, c, parent, thread)) = attach(category) {
        let id = IDS.fetch_add(1, Ordering::Relaxed);
        let e = Event {
            id,
            parent,
            thread,
            at: timestamp(&r, Instant::now()),
            category,
            name,
            context: c,
            fields: [Field::default(); 8],
            len: 0,
            thread_cpu_ns: None,
            payload: None,
            kind: Kind::Begin,
        };
        push(&r, &b, e.clone());
        span.previous = parent;
        LOCAL.with(|l| l.borrow_mut().parent = id);
        span.record = Some((r, b, e));
        span.thread_cpu_start = thread_cpu_time();
    }
    span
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
        if let Some((_, _, event)) = &mut self.record {
            event.payload = Some(Arc::new(write()));
        }
    }
    #[inline]
    pub fn set(&mut self, key: &'static str, value: f64) {
        if let Some((_, _, e)) = &mut self.record {
            if !value.is_finite() {
                return;
            }
            if let Some(f) = e.fields[..e.len].iter_mut().find(|f| f.key == key) {
                f.value = value;
            } else if e.len < 8 {
                e.fields[e.len] = Field { key, value };
                e.len += 1;
            }
        }
    }
}
impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        if self.record.is_none() {
            // Not recorded: no clock read; only the diagnostic guard unwinds.
            drop(self.diagnostic.take());
            return;
        }
        self.end_recorded();
    }
}
impl Span {
    #[inline(never)]
    fn end_recorded(&mut self) {
        if let Some(start) = self.thread_cpu_start {
            if let Some(end) = thread_cpu_time() {
                if let Some((_, _, event)) = &mut self.record {
                    event.thread_cpu_ns = Some(end.saturating_sub(start));
                }
            }
        }
        let _allocation = diagnostics::AllocationScope::trace();
        if let Some((r, b, mut e)) = self.record.take() {
            LOCAL.with(|l| {
                let mut local = l.borrow_mut();
                if local.session.as_ref().is_some_and(|session| session.id == r.id) {
                    local.parent = self.previous;
                }
            });
            e.at = timestamp(&r, Instant::now());
            e.kind = Kind::End;
            push(&r, &b, e);
        }
        drop(_allocation);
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
    if !enabled() {
        return;
    }
    emit(category, name, None, None, fields, None);
}
#[inline]
pub fn instant_at(
    category: &'static str,
    name: &'static str,
    at: Instant,
    fields: &[(&'static str, f64)],
) {
    if !enabled() {
        return;
    }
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
    if !enabled() {
        return;
    }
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
    if !enabled() {
        return;
    }
    emit(category, name, None, None, fields, Some(&|| text.into()));
}
// `at: None` reads the clock only after the recording admitted the category
// and target, so a filtered producer never touches the clock either.
#[inline(never)]
fn emit(
    category: &'static str,
    name: &'static str,
    at: Option<Instant>,
    end: Option<Instant>,
    fields: &[(&'static str, f64)],
    args: Option<&dyn Fn() -> serde_json::Value>,
) {
    if !enabled() {
        return;
    }
    let _allocation = diagnostics::AllocationScope::trace();
    if let Some((r, b, c, parent, thread)) = attach(category) {
        let mut e = Event {
            id: IDS.fetch_add(1, Ordering::Relaxed),
            parent,
            thread,
            at: timestamp(&r, at.unwrap_or_else(Instant::now)),
            category,
            name,
            context: c,
            fields: [Field::default(); 8],
            len: 0,
            thread_cpu_ns: None,
            payload: args.map(|write| Arc::new(write())),
            kind: end
                .map(|t| if args.is_some() {
                    Kind::AsyncInterval(timestamp(&r, t))
                } else {
                    Kind::Interval(timestamp(&r, t))
                })
                .unwrap_or(Kind::Instant),
        };
        for &(key, value) in fields.iter().take(8) {
            if value.is_finite() {
                e.fields[e.len] = Field { key, value };
                e.len += 1;
            }
        }
        push(&r, &b, e);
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
fn recorded(e: &Event, start: u64, end: u64, incomplete: bool) -> RecordedSpan {
    RecordedSpan {
        id: e.id,
        parent_id: e.parent,
        thread_id: e.thread,
        category: e.category.into(),
        name: e.name.into(),
        start_ns: start,
        duration_ns: end.saturating_sub(start),
        incomplete,
        context: e.context,
        text: e.payload.as_deref().and_then(|v| v.as_str()).map(str::to_owned),
        async_phase: None,
        args: e.payload.as_deref().filter(|v| v.is_object()).cloned(),
        fields: e.fields[..e.len]
            .iter()
            .map(|f| (f.key.into(), f.value))
            .chain(
                e.thread_cpu_ns
                    .map(|cpu| ("thread_cpu_ns".into(), cpu as f64)),
            )
            .collect(),
    }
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
            match e.kind {
                Kind::Begin => {
                    starts.insert(e.id, e);
                }
                Kind::End => {
                    ends.insert(e.id, e);
                }
                Kind::Instant => instants.push(recorded(e, e.at, e.at, false)),
                Kind::Interval(t) => spans.push(recorded(e, e.at, t.min(end), false)),
                Kind::AsyncInterval(t) => {
                    // A completed asynchronous measurement occupies one slot.
                    // Sort both endpoints into the trace before batching.
                    let mut begin = recorded(e, e.at, e.at, false);
                    begin.async_phase = Some('b');
                    let mut finish = recorded(e, t, t, false);
                    finish.async_phase = Some('e');
                    finish.args = Some(serde_json::json!({}));
                    instants.push(begin);
                    instants.push(finish);
                }
            }
        }
        for (id, begin) in starts {
            if let Some(finish) = ends.remove(&id) {
                spans.push(recorded(finish, begin.at, finish.at.min(end), false));
            } else {
                spans.push(recorded(begin, begin.at, end, true));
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
        let mut full = outer.record.as_ref().unwrap().2.clone();
        assert_eq!(full.len, 8);
        full.thread_cpu_ns = Some(1234);
        let full = recorded(&full, full.at, full.at, false);
        assert_eq!(full.fields.len(), 9);
        assert_eq!(full.fields["tiles"], 10.);
        assert_eq!(full.fields["thread_cpu_ns"], 1234.);
        instant_with_text(
            "test",
            "request",
            "https://example.test/style.css",
            &[("request_id", 7.)],
        );
        let nested = span("test", "nested");
        drop(nested);
        let live = snapshot(Some(id)).unwrap();
        let open = live.spans.iter().find(|s| s.name == "outer").unwrap();
        assert!(open.incomplete);
        let child = live.spans.iter().find(|s| s.name == "nested").unwrap();
        assert_eq!(child.parent_id, open.id);
        assert_eq!(child.context.frame_id, 42);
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
    }
}
