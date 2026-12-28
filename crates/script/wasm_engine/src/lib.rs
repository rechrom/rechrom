//! WebAssembly engine for the script runtime.
//!
//! Chromium runs WebAssembly in V8 (v8/src/wasm): module decoding and
//! validation (module-decoder.cc, function-body-decoder.cc), compilation
//! (module-compiler.cc), instantiation (module-instantiate.cc) and the
//! WasmModuleObject / WasmInstanceObject / WasmMemoryObject /
//! WasmTableObject / WasmGlobalObject heap objects (wasm-objects.h).
//! Rechrom keeps that object model over the pure-Rust `wasmi` interpreter.
//!
//! This crate names no JavaScript type. The JS API (v8/src/wasm/wasm-js.cc)
//! is the `javascript` crate's: it reaches the engine through small handles
//! and plain [`WasmValue`]s, and receives each call of an imported JavaScript
//! function (V8's wasm-to-js import wrapper) through [`WasmHostImports`].
//!
//! One [`WasmEngine`] serves one JavaScript realm (V8 keeps one
//! `wasm::NativeModule` cache per isolate and the instance objects on the
//! realm's heap); every object it creates lives as long as the engine.
#![allow(non_snake_case)]

use std::fmt;
use std::rc::Weak;

mod wasmi_backend;
pub use wasmi_backend::WasmiProvider;

/// Shared factory. Called lazily on the owning thread of each realm.
/// The returned engine and its handles never cross threads.
pub trait WasmProvider: Send + Sync {
    fn create(&self) -> Box<dyn WasmEngine>;
}

/// A WebAssembly value type (wasm-js.cc ToValueTypeString / the JS API's
/// ValueType enum).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmValType {
    I32,
    I64,
    F32,
    F64,
    V128,
    FuncRef,
    ExternRef,
}

impl WasmValType {
    /// The JS API type reflection name (wasm-js.cc ToValueTypeString).
    pub fn Name(self) -> &'static str {
        match self {
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::V128 => "v128",
            Self::FuncRef => "anyfunc",
            Self::ExternRef => "externref",
        }
    }
}

/// A function signature (wasm::FunctionSig).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasmFuncType {
    pub params: Vec<WasmValType>,
    pub results: Vec<WasmValType>,
}

macro_rules! handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name(pub u32);
    };
}
handle!(
    /// A compiled module (WasmModuleObject's NativeModule).
    ModuleHandle
);
handle!(
    /// An instance (WasmInstanceObject).
    InstanceHandle
);
handle!(
    /// A function: an exported Wasm function or a host import
    /// (WasmExportedFunction / WasmJSFunction).
    FuncHandle
);
handle!(
    /// A linear memory (WasmMemoryObject).
    MemoryHandle
);
handle!(
    /// A table (WasmTableObject).
    TableHandle
);
handle!(
    /// A global (WasmGlobalObject).
    GlobalHandle
);

/// A WebAssembly value crossing the JS API. `ExternRef` carries the host's
/// own reference id; the host maps it back to its JavaScript value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WasmValue {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    /// A v128 value: the JS API cannot carry one (ToJSValue throws).
    V128,
    FuncRef(Option<FuncHandle>),
    ExternRef(Option<u64>),
}

impl WasmValue {
    /// DefaultValue(type) of the JS API for the reference types and zero for
    /// numbers; the host supplies `undefined`'s externref id itself.
    pub fn Zero(ty: WasmValType) -> Self {
        match ty {
            WasmValType::I32 => Self::I32(0),
            WasmValType::I64 => Self::I64(0),
            WasmValType::F32 => Self::F32(0.0),
            WasmValType::F64 => Self::F64(0.0),
            WasmValType::V128 => Self::V128,
            WasmValType::FuncRef => Self::FuncRef(None),
            WasmValType::ExternRef => Self::ExternRef(None),
        }
    }
}

/// An imported or exported object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmExtern {
    Func(FuncHandle),
    Table(TableHandle),
    Memory(MemoryHandle),
    Global(GlobalHandle),
}

/// The type of an import or export (the JS API's ImportExportKind with the
/// type reflection details).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasmExternType {
    Func(WasmFuncType),
    Table {
        element: WasmValType,
        minimum: u64,
        maximum: Option<u64>,
    },
    Memory {
        minimum: u64,
        maximum: Option<u64>,
    },
    Global {
        content: WasmValType,
        mutable: bool,
    },
}

impl WasmExternType {
    /// The ImportExportKind string (wasm-js.cc WebAssemblyModuleImports).
    pub fn Kind(&self) -> &'static str {
        match self {
            Self::Func(_) => "function",
            Self::Table { .. } => "table",
            Self::Memory { .. } => "memory",
            Self::Global { .. } => "global",
        }
    }
}

/// A module import (WebAssembly.Module.imports() entry).
#[derive(Clone, Debug)]
pub struct WasmImport {
    pub module: String,
    pub name: String,
    pub ty: WasmExternType,
}

/// A module export (WebAssembly.Module.exports() entry).
#[derive(Clone, Debug)]
pub struct WasmExport {
    pub name: String,
    pub ty: WasmExternType,
}

/// Why a trap ended a call (V8's wasm::TrapReason, wasm-opcodes.h
/// FOREACH_WASM_TRAPREASON).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasmTrap {
    Unreachable,
    MemoryOutOfBounds,
    TableOutOfBounds,
    NullFunction,
    SignatureMismatch,
    DivisionByZero,
    DivisionUnrepresentable,
    FloatUnrepresentable,
    StackOverflow,
    Other(String),
}

/// How a call into WebAssembly ended abruptly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasmCallError {
    /// An imported host function aborted ([`WasmHostAbort`]); the host keeps
    /// the exception it raised and rethrows it (V8 propagates the pending JS
    /// exception through the Wasm frames).
    Host,
    Trap(WasmTrap),
}

/// How instantiation failed (module-instantiate.cc InstanceBuilder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstantiateError {
    /// An import did not match its declaration, or a segment did not fit
    /// (thrown as WebAssembly.LinkError).
    Link(String),
    /// The start function trapped or a host import aborted.
    Call(WasmCallError),
}

/// Returned by a host import that raised an exception.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasmHostAbort;

impl fmt::Display for WasmHostAbort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("exception thrown by an imported host function")
    }
}

// Kept: V8's wasm-to-JS import wrapper (wasm::WasmImportWrapperCache), impl
// in javascript.
pub trait WasmHostImports {
    /// Calls the host function registered as `import` by
    /// [`WasmEngine::NewHostFunc`] with `args`, returning one value per
    /// entry of `results` converted to that type.
    fn CallImport(
        &self,
        import: u32,
        args: &[WasmValue],
        results: &[WasmValType],
    ) -> Result<Vec<WasmValue>, WasmHostAbort>;
}

/// One realm's execution interface. Handle identities are local to this
/// engine. A host import can call back into the same engine synchronously.
///
/// # Safety
/// MemoryBytes exposes storage directly to the host. Implementations must
/// return writable, initialized bytes valid until the memory grows or the
/// engine is destroyed. Growth must be observable through MemoryBytes
/// before returning to the host, including before reentrant imports. No
/// concurrent access or relocation outside these boundaries is permitted.
pub unsafe trait WasmEngine {
    /// Installs the realm that runs imported host functions.
    fn SetHost(&self, host: Weak<dyn WasmHostImports>);

    /// WebAssembly.validate: decodes and validates `bytes` without
    /// compiling them (wasm-js.cc WebAssemblyValidateImpl).
    fn Validate(&self, bytes: &[u8]) -> Result<(), String>;
    /// Compiles `bytes` (wasm::WasmEngine::SyncCompile); the error text
    /// becomes the CompileError message.
    fn Compile(&self, bytes: &[u8]) -> Result<ModuleHandle, String>;
    /// WebAssembly.Module.imports (wasm-js.cc WebAssemblyModuleImports).
    fn ModuleImports(&self, handle: ModuleHandle) -> Vec<WasmImport>;
    /// WebAssembly.Module.exports (wasm-js.cc WebAssemblyModuleExports).
    fn ModuleExports(&self, handle: ModuleHandle) -> Vec<WasmExport>;
    /// WebAssembly.Module.customSections (wasm-js.cc
    /// WebAssemblyModuleCustomSections): the payload of every custom
    /// section named `name`, in module order.
    fn CustomSections(&self, handle: ModuleHandle, name: &str) -> Vec<Vec<u8>>;

    /// Instantiates `module` with one resolved object per module import, in
    /// import order, and runs its start function
    /// (module-instantiate.cc InstanceBuilder::Build).
    fn Instantiate(
        &self,
        module: ModuleHandle,
        imports: &[WasmExtern],
    ) -> Result<InstanceHandle, InstantiateError>;
    /// The instance's exports in module export order
    /// (module-instantiate.cc InstanceBuilder::ProcessExports).
    fn InstanceExports(&self, handle: InstanceHandle) -> Vec<(String, WasmExtern)>;

    fn FuncType(&self, handle: FuncHandle) -> Option<WasmFuncType>;
    /// Calls a function (the js-to-wasm wrapper's call,
    /// wasm-objects.cc WasmExportedFunction / Execution::Call).
    fn CallFunc(
        &self,
        handle: FuncHandle,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, WasmCallError>;
    /// Creates a function of type `ty` whose calls reach
    /// [`WasmHostImports::CallImport`] with `import` (V8 compiles a
    /// wasm-to-js wrapper per imported callable,
    /// module-instantiate.cc ProcessImportedFunction).
    fn NewHostFunc(&self, ty: &WasmFuncType, import: u32) -> FuncHandle;

    /// new WebAssembly.Memory (wasm-js.cc WebAssemblyMemoryImpl ->
    /// WasmMemoryObject::New), sizes in 64 KiB pages; `memory64` for the
    /// descriptor's `address: "i64"` (AddressType::kI64).
    fn NewMemory(
        &self,
        initial: u64,
        maximum: Option<u64>,
        memory64: bool,
    ) -> Result<MemoryHandle, String>;
    /// WasmMemoryObject::Grow: the previous size in pages.
    fn MemoryGrow(&self, handle: MemoryHandle, delta: u64) -> Result<u64, String>;
    /// Whether the memory is a memory64 (WasmMemoryObject::address_type()
    /// is kI64).
    fn MemoryIs64(&self, handle: MemoryHandle) -> Option<bool>;
    /// The linear memory's current bytes (its backing store's base and
    /// length). Valid until the memory grows or the engine is dropped; the
    /// host's ArrayBuffer aliases them (WasmMemoryObject's array_buffer).
    fn MemoryBytes(&self, handle: MemoryHandle) -> Option<(*mut u8, usize)>;
    /// Current size and declared maximum, in pages.
    fn MemoryLimits(&self, handle: MemoryHandle) -> Option<(u64, Option<u64>)>;

    /// new WebAssembly.Table (wasm-js.cc WebAssemblyTableImpl ->
    /// WasmTableObject::New) with every element `init`; `table64` for the
    /// descriptor's `address: "i64"`.
    fn NewTable(
        &self,
        element: WasmValType,
        initial: u64,
        maximum: Option<u64>,
        table64: bool,
        init: WasmValue,
    ) -> Result<TableHandle, String>;
    /// The element type, current length and declared maximum.
    fn TableType(&self, handle: TableHandle) -> Option<(WasmValType, u64, Option<u64>)>;
    /// Whether the table is a table64 (WasmTableObject::address_type() is
    /// kI64).
    fn TableIs64(&self, handle: TableHandle) -> Option<bool>;
    /// WasmTableObject::Get; `None` when `index` is out of bounds.
    fn TableGet(&self, handle: TableHandle, index: u64) -> Option<WasmValue>;
    /// WasmTableObject::Set.
    fn TableSet(&self, handle: TableHandle, index: u64, value: WasmValue) -> Result<(), String>;
    /// WasmTableObject::Grow: the previous length.
    fn TableGrow(&self, handle: TableHandle, delta: u64, init: WasmValue) -> Result<u64, String>;

    /// new WebAssembly.Global (wasm-js.cc WebAssemblyGlobalImpl ->
    /// WasmGlobalObject::New).
    fn NewGlobal(
        &self,
        content: WasmValType,
        mutable: bool,
        value: WasmValue,
    ) -> Result<GlobalHandle, String>;
    /// The value type and mutability.
    fn GlobalType(&self, handle: GlobalHandle) -> Option<(WasmValType, bool)>;
    fn GlobalGet(&self, handle: GlobalHandle) -> Option<WasmValue>;
    fn GlobalSet(&self, handle: GlobalHandle, value: WasmValue) -> Result<(), String>;
}
