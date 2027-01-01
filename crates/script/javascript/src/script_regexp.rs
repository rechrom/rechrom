//! Blink platform/bindings/script_regexp.cc:48-183 (Chromium 6c1d401f).
//! HTML constraint validation uses the same ECMAScript matcher as author
//! scripts. Call QuickJS's standalone libregexp with a private host, so
//! validation needs neither a JS realm nor the VM, even on a static Page.
use quickjs::{cutils, libregexp::*};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{self, NonNull};

#[derive(Clone, Copy)]
pub enum RegexpCaseSensitivity {
    Sensitive,
    AsciiInsensitive,
}
#[derive(Clone, Copy)]
pub enum RegexpUnicodeMode {
    Disabled,
    Unicode,
    UnicodeSets,
}

// As in QuickJS's js_regexp_compile, encode each code unit separately
// without /u or /v. Preserve lone surrogates even in Unicode mode.
fn pattern_bytes(pattern: &[u16], unicode: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(pattern.len() + 1);
    let mut push = |code| {
        let mut buf = [0; 6];
        // SAFETY: unicode_to_utf8 writes at most six bytes into buf.
        let n = unsafe { cutils::unicode_to_utf8(buf.as_mut_ptr(), code) };
        bytes.extend_from_slice(&buf[..n as usize]);
    };
    if unicode {
        for scalar in char::decode_utf16(pattern.iter().copied()) {
            push(
                scalar
                    .map(u32::from)
                    .unwrap_or_else(|e| u32::from(e.unpaired_surrogate())),
            );
        }
    } else {
        for &unit in pattern {
            push(u32::from(unit));
        }
    }
    bytes.push(0);
    bytes
}

// libregexp invokes its embedding callbacks synchronously. Bound recursive
// pattern compilation by the engine's normal stack budget. Execution uses
// the explicit Blink backtracking limit and has no JS interrupt handler.
fn with_host<T>(run: impl FnOnce(*mut c_void) -> T) -> T {
    unsafe fn overflow(base: *mut c_void, extra: usize) -> i32 {
        let slot = 0u8;
        let used = (base as usize).abs_diff(ptr::addr_of!(slot) as usize);
        (used.saturating_add(extra) >= quickjs::quickjs_header::JS_DEFAULT_STACK_SIZE) as i32
    }
    let mut anchor = 0u8;
    let mut host = LREHost {
        opaque: ptr::addr_of_mut!(anchor).cast(),
        check_stack_overflow: overflow,
        check_timeout: |_| 0,
        realloc: cutils::dbuf_default_realloc,
    };
    run(ptr::addr_of_mut!(host).cast())
}

pub struct ScriptRegexp {
    code: Option<NonNull<u8>>,
    error: String,
}

impl Drop for ScriptRegexp {
    fn drop(&mut self) {
        if let Some(code) = self.code {
            // SAFETY: lre_compile_for_browser transfers the buffer allocated by our host.
            unsafe {
                cutils::dbuf_default_realloc(ptr::null_mut(), code.as_ptr().cast(), 0);
            }
        }
    }
}

impl ScriptRegexp {
    pub fn Compile(
        pattern: &[u16],
        sensitivity: RegexpCaseSensitivity,
        multiline: bool,
        unicode: RegexpUnicodeMode,
    ) -> Self {
        let mut flags = match unicode {
            RegexpUnicodeMode::Disabled => 0,
            RegexpUnicodeMode::Unicode => LRE_FLAG_UNICODE,
            RegexpUnicodeMode::UnicodeSets => LRE_FLAG_UNICODE_SETS,
        };
        if matches!(sensitivity, RegexpCaseSensitivity::AsciiInsensitive) {
            flags |= LRE_FLAG_IGNORECASE;
        }
        if multiline {
            flags |= LRE_FLAG_MULTILINE;
        }
        let bytes = pattern_bytes(pattern, !matches!(unicode, RegexpUnicodeMode::Disabled));
        let mut error = [0 as c_char; 64];
        let mut len = 0;
        // SAFETY: the input has a trailing NUL outside the counted bytes.
        // Both output buffers and the host live through the synchronous call.
        let code = with_host(|host| unsafe {
            lre_compile_for_browser(
                &mut len,
                error.as_mut_ptr(),
                error.len() as i32,
                bytes.as_ptr().cast(),
                bytes.len() - 1,
                flags,
                host,
            )
        });
        let code = NonNull::new(code);
        let error = if code.is_none() {
            // SAFETY: libregexp writes a terminated diagnostic on failure.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) };
            format!("SyntaxError: {}", message.to_string_lossy())
        } else {
            String::new()
        };
        Self { code, error }
    }

    pub fn IsValid(&self) -> bool {
        self.code.is_some()
    }
    pub fn ExceptionMessage(&self) -> &str {
        &self.error
    }

    pub fn Match(&self, value: &[u16], start: usize) -> (i32, usize) {
        let Some(code) = self.code else {
            return (-1, 0);
        };
        if value.len() > i32::MAX as usize || start > value.len() {
            return (-1, 0);
        }
        // ScriptRegexp matches a substring, so ^ is relative to start.
        let subject = &value[start..];
        // SAFETY: the bytecode lives for the match. The allocation count
        // includes capture pairs AND temporary registers. Input type 1 is
        // native UTF-16 and the subject is borrowed until execution returns.
        let mut captures =
            vec![ptr::null_mut(); unsafe { lre_get_alloc_count(code.as_ptr()) } as usize];
        let result = with_host(|host| unsafe {
            lre_exec_with_backtrack_limit(
                captures.as_mut_ptr(),
                code.as_ptr(),
                subject.as_ptr().cast(),
                0,
                subject.len() as i32,
                1,
                host,
                1_000_000,
            )
        });
        if result != 1 {
            return (-1, 0);
        }
        // On success capture zero delimits the whole match in the subject.
        let begin = (captures[0] as usize - subject.as_ptr() as usize) / 2;
        let length = (captures[1] as usize - captures[0] as usize) / 2;
        ((start + begin) as i32, length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validation_preserves_wide_capture_references_and_limits() {
        let compile = |s: &str| {
            ScriptRegexp::Compile(
                &s.encode_utf16().collect::<Vec<_>>(),
                RegexpCaseSensitivity::Sensitive,
                false,
                RegexpUnicodeMode::UnicodeSets,
            )
        };
        let prefix = "()".repeat(255);
        let pattern = compile(&format!(r"^{prefix}(a)\256(?<word>b)\k<word>$"));
        assert!(pattern.IsValid(), "{}", pattern.ExceptionMessage());
        assert_eq!(
            pattern.Match(&"aabb".encode_utf16().collect::<Vec<_>>(), 0),
            (0, 4)
        );
        assert_eq!(
            pattern.Match(&"aab".encode_utf16().collect::<Vec<_>>(), 0),
            (-1, 0)
        );
        assert!(compile(&"()".repeat(32_767)).IsValid());
        assert!(!compile(&"()".repeat(32_768)).IsValid());
    }

    #[test]
    fn validation_uses_unicode_sets_and_utf16_offsets_without_a_realm() {
        let compile = |s: &str| {
            ScriptRegexp::Compile(
                &s.encode_utf16().collect::<Vec<_>>(),
                RegexpCaseSensitivity::Sensitive,
                false,
                RegexpUnicodeMode::UnicodeSets,
            )
        };
        let text = "先😀AB".encode_utf16().collect::<Vec<_>>();
        assert_eq!(compile(r"^😀[[A-Z]--[B]]+").Match(&text, 1), (1, 3));
        assert_eq!(compile("^$").Match(&[], 0), (0, 0));
        assert!(!compile("[").IsValid());
    }
}
