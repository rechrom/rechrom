// quickjs.c:48486-48493 and libregexp.h embedding contract. MIT.
use super::*;


#[repr(C)]
pub(crate) struct ValueBuffer {
    pub(crate) ctx: *mut JSContext,
    pub(crate) arr: *mut JSValue,
    pub(crate) def: [JSValue; 4],
    pub(crate) len: i32,
    pub(crate) size: i32,
    pub(crate) error_status: i32,
}
pub(crate) unsafe fn regexp_strlen(text: *const c_char) -> usize {
    core::ffi::CStr::from_ptr(text).to_bytes().len()
}
pub(crate) unsafe fn regexp_strchr(text: *const c_char, value: i32) -> *mut c_char {
    let needle = value as u8;
    match core::ffi::CStr::from_ptr(text).to_bytes_with_nul().iter().position(|&x| x == needle) {
        Some(i) => text.add(i).cast_mut(),
        None => ptr::null_mut(),
    }
}
pub(crate) unsafe fn regexp_escape_hex(dst: *mut c_char, capacity: usize, value: u32, width: usize) -> i32 {
    let hex_digit_count = ((32 - value.leading_zeros()) as usize).div_ceil(4).max(1).max(width);
    let mut bytes = [0u8; 16];
    bytes[0] = b'\\';
    bytes[1] = if width == 2 { b'x' } else { b'u' };
    let hex = b"0123456789abcdef";
    for i in 0..hex_digit_count {
        bytes[i + 2] = hex[((value >> (4 * (hex_digit_count - i - 1))) & 15) as usize];
    }
    let len = hex_digit_count + 2;
    if capacity != 0 {
        let written = len.min(capacity - 1);
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast(), written);
        *dst.add(written) = 0;
    }
    len as i32
}

// C uses embedding-supplied global callbacks. The pure Rust regexp crate
// receives the same callbacks through LREHost, preserving the original opaque
// context and allocator/stack/interrupt policies without global mutable state.
pub(crate) unsafe fn lre_compile(
    plen: *mut i32, error: *mut c_char, error_size: i32,
    text: *const c_char, text_len: usize, flags: i32, opaque: *mut c_void,
) -> *mut u8 {
    let mut host = crate::libregexp_header::LREHost {
        opaque,
        check_stack_overflow: lre_check_stack_overflow,
        check_timeout: lre_check_timeout,
        realloc: lre_realloc,
    };
    crate::libregexp::lre_compile_for_browser(
        plen, error, error_size, text, text_len, flags,
        ptr::addr_of_mut!(host).cast(),
    )
}
// Embedder-only legacy RegExp statics (RegExp.$1..$9, input, lastMatch,
// lastParen, leftContext, rightContext). Official QuickJS has none; browsers
// keep them in the engine beside the matcher (V8 RegExpLastMatchInfo, updated
// by RegExpBuiltinExec on every successful native match). Recording here, at
// the two native match sites (js_regexp_exec and the js_regexp_replace fast
// path), keeps RegExp.prototype.exec the original C function, so
// js_is_standard_regexp and the Symbol.replace fast path stay reachable, and
// derives the substrings lazily when a static is read instead of per match.
pub(crate) const JS_REGEXP_LEGACY_GROUPS: usize = 10;
#[repr(C)]
pub(crate) struct JSRegExpLegacyStatics {
    // Zeroed by JS_NewContextRaw (js_mallocz_rt): no match recorded, and the
    // two values are the non-refcounted JS_TAG_INT zero.
    pub(crate) has_match: i32,
    pub(crate) capture_count: i32,
    // Subject string of the last successful native match.
    pub(crate) subject: JSValue,
    // RegExp.input / RegExp.$_ (the subject, or the last value assigned).
    pub(crate) input: JSValue,
    // Start/end code-unit indices of groups 0..9; -1 for an unmatched group.
    pub(crate) captures: [i32; 2 * JS_REGEXP_LEGACY_GROUPS],
    // Start/end of the last group (lastParen); -1 when absent or unmatched.
    pub(crate) last_paren: [i32; 2],
}
pub(crate) unsafe fn js_regexp_legacy_free(ctx: *mut JSContext) {
    let statics = ptr::addr_of_mut!((*ctx).regexp_legacy);
    JS_FreeValue(ctx, (*statics).subject);
    JS_FreeValue(ctx, (*statics).input);
    (*statics).subject = JS_MKVAL(JS_TAG_INT, 0);
    (*statics).input = JS_MKVAL(JS_TAG_INT, 0);
    (*statics).has_match = 0;
}
/// Record a successful native match of `str_val` (a JS_TAG_STRING value
/// borrowed from the caller) whose `capture` pointers index `str_buf`.
pub(crate) unsafe fn js_regexp_legacy_record(
    ctx: *mut JSContext, str_val: JSValueConst, capture: *mut *mut u8,
    capture_count: i32, str_buf: *mut u8, shift: i32,
) {
    let statics = ptr::addr_of_mut!((*ctx).regexp_legacy);
    // The same subject is matched repeatedly by global replace/match loops:
    // swap the retained string only when it changes.
    if (*statics).subject.tag != str_val.tag
        || JS_VALUE_GET_PTR((*statics).subject) != JS_VALUE_GET_PTR(str_val)
    {
        let old = (*statics).subject;
        (*statics).subject = JS_DupValue(ctx, str_val);
        JS_FreeValue(ctx, old);
    }
    if (*statics).input.tag != str_val.tag
        || JS_VALUE_GET_PTR((*statics).input) != JS_VALUE_GET_PTR(str_val)
    {
        let old = (*statics).input;
        (*statics).input = JS_DupValue(ctx, str_val);
        JS_FreeValue(ctx, old);
    }
    let index = |p: *mut u8| -> i32 {
        if p.is_null() { -1 } else { (p.offset_from(str_buf) as i64 >> shift) as i32 }
    };
    for i in 0..JS_REGEXP_LEGACY_GROUPS {
        let (start, end) = if (i as i32) < capture_count {
            let s = *capture.add(2 * i);
            let e = *capture.add(2 * i + 1);
            if s.is_null() || e.is_null() { (-1, -1) } else { (index(s), index(e)) }
        } else {
            (-1, -1)
        };
        (*statics).captures[2 * i] = start;
        (*statics).captures[2 * i + 1] = end;
    }
    (*statics).last_paren = [-1, -1];
    if capture_count > 1 {
        let last = (capture_count - 1) as usize;
        let s = *capture.add(2 * last);
        let e = *capture.add(2 * last + 1);
        if !s.is_null() && !e.is_null() {
            (*statics).last_paren = [index(s), index(e)];
        }
    }
    (*statics).capture_count = capture_count;
    (*statics).has_match = 1;
}
unsafe fn js_regexp_legacy_substring(ctx: *mut JSContext, start: i32, end: i32) -> JSValue {
    let statics = ptr::addr_of_mut!((*ctx).regexp_legacy);
    if (*statics).has_match == 0 || start < 0 || end < start
        || JS_VALUE_GET_TAG((*statics).subject) != JS_TAG_STRING
    {
        return JS_AtomToString(ctx, crate::quickjs_atom::JS_ATOM_empty_string);
    }
    js_sub_string(ctx, JS_VALUE_GET_PTR((*statics).subject).cast(), start, end)
}
/// Read one legacy static: 0 input, 1 lastMatch, 2 lastParen, 3 leftContext,
/// 4 rightContext, 5..=13 $1..$9. Values never recorded read as "".
pub unsafe fn JS_GetRegExpLegacyStatic(ctx: *mut JSContext, which: i32) -> JSValue {
    let statics = ptr::addr_of_mut!((*ctx).regexp_legacy);
    match which {
        0 => {
            if JS_VALUE_GET_TAG((*statics).input) == JS_TAG_STRING {
                JS_DupValue(ctx, (*statics).input)
            } else {
                JS_AtomToString(ctx, crate::quickjs_atom::JS_ATOM_empty_string)
            }
        }
        1 => js_regexp_legacy_substring(ctx, (*statics).captures[0], (*statics).captures[1]),
        2 => js_regexp_legacy_substring(ctx, (*statics).last_paren[0], (*statics).last_paren[1]),
        3 => {
            let start = (*statics).captures[0];
            js_regexp_legacy_substring(ctx, if start < 0 { -1 } else { 0 }, start)
        }
        4 => {
            let end = (*statics).captures[1];
            let len = if JS_VALUE_GET_TAG((*statics).subject) == JS_TAG_STRING {
                (*JS_VALUE_GET_PTR((*statics).subject).cast::<JSString>()).len() as i32
            } else {
                -1
            };
            js_regexp_legacy_substring(ctx, end, len)
        }
        5..=13 => {
            let group = (which - 4) as usize;
            js_regexp_legacy_substring(
                ctx, (*statics).captures[2 * group], (*statics).captures[2 * group + 1],
            )
        }
        _ => JS_AtomToString(ctx, crate::quickjs_atom::JS_ATOM_empty_string),
    }
}
/// RegExp.input setter: ToString(value) becomes the input; the match record
/// (and so lastMatch / contexts) is unchanged. Returns -1 on exception.
pub unsafe fn JS_SetRegExpLegacyInput(ctx: *mut JSContext, value: JSValueConst) -> i32 {
    let str_val = JS_ToString(ctx, value);
    if JS_IsException(str_val) != 0 {
        return -1;
    }
    let statics = ptr::addr_of_mut!((*ctx).regexp_legacy);
    let old = (*statics).input;
    (*statics).input = str_val;
    JS_FreeValue(ctx, old);
    0
}
// Embedder-only RegExp compilation cache. Official QuickJS runs lre_compile
// for every RegExp it creates from a source string (`new RegExp(src, flags)`,
// String.prototype.match / matchAll / search with a string pattern). V8 keeps
// compiled regular expressions in a compilation cache keyed by (source,
// flags): RegExp::Compile (v8/src/regexp/regexp.cc) asks
// CompilationCache::LookupRegExp before parsing and stores its result with
// CompilationCache::PutRegExp (v8/src/codegen/compilation-cache.h,
// CompilationCacheRegExp). Library code that builds the same pattern on every
// call (escaping helpers, `new RegExp(name, 'i')` in render paths) then pays
// the Unicode class construction of lre_compile (cr_op, cr_invert,
// unicode_case1) once.
//
// The cached value is exactly the bytecode JSString js_compile_regexp returns.
// RegExp objects already share one bytecode string by reference (RegExp(re)
// and RegExp.prototype.compile dup it), lre_exec only reads it, and lastIndex,
// the pattern string and the legacy statics are per object or per context, so
// handing several objects the same bytecode changes no observable behaviour.
// The key is the exact byte string lre_compile parsed (its encoding already
// depends on the u / v flags) plus every flag bit, since the flags are encoded
// in the bytecode header.
pub(crate) const JS_REGEXP_COMPILE_CACHE_SIZE: usize = 64;
// Longer sources are compiled every time instead of being retained.
const JS_REGEXP_COMPILE_CACHE_MAX_SOURCE: usize = 16 * 1024;
#[repr(C)]
pub(crate) struct JSRegExpCompileCacheEntry {
    // Zeroed by JS_NewContextRaw (js_mallocz_rt): both null means empty.
    // `source` is an 8-bit JSString holding the parsed source bytes.
    pub(crate) source: *mut JSString,
    pub(crate) bytecode: *mut JSString,
    pub(crate) flags: i32,
    pub(crate) hash: u32,
    pub(crate) last_use: u32,
}
#[repr(C)]
pub(crate) struct JSRegExpCompileCache {
    // Off until the embedder enables it (JS_EnableRegExpCompileCache), so a
    // context created by JS_NewContext keeps official QuickJS's allocation
    // behaviour, which the C differential tests compare.
    pub(crate) enabled: i32,
    pub(crate) clock: u32,
    pub(crate) entries: [JSRegExpCompileCacheEntry; JS_REGEXP_COMPILE_CACHE_SIZE],
}
/// Enable (or disable and release) the compiled-RegExp cache of `ctx`.
pub unsafe fn JS_EnableRegExpCompileCache(ctx: *mut JSContext, enable: bool) {
    if !enable {
        js_regexp_compile_cache_free(ctx);
    }
    (*ctx).regexp_compile_cache.enabled = enable as i32;
}
pub(crate) unsafe fn js_regexp_compile_cache_hash(text: *const c_char, len: usize, flags: i32) -> u32 {
    let bytes = core::slice::from_raw_parts(text.cast::<u8>(), len);
    let mut hash = 0x811c_9dc5u32 ^ (flags as u32);
    for &byte in bytes {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}
unsafe fn js_regexp_compile_cache_source_equals(
    source: *mut JSString, text: *const c_char, len: usize,
) -> bool {
    (*source).is_wide_char() == 0
        && (*source).len() as usize == len
        && core::slice::from_raw_parts(ptr::addr_of!((*source).u).cast::<u8>(), len)
            == core::slice::from_raw_parts(text.cast::<u8>(), len)
}
/// CompilationCache::LookupRegExp: a new reference to the bytecode compiled
/// earlier for these exact source bytes and flags.
pub(crate) unsafe fn js_regexp_compile_cache_lookup(
    ctx: *mut JSContext, text: *const c_char, len: usize, flags: i32, hash: u32,
) -> Option<JSValue> {
    let cache = ptr::addr_of_mut!((*ctx).regexp_compile_cache);
    if (*cache).enabled == 0 {
        return None;
    }
    for i in 0..JS_REGEXP_COMPILE_CACHE_SIZE {
        let entry = ptr::addr_of_mut!((*cache).entries[i]);
        if (*entry).bytecode.is_null()
            || (*entry).hash != hash
            || (*entry).flags != flags
            || !js_regexp_compile_cache_source_equals((*entry).source, text, len)
        {
            continue;
        }
        (*cache).clock = (*cache).clock.wrapping_add(1);
        (*entry).last_use = (*cache).clock;
        return Some(JS_DupValue(ctx, JS_MKPTR(JS_TAG_STRING, (*entry).bytecode.cast())));
    }
    None
}
/// The cache key for a source about to be compiled, allocated without
/// throwing (null when the source is not retained or memory is short).
pub(crate) unsafe fn js_regexp_compile_cache_key(
    ctx: *mut JSContext, text: *const c_char, len: usize,
) -> *mut JSString {
    if (*ctx).regexp_compile_cache.enabled == 0 || len > JS_REGEXP_COMPILE_CACHE_MAX_SOURCE {
        return ptr::null_mut();
    }
    let source = js_alloc_string_rt((*ctx).rt, len as i32, 0);
    if source.is_null() {
        return ptr::null_mut();
    }
    let dst = ptr::addr_of_mut!((*source).u).cast::<u8>();
    ptr::copy_nonoverlapping(text.cast::<u8>(), dst, len);
    *dst.add(len) = 0;
    source
}
pub(crate) unsafe fn js_regexp_compile_cache_key_free(ctx: *mut JSContext, key: *mut JSString) {
    if !key.is_null() {
        JS_FreeValueRT((*ctx).rt, JS_MKPTR(JS_TAG_STRING, key.cast()));
    }
}
/// CompilationCache::PutRegExp: retain `bytecode` (borrowed) under `key`
/// (owned), replacing the least recently used entry when full.
pub(crate) unsafe fn js_regexp_compile_cache_insert(
    ctx: *mut JSContext, key: *mut JSString, flags: i32, hash: u32, bytecode: JSValueConst,
) {
    if key.is_null() {
        return;
    }
    if JS_VALUE_GET_TAG(bytecode) != JS_TAG_STRING {
        js_regexp_compile_cache_key_free(ctx, key);
        return;
    }
    let cache = ptr::addr_of_mut!((*ctx).regexp_compile_cache);
    let mut victim = 0;
    for i in 0..JS_REGEXP_COMPILE_CACHE_SIZE {
        let entry = ptr::addr_of!((*cache).entries[i]);
        if (*entry).bytecode.is_null() {
            victim = i;
            break;
        }
        let oldest = ptr::addr_of!((*cache).entries[victim]);
        if (*cache).clock.wrapping_sub((*entry).last_use)
            > (*cache).clock.wrapping_sub((*oldest).last_use)
        {
            victim = i;
        }
    }
    let entry = ptr::addr_of_mut!((*cache).entries[victim]);
    js_regexp_compile_cache_entry_free(ctx, entry);
    (*cache).clock = (*cache).clock.wrapping_add(1);
    (*entry).source = key;
    (*entry).bytecode = JS_VALUE_GET_PTR(JS_DupValue(ctx, bytecode)).cast();
    (*entry).flags = flags;
    (*entry).hash = hash;
    (*entry).last_use = (*cache).clock;
}
unsafe fn js_regexp_compile_cache_entry_free(ctx: *mut JSContext, entry: *mut JSRegExpCompileCacheEntry) {
    let rt = (*ctx).rt;
    if !(*entry).source.is_null() {
        JS_FreeValueRT(rt, JS_MKPTR(JS_TAG_STRING, (*entry).source.cast()));
    }
    if !(*entry).bytecode.is_null() {
        JS_FreeValueRT(rt, JS_MKPTR(JS_TAG_STRING, (*entry).bytecode.cast()));
    }
    (*entry).source = ptr::null_mut();
    (*entry).bytecode = ptr::null_mut();
}
pub(crate) unsafe fn js_regexp_compile_cache_free(ctx: *mut JSContext) {
    let cache = ptr::addr_of_mut!((*ctx).regexp_compile_cache);
    for i in 0..JS_REGEXP_COMPILE_CACHE_SIZE {
        js_regexp_compile_cache_entry_free(ctx, ptr::addr_of_mut!((*cache).entries[i]));
    }
}
pub(crate) unsafe fn lre_exec(
    capture: *mut *mut u8, bytecode: *const u8, text: *const u8,
    index: i32, len: i32, wide: i32, opaque: *mut c_void,
) -> i32 {
    let mut host = crate::libregexp_header::LREHost {
        opaque,
        check_stack_overflow: lre_check_stack_overflow,
        check_timeout: lre_check_timeout,
        realloc: lre_realloc,
    };
    let ctx = opaque.cast::<JSContext>();
    crate::libregexp::lre_exec_with_backtrack_limit(
        capture, bytecode, text, index, len, wide, ptr::addr_of_mut!(host).cast(),
        (*(*ctx).rt).regexp_backtrack_limit,
    )
}
