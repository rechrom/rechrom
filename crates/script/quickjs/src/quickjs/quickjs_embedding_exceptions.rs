// Optional exception diagnostics. C values, layouts, language behavior, and
// Error.stack remain untouched. Host-owned sidecars are disabled by default.
use super::*;
use memory_allocator::{AllocatedString, MemoryAllocator};


#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JSExceptionLocation {
    pub filename: String,
    pub line: usize,
    /// Zero-based UTF-16 column, as used by the browser host contract.
    pub column: usize,
    pub source_line: String,
}
pub(crate) struct DiagnosticSource {
    pub(crate) script_id: std::sync::OnceLock<u64>,
    pub(crate) text: AllocatedString,
    // Call tokens map back to the expression start. Function declarations
    // map forward to their parameter list. These are disjoint token offsets.
    pub(crate) call_sites: Mutex<DiagnosticMap<usize, usize, MemoryAllocator>>,
    pub(crate) positions: std::sync::OnceLock<DiagnosticSourceIndex>,
}
// The optional embedding diagnostics must not rescan a minified bundle for
// every caught exception. Sparse checkpoints bound a query to 255 Unicode
// scalars, while separator offsets avoid rescanning an entire source line.
// No JS-visible values, parser positions or exception semantics are changed.
#[derive(Clone, Copy)]
pub(crate) struct DiagnosticCheckpoint {
    pub(crate) offset: usize,
    pub(crate) raw_line: usize,
    pub(crate) raw_column: usize,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) line_start: usize,
    pub(crate) last_cr: bool,
}
impl DiagnosticCheckpoint {
    pub(crate) fn Advance(&mut self, offset: usize, ch: char) {
        if ch == '\n' {
            self.raw_line += 1;
            self.raw_column = 1;
        } else {
            self.raw_column += 1;
        }
        match ch {
            '\r' => {
                self.line += 1;
                self.column = 0;
                self.line_start = offset + 1;
                self.last_cr = true;
            }
            '\n' => {
                if !self.last_cr { self.line += 1; }
                self.column = 0;
                self.line_start = offset + 1;
                self.last_cr = false;
            }
            '\u{2028}' | '\u{2029}' => {
                self.line += 1;
                self.column = 0;
                self.line_start = offset + ch.len_utf8();
                self.last_cr = false;
            }
            _ => {
                self.column += ch.len_utf16();
                self.last_cr = false;
            }
        }
        self.offset = offset + ch.len_utf8();
    }
}
pub(crate) struct DiagnosticSourceIndex {
    pub(crate) checkpoints: Vec<DiagnosticCheckpoint, MemoryAllocator>,
    pub(crate) separators: Vec<usize, MemoryAllocator>,
}
impl DiagnosticSourceIndex {
    fn new_in(source: &str, owner: &MemoryAllocator) -> Self {
        let mut point = DiagnosticCheckpoint { offset: 0, raw_line: 1, raw_column: 1,
            line: 1, column: 0, line_start: 0, last_cr: false };
        let mut checkpoints = Vec::with_capacity_in(1, owner.clone());
        checkpoints.push(point);
        let mut separators = Vec::new_in(owner.clone());
        for (count, (offset, ch)) in source.char_indices().enumerate() {
            if count != 0 && count % 256 == 0 { checkpoints.push(point); }
            if matches!(ch, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
                separators.push(offset);
            }
            point.Advance(offset, ch);
        }
        if checkpoints.last().unwrap().offset != source.len() { checkpoints.push(point); }
        Self { checkpoints, separators }
    }
    pub(crate) fn raw_source_offset(&self, source: &str, raw_line: i32, raw_column: i32) -> usize {
        let target = (raw_line.max(1) as usize, raw_column.max(1) as usize);
        let next = self.checkpoints.partition_point(|point| (point.raw_line, point.raw_column) <= target);
        let mut point = self.checkpoints[next.saturating_sub(1)];
        let start = point.offset;
        for (relative, ch) in source[start..].char_indices() {
            let offset = start + relative;
            if point.raw_line == target.0 && (point.raw_column >= target.1 || ch == '\n') {
                return offset;
            }
            point.Advance(offset, ch);
        }
        source.len()
    }
    pub(crate) fn point_at_offset(&self, source: &str, index: usize) -> DiagnosticCheckpoint {
        let next = self.checkpoints.partition_point(|point| point.offset <= index);
        let mut point = self.checkpoints[next.saturating_sub(1)];
        let start = point.offset;
        for (relative, ch) in source[start..index].char_indices() { point.Advance(start + relative, ch); }
        point
    }
    pub(crate) fn position_at_offset(&self, filename: String, source: &str, index: usize) -> JSExceptionLocation {
        let point = self.point_at_offset(source, index);
        let separator = self.separators.partition_point(|&offset| offset < point.line_start);
        let end = self.separators.get(separator).copied().unwrap_or(source.len());
        JSExceptionLocation { filename, line: point.line, column: point.column,
            source_line: source[point.line_start..end].to_owned() }
    }
}
impl DiagnosticSource {
    pub(crate) fn index(&self) -> &DiagnosticSourceIndex {
        self.positions.get_or_init(|| DiagnosticSourceIndex::new_in(&self.text, self.text.allocator()))
    }
    pub(crate) fn mapped_offset(&self, offset: usize) -> usize {
        self.call_sites.lock().unwrap_or_else(|e| e.into_inner())
            .get(&offset).copied().unwrap_or(offset)
    }
    pub(crate) fn raw_source_offset(&self, line: i32, column: i32) -> usize {
        self.index()
            .raw_source_offset(&self.text, line, column)
    }
    pub(crate) fn position_at_offset(&self, filename: String, index: usize) -> JSExceptionLocation {
        self.index()
            .position_at_offset(filename, &self.text, index)
    }
}
impl core::ops::Deref for DiagnosticSource {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}
// V8 MessageLocation keeps the script and position, not a copied source line.
// QuickJS bytecode may be freed before the host reads its Error message, so
// capture the raw line/column while it is alive and own only immutable Rust
// source data. Caught exceptions never materialize diagnostic text.
#[derive(Clone)]
pub(crate) struct DiagnosticLocation(pub(crate) DiagnosticArc<DiagnosticLocationData>);
pub(crate) struct DiagnosticLocationData {
    pub(crate) filename: String,
    pub(crate) raw_line: i32,
    pub(crate) raw_column: i32,
    pub(crate) source: Option<DiagnosticArc<DiagnosticSource>>,
    pub(crate) creation: bool,
}
impl DiagnosticLocation {
    pub(crate) fn new(filename: String, raw_line: i32, raw_column: i32,
        source: Option<DiagnosticArc<DiagnosticSource>>, creation: bool) -> Self
    {
        Self(DiagnosticArc::new(DiagnosticLocationData {
            filename, raw_line, raw_column, source, creation,
        }))
    }
    pub(crate) fn resolve(&self) -> JSExceptionLocation {
        let data = &self.0;
        let Some(source) = &data.source else {
            return JSExceptionLocation {
                filename: data.filename.clone(), line: data.raw_line.max(0) as usize,
                column: data.raw_column.max(1) as usize - 1, source_line: String::new(),
            };
        };
        let mut index = source.raw_source_offset(data.raw_line, data.raw_column);
        if data.creation {
            index = index.min(source.mapped_offset(index));
        }
        source.position_at_offset(data.filename.clone(), index)
    }
}

pub(crate) struct ExceptionDiagnostics {
    owner: MemoryAllocator,
    pub(crate) captured: bool,
    pub(crate) consume_creation_on_stack_read: bool,
    pub(crate) pending: Option<DiagnosticLocation>,
    pub(crate) sources: DiagnosticMap<usize, DiagnosticArc<DiagnosticSource>, MemoryAllocator>,
    pub(crate) compiling: Vec<DiagnosticArc<DiagnosticSource>>,
    pub(crate) creations: DiagnosticMap<usize, DiagnosticLocation, MemoryAllocator>,
    pub(crate) suspended: DiagnosticMap<(usize, usize), Option<DiagnosticLocation>>,
}
// The registry owns lifetime only. Runtime operations never hold its lock:
// source lookup/indexing, compilation and GC belong to each independent VM.
// Weak thread-local lookup entries do not extend metadata lifetime. A registry
// revision also invalidates cached absence and disable/re-enable/address reuse.
// State remains runtime-owned when an idle runtime moves between owner threads.
pub(crate) type RuntimeExceptionDiagnostics = DiagnosticArc<Mutex<ExceptionDiagnostics>>;
pub(crate) static EXCEPTION_DIAGNOSTICS: Mutex<DiagnosticMap<usize, RuntimeExceptionDiagnostics>> =
    Mutex::new(DiagnosticMap::new());
pub(crate) static EXCEPTION_DIAGNOSTICS_REVISION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);
pub(crate) struct ExceptionDiagnosticsLookup {
    pub(crate) runtime: usize,
    pub(crate) revision: u64,
    pub(crate) state: Option<std::sync::Weak<Mutex<ExceptionDiagnostics>>>,
}
std::thread_local! {
    static EXCEPTION_DIAGNOSTICS_LOOKUP: std::cell::RefCell<ExceptionDiagnosticsLookup> =
        const { std::cell::RefCell::new(ExceptionDiagnosticsLookup {
            runtime: 0, revision: 0, state: None,
        }) };
}
pub(crate) fn js_host_exception_diagnostics(rt: *mut JSRuntime) -> Option<RuntimeExceptionDiagnostics> {
    let revision = EXCEPTION_DIAGNOSTICS_REVISION.load(std::sync::atomic::Ordering::Acquire);
    if revision != u64::MAX {
        let cached = EXCEPTION_DIAGNOSTICS_LOOKUP.with(|slot| {
            let slot = slot.borrow();
            if slot.runtime != rt as usize || slot.revision != revision { return None; }
            match &slot.state {
                None => Some(None),
                Some(state) => state.upgrade().map(Some),
            }
        });
        if let Some(state) = cached { return state; }
    }
    let state = EXCEPTION_DIAGNOSTICS.lock().unwrap_or_else(|e| e.into_inner())
        .get(&(rt as usize)).cloned();
    EXCEPTION_DIAGNOSTICS_LOOKUP.with(|slot| {
        *slot.borrow_mut() = ExceptionDiagnosticsLookup {
            runtime: rt as usize, revision,
            state: state.as_ref().map(DiagnosticArc::downgrade),
        };
    });
    state
}
// Only owned results escape this closure. Location decoding does not execute
// JS or reenter a VM; large immutable source work is performed after cloning
// its source handle and releasing this runtime's short state access below.
pub(crate) fn with_exception_diagnostics<R>(
    rt: *mut JSRuntime,
    read: impl FnOnce(&mut ExceptionDiagnostics) -> R,
) -> Option<R> {
    let state = js_host_exception_diagnostics(rt)?;
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    Some(read(&mut state))
}

/// Opt into independent diagnostics; false discards all sidecar state. This
/// neither edits Error properties nor changes the official exception value.
pub unsafe fn JS_EnableExceptionMetadata(rt: *mut JSRuntime, enabled: bool) {
    JS_EnableExceptionMetadataIn(rt, enabled, MemoryAllocator::default());
}

/// Source metadata can outlive the compiling runtime and move into a
/// different realm. Each shared source retains its own allocation handle.
pub unsafe fn JS_EnableExceptionMetadataIn(rt: *mut JSRuntime, enabled: bool, owner: MemoryAllocator) {
    let mut states = EXCEPTION_DIAGNOSTICS.lock().unwrap_or_else(|e| e.into_inner());
    let (changed, retired) = if enabled {
        if let std::collections::btree_map::Entry::Vacant(entry) = states.entry(rt as usize) {
            entry.insert(DiagnosticArc::new(Mutex::new(ExceptionDiagnostics {
                sources: DiagnosticMap::new_in(owner.clone()),
                creations: DiagnosticMap::new_in(owner.clone()),
                captured: false,
                consume_creation_on_stack_read: false,
                pending: None,
                compiling: Vec::new(),
                suspended: DiagnosticMap::new(),
                owner,
            })));
            (true, None)
        } else { (false, None) }
    } else {
        let retired = states.remove(&(rt as usize));
        (retired.is_some(), retired)
    };
    if changed {
        // Saturation disables lookup reuse permanently instead of allowing ABA.
        let _ = EXCEPTION_DIAGNOSTICS_REVISION.fetch_update(
            std::sync::atomic::Ordering::Release, std::sync::atomic::Ordering::Relaxed,
            |revision| Some(revision.saturating_add(1)),
        );
    }
    drop(states);
    if let Some(retired) = &retired {
        let suspended = retired.lock().unwrap_or_else(|e| e.into_inner()).suspended.len();
        if suspended != 0 {
            SUSPENDED_DIAGNOSTICS.fetch_sub(suspended, std::sync::atomic::Ordering::Relaxed);
        }
    }
    // Destroy potentially large source tables outside the lifetime registry.
    drop(retired);
}
/// Choose whether reading stack consumes the separate creation-message
/// diagnostic. Default false keeps creation metadata; browser hosts may opt in
/// to the message policy of an engine that formats structured stacks lazily.
/// This never changes the returned JS stack property or its descriptor.
pub unsafe fn JS_SetExceptionMetadataStackReadPolicy(rt: *mut JSRuntime, consume: bool) {
    with_exception_diagnostics(rt, |state| state.consume_creation_on_stack_read = consume);
}
/// Read before JS_GetException, which transfers/clears the current exception.
pub unsafe fn JS_GetExceptionMetadata(ctx: *mut JSContext) -> Option<JSExceptionLocation> {
    js_host_pending_location((*ctx).rt).map(|location| location.resolve())
}
pub(crate) fn js_host_pending_location(rt: *mut JSRuntime) -> Option<DiagnosticLocation> {
    with_exception_diagnostics(rt, |state| state.pending.clone()).flatten()
}
/// Creation metadata is separate from an actual throw, for host contracts that
/// create a diagnostic message from a Promise's rejection reason.
pub unsafe fn JS_GetErrorCreationMetadata(
    ctx: *mut JSContext,
    value: JSValueConst,
) -> Option<JSExceptionLocation> {
    if JS_VALUE_GET_TAG(value) != JS_TAG_OBJECT { return None; }
    with_exception_diagnostics((*ctx).rt, |state| {
        state.creations.get(&(JS_VALUE_GET_PTR(value) as usize)).cloned()
    }).flatten().map(|location| location.resolve())
}
pub(crate) fn js_host_diagnostics_enabled(rt: *mut JSRuntime) -> bool {
    js_host_exception_diagnostics(rt).is_some()
}
pub(crate) unsafe fn js_host_exception_begin(rt: *mut JSRuntime) {
    with_exception_diagnostics(rt, |state| {
        state.pending = None;
        state.captured = false;
    });
}
pub(crate) unsafe fn js_host_exception_taken(rt: *mut JSRuntime) {
    js_host_exception_begin(rt);
}
pub(crate) unsafe fn js_host_clear_exception_diagnostics(rt: *mut JSRuntime) {
    JS_EnableExceptionMetadata(rt, false);
}
pub(crate) unsafe fn js_host_free_bytecode_diagnostics(rt: *mut JSRuntime, bytecode: *mut JSFunctionBytecode) {
    with_exception_diagnostics(rt, |state| { state.sources.remove(&(bytecode as usize)); });
}
pub(crate) unsafe fn js_host_free_object_diagnostics(rt: *mut JSRuntime, object: *mut JSObject) {
    with_exception_diagnostics(rt, |state| { state.creations.remove(&(object as usize)); });
}
// Live `suspended` entries over every runtime. Every JS frame exit frees its
// frame diagnostics; while no caught exception is suspended anywhere (the
// common case) that exit skips the registry lookup, lock and map scan.
// Errors only over-count, which keeps the original scan.
static SUSPENDED_DIAGNOSTICS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
#[inline(always)]
pub(crate) unsafe fn js_host_free_frame_diagnostics(rt: *mut JSRuntime, frame: *mut JSStackFrame) {
    if SUSPENDED_DIAGNOSTICS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    js_host_free_frame_diagnostics_slow(rt, frame);
}
#[inline(never)]
unsafe fn js_host_free_frame_diagnostics_slow(rt: *mut JSRuntime, frame: *mut JSStackFrame) {
    with_exception_diagnostics(rt, |state| {
        let before = state.suspended.len();
        state.suspended.retain(|(owner, _), _| *owner != frame as usize);
        let removed = before - state.suspended.len();
        if removed != 0 {
            SUSPENDED_DIAGNOSTICS.fetch_sub(removed, std::sync::atomic::Ordering::Relaxed);
        }
    });
}
pub(crate) struct JSHostSourceScope {
    pub(crate) runtime: *mut JSRuntime,
    pub(crate) enabled: bool,
    pub(crate) _source_positions: CompilerSourcePositionScope,
}
impl JSHostSourceScope {
    pub(crate) unsafe fn new(ctx: *mut JSContext, input: *const c_char, len: usize) -> Self {
        let source_positions = CompilerSourcePositionScope::new(input, len);
        let runtime = (*ctx).rt;
        let enabled = with_exception_diagnostics(runtime, |state| {
            state.compiling.push(DiagnosticArc::new(DiagnosticSource {
                text: AllocatedString::new_in(
                    String::from_utf8_lossy(core::slice::from_raw_parts(input.cast::<u8>(), len)).into_owned(),
                    &state.owner,
                ),
                call_sites: Mutex::new(DiagnosticMap::new_in(state.owner.clone())),
                script_id: Default::default(),
                positions: std::sync::OnceLock::new(),
            }));
        }).is_some();
        Self { runtime, enabled, _source_positions: source_positions }
    }
}
impl Drop for JSHostSourceScope {
    fn drop(&mut self) {
        if self.enabled {
            with_exception_diagnostics(self.runtime, |state| { state.compiling.pop(); });
        }
    }
}
pub(crate) unsafe fn js_host_register_evaluated_source(ctx: *mut JSContext, value: JSValueConst) {
    let runtime = (*ctx).rt;
    with_exception_diagnostics(runtime, |state| {
        let Some(source) = state.compiling.last().cloned() else {
            return;
        };
        let root = match JS_VALUE_GET_TAG(value) {
            JS_TAG_FUNCTION_BYTECODE => JS_VALUE_GET_PTR(value).cast::<JSFunctionBytecode>(),
            JS_TAG_MODULE => {
                JS_VALUE_GET_PTR((*JS_VALUE_GET_PTR(value).cast::<JSModuleDef>()).func_obj)
                    .cast::<JSFunctionBytecode>()
            }
            _ => return,
        };
        let mut pending = vec![root];
        while let Some(bytecode) = pending.pop() {
            if bytecode.is_null() {
                continue;
            }
            state.sources.insert(bytecode as usize, source.clone());
            for index in 0..(*bytecode).cpool_count as usize {
                let child = *(*bytecode).cpool.add(index);
                if JS_VALUE_GET_TAG(child) == JS_TAG_FUNCTION_BYTECODE {
                    pending.push(JS_VALUE_GET_PTR(child).cast());
                }
            }
        }
    });
}
/// Owned optional diagnostic data for trusted compile-only bytecode transfer.
/// This contains source text, source offsets and Rust position indexes only;
/// it owns no JS value, runtime/context pointer, atom, or engine callback.
#[derive(Clone)]
pub struct JSCompiledSourceMetadata {
    pub(crate) source: DiagnosticArc<DiagnosticSource>,
}
impl JSCompiledSourceMetadata {
    /// Parser offsets for calls and function declarations. The code cache persists them
    /// beside the bytecode so the original tokens need not be parsed again.
    pub fn CallSites(&self) -> Vec<(usize, usize)> {
        self.source.call_sites.lock().unwrap_or_else(|e| e.into_inner())
            .iter().map(|(&call, &start)| (call, start)).collect()
    }
    /// The metadata of bytecode read back from a code cache: the same source
    /// text the bytecode was compiled from (the cache verified its hash) and
    /// the call sites recorded at that compile. The source index is prewarmed
    /// as JS_ExportCompiledSourceMetadata does. Owns no JS value.
    pub fn FromCodeCache(text: String, call_sites: impl IntoIterator<Item = (usize, usize)>) -> Self {
        Self::FromCodeCacheIn(text, call_sites, MemoryAllocator::default())
    }

    pub fn FromCodeCacheIn(
        text: String, call_sites: impl IntoIterator<Item = (usize, usize)>, owner: MemoryAllocator,
    ) -> Self {
        let len = text.len();
        let mut sites = DiagnosticMap::new_in(owner.clone());
        sites.extend(call_sites.into_iter().filter(|&(call, start)| call <= len && start <= len));
        let source = DiagnosticArc::new(DiagnosticSource {
            text: AllocatedString::new_in(text, &owner),
            call_sites: Mutex::new(sites),
            script_id: Default::default(),
            positions: std::sync::OnceLock::new(),
        });
        source.index();
        Self { source }
    }
}
pub(crate) unsafe fn js_host_compiled_source_root(value: JSValueConst) -> Option<*mut JSFunctionBytecode> {
    match JS_VALUE_GET_TAG(value) {
        JS_TAG_FUNCTION_BYTECODE => Some(JS_VALUE_GET_PTR(value).cast()),
        JS_TAG_MODULE => {
            let module = JS_VALUE_GET_PTR(value).cast::<JSModuleDef>();
            let function = (*module).func_obj;
            if JS_VALUE_GET_TAG(function) == JS_TAG_FUNCTION_BYTECODE {
                Some(JS_VALUE_GET_PTR(function).cast())
            } else { None }
        }
        _ => None,
    }
}
/// Export while the compiled value is alive on its owning engine thread.
/// Prewarming the pure Rust source index here avoids a first-read full source
/// scan after destination hydration. No JS getter, job or script is executed.
pub unsafe fn JS_ExportCompiledSourceMetadata(
    ctx: *mut JSContext, value: JSValueConst,
) -> Option<JSCompiledSourceMetadata> {
    let root = js_host_compiled_source_root(value)?;
    let source = with_exception_diagnostics((*ctx).rt, |state| {
        state.sources.get(&(root as usize)).cloned()
    }).flatten()?;
    source.index();
    Some(JSCompiledSourceMetadata { source })
}
/// Register metadata only after a successful trusted JS_ReadObject on the
/// destination's owner thread. Traversal follows the same cpool children as
/// js_host_register_evaluated_source; destination finalizers remove entries.
/// Returns false for a noncompiled value or diagnostics-disabled runtime.
pub unsafe fn JS_ImportCompiledSourceMetadata(
    ctx: *mut JSContext, value: JSValueConst, metadata: &JSCompiledSourceMetadata,
) -> bool {
    let Some(root) = js_host_compiled_source_root(value) else { return false; };
    with_exception_diagnostics((*ctx).rt, |state| {
        let mut pending = vec![root];
        while let Some(bytecode) = pending.pop() {
            if bytecode.is_null() { continue; }
            state.sources.insert(bytecode as usize, metadata.source.clone());
            let mut index = 0;
            while index < (*bytecode).cpool_count {
                let child = *(*bytecode).cpool.offset(index as isize);
                if JS_VALUE_GET_TAG(child) == JS_TAG_FUNCTION_BYTECODE {
                    pending.push(JS_VALUE_GET_PTR(child).cast());
                }
                index += 1;
            }
        }
        true
    }).unwrap_or(false)
}
#[cfg(test)]
#[test]
pub(crate) fn compiled_source_metadata_is_owned_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<JSCompiledSourceMetadata>();
}

// Diagnostic decoding never calls JS getters, allocators, or callbacks: those
// could themselves throw and alter the exception being reported.
pub(crate) unsafe fn js_host_atom_text(rt: *mut JSRuntime, atom: JSAtom) -> String {
    if atom & JS_ATOM_TAG_INT != 0 {
        return (atom & !JS_ATOM_TAG_INT).to_string();
    }
    if atom == 0 || atom >= (*rt).atom_size as u32 {
        return String::new();
    }
    let string = *(*rt).atom_array.add(atom as usize);
    if string.is_null() {
        return String::new();
    }
    let len = (*string).len() as usize;
    if (*string).is_wide_char() != 0 {
        String::from_utf16_lossy(core::slice::from_raw_parts(string_data16(string), len))
    } else {
        core::slice::from_raw_parts(string_data8(string), len)
            .iter()
            .map(|&ch| char::from(ch))
            .collect()
    }
}
pub(crate) fn js_host_raw_source_offset(source: &str, raw_line: i32, raw_column: i32) -> usize {
    let mut start = 0;
    for _ in 1..raw_line.max(1) {
        match source[start..].find('\n') {
            Some(offset) => start += offset + 1,
            None => {
                start = source.len();
                break;
            }
        }
    }
    let row_end = source[start..]
        .find('\n')
        .map_or(source.len(), |offset| start + offset);
    let chars = (raw_column.max(1) - 1) as usize;
    let index = source[start..row_end]
        .char_indices()
        .nth(chars)
        .map_or(row_end, |(offset, _)| start + offset);
    index
}
pub(crate) fn js_host_source_position(
    filename: String,
    source: &str,
    raw_line: i32,
    raw_column: i32,
) -> JSExceptionLocation {
    let index = js_host_raw_source_offset(source, raw_line, raw_column);
    js_host_source_position_at_offset(filename, source, index)
}
pub(crate) fn js_host_source_position_at_offset(
    filename: String,
    source: &str,
    index: usize,
) -> JSExceptionLocation {
    let mut line = 1;
    let mut column = 0;
    let mut line_start = 0;
    let mut last_cr = false;
    for (offset, ch) in source[..index].char_indices() {
        match ch {
            '\r' => {
                line += 1;
                column = 0;
                line_start = offset + 1;
                last_cr = true;
            }
            '\n' => {
                if !last_cr {
                    line += 1;
                }
                column = 0;
                line_start = offset + 1;
                last_cr = false;
            }
            '\u{2028}' | '\u{2029}' => {
                line += 1;
                column = 0;
                line_start = offset + ch.len_utf8();
                last_cr = false;
            }
            _ => {
                column += ch.len_utf16();
                last_cr = false;
            }
        }
    }
    let end = source[line_start..]
        .find(['\r', '\n', '\u{2028}', '\u{2029}'])
        .map_or(source.len(), |offset| line_start + offset);
    JSExceptionLocation {
        filename,
        line,
        column,
        source_line: source[line_start..end].to_owned(),
    }
}
pub(crate) unsafe fn js_host_bytecode_location(
    ctx: *mut JSContext,
    b: *mut JSFunctionBytecode,
    pc: *const u8,
    creation: bool,
) -> Option<DiagnosticLocation> {
    if b.is_null() || (*b).has_debug() == 0 || pc.is_null() || (*b).byte_code_buf.is_null() {
        return None;
    }
    let offset = pc.offset_from((*b).byte_code_buf) - 1;
    if offset < 0 || offset >= (*b).byte_code_len as isize { return None; }
    let mut column = 0;
    let line = find_line_num(ctx, b, offset as u32, &mut column);
    if line <= 0 { return None; }
    let source = with_exception_diagnostics((*ctx).rt, |state| {
        state.sources.get(&(b as usize)).cloned()
    })?;
    let filename = js_host_atom_text((*ctx).rt, (*b).debug.filename);
    Some(DiagnosticLocation::new(filename, line, column, source, creation))
}
mod source_location_capture;
pub use source_location_capture::JS_CaptureCurrentSourceLocation;
pub(crate) unsafe fn js_host_current_location(ctx: *mut JSContext) -> Option<DiagnosticLocation> {
    let mut frame = (*(*ctx).rt).current_stack_frame;
    while !frame.is_null() {
        let b = JS_GetFunctionBytecode((*frame).cur_func);
        if !b.is_null() {
            return js_host_bytecode_location(ctx, b, (*frame).cur_pc, true);
        }
        frame = (*frame).prev_frame;
    }
    None
}
pub(crate) unsafe fn js_host_vm_exception(ctx: *mut JSContext, b: *mut JSFunctionBytecode, pc: *const u8) {
    let rt = (*ctx).rt;
    if with_exception_diagnostics(rt, |state| state.captured) != Some(false) { return; }
    let location = js_host_bytecode_location(ctx, b, pc, false);
    with_exception_diagnostics(rt, |state| {
        state.pending = location;
        state.captured = true;
    });
}
pub(crate) unsafe fn js_host_catch_exception(
    rt: *mut JSRuntime, frame: *mut JSStackFrame, slot: *mut JSValue,
) {
    with_exception_diagnostics(rt, |state| {
        let location = state.pending.take();
        state.captured = false;
        if state.suspended.insert((frame as usize, slot as usize), location).is_none() {
            SUSPENDED_DIAGNOSTICS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
}
pub(crate) unsafe fn js_host_is_finally_rethrow(b: *mut JSFunctionBytecode, pc: *const u8) -> bool {
    let target = (pc.offset_from((*b).byte_code_buf) - 1) as usize;
    let mut offset = 0;
    let mut previous = 0;
    while offset < target {
        previous = *(*b).byte_code_buf.add(offset) as u16;
        let size = crate::quickjs_opcode::short_opcode_info(previous as usize).size as usize;
        if size == 0 {
            return false;
        }
        offset += size;
    }
    offset == target && previous == OP_gosub
}
pub(crate) unsafe fn js_host_vm_throw(
    ctx: *mut JSContext, b: *mut JSFunctionBytecode, frame: *mut JSStackFrame,
    pc: *const u8, slot: *mut JSValue, value: JSValue,
) -> JSValue {
    let rt = (*ctx).rt;
    let saved = if js_host_diagnostics_enabled(rt) && js_host_is_finally_rethrow(b, pc) {
        with_exception_diagnostics(rt, |state| {
            let removed = state.suspended.remove(&(frame as usize, slot as usize));
            if removed.is_some() {
                SUSPENDED_DIAGNOSTICS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            }
            removed
        }).flatten()
    } else { None };
    let result = JS_Throw(ctx, value);
    if let Some(location) = saved {
        with_exception_diagnostics(rt, |state| {
            state.pending = location;
            state.captured = true;
        });
    }
    result
}
pub(crate) struct JSHostPreserveException {
    pub(crate) captured: bool,
    pub(crate) runtime: *mut JSRuntime,
    pub(crate) saved: Option<DiagnosticLocation>,
    pub(crate) enabled: bool,
}
impl JSHostPreserveException {
    pub(crate) unsafe fn new(ctx: *mut JSContext, preserve: bool) -> Self {
        let runtime = (*ctx).rt;
        let enabled = preserve && js_host_diagnostics_enabled(runtime);
        let captured = enabled
            && with_exception_diagnostics(runtime, |state| state.captured).unwrap_or(false);
        Self {
            runtime,
            enabled,
            captured,
            saved: if enabled {
                js_host_pending_location(runtime)
            } else {
                None
            },
        }
    }
}
impl Drop for JSHostPreserveException {
    fn drop(&mut self) {
        if self.enabled {
            with_exception_diagnostics(self.runtime, |state| {
                state.pending = self.saved.take();
                state.captured = self.captured;
            });
        }
    }
}
pub(crate) unsafe fn js_host_error_creation(
    ctx: *mut JSContext, value: JSValueConst, filename: *const c_char,
    line: i32, column: i32,
) {
    let rt = (*ctx).rt;
    if JS_VALUE_GET_TAG(value) != JS_TAG_OBJECT { return; }
    let key = JS_VALUE_GET_PTR(value) as usize;
    if with_exception_diagnostics(rt, |state| state.creations.contains_key(&key)) != Some(false) {
        return;
    }
    let location = if !filename.is_null() {
        let source = with_exception_diagnostics(rt, |state| state.compiling.last().cloned()).flatten();
        let name = core::ffi::CStr::from_ptr(filename).to_string_lossy().into_owned();
        Some(DiagnosticLocation::new(name, line, column, source, false))
    } else if JS_VALUE_GET_TAG((*rt).current_exception) == JS_TAG_OBJECT
        && JS_VALUE_GET_PTR((*rt).current_exception) == JS_VALUE_GET_PTR(value)
    {
        js_host_pending_location(rt).or_else(|| js_host_current_location(ctx))
    } else { js_host_current_location(ctx) };
    if let Some(location) = location {
        // free_object removes the entry only for flagged objects.
        (*JS_VALUE_GET_PTR(value).cast::<JSObject>()).set_has_host_creation(1);
        with_exception_diagnostics(rt, |state| {
            state.creations.insert(key, location.clone());
            if !filename.is_null() {
                state.pending = Some(location);
                state.captured = true;
            }
        });
    }
}

pub(crate) unsafe fn js_host_parser_position(
    s: *mut JSParseState, token: *const u8, location: *const u8,
) {
    let Some(source) = with_exception_diagnostics((*(*s).ctx).rt,
        |state| state.compiling.last().cloned()).flatten()
    else { return; };
    let call = token.offset_from((*s).buf_start);
    let start = location.offset_from((*s).buf_start);
    if call >= 0 && start >= 0 && (call as usize) <= source.len() && (start as usize) <= source.len() {
        source.call_sites.lock().unwrap_or_else(|e| e.into_inner())
            .insert(call as usize, start as usize);
    }
}
// V8's formatted stack no longer retains the structured creation location.
// This affects only opt-in message diagnostics, never the actual stack value.
// Called from every property read (JS_GetPropertyInternal, OP_get_field):
// the atom test stays inline and only `stack` reads of objects holding a
// creation entry reach the sidecar.
#[inline(always)]
pub(crate) unsafe fn js_host_error_stack_read(ctx: *mut JSContext, value: JSValueConst, prop: JSAtom) {
    if prop != crate::quickjs_atom::JS_ATOM_stack as JSAtom
        || JS_VALUE_GET_TAG(value) != JS_TAG_OBJECT
        || (*JS_VALUE_GET_PTR(value).cast::<JSObject>()).has_host_creation() == 0
    { return; }
    js_host_error_stack_read_slow(ctx, value);
}
#[inline(never)]
unsafe fn js_host_error_stack_read_slow(ctx: *mut JSContext, value: JSValueConst) {
    with_exception_diagnostics((*ctx).rt, |state| {
        if state.consume_creation_on_stack_read {
            state.creations.remove(&(JS_VALUE_GET_PTR(value) as usize));
        }
    });
}

#[cfg(test)]
mod diagnostic_source_index_tests {
    use super::*;
    #[test]
    fn runtime_metadata_is_independent_and_survives_owner_transfer_without_stale_cache() {
        unsafe {
            let a = JS_NewRuntime();
            let b = JS_NewRuntime();
            let ctx = JS_NewContext(b);
            assert!(!js_host_diagnostics_enabled(a));
            assert!(!js_host_diagnostics_enabled(b));
            JS_EnableExceptionMetadata(a, true);
            JS_EnableExceptionMetadata(b, true);
            let state_a = js_host_exception_diagnostics(a).unwrap();
            let state_b = js_host_exception_diagnostics(b).unwrap();
            assert!(!DiagnosticArc::ptr_eq(&state_a, &state_b));
            {
                let _held_a = state_a.lock().unwrap();
                let source = DiagnosticArc::new(DiagnosticSource {
                    text: AllocatedString::new_in("\n\nthrow 1".into(), &Default::default()),
                    call_sites: Mutex::new(DiagnosticMap::new_in(MemoryAllocator::default())),
                    script_id: Default::default(),
                    positions: std::sync::OnceLock::new(),
                });
                with_exception_diagnostics(b, |state| state.pending = Some(DiagnosticLocation::new(
                    "moved.js".into(), 3, 2, Some(source.clone()), false,
                ))).unwrap();
                assert!(source.positions.get().is_none(), "capturing a location must not decode source");
            }
            let pointers = (b as usize, ctx as usize);
            std::thread::spawn(move || {
                let b = pointers.0 as *mut JSRuntime;
                let ctx = pointers.1 as *mut JSContext;
                JS_UpdateStackTop(b);
                let location = JS_GetExceptionMetadata(ctx).unwrap();
                assert_eq!((location.filename.as_str(), location.line, location.column,
                    location.source_line.as_str()), ("moved.js", 3, 1, "throw 1"));
                JS_EnableExceptionMetadata(b, false);
                assert!(JS_GetExceptionMetadata(ctx).is_none());
                JS_EnableExceptionMetadata(b, true);
                assert!(JS_GetExceptionMetadata(ctx).is_none());
                with_exception_diagnostics(b, |state| state.pending = Some(DiagnosticLocation::new(
                    "new-owner.js".into(), 0, 1, None, false,
                ))).unwrap();
            }).join().unwrap();
            JS_UpdateStackTop(b);
            assert_eq!(JS_GetExceptionMetadata(ctx).unwrap().filename, "new-owner.js");
            assert!(!DiagnosticArc::ptr_eq(&state_b, &js_host_exception_diagnostics(b).unwrap()));
            JS_EnableExceptionMetadata(a, false);
            assert!(!js_host_diagnostics_enabled(a));
            JS_EnableExceptionMetadata(a, true);
            assert!(!DiagnosticArc::ptr_eq(&state_a, &js_host_exception_diagnostics(a).unwrap()));
            JS_FreeContext(ctx);
            JS_FreeRuntime(b);
            JS_FreeRuntime(a);
            assert!(!js_host_diagnostics_enabled(a));
            assert!(!js_host_diagnostics_enabled(b));
        }
    }
    #[test]
    fn sparse_source_positions_match_original_unicode_and_line_break_rules() {
        let sources = [String::new(), "A😀B\r\n漢\u{2028}字\u{2029}x\ry\nz".into(),
            format!("{}\r\n😀{}\u{2028}end", "a".repeat(255), "漢x".repeat(300))];
        for source in sources {
            let index = DiagnosticSourceIndex::new_in(&source, &Default::default());
            for offset in source.char_indices().map(|(offset,_)|offset).chain(std::iter::once(source.len())) {
                assert_eq!(index.position_at_offset("source.js".into(),&source,offset),
                    js_host_source_position_at_offset("source.js".into(),&source,offset),"offset {offset}");
            }
            for line in 0..7 {
                for column in 0..source.chars().count() as i32 + 3 {
                    assert_eq!(index.raw_source_offset(&source,line,column),
                        js_host_raw_source_offset(&source,line,column),"raw ({line},{column})");
                }
            }
            assert!(index.checkpoints.len() <= source.chars().count()/256+2);
        }
        let source = "A😀B\r\n漢\u{2028}字\u{2029}end";
        let index = DiagnosticSourceIndex::new_in(source, &Default::default());
        let location = index.position_at_offset("unicode.js".into(),source,5);
        assert_eq!((location.line,location.column,location.source_line.as_str()),(1,3,"A😀B"));
    }
}
