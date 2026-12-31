// quickjs.c:7504-7795. MIT. Awaiting full DefineProperty and the production
// string/object/context path. Stable Rust replaces C varargs with typed
// messages; the 256-byte message buffer and truncation remain unchanged.
use super::*;
pub enum JSErrorMessage<'a> {
    C(*const c_char),
    Args(core::fmt::Arguments<'a>),
    Pieces(&'a [&'a [u8]]),
}
impl<'a> From<*const c_char> for JSErrorMessage<'a> {
    fn from(p: *const c_char) -> Self {
        Self::C(p)
    }
}
impl<'a> From<core::fmt::Arguments<'a>> for JSErrorMessage<'a> {
    fn from(a: core::fmt::Arguments<'a>) -> Self {
        Self::Args(a)
    }
}
pub(crate) struct ErrorBufferWriter<'a> {
    pub(crate) buf: &'a mut [u8],
    pub(crate) pos: usize,
}
impl core::fmt::Write for ErrorBufferWriter<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let remaining = self.buf.len().saturating_sub(self.pos);
        let n = remaining.min(text.len());
        self.buf[self.pos..self.pos + n].copy_from_slice(&text.as_bytes()[..n]);
        self.pos += n;
        Ok(())
    }
}
pub(crate) unsafe fn format_error_message(buf: &mut [u8; 256], message: JSErrorMessage<'_>) {
    match message {
        JSErrorMessage::C(p) => {
            let bytes = core::ffi::CStr::from_ptr(p).to_bytes();
            let n = bytes.len().min(255);
            buf[..n].copy_from_slice(&bytes[..n]);
            buf[n] = 0;
        }
        JSErrorMessage::Args(args) => {
            let mut writer = ErrorBufferWriter {
                buf: &mut buf[..255],
                pos: 0,
            };
            core::fmt::write(&mut writer, args).expect("bounded error writer");
            let n = writer.pos;
            buf[n] = 0;
        }
        JSErrorMessage::Pieces(parts) => {
            let mut pos = 0;
            for part in parts {
                let n = part.len().min(255 - pos);
                buf[pos..pos + n].copy_from_slice(&part[..n]);
                pos += n;
            }
            buf[pos] = 0;
        }
    }
}
pub(crate) unsafe fn get_prop_string(ctx: *mut JSContext, obj: JSValueConst, prop: JSAtom) -> *const c_char {
    if JS_VALUE_GET_TAG(obj) != JS_TAG_OBJECT {
        return ptr::null();
    }
    let mut p = JS_VALUE_GET_PTR(obj).cast::<JSObject>();
    let mut pr = ptr::null_mut();
    let mut prs = find_own_property(&mut pr, p, prop);
    if prs.is_null() {
        p = (*(*p).shape).proto;
        if p.is_null() {
            return ptr::null();
        }
        prs = find_own_property(&mut pr, p, prop);
        if prs.is_null() {
            return ptr::null();
        }
    }
    if (*prs).flags() as i32 & JS_PROP_TMASK != JS_PROP_NORMAL {
        return ptr::null();
    }
    let val = (*pr).u.value;
    if JS_VALUE_GET_TAG(val) != JS_TAG_STRING {
        return ptr::null();
    }
    JS_ToCStringLen2(ctx, ptr::null_mut(), val, 0)
}
pub(crate) const JS_BACKTRACE_FLAG_SKIP_FIRST_LEVEL: i32 = 1 << 0;
// A raw C string goes to DynBuf as bytes, preserving surrogate UTF-8 and NUL
// termination semantics. Numeric printf sites use the existing typed adapter.
pub(crate) unsafe fn backtrace_printf_s(
    s: *mut crate::cutils_header::DynBuf,
    prefix: &[u8],
    text: *const c_char,
) {
    let bytes = core::ffi::CStr::from_ptr(text).to_bytes();
    crate::cutils::dbuf_printf(s, |dst, cap| {
        let len = prefix.len().wrapping_add(bytes.len());
        if cap != 0 {
            let first = prefix.len().min(cap - 1);
            ptr::copy_nonoverlapping(prefix.as_ptr(), dst, first);
            let second = bytes.len().min((cap - 1).saturating_sub(first));
            ptr::copy_nonoverlapping(bytes.as_ptr(), dst.add(first), second);
            *dst.add(first + second) = 0;
        }
        len as i32
    });
}
pub(crate) unsafe fn backtrace_puts(s: *mut crate::cutils_header::DynBuf, text: *const c_char) {
    backtrace_printf_s(s, b"", text);
}
pub(crate) unsafe fn build_backtrace(
    ctx: *mut JSContext,
    error_obj: JSValueConst,
    filename: *const c_char,
    line_num: i32,
    col_num: i32,
    backtrace_flags: i32,
) {
    js_host_error_creation(ctx, error_obj, filename, line_num, col_num);
    use crate::cutils::{dbuf_printf_args, dbuf_putc};
    use crate::quickjs_atom::{
        JS_ATOM_columnNumber, JS_ATOM_fileName, JS_ATOM_lineNumber, JS_ATOM_stack,
    };
    if JS_IsObject(error_obj) == 0 {
        return;
    }
    let v8_stack = (*(*ctx).rt).v8_error_stack != 0;
    let mut dbuf: crate::cutils_header::DynBuf = core::mem::zeroed();
    js_dbuf_init(ctx, &mut dbuf);
    let flags = JS_PROP_WRITABLE | JS_PROP_CONFIGURABLE;
    if v8_stack {
        // V8 ErrorUtils::FormatStackTrace: the header line, then one
        // "\n    at ..." per frame. The separator written here is removed
        // with the final frame's line end below when there is no frame.
        append_v8_stack_header(ctx, &mut dbuf, error_obj);
        dbuf_putc(&mut dbuf, b'\n');
    }
    if !filename.is_null() {
        backtrace_printf_s(&mut dbuf, b"    at ", filename);
        if line_num != -1 {
            dbuf_printf_args(&mut dbuf, format_args!(":{}:{}", line_num, col_num));
        }
        dbuf_putc(&mut dbuf, b'\n');
        let str = JS_NewStringLen(
            ctx,
            filename,
            core::ffi::CStr::from_ptr(filename).to_bytes().len(),
        );
        if JS_IsException(str) != 0 {
            return;
        }
        if JS_DefinePropertyValue(ctx, error_obj, JS_ATOM_fileName, str, flags) < 0
            || JS_DefinePropertyValue(
                ctx,
                error_obj,
                JS_ATOM_lineNumber,
                JS_NewInt32(ctx, line_num),
                flags,
            ) < 0
            || JS_DefinePropertyValue(
                ctx,
                error_obj,
                JS_ATOM_columnNumber,
                JS_NewInt32(ctx, col_num),
                flags,
            ) < 0
        {
            return;
        }
    }
    append_backtrace_frames(ctx, &mut dbuf, backtrace_flags, ptr::null_mut());
    let str = finish_backtrace_string(ctx, &mut dbuf, v8_stack);
    JS_DefinePropertyValue(ctx, error_obj, JS_ATOM_stack, str, flags);
}
/// One "    at name (file:line:col)\n" line per stack frame, innermost
/// first. `skip_until`, when not null, drops every frame up to and including
/// the first one running that function (V8 FrameSkipMode SKIP_UNTIL_SEEN).
unsafe fn append_backtrace_frames(
    ctx: *mut JSContext,
    dbuf: *mut crate::cutils_header::DynBuf,
    mut backtrace_flags: i32,
    mut skip_until: *mut JSObject,
) {
    use crate::cutils::{dbuf_printf_args, dbuf_putc};
    use crate::quickjs_atom::JS_ATOM_name;
    let mut sf = (*(*ctx).rt).current_stack_frame;
    while !sf.is_null() {
        if (*sf).js_mode & JS_MODE_BACKTRACE_BARRIER != 0 {
            break;
        }
        if backtrace_flags & JS_BACKTRACE_FLAG_SKIP_FIRST_LEVEL != 0 {
            backtrace_flags &= !JS_BACKTRACE_FLAG_SKIP_FIRST_LEVEL;
            sf = (*sf).prev_frame;
            continue;
        }
        if !skip_until.is_null() {
            if JS_VALUE_GET_TAG((*sf).cur_func) == JS_TAG_OBJECT
                && JS_VALUE_GET_PTR((*sf).cur_func).cast::<JSObject>() == skip_until
            {
                skip_until = ptr::null_mut();
            }
            sf = (*sf).prev_frame;
            continue;
        }
        let func_name_str = get_prop_string(ctx, (*sf).cur_func, JS_ATOM_name);
        let str1 = if func_name_str.is_null() || *func_name_str == 0 {
            c"<anonymous>".as_ptr()
        } else {
            func_name_str
        };
        backtrace_printf_s(dbuf, b"    at ", str1);
        JS_FreeCString(ctx, func_name_str);
        let p = JS_VALUE_GET_PTR((*sf).cur_func).cast::<JSObject>();
        if js_class_has_bytecode((*p).class_id as u32) != 0 {
            let b = (*p).u.func.function_bytecode;
            if (*b).has_debug() != 0 {
                let mut col_num1 = 0;
                let line_num1 = find_line_num(
                    ctx,
                    b,
                    ((*sf).cur_pc.offset_from((*b).byte_code_buf) - 1) as u32,
                    &mut col_num1,
                );
                let atom_str = JS_AtomToCStringLen(ctx, ptr::null_mut(), (*b).debug.filename);
                backtrace_printf_s(
                    dbuf,
                    b" (",
                    if atom_str.is_null() {
                        c"<null>".as_ptr()
                    } else {
                        atom_str
                    },
                );
                JS_FreeCString(ctx, atom_str);
                if line_num1 != 0 {
                    dbuf_printf_args(dbuf, format_args!(":{}:{}", line_num1, col_num1));
                }
                dbuf_putc(dbuf, b')');
            }
        } else {
            backtrace_puts(dbuf, c" (native)".as_ptr());
        }
        dbuf_putc(dbuf, b'\n');
        sf = (*sf).prev_frame;
    }
}
/// The stack string built in `dbuf`, which is freed. V8 stacks end with the
/// last frame, without the line end QuickJS leaves after every frame.
unsafe fn finish_backtrace_string(
    ctx: *mut JSContext,
    dbuf: *mut crate::cutils_header::DynBuf,
    v8_stack: bool,
) -> JSValue {
    use crate::cutils::{dbuf_error, dbuf_free, dbuf_putc};
    if v8_stack && (*dbuf).size > 0 && *(*dbuf).buf.add((*dbuf).size - 1) == b'\n' {
        (*dbuf).size -= 1;
    }
    dbuf_putc(dbuf, 0);
    let str = if dbuf_error(dbuf) != 0 {
        JS_NULL
    } else {
        JS_NewStringLen(
            ctx,
            (*dbuf).buf.cast(),
            core::ffi::CStr::from_ptr((*dbuf).buf.cast()).to_bytes().len(),
        )
    };
    dbuf_free(dbuf);
    str
}
/// V8 ErrorUtils::FormatStackTrace (v8/src/execution/messages.cc) starts the
/// formatted stack with ErrorUtils::ToString(error), the
/// Error.prototype.toString rule over the error's `name` and `message`. When
/// that throws, V8 formats the thrown value instead as "<error: ...>", or
/// writes "<error>" when that throws too. Any exception pending around the
/// capture (the error being unwound) is kept.
unsafe fn append_v8_stack_header(
    ctx: *mut JSContext,
    dbuf: *mut crate::cutils_header::DynBuf,
    error_obj: JSValueConst,
) {
    use crate::cutils::{dbuf_put, dbuf_putc, dbuf_putstr};
    let rt = (*ctx).rt;
    let saved = (*rt).current_exception;
    let saved_uncatchable = (*rt).current_exception_is_uncatchable;
    (*rt).current_exception = JS_UNINITIALIZED;
    let mut header = js_error_toString(ctx, error_obj, 0, ptr::null_mut());
    let mut wrapped = false;
    if JS_IsException(header) != 0 {
        let thrown = (*rt).current_exception;
        (*rt).current_exception = JS_UNINITIALIZED;
        header = if JS_IsObject(thrown) != 0 {
            js_error_toString(ctx, thrown, 0, ptr::null_mut())
        } else {
            JS_EXCEPTION
        };
        JS_FreeValue(ctx, thrown);
        wrapped = true;
    }
    if JS_IsException(header) != 0 {
        dbuf_putstr(dbuf, c"<error>".as_ptr());
    } else {
        let mut len = 0usize;
        let text = JS_ToCStringLen2(ctx, &mut len, header, 0);
        JS_FreeValue(ctx, header);
        if wrapped {
            dbuf_putstr(dbuf, c"<error: ".as_ptr());
        }
        if !text.is_null() {
            dbuf_put(dbuf, text.cast(), len);
            JS_FreeCString(ctx, text);
        }
        if wrapped {
            dbuf_putc(dbuf, b'>');
        }
    }
    JS_FreeValue(ctx, (*rt).current_exception);
    (*rt).current_exception = saved;
    (*rt).current_exception_is_uncatchable = saved_uncatchable;
}
/// V8 extension Error.captureStackTrace(targetObject[, constructorOpt])
/// (v8/src/builtins/builtins-error.cc ErrorCaptureStackTrace): defines
/// `stack` on the target, formatted as for an error created here; frames
/// above and including `constructorOpt`, when it is a function, are omitted.
pub(crate) unsafe fn js_error_captureStackTrace(
    ctx: *mut JSContext,
    _this_val: JSValueConst,
    argc: i32,
    argv: *mut JSValueConst,
) -> JSValue {
    let object = if argc > 0 { *argv } else { JS_UNDEFINED };
    if JS_IsObject(object) == 0 {
        // MessageTemplate::kInvalidArgument.
        return JS_ThrowTypeError(ctx, c"invalid_argument".as_ptr());
    }
    let caller = if argc > 1 { *argv.add(1) } else { JS_UNDEFINED };
    let skip_until = if JS_IsFunction(ctx, caller) != 0 {
        JS_VALUE_GET_PTR(caller).cast::<JSObject>()
    } else {
        ptr::null_mut()
    };
    let mut dbuf: crate::cutils_header::DynBuf = core::mem::zeroed();
    js_dbuf_init(ctx, &mut dbuf);
    append_v8_stack_header(ctx, &mut dbuf, object);
    crate::cutils::dbuf_putc(&mut dbuf, b'\n');
    // The first frame is this builtin's own.
    append_backtrace_frames(
        ctx,
        &mut dbuf,
        JS_BACKTRACE_FLAG_SKIP_FIRST_LEVEL,
        skip_until,
    );
    let stack = finish_backtrace_string(ctx, &mut dbuf, true);
    if JS_IsException(stack) != 0 {
        return JS_EXCEPTION;
    }
    if JS_DefinePropertyValue(
        ctx,
        object,
        crate::quickjs_atom::JS_ATOM_stack,
        stack,
        JS_PROP_WRITABLE | JS_PROP_CONFIGURABLE | JS_PROP_THROW,
    ) < 0
    {
        return JS_EXCEPTION;
    }
    JS_UNDEFINED
}
pub(crate) unsafe fn is_backtrace_needed(_ctx: *mut JSContext, obj: JSValueConst) -> JS_BOOL {
    if JS_VALUE_GET_TAG(obj) != JS_TAG_OBJECT {
        return 0;
    }
    let p = JS_VALUE_GET_PTR(obj).cast::<JSObject>();
    if (*p).class_id as u32 != JS_CLASS_ERROR {
        return 0;
    }
    find_own_property1(p, crate::quickjs_atom::JS_ATOM_stack).is_null() as i32
}
pub(crate) unsafe fn JS_ThrowError2(
    ctx: *mut JSContext,
    error_num: JSErrorEnum,
    message: JSErrorMessage<'_>,
    add_backtrace: JS_BOOL,
) -> JSValue {
    let mut buf = [0u8; 256];
    format_error_message(&mut buf, message);
    let mut obj = JS_NewObjectProtoClass(
        ctx,
        (*ctx).error_proto[error_num as usize],
        JS_CLASS_ERROR,
    );
    if JS_IsException(obj) != 0 {
        obj = JS_NULL;
    } else {
        JS_DefinePropertyValue(
            ctx,
            obj,
            crate::quickjs_atom::JS_ATOM_message,
            JS_NewStringLen(
                ctx,
                buf.as_ptr().cast(),
                core::ffi::CStr::from_ptr(buf.as_ptr().cast())
                    .to_bytes()
                    .len(),
            ),
            JS_PROP_WRITABLE | JS_PROP_CONFIGURABLE,
        );
        if add_backtrace != 0 {
            build_backtrace(ctx, obj, ptr::null(), 0, 0, 0);
        }
    }
    JS_Throw(ctx, obj)
}
pub(crate) unsafe fn JS_ThrowError(
    ctx: *mut JSContext,
    error_num: JSErrorEnum,
    message: JSErrorMessage<'_>,
) -> JSValue {
    let rt = (*ctx).rt;
    let sf = (*rt).current_stack_frame;
    let add_backtrace = ((*rt).in_out_of_memory == 0
        && (sf.is_null() || JS_GetFunctionBytecode((*sf).cur_func).is_null()))
        as i32;
    JS_ThrowError2(ctx, error_num, message, add_backtrace)
}
pub unsafe fn JS_ThrowSyntaxError<'a>(
    ctx: *mut JSContext,
    message: impl Into<JSErrorMessage<'a>>,
) -> JSValue {
    JS_ThrowError(ctx, JS_SYNTAX_ERROR, message.into())
}
pub unsafe fn JS_ThrowTypeError<'a>(
    ctx: *mut JSContext,
    message: impl Into<JSErrorMessage<'a>>,
) -> JSValue {
    JS_ThrowError(ctx, JS_TYPE_ERROR, message.into())
}
pub unsafe fn JS_ThrowReferenceError<'a>(
    ctx: *mut JSContext,
    message: impl Into<JSErrorMessage<'a>>,
) -> JSValue {
    JS_ThrowError(ctx, JS_REFERENCE_ERROR, message.into())
}
pub unsafe fn JS_ThrowRangeError<'a>(
    ctx: *mut JSContext,
    message: impl Into<JSErrorMessage<'a>>,
) -> JSValue {
    JS_ThrowError(ctx, JS_RANGE_ERROR, message.into())
}
pub unsafe fn JS_ThrowInternalError<'a>(
    ctx: *mut JSContext,
    message: impl Into<JSErrorMessage<'a>>,
) -> JSValue {
    JS_ThrowError(ctx, JS_INTERNAL_ERROR, message.into())
}
pub unsafe fn JS_ThrowOutOfMemory(ctx: *mut JSContext) -> JSValue {
    let rt = (*ctx).rt;
    if (*rt).in_out_of_memory == 0 {
        (*rt).in_out_of_memory = 1;
        JS_ThrowInternalError(ctx, c"out of memory".as_ptr());
        (*rt).in_out_of_memory = 0;
    }
    JS_EXCEPTION
}
pub(crate) unsafe fn JS_ThrowStackOverflow(ctx: *mut JSContext) -> JSValue {
    // V8 Isolate::StackOverflow (96550751 src/execution/isolate.cc:2496-2540).
    // Keep the QuickJS exception for standalone runtimes.
    if (*(*ctx).rt).v8_error_stack != 0 {
        return JS_ThrowRangeError(ctx, c"Maximum call stack size exceeded".as_ptr());
    }
    JS_ThrowInternalError(ctx, c"stack overflow".as_ptr())
}
pub(crate) unsafe fn JS_ThrowTypeErrorOrFalse<'a>(
    ctx: *mut JSContext,
    flags: i32,
    message: impl Into<JSErrorMessage<'a>>,
) -> i32 {
    if flags & JS_PROP_THROW != 0 || flags & JS_PROP_THROW_STRICT != 0 && is_strict_mode(ctx) != 0 {
        JS_ThrowTypeError(ctx, message);
        -1
    } else {
        0
    }
}
pub(crate) unsafe fn JS_ThrowTypeErrorReadOnly(ctx: *mut JSContext, flags: i32, atom: JSAtom) -> i32 {
    if flags & JS_PROP_THROW != 0 || flags & JS_PROP_THROW_STRICT != 0 && is_strict_mode(ctx) != 0 {
        let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
        let name = JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, atom);
        JS_ThrowTypeError(
            ctx,
            JSErrorMessage::Pieces(&[
                b"'",
                core::ffi::CStr::from_ptr(name).to_bytes(),
                b"' is read-only",
            ]),
        );
        -1
    } else {
        0
    }
}
pub(crate) unsafe fn JS_ThrowTypeErrorNotAnObject(ctx: *mut JSContext) -> JSValue {
    JS_ThrowTypeError(ctx, c"not an object".as_ptr())
}
pub(crate) unsafe fn JS_ThrowTypeErrorNotAConstructor(ctx: *mut JSContext, func_obj: JSValueConst) -> JSValue {
    if JS_IsFunction(ctx, func_obj) == 0 {
        return JS_ThrowTypeError(ctx, c"not a constructor".as_ptr());
    }
    let name = get_prop_string(ctx, func_obj, crate::quickjs_atom::JS_ATOM_name);
    if name.is_null() {
        return JS_ThrowTypeError(ctx, c"not a constructor".as_ptr());
    }
    JS_ThrowTypeError(
        ctx,
        JSErrorMessage::Pieces(&[
            core::ffi::CStr::from_ptr(name).to_bytes(),
            b" is not a constructor",
        ]),
    );
    JS_FreeCString(ctx, name);
    JS_EXCEPTION
}
pub(crate) unsafe fn JS_ThrowTypeErrorNotASymbol(ctx: *mut JSContext) -> JSValue {
    JS_ThrowTypeError(ctx, c"not a symbol".as_ptr())
}
pub(crate) unsafe fn JS_ThrowReferenceErrorNotDefined(ctx: *mut JSContext, name: JSAtom) -> JSValue {
    let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
    let name = JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, name);
    JS_ThrowReferenceError(
        ctx,
        JSErrorMessage::Pieces(&[
            b"'",
            core::ffi::CStr::from_ptr(name).to_bytes(),
            b"' is not defined",
        ]),
    )
}
pub(crate) unsafe fn JS_ThrowReferenceErrorUninitialized(ctx: *mut JSContext, name: JSAtom) -> JSValue {
    let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
    let name = if name == JS_ATOM_NULL as u32 {
        c"lexical variable".as_ptr()
    } else {
        JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, name)
    };
    JS_ThrowReferenceError(
        ctx,
        JSErrorMessage::Pieces(&[
            core::ffi::CStr::from_ptr(name).to_bytes(),
            b" is not initialized",
        ]),
    )
}
pub(crate) unsafe fn JS_ThrowReferenceErrorUninitialized2(
    ctx: *mut JSContext,
    b: *mut JSFunctionBytecode,
    idx: i32,
    is_ref: JS_BOOL,
) -> JSValue {
    let mut atom = JS_ATOM_NULL as u32;
    if is_ref != 0 {
        atom = (*(*b).closure_var.offset(idx as isize)).var_name;
    } else if !(*b).vardefs.is_null() {
        atom = (*(*b).vardefs.offset((*b).arg_count as isize + idx as isize)).var_name;
    }
    JS_ThrowReferenceErrorUninitialized(ctx, atom)
}
pub(crate) unsafe fn JS_ThrowTypeErrorInvalidClass(ctx: *mut JSContext, class_id: i32) -> JSValue {
    let atom = (*(*(*ctx).rt).class_array.offset(class_id as isize)).class_name;
    let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
    let name = JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, atom);
    JS_ThrowTypeError(
        ctx,
        JSErrorMessage::Pieces(&[
            core::ffi::CStr::from_ptr(name).to_bytes(),
            b" object expected",
        ]),
    )
}
pub(crate) unsafe fn JS_ThrowInterrupted(ctx: *mut JSContext) {
    JS_ThrowInternalError(ctx, c"interrupted".as_ptr());
    JS_SetUncatchableException(ctx, 1);
}
#[inline(never)]
pub(crate) unsafe fn __js_poll_interrupts_at(ctx: *mut JSContext, current_pc: *const u8) -> i32 {
    let rt = (*ctx).rt;
    (*ctx).interrupt_counter = JS_INTERRUPT_COUNTER_INIT;
    js_job_stack_profile_poll(ctx, current_pc);
    if let Some(handler) = (*rt).interrupt_handler {
        if handler(rt, (*rt).interrupt_opaque) != 0 {
            JS_ThrowInterrupted(ctx);
            return -1;
        }
    }
    0
}
#[inline]
pub(crate) unsafe fn js_poll_interrupts(ctx: *mut JSContext) -> i32 {
    js_poll_interrupts_at(ctx, ptr::null())
}
// Keep the VM's interrupt handler and slow-job diagnostics on their original
// 10,000-poll countdown. Give the time-based CPU profiler more opportunities
// to observe live bytecode during calls and loops, without advancing that clock.
#[inline]
pub(crate) unsafe fn js_poll_interrupts_at(ctx: *mut JSContext, current_pc: *const u8) -> i32 {
    (*ctx).interrupt_counter -= 1;
    let remaining = (*ctx).interrupt_counter;
    if remaining & 255 == 0 {
        js_trace_stack_poll(ctx, current_pc);
    }
    if remaining <= 0 {
        __js_poll_interrupts_at(ctx, current_pc)
    } else {
        0
    }
}
// C atom-error helpers have exactly one %s argument. Keep its raw bytes so
// invalid UTF-8 and truncation agree with snprintf before JS_NewStringLen.
pub(crate) unsafe fn __JS_ThrowTypeErrorAtom(
    ctx: *mut JSContext,
    atom: JSAtom,
    fmt: *const c_char,
) -> JSValue {
    let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
    let name = JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, atom);
    let fmt = core::ffi::CStr::from_ptr(fmt).to_bytes();
    let i = fmt
        .windows(2)
        .position(|p| p == b"%s")
        .expect("single atom placeholder");
    JS_ThrowTypeError(
        ctx,
        JSErrorMessage::Pieces(&[
            &fmt[..i],
            core::ffi::CStr::from_ptr(name).to_bytes(),
            &fmt[i + 2..],
        ]),
    )
}
pub(crate) unsafe fn __JS_ThrowSyntaxErrorAtom(
    ctx: *mut JSContext,
    atom: JSAtom,
    fmt: *const c_char,
) -> JSValue {
    let mut buf = [0 as c_char; ATOM_GET_STR_BUF_SIZE];
    let name = JS_AtomGetStr(ctx, buf.as_mut_ptr(), buf.len() as i32, atom);
    let fmt = core::ffi::CStr::from_ptr(fmt).to_bytes();
    let i = fmt
        .windows(2)
        .position(|p| p == b"%s")
        .expect("single atom placeholder");
    JS_ThrowSyntaxError(
        ctx,
        JSErrorMessage::Pieces(&[
            &fmt[..i],
            core::ffi::CStr::from_ptr(name).to_bytes(),
            &fmt[i + 2..],
        ]),
    )
}
pub(crate) unsafe fn JS_ThrowTypeErrorAtom(ctx: *mut JSContext, fmt: *const c_char, atom: JSAtom) -> JSValue {
    __JS_ThrowTypeErrorAtom(ctx, atom, fmt)
}
pub(crate) unsafe fn JS_ThrowSyntaxErrorAtom(
    ctx: *mut JSContext,
    fmt: *const c_char,
    atom: JSAtom,
) -> JSValue {
    __JS_ThrowSyntaxErrorAtom(ctx, atom, fmt)
}
