//! Numeric trace probes for engine code (base/trace_event/trace_event.h).
//! The embedding owns recording, filtering, clocks and serialization.
use std::{cell::RefCell, rc::Rc, sync::OnceLock};

// Kept: trace_event.h producer interface, impl in browser_tracing.
pub trait ITracingProvider {
    fn enabled(&self) -> bool {
        true
    }
    fn begin(&self, category: &'static str, name: &'static str) -> Option<Recording>;
    fn instant(
        &self,
        _category: &'static str,
        _name: &'static str,
        _fields: &[(&'static str, f64)],
        _text: Option<&str>,
    ) {
    }
    fn style_resolved(&self) {}
    fn frame_event(&self, _name: &'static str, _node: Option<u64>) {}
}

// Kept: scoped trace events end on the original writer across recording restarts.
pub trait ISpanWriter {
    fn finish(&self, event: EventData, cpu_start: Option<u64>);
}

pub struct Recording {
    pub writer: Rc<dyn ISpanWriter>,
    pub event: EventData,
    pub cpu_start: Option<u64>,
}

#[derive(Clone, Copy, Default)]
struct Field {
    pub key: &'static str,
    pub value: f64,
}

#[derive(Clone, Copy, Default)]
pub struct EventData {
    pub id: u64,
    pub parent: u64,
    fields: [Field; 8],
    len: usize,
}
impl EventData {
    pub fn new(id: u64, parent: u64) -> Self {
        Self {
            id,
            parent,
            ..Self::default()
        }
    }
    pub fn fields(&self) -> impl ExactSizeIterator<Item = (&'static str, f64)> + '_ {
        self.fields[..self.len].iter().map(|f| (f.key, f.value))
    }
    pub fn append(&mut self, key: &'static str, value: f64) {
        if value.is_finite() && self.len < self.fields.len() {
            self.fields[self.len] = Field { key, value };
            self.len += 1;
        }
    }
    #[inline]
    pub fn set(&mut self, key: &'static str, value: f64) {
        if !value.is_finite() {
            return;
        }
        if let Some(f) = self.fields[..self.len].iter_mut().find(|f| f.key == key) {
            f.value = value;
        } else {
            self.append(key, value);
        }
    }
}

// Standalone DOM and GC probes have no owning style pass. Only those calls
// use the process recorder. An explicit None masks it for the entire pass.
static PROCESS: OnceLock<&'static (dyn ITracingProvider + Sync)> = OnceLock::new();
pub fn install_process_provider(provider: &'static (dyn ITracingProvider + Sync)) {
    PROCESS.get_or_init(|| provider);
}

enum Source {
    Process,
    Engine(Option<Rc<dyn ITracingProvider>>),
}
thread_local! {
    static SOURCE: RefCell<Source> = const { RefCell::new(Source::Process) };
}

/// One synchronous engine call. Child algorithms share its selection. A
/// nested document restores the caller's selection even during unwinding.
pub fn with_provider<T>(provider: Option<Rc<dyn ITracingProvider>>, run: impl FnOnce() -> T) -> T {
    struct Restore(Source);
    impl Drop for Restore {
        fn drop(&mut self) {
            SOURCE.replace(std::mem::replace(&mut self.0, Source::Process));
        }
    }
    let _restore = Restore(SOURCE.replace(Source::Engine(provider)));
    run()
}

#[inline]
fn active<T: Default>(run: impl FnOnce(&dyn ITracingProvider) -> T) -> T {
    SOURCE.with(|source| {
        let current = source.borrow();
        match &*current {
            Source::Engine(None) => T::default(),
            Source::Engine(Some(provider)) => {
                let provider = provider.clone();
                drop(current);
                if provider.enabled() {
                    run(&*provider)
                } else {
                    T::default()
                }
            }
            Source::Process => {
                drop(current);
                match PROCESS.get() {
                    Some(provider) if provider.enabled() => run(*provider),
                    _ => T::default(),
                }
            }
        }
    })
}

#[inline]
pub fn enabled() -> bool {
    active(|_| true)
}

pub struct Span {
    recording: Option<Recording>,
}
#[inline]
pub fn span(category: &'static str, name: &'static str) -> Span {
    let recording = active(|provider| provider.begin(category, name));
    Span { recording }
}
impl Span {
    #[inline]
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
    #[inline]
    pub fn set(&mut self, key: &'static str, value: f64) {
        if let Some(record) = &mut self.recording {
            record.event.set(key, value);
        }
    }
}
impl Drop for Span {
    #[inline]
    fn drop(&mut self) {
        if let Some(record) = self.recording.take() {
            record.writer.finish(record.event, record.cpu_start);
        }
    }
}

#[inline]
pub fn instant(category: &'static str, name: &'static str, fields: &[(&'static str, f64)]) {
    active(|provider| provider.instant(category, name, fields, None))
}
#[inline]
pub fn instant_with_text(
    category: &'static str,
    name: &'static str,
    text: &str,
    fields: &[(&'static str, f64)],
) {
    active(|provider| provider.instant(category, name, fields, Some(text)))
}
#[inline]
pub fn style_resolved() {
    active(|provider| provider.style_resolved())
}
#[inline]
pub fn frame_event(name: &'static str, node: Option<u64>) {
    active(|provider| provider.frame_event(name, node))
}
pub fn profile_input() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BROWSER_PROFILE_INPUT").is_some())
}
