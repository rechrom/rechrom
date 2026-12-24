//! Windows x86-64 stack capture and symbolization.
//!
//! Capture follows Chromium's base/profiler: StackSamplerImpl suspends the
//! target (SuspendableThreadDelegateWin::ScopedSuspendThread), copies its
//! stack between the current stack pointer and the stack base into a buffer
//! allocated before the suspension, resumes it, and only then unwinds the
//! copy (StackCopier::CopyStack, RewritePointerIfInOriginalStack) with
//! RtlLookupFunctionEntry / RtlVirtualUnwind (Win32StackFrameUnwinder). While
//! a target is suspended the sampler neither allocates nor takes a lock: the
//! target may hold the heap lock, the loader lock or any Rechrom lock.
//!
//! Symbolization loads dbghelp.dll from System32 once sampling stops, with the
//! executable's directory as the symbol search path so `rechrom.pdb` is found.

use super::{pattern_matches, Capture, ThreadSamples};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

/// Frames kept per sample.
const MAX_FRAMES: usize = 64;
/// Bytes of stack copied per sample, from the stack pointer upward. Deeper
/// stacks keep their innermost part, which is all `MAX_FRAMES` frames need.
const STACK_COPY_BYTES: usize = 1 << 20;
/// Total program counters kept (512 MiB); later samples are dropped.
const MAX_STORED_FRAMES: usize = 64 << 20;
/// How often the thread list is re-enumerated, so threads started after
/// `Profiler.startSampling` (a navigation's new document thread) are found.
const REFRESH_INTERVAL: Duration = Duration::from_millis(100);

// winnt.h
const CONTEXT_AMD64: u32 = 0x0010_0000;
const CONTEXT_CONTROL: u32 = CONTEXT_AMD64 | 0x1;
const CONTEXT_INTEGER: u32 = CONTEXT_AMD64 | 0x2;
const THREAD_SUSPEND_RESUME: u32 = 0x0002;
const THREAD_GET_CONTEXT: u32 = 0x0008;
const THREAD_QUERY_INFORMATION: u32 = 0x0040;
const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const UNW_FLAG_NHANDLER: u32 = 0;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_VM_READ: u32 = 0x0010;
// tlhelp32.h
const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
// minwinbase.h
const STILL_ACTIVE: u32 = 259;
// synchapi.h / winbase.h
const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
const INFINITE: u32 = 0xFFFF_FFFF;
// libloaderapi.h
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
// dbghelp.h
const SYMOPT_UNDNAME: u32 = 0x0000_0002;
const SYMOPT_DEFERRED_LOADS: u32 = 0x0000_0004;
const SYMOPT_FAIL_CRITICAL_ERRORS: u32 = 0x0000_0200;
const SYMOPT_NO_PROMPTS: u32 = 0x0008_0000;
const MAX_SYM_NAME: u32 = 1024;
// winternl.h THREADINFOCLASS ThreadBasicInformation.
const THREAD_BASIC_INFORMATION_CLASS: u32 = 0;
// TEB64 offsets: NT_TIB::StackBase and DeallocationStack (the reserved
// allocation base of the stack).
const TEB_STACK_BASE: usize = 0x08;
const TEB_DEALLOCATION_STACK: usize = 0x1478;

/// winnt.h `CONTEXT` for AMD64.
#[repr(C, align(16))]
#[allow(dead_code)]
struct Context {
    p_home: [u64; 6],
    context_flags: u32,
    mx_csr: u32,
    seg_cs: u16,
    seg_ds: u16,
    seg_es: u16,
    seg_fs: u16,
    seg_gs: u16,
    seg_ss: u16,
    e_flags: u32,
    dr: [u64; 6],
    rax: u64,
    rcx: u64,
    rdx: u64,
    rbx: u64,
    rsp: u64,
    rbp: u64,
    rsi: u64,
    rdi: u64,
    r8: u64,
    r9: u64,
    r10: u64,
    r11: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    rip: u64,
    flt_save: [u8; 512],
    vector_register: [u8; 416],
    vector_control: u64,
    debug_control: u64,
    last_branch_to_rip: u64,
    last_branch_from_rip: u64,
    last_exception_to_rip: u64,
    last_exception_from_rip: u64,
}
const _: () = assert!(std::mem::size_of::<Context>() == 1232);

/// tlhelp32.h `THREADENTRY32`.
#[repr(C)]
#[allow(dead_code)]
struct ThreadEntry32 {
    size: u32,
    usage: u32,
    thread_id: u32,
    owner_process_id: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

/// winternl.h `THREAD_BASIC_INFORMATION`.
#[repr(C)]
#[allow(dead_code)]
struct ThreadBasicInformation {
    exit_status: i32,
    teb_base_address: *mut c_void,
    client_id: [usize; 2],
    affinity_mask: usize,
    priority: i32,
    base_priority: i32,
}

/// dbghelp.h `SYMBOL_INFOW` (the name continues past the struct).
#[repr(C)]
#[allow(dead_code)]
struct SymbolInfoW {
    size_of_struct: u32,
    type_index: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    mod_base: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    name_len: u32,
    max_name_len: u32,
    name: [u16; 1],
}
const _: () = assert!(std::mem::size_of::<SymbolInfoW>() == 88);
const SYMBOL_NAME_OFFSET: usize = std::mem::offset_of!(SymbolInfoW, name);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
    fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry32) -> i32;
    fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry32) -> i32;
    fn OpenThread(access: u32, inherit: i32, thread_id: u32) -> Handle;
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetThreadDescription(thread: Handle, description: *mut *mut u16) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentThread() -> Handle;
    fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    fn SuspendThread(thread: Handle) -> u32;
    fn ResumeThread(thread: Handle) -> u32;
    fn GetThreadContext(thread: Handle, context: *mut Context) -> i32;
    fn GetExitCodeThread(thread: Handle, exit_code: *mut u32) -> i32;
    fn QueryThreadCycleTime(thread: Handle, cycle_time: *mut u64) -> i32;
    fn RtlLookupFunctionEntry(
        control_pc: u64,
        image_base: *mut u64,
        history_table: *mut c_void,
    ) -> *mut c_void;
    fn RtlVirtualUnwind(
        handler_type: u32,
        image_base: u64,
        control_pc: u64,
        function_entry: *mut c_void,
        context: *mut Context,
        handler_data: *mut *mut c_void,
        establisher_frame: *mut u64,
        context_pointers: *mut c_void,
    ) -> *mut c_void;
    fn CreateWaitableTimerExW(
        attributes: *mut c_void,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> Handle;
    fn SetWaitableTimer(
        timer: Handle,
        due_time: *const i64,
        period: i32,
        completion: *mut c_void,
        argument: *mut c_void,
        resume: i32,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut Handle) -> i32;
    fn GetModuleFileNameW(module: Handle, file_name: *mut u16, size: u32) -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread: Handle,
        class: u32,
        information: *mut c_void,
        length: u32,
        return_length: *mut u32,
    ) -> i32;
}

pub fn start(
    patterns: Vec<String>,
    interval_us: u64,
    include_idle: bool,
    stop: Arc<AtomicBool>,
) -> Result<JoinHandle<Capture>, String> {
    std::thread::Builder::new()
        .name("sampling-profiler".into())
        .spawn(move || Sampler::new(patterns, interval_us, include_idle).run(&stop))
        .map_err(|error| format!("failed to start the sampler thread: {error}"))
}

struct Target {
    tid: u32,
    handle: Handle,
    /// [deallocation stack, stack base): the thread's reserved stack.
    stack_low: u64,
    stack_base: u64,
    last_cycles: u64,
    samples: ThreadSamples,
}

struct Sampler {
    patterns: Vec<String>,
    interval_us: u64,
    include_idle: bool,
    self_tid: u32,
    targets: Vec<Target>,
    /// Threads whose (non-empty) name matched no pattern.
    rejected: HashSet<u32>,
    finished: Vec<ThreadSamples>,
    /// The stack copy, allocated before any target is suspended.
    stack_copy: Vec<u64>,
    timer: Handle,
    ticks: u64,
    stored_frames: usize,
    truncated: bool,
}

impl Sampler {
    fn new(patterns: Vec<String>, interval_us: u64, include_idle: bool) -> Self {
        let timer = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null_mut(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        Self {
            patterns,
            interval_us,
            include_idle,
            self_tid: unsafe { GetCurrentThreadId() },
            targets: Vec::new(),
            rejected: HashSet::new(),
            finished: Vec::new(),
            stack_copy: vec![0; STACK_COPY_BYTES / 8],
            timer,
            ticks: 0,
            stored_frames: 0,
            truncated: false,
        }
    }

    fn run(mut self, stop: &AtomicBool) -> Capture {
        // A preempted sampler would leave its target suspended; keep the
        // suspension window short as StackSamplingProfiler's thread does.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
        let mut last_refresh: Option<Instant> = None;
        while !stop.load(Ordering::Acquire) {
            if last_refresh.is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL) {
                self.refresh();
                last_refresh = Some(Instant::now());
            }
            for index in 0..self.targets.len() {
                self.sample(index);
            }
            self.ticks += 1;
            self.wait();
        }
        for target in self.targets.drain(..) {
            unsafe { CloseHandle(target.handle) };
            self.finished.push(target.samples);
        }
        if !self.timer.is_null() {
            unsafe { CloseHandle(self.timer) };
        }
        Capture {
            threads: std::mem::take(&mut self.finished),
            ticks: self.ticks,
            truncated: self.truncated,
        }
    }

    fn wait(&self) {
        if self.timer.is_null() {
            std::thread::sleep(Duration::from_micros(self.interval_us));
            return;
        }
        // Relative due time in 100 ns units.
        let due = -(self.interval_us as i64 * 10);
        unsafe {
            if SetWaitableTimer(
                self.timer,
                &due,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) != 0
            {
                WaitForSingleObject(self.timer, INFINITE);
            } else {
                std::thread::sleep(Duration::from_micros(self.interval_us));
            }
        }
    }

    /// Enumerate the process's threads; retire exited targets and open the
    /// new threads whose names match.
    fn refresh(&mut self) {
        let live = process_thread_ids();
        let mut index = 0;
        while index < self.targets.len() {
            let target = &self.targets[index];
            if !live.contains(&target.tid) || !thread_alive(target.handle) {
                let target = self.targets.swap_remove(index);
                unsafe { CloseHandle(target.handle) };
                self.finished.push(target.samples);
            } else {
                index += 1;
            }
        }
        self.rejected.retain(|tid| live.contains(tid));
        for tid in live {
            if tid == self.self_tid
                || self.rejected.contains(&tid)
                || self.targets.iter().any(|target| target.tid == tid)
            {
                continue;
            }
            let handle = unsafe {
                OpenThread(
                    THREAD_SUSPEND_RESUME
                        | THREAD_GET_CONTEXT
                        | THREAD_QUERY_INFORMATION
                        | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    tid,
                )
            };
            if handle.is_null() {
                continue;
            }
            let name = thread_description(handle);
            // std names a thread from inside it, just after it starts; an
            // unnamed thread is looked at again on the next refresh.
            let wanted = !name.is_empty()
                && !name.starts_with("devtools-")
                && self
                    .patterns
                    .iter()
                    .any(|pattern| pattern_matches(pattern, &name));
            let stack = if wanted { stack_range(handle) } else { None };
            let Some((stack_low, stack_base)) = stack else {
                if !name.is_empty() {
                    self.rejected.insert(tid);
                }
                unsafe { CloseHandle(handle) };
                continue;
            };
            self.targets.push(Target {
                tid,
                handle,
                stack_low,
                stack_base,
                last_cycles: 0,
                samples: ThreadSamples {
                    name,
                    tid: u64::from(tid),
                    samples: 0,
                    idle_samples: 0,
                    failed_samples: 0,
                    frames: Vec::with_capacity(64 * 1024),
                    stack_ends: Vec::with_capacity(4 * 1024),
                },
            });
        }
    }

    fn sample(&mut self, index: usize) {
        let target = &mut self.targets[index];
        if !self.include_idle {
            let mut cycles = 0u64;
            if unsafe { QueryThreadCycleTime(target.handle, &mut cycles) } != 0 {
                if cycles == target.last_cycles {
                    target.samples.idle_samples += 1;
                    return;
                }
                target.last_cycles = cycles;
            }
        }
        if self.stored_frames >= MAX_STORED_FRAMES {
            self.truncated = true;
            return;
        }
        let copy = self.stack_copy.as_mut_ptr();
        let capacity = (self.stack_copy.len() * 8) as u64;
        let mut context: Context = unsafe { std::mem::zeroed() };
        context.context_flags = CONTEXT_CONTROL | CONTEXT_INTEGER;
        // Suspended section: system calls and a memcpy into the buffer above,
        // nothing that allocates or locks.
        let copied = unsafe {
            if SuspendThread(target.handle) == u32::MAX {
                target.samples.failed_samples += 1;
                return;
            }
            let mut exit_code = 0u32;
            let captured = GetThreadContext(target.handle, &mut context) != 0
                && GetExitCodeThread(target.handle, &mut exit_code) != 0
                && exit_code == STILL_ACTIVE;
            let rsp = context.rsp;
            let copied = if captured
                && rsp % 8 == 0
                && rsp >= target.stack_low
                && rsp < target.stack_base
            {
                let bytes = (target.stack_base - rsp).min(capacity);
                std::ptr::copy_nonoverlapping(rsp as *const u8, copy as *mut u8, bytes as usize);
                bytes
            } else {
                0
            };
            ResumeThread(target.handle);
            copied
        };
        if copied == 0 {
            target.samples.failed_samples += 1;
            return;
        }
        // StackCopier::RewritePointerIfInOriginalStack: point every saved
        // frame pointer and stack address into the copy.
        let original_low = context.rsp;
        let original_high = original_low + copied;
        let copy_low = copy as u64;
        let copy_high = copy_low + copied;
        let relocate = |value: u64| {
            if value >= original_low && value < original_high {
                value - original_low + copy_low
            } else {
                value
            }
        };
        for word in &mut self.stack_copy[..(copied / 8) as usize] {
            *word = relocate(*word);
        }
        for register in [
            &mut context.rax,
            &mut context.rbx,
            &mut context.rcx,
            &mut context.rdx,
            &mut context.rsi,
            &mut context.rdi,
            &mut context.rbp,
            &mut context.r8,
            &mut context.r9,
            &mut context.r10,
            &mut context.r11,
            &mut context.r12,
            &mut context.r13,
            &mut context.r14,
            &mut context.r15,
        ] {
            *register = relocate(*register);
        }
        context.rsp = copy_low;
        let frames = &mut target.samples.frames;
        let before = frames.len();
        unwind(&mut context, copy_low, copy_high, frames);
        let recorded = frames.len() - before;
        if recorded == 0 {
            target.samples.failed_samples += 1;
            return;
        }
        target.samples.stack_ends.push(frames.len());
        target.samples.samples += 1;
        self.stored_frames += recorded;
    }
}

/// Win32StackFrameUnwinder over the copied stack [low, high). The first
/// frame is the interrupted instruction; later frames are return addresses,
/// recorded one byte back so they symbolize to the call site's function.
fn unwind(context: &mut Context, low: u64, high: u64, frames: &mut Vec<u64>) {
    for depth in 0..MAX_FRAMES {
        let pc = context.rip;
        if pc == 0 {
            break;
        }
        frames.push(if depth == 0 { pc } else { pc - 1 });
        let previous_rsp = context.rsp;
        if previous_rsp < low || previous_rsp >= high {
            break;
        }
        let mut image_base = 0u64;
        let entry = unsafe { RtlLookupFunctionEntry(pc, &mut image_base, std::ptr::null_mut()) };
        if !entry.is_null() {
            let mut handler_data = std::ptr::null_mut();
            let mut establisher_frame = 0u64;
            unsafe {
                RtlVirtualUnwind(
                    UNW_FLAG_NHANDLER,
                    image_base,
                    pc,
                    entry,
                    context,
                    &mut handler_data,
                    &mut establisher_frame,
                    std::ptr::null_mut(),
                )
            };
        } else if depth == 0 && previous_rsp + 8 <= high {
            // A leaf function has no unwind data: its return address is at
            // the stack pointer. Only the interrupted frame can be a leaf.
            context.rip = unsafe { *(previous_rsp as *const u64) };
            context.rsp = previous_rsp + 8;
        } else {
            break;
        }
        // The stack only grows toward lower addresses: each caller's frame
        // lies above its callee's.
        if context.rsp <= previous_rsp || context.rsp > high {
            break;
        }
    }
}

fn process_thread_ids() -> HashSet<u32> {
    let mut ids = HashSet::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return ids;
        }
        let process_id = GetCurrentProcessId();
        let mut entry: ThreadEntry32 = std::mem::zeroed();
        entry.size = std::mem::size_of::<ThreadEntry32>() as u32;
        if Thread32First(snapshot, &mut entry) != 0 {
            loop {
                if entry.owner_process_id == process_id {
                    ids.insert(entry.thread_id);
                }
                entry.size = std::mem::size_of::<ThreadEntry32>() as u32;
                if Thread32Next(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    ids
}

fn thread_alive(handle: Handle) -> bool {
    let mut exit_code = 0u32;
    unsafe { GetExitCodeThread(handle, &mut exit_code) != 0 && exit_code == STILL_ACTIVE }
}

/// The name std::thread::Builder set (SetThreadDescription).
fn thread_description(handle: Handle) -> String {
    let mut description: *mut u16 = std::ptr::null_mut();
    unsafe {
        if GetThreadDescription(handle, &mut description) < 0 || description.is_null() {
            return String::new();
        }
        let mut length = 0;
        while *description.add(length) != 0 {
            length += 1;
        }
        let name =
            String::from_utf16_lossy(std::slice::from_raw_parts(description, length));
        LocalFree(description.cast());
        name
    }
}

/// The thread's reserved stack range, read from its TEB.
fn stack_range(handle: Handle) -> Option<(u64, u64)> {
    if !thread_alive(handle) {
        return None;
    }
    unsafe {
        let mut information: ThreadBasicInformation = std::mem::zeroed();
        let status = NtQueryInformationThread(
            handle,
            THREAD_BASIC_INFORMATION_CLASS,
            (&mut information as *mut ThreadBasicInformation).cast(),
            std::mem::size_of::<ThreadBasicInformation>() as u32,
            std::ptr::null_mut(),
        );
        if status < 0 || information.teb_base_address.is_null() {
            return None;
        }
        let teb = information.teb_base_address as *const u8;
        let base = *(teb.add(TEB_STACK_BASE) as *const u64);
        let low = *(teb.add(TEB_DEALLOCATION_STACK) as *const u64);
        (low != 0 && low < base).then_some((low, base))
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

type SymSetOptionsFn = unsafe extern "system" fn(u32) -> u32;
type SymInitializeWFn = unsafe extern "system" fn(Handle, *const u16, i32) -> i32;
type SymCleanupFn = unsafe extern "system" fn(Handle) -> i32;
type SymFromAddrWFn = unsafe extern "system" fn(Handle, u64, *mut u64, *mut SymbolInfoW) -> i32;
type SymGetLineFromAddrW64Fn = unsafe extern "system" fn(Handle, u64, *mut u32, *mut ImagehlpLineW64) -> i32;

/// dbghelp IMAGEHLP_LINEW64.
#[repr(C)]
struct ImagehlpLineW64 {
    size_of_struct: u32,
    key: *mut c_void,
    line_number: u32,
    file_name: *mut u16,
    address: u64,
}

/// dbghelp is single-threaded; this serializes Rechrom's own sessions.
static DBGHELP: Mutex<()> = Mutex::new(());

pub struct Symbolizer {
    _lock: MutexGuard<'static, ()>,
    /// A process handle of our own: dbghelp keys sessions by handle, and the
    /// std backtrace printer may hold one on `GetCurrentProcess()`.
    process: Handle,
    cleanup: SymCleanupFn,
    from_address: SymFromAddrWFn,
    line_from_address: Option<SymGetLineFromAddrW64Fn>,
    executable: usize,
    module_names: HashMap<usize, String>,
    buffer: Vec<u64>,
}

impl Symbolizer {
    pub fn new() -> Result<Self, String> {
        let lock = DBGHELP.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        unsafe {
            let library = LoadLibraryExW(
                wide("dbghelp.dll").as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if library.is_null() {
                return Err("dbghelp.dll is not available".into());
            }
            let function = |name: &[u8]| {
                let address = GetProcAddress(library, name.as_ptr());
                if address.is_null() {
                    Err(format!(
                        "dbghelp.dll has no {}",
                        String::from_utf8_lossy(&name[..name.len() - 1])
                    ))
                } else {
                    Ok(address)
                }
            };
            let set_options: SymSetOptionsFn = std::mem::transmute(function(b"SymSetOptions\0")?);
            let initialize: SymInitializeWFn =
                std::mem::transmute(function(b"SymInitializeW\0")?);
            let cleanup: SymCleanupFn = std::mem::transmute(function(b"SymCleanup\0")?);
            let from_address: SymFromAddrWFn =
                std::mem::transmute(function(b"SymFromAddrW\0")?);
            let line_from_address: Option<SymGetLineFromAddrW64Fn> = function(
                b"SymGetLineFromAddrW64\0",
            )
            .ok()
            .map(|address| std::mem::transmute(address));
            let process = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                0,
                GetCurrentProcessId(),
            );
            if process.is_null() {
                return Err("OpenProcess failed for symbolization".into());
            }
            set_options(
                SYMOPT_UNDNAME
                    | SYMOPT_DEFERRED_LOADS
                    | SYMOPT_FAIL_CRITICAL_ERRORS
                    | SYMOPT_NO_PROMPTS,
            );
            let search_path = std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(|dir| dir.display().to_string()))
                .unwrap_or_default();
            if initialize(process, wide(&search_path).as_ptr(), 1) == 0 {
                CloseHandle(process);
                return Err("SymInitializeW failed".into());
            }
            Ok(Self {
                _lock: lock,
                process,
                cleanup,
                from_address,
                line_from_address,
                executable: GetModuleHandleW(std::ptr::null()) as usize,
                module_names: HashMap::new(),
                buffer: vec![
                    0;
                    (SYMBOL_NAME_OFFSET + 2 * MAX_SYM_NAME as usize + 2).div_ceil(8)
                ],
            })
        }
    }

    /// The source `file:line` of `address` when its module has line tables
    /// (debug = "line-tables-only" builds), else None.
    pub fn line(&mut self, address: u64) -> Option<String> {
        let line_from_address = self.line_from_address?;
        let mut info = ImagehlpLineW64 {
            size_of_struct: std::mem::size_of::<ImagehlpLineW64>() as u32,
            key: std::ptr::null_mut(),
            line_number: 0,
            file_name: std::ptr::null_mut(),
            address: 0,
        };
        let mut displacement = 0u32;
        unsafe {
            if line_from_address(self.process, address, &mut displacement, &mut info) == 0
                || info.file_name.is_null()
            {
                return None;
            }
            let mut length = 0usize;
            while *info.file_name.add(length) != 0 {
                length += 1;
            }
            let file = String::from_utf16_lossy(std::slice::from_raw_parts(info.file_name, length));
            let short = file.rsplit(['\\', '/']).next().unwrap_or(&file).to_owned();
            Some(format!("{short}:{}", info.line_number))
        }
    }

    pub fn symbol(&mut self, address: u64) -> String {
        let (module, module_name) = self.module(address);
        let info = self.buffer.as_mut_ptr() as *mut SymbolInfoW;
        let mut displacement = 0u64;
        let name = unsafe {
            std::ptr::write_bytes(info as *mut u8, 0, SYMBOL_NAME_OFFSET);
            (*info).size_of_struct = std::mem::size_of::<SymbolInfoW>() as u32;
            (*info).max_name_len = MAX_SYM_NAME;
            if (self.from_address)(self.process, address, &mut displacement, info) != 0 {
                let length = ((*info).name_len.min(MAX_SYM_NAME)) as usize;
                let name = (info as *const u8).add(SYMBOL_NAME_OFFSET) as *const u16;
                Some(String::from_utf16_lossy(std::slice::from_raw_parts(name, length)))
            } else {
                None
            }
        };
        match (name, module_name) {
            (Some(name), Some(module_name)) if module != self.executable => {
                format!("{module_name}!{name}")
            }
            (Some(name), _) => name,
            (None, Some(module_name)) => {
                format!("{module_name}+0x{:x}", address - module as u64)
            }
            (None, None) => format!("0x{address:x}"),
        }
    }

    fn module(&mut self, address: u64) -> (usize, Option<String>) {
        let mut module: Handle = std::ptr::null_mut();
        let found = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                address as usize as *const u16,
                &mut module,
            ) != 0
        };
        if !found || module.is_null() {
            return (0, None);
        }
        let key = module as usize;
        let name = self
            .module_names
            .entry(key)
            .or_insert_with(|| {
                let mut path = vec![0u16; 1024];
                let length =
                    unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
                let path = String::from_utf16_lossy(&path[..length as usize]);
                path.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
            })
            .clone();
        (key, (!name.is_empty()).then_some(name))
    }
}

impl Drop for Symbolizer {
    fn drop(&mut self) {
        unsafe {
            (self.cleanup)(self.process);
            CloseHandle(self.process);
        }
    }
}
