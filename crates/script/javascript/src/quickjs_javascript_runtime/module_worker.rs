// Owner-isolated compile-only actor. No JS value, realm or callback state crosses.
use crate::code_cache::{
    self, CachedScriptKind, CodeCacheEvent, CodeCacheHost, RecordCodeCacheEvent,
};
use executor::completion::{self, Receiver, Sender};
use memory_allocator::MemoryAllocator;
use quickjs::{quickjs::*, quickjs_header::*};
use std::{
    ffi::CString,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::TryRecvError,
        Arc, Mutex,
    },
};
type Wake = Arc<dyn Fn() + Send + Sync>;
pub(crate) enum Outcome {
    Compiled {
        bytes: Vec<u8>,
        metadata: JSCompiledSourceMetadata,
        /// Set when the bytecode came from the code cache rather than a
        /// compile: the owner rejects the entry if hydration fails.
        cached: Option<CodeCacheSource>,
    },
    MainFallback,
}
/// The code cache entry a script consumes or produces: the Page's
/// CodeCacheHost and the resource URL (ScriptResource's
/// CachedMetadataHandler).
#[derive(Clone)]
pub(crate) struct CodeCacheSource {
    host: Arc<dyn CodeCacheHost>,
    url: String,
}
impl CodeCacheSource {
    /// Only external http(s) scripts have a cache entry.
    pub fn ForScript(host: Option<&Arc<dyn CodeCacheHost>>, url: &str) -> Option<Self> {
        let host = host?;
        code_cache::IsCacheableScriptURL(url).then(|| Self {
            host: host.clone(),
            url: url.to_owned(),
        })
    }
    /// V8CodeCache: the engine rejected a cached entry (hydration failed);
    /// drop it so the next load compiles and produces a fresh one.
    pub fn Reject(&self) {
        RecordCodeCacheEvent(CodeCacheEvent::Rejected);
        self.host.ClearCodeCacheEntry(&self.url);
    }
}
struct Request {
    allocator: MemoryAllocator,
    metadata: MemoryAllocator,
    source: Arc<String>,
    name: String,
    stack: usize,
    module: bool,
    code_cache: Option<CodeCacheSource>,
    trace_context: browser_tracing::Context,
    cancelled: Arc<AtomicBool>,
    reply: Sender<Outcome>,
}
pub(crate) struct Worker {
    allocator: MemoryAllocator,
    metadata: MemoryAllocator,
    executor: Arc<dyn executor::Executor>,
    stopped: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Wake>>>,
}
pub(crate) struct Job {
    pub source: Arc<String>,
    pub name: String,
    receiver: Receiver<Outcome>,
    cancelled: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}
fn notify(wake: &Mutex<Option<Wake>>) {
    let callback = wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(callback) = callback {
        callback();
    }
}
impl Worker {
    pub fn with_executor(executor: Arc<dyn executor::Executor>, allocator: MemoryAllocator) -> Self {
        Self {
            metadata: allocator.child("SourceMetadata"),
            allocator,
            executor,
            stopped: Arc::new(AtomicBool::new(false)),
            wake: Default::default(),
        }
    }
    pub fn set_wake(&mut self, wake: Option<Wake>) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = wake;
    }
    pub fn begin(
        &self,
        source: &str,
        name: &str,
        stack: usize,
        code_cache: Option<CodeCacheSource>,
    ) -> Job {
        self.begin_kind(Arc::new(source.to_owned()), name, stack, true, code_cache)
    }
    pub fn begin_classic(
        &self,
        source: Arc<String>,
        name: &str,
        stack: usize,
        code_cache: Option<CodeCacheSource>,
    ) -> Job {
        self.begin_kind(source, name, stack, false, code_cache)
    }
    fn begin_kind(
        &self,
        source: Arc<String>,
        name: &str,
        stack: usize,
        module: bool,
        code_cache: Option<CodeCacheSource>,
    ) -> Job {
        let (reply, mut receiver) = completion::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let request = Request {
            allocator: self.allocator.clone(),
            metadata: self.metadata.clone(),
            source: source.clone(),
            name: name.to_owned(),
            stack,
            module,
            code_cache,
            trace_context: browser_tracing::context(),
            cancelled: cancelled.clone(),
            reply,
        };
        let stopped = self.stopped.clone();
        let wake = self.wake.clone();
        if self
            .executor
            .execute(Box::new(move || {
                if stopped.load(Ordering::Acquire) || request.cancelled.load(Ordering::Acquire) {
                    return;
                }
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                    compile(&request)
                }))
                .unwrap_or(Outcome::MainFallback);
                if !stopped.load(Ordering::Acquire)
                    && !request.cancelled.load(Ordering::Acquire)
                    && request.reply.send(outcome).is_ok()
                {
                    notify(&wake);
                }
            }))
            .is_err()
        {
            receiver = Receiver::ready(Outcome::MainFallback);
        }
        Job {
            source,
            name: name.to_owned(),
            receiver,
            cancelled,
        }
    }
}
impl Job {
    pub fn poll(&mut self) -> Option<Outcome> {
        match self.receiver.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Outcome::MainFallback),
        }
    }
}

struct Runtime {
    rt: *mut JSRuntime,
    ctx: *mut JSContext,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            if !self.ctx.is_null() {
                JS_FreeContext(self.ctx);
            }
            JS_FreeRuntime(self.rt);
        }
    }
}
struct Module {
    ctx: *mut JSContext,
    value: JSValue,
}
impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            JS_FreeValue(self.ctx, self.value);
        }
    }
}
struct Buffer {
    ctx: *mut JSContext,
    ptr: *mut u8,
}
impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            js_free(self.ctx, self.ptr.cast());
        }
    }
}
unsafe fn compile(request: &Request) -> Outcome {
    let _scope = browser_tracing::scope(request.trace_context);
    let kind = if request.module {
        CachedScriptKind::Module
    } else {
        CachedScriptKind::Classic
    };
    // V8CodeCache::GetCompileOptions / ScriptResource's cache handler: a
    // verified entry for this exact source replaces the compile. The hash
    // is computed once and keys both the consume and the produce.
    let mut cache = None;
    if let Some(source) = &request.code_cache {
        let hash = code_cache::HashSource(&request.source);
        if let Some(outcome) = consume(source, kind, &hash, request) {
            return outcome;
        }
        cache = Some((source, hash));
    }
    let outcome = compile_source(request);
    // V8CodeCache::ProduceCache after the compile: the bytecode already
    // serialized for the owner transfer is the cache payload. Produced off
    // the compile span so the entry's hashing and store are attributed apart.
    if let (Some((source, hash)), Outcome::Compiled { bytes, metadata, .. }) = (cache, &outcome) {
        produce(source, kind, &hash, metadata, bytes);
    }
    outcome
}
fn consume(
    cache: &CodeCacheSource,
    kind: CachedScriptKind,
    hash: &code_cache::SourceHash,
    request: &Request,
) -> Option<Outcome> {
    let mut trace = browser_tracing::span("javascript", "CodeCacheConsume");
    trace.set("source_bytes", request.source.len() as f64);
    trace.set("module", request.module as u8 as f64);
    let Some(data) = cache.host.FetchCachedCode(&cache.url) else {
        RecordCodeCacheEvent(CodeCacheEvent::Miss);
        trace.set("hit", 0.0);
        return None;
    };
    trace.set("entry_bytes", data.len() as f64);
    let Some(entry) = code_cache::DeserializeCachedScript(&data, kind, hash) else {
        // Another engine build, a changed script or a damaged entry: compile;
        // the produced entry replaces this one.
        RecordCodeCacheEvent(CodeCacheEvent::Rejected);
        trace.set("hit", 0.0);
        return None;
    };
    let metadata = JSCompiledSourceMetadata::FromCodeCacheIn(
        request.source.as_str().to_owned(), entry.call_sites, request.metadata.clone(),
    );
    let bytes = entry.bytecode.to_vec();
    RecordCodeCacheEvent(CodeCacheEvent::Hit { bytes: bytes.len() });
    trace.set("hit", 1.0);
    trace.set("bytecode_bytes", bytes.len() as f64);
    Some(Outcome::Compiled {
        bytes,
        metadata,
        cached: Some(cache.clone()),
    })
}
fn produce(
    cache: &CodeCacheSource,
    kind: CachedScriptKind,
    hash: &code_cache::SourceHash,
    metadata: &JSCompiledSourceMetadata,
    bytes: &[u8],
) {
    let mut trace = browser_tracing::span("javascript", "CodeCacheProduce");
    let data = code_cache::serialize_in(
        kind, hash, &metadata.CallSites(), bytes, cache.host.allocator(),
    );
    trace.set("bytecode_bytes", bytes.len() as f64);
    trace.set("entry_bytes", data.len() as f64);
    RecordCodeCacheEvent(CodeCacheEvent::Produced { bytes: data.len() });
    cache.host.DidGenerateCacheableCode(&cache.url, Arc::new(data));
}
unsafe fn compile_source(request: &Request) -> Outcome {
    // A fresh context avoids retained module names/realm records across jobs.
    let mut trace = browser_tracing::span("javascript", "BackgroundScriptCompile");
    trace.set("source_bytes", request.source.len() as f64);
    trace.set("module", request.module as u8 as f64);
    // The borrowed request outlives Runtime and JS_FreeRuntime, including
    // exceptional exits. No current-thread allocator is involved.
    let rt = if request.allocator.is_enabled() {
        JS_NewRuntime2(
            &super::adapter::heap::FUNCTIONS,
            std::ptr::from_ref(&request.allocator).cast_mut().cast(),
        )
    } else {
        JS_NewRuntime()
    };
    if rt.is_null() {
        return Outcome::MainFallback;
    }
    let mut runtime = Runtime {
        rt,
        ctx: std::ptr::null_mut(),
    };
    JS_SetMaxStackSize(rt, request.stack);
    JS_EnableExceptionMetadataIn(rt, true, request.metadata.clone());
    JS_SetExceptionMetadataStackReadPolicy(rt, true);
    JS_SetV8ErrorStack(rt, true);
    runtime.ctx = JS_NewContext(rt);
    if runtime.ctx.is_null() {
        return Outcome::MainFallback;
    }
    let ctx = runtime.ctx;
    JS_EnableRegExpCompileCache(ctx, true);
    let mut source = Vec::with_capacity_in(request.source.len() + 1, request.allocator.clone());
    source.extend_from_slice(request.source.as_bytes());
    source.push(0);
    let Ok(name) = CString::new(request.name.as_bytes()) else {
        return Outcome::MainFallback;
    };
    let module = JS_WithCompileCancellation(ctx, &request.cancelled, || {
        JS_Eval(
            ctx,
            source.as_ptr().cast(),
            request.source.len(),
            name.as_ptr(),
            JS_EVAL_FLAG_COMPILE_ONLY
                | if request.module {
                    JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_HOST_NO_RESOLVE
                } else {
                    JS_EVAL_TYPE_GLOBAL
                },
        )
    });
    if JS_IsException(module) != 0 {
        return Outcome::MainFallback;
    }
    let _module_owner = Module { ctx, value: module };
    if request.cancelled.load(Ordering::Acquire) {
        return Outcome::MainFallback;
    }
    (|| {
        let Some(metadata) = JS_ExportCompiledSourceMetadata(ctx, module) else {
            return Outcome::MainFallback;
        };
        let mut len = 0;
        let buffer = JS_WriteObject(ctx, &mut len, module, JS_WRITE_OBJ_BYTECODE);
        if buffer.is_null() {
            return Outcome::MainFallback;
        }
        let _buffer_owner = Buffer { ctx, ptr: buffer };
        let bytes = std::slice::from_raw_parts(buffer, len).to_vec();
        Outcome::Compiled {
            bytes,
            metadata,
            cached: None,
        }
    })()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Queued(Mutex<Vec<executor::Task>>);
    impl executor::Executor for Queued {
        fn execute(&self, task: executor::Task) -> std::io::Result<()> {
            self.0.lock().unwrap().push(task);
            Ok(())
        }

        fn execute_after(
            &self,
            _delay: std::time::Duration,
            task: executor::Task,
        ) -> std::io::Result<()> {
            self.execute(task)
        }
    }
    #[test]
    fn cancellation_stops_compilation_without_poisoning_the_next_script() {
        unsafe {
            let rt = JS_NewRuntime();
            assert!(!rt.is_null());
            let ctx = JS_NewContext(rt);
            let _runtime = Runtime { rt, ctx };
            assert!(!ctx.is_null());
            let source = c"function f() { return 1; }";
            let compile = || {
                JS_Eval(
                    ctx,
                    source.as_ptr(),
                    source.to_bytes().len(),
                    c"cancel.js".as_ptr(),
                    JS_EVAL_FLAG_COMPILE_ONLY | JS_EVAL_TYPE_GLOBAL,
                )
            };
            let cancelled = Arc::new(AtomicBool::new(false));
            let result = JS_WithCompileCancellation(ctx, &cancelled, || {
                cancelled.store(true, Ordering::Release);
                compile()
            });
            assert_ne!(JS_IsException(result), 0);
            JS_FreeValue(ctx, JS_GetException(ctx));
            let next = compile();
            assert_eq!(JS_IsException(next), 0);
            JS_FreeValue(ctx, next);
        }
    }

    #[test]
    fn background_module_worker_uses_injected_executor_and_discards_cancelled_jobs() {
        let executor = Arc::new(Queued::default());
        let mut worker = Worker::with_executor(executor.clone(), Default::default());
        let (send, receive) = std::sync::mpsc::channel();
        worker.set_wake(Some(Arc::new(move || {
            let _ = send.send(());
        })));
        let mut jobs: Vec<_> = (0..8)
            .map(|i| worker.begin("export const x=1;", &format!("queue-{i}.js"), 1024 * 1024, None))
            .collect();
        assert!(jobs.iter_mut().all(|job| job.poll().is_none()));
        let cancelled = jobs[1].cancelled.clone();
        jobs.remove(1);
        assert!(cancelled.load(Ordering::Acquire));
        let tasks = std::mem::take(&mut *executor.0.lock().unwrap());
        for task in tasks {
            task();
        }
        assert_eq!(receive.try_iter().count(), 7);
        for mut job in jobs {
            match job.poll() {
                Some(Outcome::Compiled { bytes, .. }) => assert!(!bytes.is_empty()),
                _ => panic!("valid injected compile did not finish"),
            }
        }
        let cancelled_owner = worker.begin("export const y=1;", "closed.js", 1024 * 1024, None);
        drop(worker);
        executor.0.lock().unwrap().pop().unwrap()();
        assert_eq!(receive.try_iter().count(), 0);
        drop(cancelled_owner);
    }
}
