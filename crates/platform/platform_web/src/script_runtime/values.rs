//! A Worker owns the JS references. Only scoped integers cross Wasm.
//! The callback stack is synchronous and reentrant in both directions.
use super::*;
use std::any::Any;

#[link(wasm_import_module = "scriptruntime")]
extern "C" {
    fn checkpoint_pending() -> bool;
    fn checkpoint();
    fn run(realm: u32, name: *const u8, len: usize, args: *const Js, count: usize) -> i32;
    fn argument(index: usize) -> i32;
    fn retain(value: i32) -> i32;
    fn release(value: i32);
    fn number(value: f64) -> i32;
    fn string(ptr: *const u16, len: usize) -> i32;
    fn bytes(ptr: *const u8, len: usize) -> i32;
    fn kind(value: i32) -> i32;
    fn as_number(value: i32) -> f64;
    fn copy_bytes(value: i32, out: *mut u8, capacity: usize) -> usize;
    fn copy_units(value: i32, out: *mut u16) -> usize;
    fn object_id(value: i32) -> u64;
    fn namespace(value: i32) -> u32;
    fn same(a: i32, b: i32) -> bool;
}

pub(super) fn microtask_checkpoint() {
    unsafe {
        if checkpoint_pending() {
            checkpoint();
        }
    }
}

// Zero is undefined. A negative return transfers an exception handle.
#[repr(transparent)]
#[derive(Default)]
pub(super) struct Js(i32);

impl Drop for Js {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { release(self.0) }
        }
    }
}
impl Clone for Js {
    fn clone(&self) -> Self {
        Self(unsafe { retain(self.0) })
    }
}
impl Js {
    pub fn arg(i: usize) -> Self {
        Self(unsafe { argument(i) })
    }
    pub fn num(n: f64) -> Self {
        Self(unsafe { number(n) })
    }
    pub fn string(s: &str) -> Self {
        Self::units(&s.encode_utf16().collect::<Vec<_>>())
    }
    pub fn units(s: &[u16]) -> Self {
        Self(unsafe { string(s.as_ptr(), s.len()) })
    }
    pub fn bytes(b: &[u8]) -> Self {
        Self(unsafe { bytes(b.as_ptr(), b.len()) })
    }
    pub fn to_number(&self) -> f64 {
        unsafe { as_number(self.0) }
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.to_units())
    }
    pub fn copy_bytes(&self) -> Vec<u8> {
        let mut b = vec![0; unsafe { copy_bytes(self.0, std::ptr::null_mut(), 0) }];
        if !b.is_empty() {
            unsafe {
                copy_bytes(self.0, b.as_mut_ptr(), b.len());
            }
        }
        b
    }
    pub fn to_units(&self) -> Vec<u16> {
        // Only primitive strings are read, so the size cannot change.
        let mut out = vec![0; unsafe { copy_units(self.0, std::ptr::null_mut()) }];
        if !out.is_empty() {
            unsafe {
                copy_units(self.0, out.as_mut_ptr());
            }
        }
        out
    }
    pub fn same(&self, other: &Self) -> bool {
        unsafe { same(self.0, other.0) }
    }
    pub fn kind(&self) -> i32 {
        unsafe { kind(self.0) }
    }
    pub fn object(&self) -> Option<(u32, u64)> {
        let ns = unsafe { namespace(self.0) };
        (ns != 0).then(|| (ns, unsafe { object_id(self.0) }))
    }
    pub fn run(realm: u32, name: &str, args: &[Js]) -> Result<Js, Js> {
        let id = unsafe { run(realm, name.as_ptr(), name.len(), args.as_ptr(), args.len()) };
        if id < 0 {
            Err(Self(-id))
        } else {
            Ok(Self(id))
        }
    }
    pub fn give(self) -> i32 {
        let id = self.0;
        std::mem::forget(self);
        id
    }
    pub fn value(self) -> JavaScriptValue {
        JavaScriptValue::new_traced(self)
    }
    pub fn function(self) -> JavaScriptFunction {
        JavaScriptFunction::new(self)
    }
}

// Retain callback handles for the lifetime of their registration. JS handles
// don't point back into Rust. The owning realm revokes dispatch on teardown.
impl JavaScriptFunctionStorage for Js {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn IsSameFunction(&self, other: &dyn JavaScriptFunctionStorage) -> bool {
        other
            .AsAny()
            .downcast_ref::<Self>()
            .is_some_and(|v| self.same(v))
    }
    fn Downgrade(&self) -> WeakJavaScriptFunction {
        WeakJavaScriptFunction::new(self.clone())
    }
}
impl WeakJavaScriptFunctionStorage for Js {
    fn Upgrade(&self) -> Option<JavaScriptFunction> {
        Some(self.clone().function())
    }
}
impl JavaScriptValueStorage for Js {
    fn Downgrade(&self) -> WeakJavaScriptValue {
        WeakJavaScriptValue::new(self.clone())
    }
}
impl WeakJavaScriptValueStorage for Js {
    fn Upgrade(&self) -> Option<JavaScriptValue> {
        Some(self.clone().value())
    }
}
