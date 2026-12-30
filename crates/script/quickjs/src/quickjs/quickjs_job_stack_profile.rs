// Opt-in embedding diagnostics. Never call JS, set an exception, or alter the
// interrupt handler. Snapshot native frames only at existing interrupt polls.
use super::*;
pub(crate) static JS_JOB_STACK_PROFILE_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
pub(crate) static JS_JOB_STACK_PROFILE_SEQUENCE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(crate) fn js_job_stack_profile_enabled() -> bool {
    *JS_JOB_STACK_PROFILE_ENABLED.get_or_init(|| {
        std::env::var_os("BROWSER_PROFILE_JS_STACK").is_some_and(|value| value == "1")
    })
}

pub(crate) struct JSJobStackProfile {
    pub(crate) runtime: *mut JSRuntime,
    pub(crate) sequence: u64,
    pub(crate) job_func: usize,
    pub(crate) kind: &'static str,
    pub(crate) started: std::time::Instant,
    pub(crate) next_threshold: usize,
    pub(crate) snapshots: Vec<(f64, String)>,
}

std::thread_local! {
    static JS_JOB_STACK_PROFILE: std::cell::RefCell<Option<JSJobStackProfile>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) struct JSJobStackProfileGuard {
    pub(crate) previous: Option<JSJobStackProfile>,
}

impl Drop for JSJobStackProfileGuard {
    fn drop(&mut self) {
        let profile = JS_JOB_STACK_PROFILE.with(|slot| {
            slot.replace(self.previous.take()).expect("active job stack profile")
        });
        let elapsed_ms = profile.started.elapsed().as_secs_f64() * 1000.0;
        if elapsed_ms < 16.0 {
            return;
        }
        // Print after execution, outside the polling path. Ignore diagnostic
        // I/O errors; they must not affect JS completion or pending exceptions.
        use std::io::Write;
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr,
            "quickjs-slow-job id={} rt={:p} job_func=0x{:x} execute_ms={elapsed_ms:.3} snapshots={} kind={}",
            profile.sequence, profile.runtime, profile.job_func, profile.snapshots.len(), profile.kind);
        for (sample_ms, stack) in profile.snapshots {
            let _ = writeln!(stderr,
                "quickjs-slow-job-stack id={} elapsed_ms={sample_ms:.3} stack={stack:?}",
                profile.sequence);
        }
    }
}

pub(crate) fn js_job_stack_profile_begin(
    runtime: *mut JSRuntime,
    job_func: usize,
) -> Option<JSJobStackProfileGuard> {
    js_stack_profile_begin(runtime, job_func, "job")
}

pub(crate) fn js_stack_profile_begin(
    runtime: *mut JSRuntime,
    job_func: usize,
    kind: &'static str,
) -> Option<JSJobStackProfileGuard> {
    if !js_job_stack_profile_enabled() {
        return None;
    }
    let profile = JSJobStackProfile {
        runtime,
        sequence: JS_JOB_STACK_PROFILE_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
        job_func,
        kind,
        started: std::time::Instant::now(),
        next_threshold: 0,
        snapshots: Vec::new(),
    };
    Some(JSJobStackProfileGuard {
        previous: JS_JOB_STACK_PROFILE.with(|slot| slot.replace(Some(profile))),
    })
}

// Read atom storage directly, with bounded Rust allocations. In particular do
// not read Function.name through JS properties: getters could execute JS.
pub(crate) unsafe fn js_job_stack_profile_atom(rt: *mut JSRuntime, atom: JSAtom) -> String {
    if __JS_AtomIsTaggedInt(atom) != 0 {
        return __JS_AtomToUInt32(atom).to_string();
    }
    if atom == JS_ATOM_NULL as u32 || atom >= (*rt).atom_size as u32 {
        return String::new();
    }
    let string = *(*rt).atom_array.add(atom as usize);
    if string.is_null() || atom_is_free(string) != 0 {
        return String::new();
    }
    let length = ((*string).len() as usize).min(512);
    let data = ptr::addr_of!((*string).u);
    let mut result = if (*string).is_wide_char() != 0 {
        String::from_utf16_lossy(std::slice::from_raw_parts(data.cast::<u16>(), length))
    } else {
        std::slice::from_raw_parts(data.cast::<u8>(), length)
            .iter().map(|&byte| char::from(byte)).collect()
    };
    if (*string).len() as usize > length {
        result.push_str("...");
    }
    result
}

// Use the same live/saved PC convention for trace samples and slow job reports.
unsafe fn profile_pc(
    frame: *mut JSStackFrame,
    b: *mut JSFunctionBytecode,
    live: *const u8,
) -> Option<u32> {
    let pc = if live.is_null() {
        (*frame).cur_pc
    } else {
        live
    };
    (pc as usize)
        .checked_sub((*b).byte_code_buf as usize)
        .filter(|offset| *offset <= (*b).byte_code_len as usize)
        .map(|offset| {
            if live.is_null() {
                offset.saturating_sub(1) as u32
            } else {
                offset as u32
            }
        })
}

unsafe fn trace_frame(
    ctx: *mut JSContext,
    b: *mut JSFunctionBytecode,
    pc: Option<u32>,
) -> (browser_tracing::js_profile::CallFrame, (i32, i32)) {
    let rt = (*ctx).rt;
    let source =
        with_exception_diagnostics(rt, |state| state.sources.get(&(b as usize)).cloned()).flatten();
    let position = |offset| {
        let mut column = 0;
        let line = find_line_num(ctx, b, offset, &mut column);
        if let Some(source) = source.as_ref().filter(|_| line > 0 && column > 0) {
            let index = source
                .positions
                .get_or_init(|| DiagnosticSourceIndex::new(source));
            let raw = index.raw_source_offset(source, line, column);
            let raw = if offset == u32::MAX { raw.max(source.mapped_offset(raw)) } else { raw };
            let point = index.point_at_offset(source, raw);
            return (point.line as i32, point.column as i32 + 1);
        }
        (line, column)
    };
    let (line, column) = position(u32::MAX);
    let frame = browser_tracing::js_profile::CallFrame {
        function_name: js_host_atom_text(rt, (*b).func_name),
        url: if (*b).has_debug() != 0 {
            js_host_atom_text(rt, (*b).debug.filename)
        } else {
            String::new()
        },
        script_id: source
            .as_ref()
            .map_or(0, |s| *s.script_id.get_or_init(browser_tracing::next_id)),
        line,
        column,
    };
    (frame, pc.map(position).unwrap_or_default())
}

// cpp: third_party/blink/renderer/core/inspector/inspector_trace_events.cc:1328-1363
/// Read a live callback's bytecode without invoking a JS name getter.
pub unsafe fn JS_CaptureFunctionLocation(
    ctx: *mut JSContext,
    mut function: JSValueConst,
) -> Option<browser_tracing::js_profile::CallFrame> {
    while JS_VALUE_GET_TAG(function) == JS_TAG_OBJECT {
        let p = JS_VALUE_GET_PTR(function).cast::<JSObject>();
        if (*p).class_id as u32 != JS_CLASS_BOUND_FUNCTION {
            break;
        }
        function = (*(*p).u.bound_function).func_obj;
    }
    let b = JS_GetFunctionBytecode(function);
    (!b.is_null()).then(|| trace_frame(ctx, b, None).0)
}

unsafe fn capture_trace_stack(
    ctx: *mut JSContext,
    current_pc: *const u8,
    stack: &mut Vec<browser_tracing::js_profile::CallFrame>,
) -> (i32, i32) {
    let mut frame = (*(*ctx).rt).current_stack_frame;
    let mut leaf = (0, 0);
    for depth in 0..48 {
        if frame.is_null() {
            break;
        }
        let b = JS_GetFunctionBytecode((*frame).cur_func);
        if !b.is_null() {
            let pc = if stack.is_empty() {
                profile_pc(frame, b, if depth == 0 { current_pc } else { ptr::null() })
            } else {
                None
            };
            let (call, position) = trace_frame(ctx, b, pc);
            if stack.is_empty() {
                leaf = position;
            }
            stack.push(call);
        }
        frame = (*frame).prev_frame;
    }
    leaf
}

#[inline]
pub(crate) unsafe fn js_trace_stack_poll(ctx: *mut JSContext, current_pc: *const u8) {
    browser_tracing::js_profile::sample(&|stack| capture_trace_stack(ctx, current_pc, stack));
}

pub(crate) unsafe fn js_job_stack_profile_poll(ctx: *mut JSContext, current_pc: *const u8) {
    if !js_job_stack_profile_enabled() {
        return;
    }
    const THRESHOLDS_MS: [u64; 4] = [16, 64, 256, 512];
    JS_JOB_STACK_PROFILE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(profile) = slot.as_mut() else { return; };
        let rt = (*ctx).rt;
        if profile.runtime != rt || profile.next_threshold == THRESHOLDS_MS.len() {
            return;
        }
        let elapsed = profile.started.elapsed();
        if elapsed < std::time::Duration::from_millis(THRESHOLDS_MS[profile.next_threshold]) {
            return;
        }
        // A late first poll produces one sample, not several identical samples.
        while profile.next_threshold < THRESHOLDS_MS.len()
            && elapsed >= std::time::Duration::from_millis(THRESHOLDS_MS[profile.next_threshold])
        {
            profile.next_threshold += 1;
        }
        use std::fmt::Write;
        let mut stack = String::new();
        let mut frame = (*rt).current_stack_frame;
        let mut depth = 0;
        while !frame.is_null() && depth < 48 {
            let function = (*frame).cur_func;
            if JS_VALUE_GET_TAG(function) == JS_TAG_OBJECT {
                let object = JS_VALUE_GET_PTR(function).cast::<JSObject>();
                if js_class_has_bytecode((*object).class_id as u32) != 0 {
                    let bytecode = (*object).u.func.function_bytecode;
                    let name = js_job_stack_profile_atom(rt, (*bytecode).func_name);
                    // VM backward-branch polls supply their live PC without
                    // modifying frame.cur_pc. Caller frames retain saved PCs.
                    let live_pc = depth == 0 && !current_pc.is_null();
                    let offset = profile_pc(frame, bytecode, if live_pc { current_pc } else { ptr::null() });
                    let mut column = 0;
                    let line = offset.map(|offset| find_line_num(ctx, bytecode, offset, &mut column))
                        .unwrap_or(0);
                    let file = if (*bytecode).has_debug() != 0 {
                        js_job_stack_profile_atom(rt, (*bytecode).debug.filename)
                    } else { String::new() };
                    let _ = writeln!(stack,
                        "#{depth} function={name:?} object={object:p} bytecode={bytecode:p} pc={offset:?} file={file:?} line={line} column={column} pc_kind={}",
                        if live_pc { "live" } else { "saved" });
                } else {
                    let class = js_job_stack_profile_atom(rt,
                        (*(*rt).class_array.add((*object).class_id as usize)).class_name);
                    let _ = writeln!(stack, "#{depth} class={class:?} object={object:p}");
                }
            }
            frame = (*frame).prev_frame;
            depth += 1;
        }
        if !frame.is_null() {
            stack.push_str("<stack truncated after 48 frames>\n");
        }
        profile.snapshots.push((elapsed.as_secs_f64() * 1000.0, stack));
    });
}
