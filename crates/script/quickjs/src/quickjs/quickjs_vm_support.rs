// VM support for pure Rust temporary storage and the original operand enums. MIT.
use super::*;



pub(crate) const OP_SPECIAL_OBJECT_ARGUMENTS: i32 = 0;
pub(crate) const OP_SPECIAL_OBJECT_MAPPED_ARGUMENTS: i32 = 1;
pub(crate) const OP_SPECIAL_OBJECT_THIS_FUNC: i32 = 2;
pub(crate) const OP_SPECIAL_OBJECT_NEW_TARGET: i32 = 3;
pub(crate) const OP_SPECIAL_OBJECT_HOME_OBJECT: i32 = 4;
pub(crate) const OP_SPECIAL_OBJECT_VAR_OBJECT: i32 = 5;
pub(crate) const OP_SPECIAL_OBJECT_IMPORT_META: i32 = 6;
pub(crate) const FUNC_RET_AWAIT: i32 = 0;
pub(crate) const FUNC_RET_YIELD: i32 = 1;
pub(crate) const FUNC_RET_YIELD_STAR: i32 = 2;
pub(crate) const FUNC_RET_INITIAL_YIELD: i32 = 3;
// Rust owns the C alloca equivalent until the call frame returns. It uses
// the Rust allocator, so the JS runtime allocator trace remains unchanged.
// Alignment and contiguous value/var-ref layout match the original C frame.
pub(crate) unsafe fn vm_temp_allocate(
    storage: &mut Vec<core::mem::MaybeUninit<u64>>,
    size: usize,
    ctx: *mut JSContext,
) -> Option<*mut c_void> {
    let words = size.div_ceil(size_of::<u64>());
    if storage.try_reserve_exact(words).is_err() {
        JS_ThrowOutOfMemory(ctx);
        return None;
    }
    // The C operand stack is uninitialized alloca storage. JS_CallInternal
    // initializes copied arguments, locals and varrefs before publishing the
    // frame, and writes each operand before making it live. MaybeUninit keeps
    // the raw allocation valid without clearing unused operand-stack capacity.
    storage.set_len(words);
    Some(storage.as_mut_ptr().cast())
}
// C obtains every bytecode call frame from the native stack with `alloca`.
// A Vec-per-call translation makes hot JavaScript pay for TLS lookup, pool
// search and Vec ownership transfer at every nesting level, and starts
// allocating again as soon as the small cache is deeper than eight calls.
//
// Retain the same LIFO lifetime in one stable, thread-local backing store.
// Page owns its JavaScript runtime on one executor, calls nest on that owner
// thread, and the fixed Box never moves while frame pointers are live. A frame
// that exceeds the bounded arena keeps the existing fallible heap path.
pub(crate) const VM_CALL_FRAME_ARENA_WORDS: usize = 1024 * 1024 / size_of::<u64>();
pub(crate) struct VmCallFrameArena {
    pub(crate) words: Box<[core::mem::MaybeUninit<u64>], memory_allocator::MemoryAllocator>,
    pub(crate) used: usize,
}
impl VmCallFrameArena {
    pub(crate) fn new() -> Self {
        Self {
            words: VM_ARENA_OWNER.with(|owner| {
                Box::<[u64], _>::new_uninit_slice_in(
                    VM_CALL_FRAME_ARENA_WORDS, owner.get_or_init(Default::default).clone(),
                )
            }),
            used: 0,
        }
    }
}
/// Set once on the renderer's document sequence. All agents using this
/// scratch arena share its storage, including calls nested across realms.
/// No backing memory is requested until that sequence executes bytecode.
pub fn InitializeCallFrameArena(owner: memory_allocator::MemoryAllocator) {
    VM_ARENA_OWNER.with(|slot| {
        assert!(slot.set(owner).is_ok(), "QuickJS call frame arena already initialized");
    });
}

std::thread_local! {
    static VM_ARENA_OWNER: std::cell::OnceCell<memory_allocator::MemoryAllocator> =
        const { std::cell::OnceCell::new() };
    static VM_CALL_FRAME_ARENA: std::cell::RefCell<VmCallFrameArena> =
        std::cell::RefCell::new(VmCallFrameArena::new());
}
pub(crate) struct VmCallFrameStorage {
    pub(crate) words: Vec<core::mem::MaybeUninit<u64>>,
    pub(crate) arena_range: Option<(usize, usize)>,
}
impl VmCallFrameStorage {
    pub(crate) fn new() -> Self { Self { words: Vec::new(), arena_range: None } }
    pub(crate) unsafe fn allocate(&mut self, size: usize, ctx: *mut JSContext) -> Option<*mut c_void> {
        let words = size.div_ceil(size_of::<u64>());
        if self.arena_range.is_none() && self.words.capacity() == 0 && words != 0 {
            let allocated = VM_CALL_FRAME_ARENA.try_with(|arena| {
                let mut arena = arena.try_borrow_mut().ok()?;
                let start = arena.used;
                let end = start.checked_add(words)?;
                if end > arena.words.len() {
                    return None;
                }
                let pointer = arena.words.as_mut_ptr().add(start).cast();
                arena.used = end;
                Some((pointer, start, end))
            });
            if let Ok(Some((pointer, start, end))) = allocated {
                self.arena_range = Some((start, end));
                return Some(pointer);
            }
        }
        // Arena exhaustion preserves the former fallible allocation behavior.
        vm_temp_allocate(&mut self.words, size, ctx)
    }
}
impl Drop for VmCallFrameStorage {
    fn drop(&mut self) {
        let Some((start, end)) = self.arena_range.take() else {
            return;
        };
        let _ = VM_CALL_FRAME_ARENA.try_with(|arena| {
            if let Ok(mut arena) = arena.try_borrow_mut() {
                debug_assert_eq!(arena.used, end, "QuickJS call frames must unwind LIFO");
                arena.used = start;
            }
        });
    }
}
// c: quickjs.c:16999
pub(crate) unsafe fn JS_GetActiveFunction(ctx: *mut JSContext) -> JSValueConst {
    (*(*(*ctx).rt).current_stack_frame).cur_func
}
// c: quickjs.c:50373
pub(crate) unsafe fn JS_ThrowTypeErrorRevokedProxy(ctx: *mut JSContext) -> JSValue {
    JS_ThrowTypeError(ctx, c"revoked proxy".as_ptr())
}
// C macro pointer accessor used by the manually translated call helpers.
#[inline]
pub(crate) unsafe fn JS_VALUE_GET_OBJ(val: JSValueConst) -> *mut JSObject {
    JS_VALUE_GET_PTR(val).cast()
}
// c: quickjs.c:14568
pub(crate) unsafe fn js_pow(a: f64, b: f64) -> f64 {
    if !b.is_finite() && a.abs() == 1.0 { JS_FLOAT64_NAN } else { a.powf(b) }
}
// c: quickjs.c:15602. The equality algorithm groups all numeric tags.
pub(crate) fn tag_is_number(tag: u32) -> JS_BOOL {
    (tag == JS_TAG_INT as u32 || tag == JS_TAG_FLOAT64 as u32
        || tag == JS_TAG_BIG_INT as u32 || tag == JS_TAG_SHORT_BIG_INT as u32) as JS_BOOL
}

// V8 96550751 src/interpreter/interpreter-assembler.cc:831-890 saves the
// bytecode offset across JS calls. Preserve the QuickJS call and return
// semantics (quickjs.c:17860-17877, 18216-18228, 18252-18264). WebAssembly
// has a second, host-controlled call stack with no guest-visible limit.
// Once calls are deep, dispatch ordinary bytecode children in the same
// interpreter loop. Native, constructor and generator entries retain their
// existing calling convention. Keep charging the measured Web frame size
// against the runtime stack budget even when the host frame is elided.
pub(crate) const VM_WEB_FRAME_BYTES: usize = 1024;

#[inline(always)]
pub(crate) unsafe fn vm_suspend_call(rt: *mut JSRuntime, callee: JSValue) -> bool {
    cfg!(target_arch = "wasm32")
        && (*rt).stack_top.saturating_sub(js_get_stack_pointer()) >= 64 * 1024
        && JS_IsObject(callee) != 0
        && (*JS_VALUE_GET_OBJ(callee)).class_id as i32 == JS_CLASS_BYTECODE_FUNCTION as i32
}
