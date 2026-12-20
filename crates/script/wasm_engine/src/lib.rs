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

use std::cell::{RefCell, UnsafeCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use wasmi::{
    AsContext, AsContextMut, Caller, ExternRef, ExternType, Func, FuncType, Global, Instance,
    Memory, MemoryType, Module, Mutability, Nullable, Ref, RefType, Store, StoreContextMut, Table,
    TableType, TrapCode, Val, ValType,
};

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
    fn from_wasmi(ty: ValType) -> Self {
        match ty {
            ValType::I32 => Self::I32,
            ValType::I64 => Self::I64,
            ValType::F32 => Self::F32,
            ValType::F64 => Self::F64,
            ValType::FuncRef => Self::FuncRef,
            ValType::ExternRef => Self::ExternRef,
            #[allow(unreachable_patterns)]
            _ => Self::V128,
        }
    }
    fn to_wasmi(self) -> ValType {
        match self {
            Self::I32 => ValType::I32,
            Self::I64 => ValType::I64,
            Self::F32 => ValType::F32,
            Self::F64 => ValType::F64,
            Self::V128 => ValType::V128,
            Self::FuncRef => ValType::FuncRef,
            Self::ExternRef => ValType::ExternRef,
        }
    }
    fn from_ref_type(ty: RefType) -> Self {
        match ty {
            RefType::Func => Self::FuncRef,
            RefType::Extern => Self::ExternRef,
            #[allow(unreachable_patterns)]
            _ => Self::FuncRef,
        }
    }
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

impl WasmFuncType {
    fn from_wasmi(ty: &FuncType) -> Self {
        Self {
            params: ty.params().iter().map(|t| WasmValType::from_wasmi(*t)).collect(),
            results: ty.results().iter().map(|t| WasmValType::from_wasmi(*t)).collect(),
        }
    }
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
    fn from_wasmi(ty: &ExternType) -> Self {
        match ty {
            ExternType::Func(f) => Self::Func(WasmFuncType::from_wasmi(f)),
            ExternType::Table(t) => Self::Table {
                element: WasmValType::from_ref_type(t.element()),
                minimum: t.minimum(),
                maximum: t.maximum(),
            },
            ExternType::Memory(m) => Self::Memory {
                minimum: m.minimum(),
                maximum: m.maximum(),
            },
            ExternType::Global(g) => Self::Global {
                content: WasmValType::from_wasmi(g.content()),
                mutable: g.mutability().is_mut(),
            },
            // Kinds the JS API cannot import or export (tags).
            #[allow(unreachable_patterns)]
            _ => Self::Global {
                content: WasmValType::V128,
                mutable: false,
            },
        }
    }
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
impl wasmi::errors::HostError for WasmHostAbort {}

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

/// One handle per engine object, so a function reached twice (an export
/// and a table entry) maps to one handle as V8's WasmInternalFunction maps
/// to one JS function. wasmi 2.0's handles (Func, Memory, Table, Global)
/// expose no `Eq`, `Hash` or raw index, and a funcref can come back from
/// Wasm through `table.get`, a call result or a global without ever having
/// been handed out by this engine, so a side table of ids assigned on first
/// export cannot find it again. The key is therefore the handle's Debug
/// form, which names the store and the arena key (RawHandle's `key`) and
/// so identifies the object exactly.
struct Registry<T> {
    items: Vec<T>,
    keys: HashMap<String, u32>,
}

impl<T: Clone + fmt::Debug> Registry<T> {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            keys: HashMap::new(),
        }
    }
    fn intern(&mut self, item: T) -> u32 {
        let key = format!("{item:?}");
        if let Some(&index) = self.keys.get(&key) {
            return index;
        }
        let index = self.items.len() as u32;
        self.items.push(item);
        self.keys.insert(key, index);
        index
    }
    fn get(&self, index: u32) -> Option<T> {
        self.items.get(index as usize).cloned()
    }
}

struct Shared {
    host: RefCell<Option<Weak<dyn WasmHostImports>>>,
    /// The callers of the host imports now running, innermost last. A host
    /// import may call back into WebAssembly (JS calling an exported
    /// function); that call runs on the innermost caller's store context,
    /// as V8 runs nested wasm frames on the same isolate stack.
    active: RefCell<Vec<*mut ()>>,
    funcs: RefCell<Registry<Func>>,
    memories: RefCell<Registry<Memory>>,
    tables: RefCell<Registry<Table>>,
    globals: RefCell<Registry<Global>>,
}

struct HostState {
    shared: Rc<Shared>,
}

/// Pops the innermost active caller, also on unwind.
struct ActiveCaller<'a>(&'a Shared);
impl Drop for ActiveCaller<'_> {
    fn drop(&mut self) {
        self.0.active.borrow_mut().pop();
    }
}

/// One realm's WebAssembly engine: its wasmi engine and store and every
/// module, instance, function, memory, table and global created in it.
pub struct WasmEngine {
    engine: wasmi::Engine,
    store: UnsafeCell<Store<HostState>>,
    shared: Rc<Shared>,
    modules: RefCell<Vec<Rc<Module>>>,
    instances: RefCell<Vec<(Instance, Rc<Module>)>>,
}

/// The proposals V8 validates and runs by default at the pinned Chromium
/// (M154; v8/src/wasm/wasm-feature-flags.h shipped features plus the
/// finished proposals folded into the core spec), as far as wasmi
/// implements them. Consumes no fuel.
///
/// V8 also ships exception handling (legacy `try`/`catch` and `exnref`
/// `try_table`), threads (shared memories and atomics), GC with
/// typed function references, JS string builtins and JSPI. wasmi 2.0.6
/// implements none of them, so wasmparser rejects such modules and they
/// fail with a CompileError (WebAssembly.validate returns false), as V8
/// does for a proposal whose flag is off. Custom page sizes and wide
/// arithmetic are wasmi proposals V8 does not ship: off.
fn EngineConfig() -> wasmi::Config {
    let mut config = wasmi::Config::default();
    config
        .wasm_mutable_global(true)
        .wasm_sign_extension(true)
        .wasm_saturating_float_to_int(true)
        .wasm_multi_value(true)
        .wasm_bulk_memory(true)
        .wasm_reference_types(true)
        // --experimental-wasm-tail-call, shipped in M112.
        .wasm_tail_call(true)
        // --experimental-wasm-extended-const, shipped in M114.
        .wasm_extended_const(true)
        // --experimental-wasm-multi-memory, shipped in M120.
        .wasm_multi_memory(true)
        // --experimental-wasm-memory64 (memory64 and table64), shipped in
        // M133.
        .wasm_memory64(true)
        // Fixed-width SIMD (M91) and --experimental-wasm-relaxed-simd
        // (M114).
        .wasm_simd(true)
        .wasm_relaxed_simd(true)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false)
        .consume_fuel(false);
    config
}

impl Default for WasmEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WasmEngine {
    pub fn new() -> Self {
        let engine = wasmi::Engine::new(&EngineConfig());
        let shared = Rc::new(Shared {
            host: RefCell::new(None),
            active: RefCell::new(Vec::new()),
            funcs: RefCell::new(Registry::new()),
            memories: RefCell::new(Registry::new()),
            tables: RefCell::new(Registry::new()),
            globals: RefCell::new(Registry::new()),
        });
        let store = Store::new(
            &engine,
            HostState {
                shared: shared.clone(),
            },
        );
        Self {
            engine,
            store: UnsafeCell::new(store),
            shared,
            modules: RefCell::new(Vec::new()),
            instances: RefCell::new(Vec::new()),
        }
    }

    /// Installs the realm that runs imported host functions.
    pub fn SetHost(&self, host: Weak<dyn WasmHostImports>) {
        *self.shared.host.borrow_mut() = Some(host);
    }

    /// Runs `f` on the store: the innermost running host import's caller
    /// while WebAssembly is on the stack, the engine's store otherwise.
    fn with_ctx<R>(&self, f: impl FnOnce(StoreContextMut<'_, HostState>) -> R) -> R {
        let active = self.shared.active.borrow().last().copied();
        match active {
            Some(caller) => {
                // SAFETY: `caller` points at the `Caller` of a host import
                // whose `dispatch` frame is still running (it is popped
                // before that frame returns), and this engine is used from
                // its realm's thread only. That frame is suspended inside
                // the host call, so this is the only live use of it.
                let caller = unsafe { &mut *caller.cast::<Caller<'static, HostState>>() };
                f(caller.as_context_mut())
            }
            None => {
                // SAFETY: no WebAssembly is running (no active caller), so
                // nothing else borrows the store; the engine is confined to
                // its realm's thread.
                let store = unsafe { &mut *self.store.get() };
                f(store.as_context_mut())
            }
        }
    }

    // --- Modules (WasmModuleObject) ---------------------------------------

    /// WebAssembly.validate: decodes and validates `bytes` without
    /// compiling them (wasm-js.cc WebAssemblyValidateImpl).
    pub fn Validate(&self, bytes: &[u8]) -> Result<(), String> {
        if !bytes.starts_with(b"\0asm") {
            return Err(MagicError(bytes));
        }
        Module::validate(&self.engine, bytes).map_err(|error| error.to_string())
    }

    /// Compiles `bytes` (wasm::WasmEngine::SyncCompile); the error text
    /// becomes the CompileError message.
    pub fn Compile(&self, bytes: &[u8]) -> Result<ModuleHandle, String> {
        if !bytes.starts_with(b"\0asm") {
            return Err(MagicError(bytes));
        }
        let module = Module::new(&self.engine, bytes).map_err(|error| error.to_string())?;
        let mut modules = self.modules.borrow_mut();
        modules.push(Rc::new(module));
        Ok(ModuleHandle(modules.len() as u32 - 1))
    }

    fn module(&self, handle: ModuleHandle) -> Option<Rc<Module>> {
        self.modules.borrow().get(handle.0 as usize).cloned()
    }

    /// WebAssembly.Module.imports (wasm-js.cc WebAssemblyModuleImports).
    pub fn ModuleImports(&self, handle: ModuleHandle) -> Vec<WasmImport> {
        let Some(module) = self.module(handle) else {
            return Vec::new();
        };
        module
            .imports()
            .map(|import| WasmImport {
                module: import.module().to_owned(),
                name: import.name().to_owned(),
                ty: WasmExternType::from_wasmi(import.ty()),
            })
            .collect()
    }

    /// WebAssembly.Module.exports (wasm-js.cc WebAssemblyModuleExports).
    pub fn ModuleExports(&self, handle: ModuleHandle) -> Vec<WasmExport> {
        let Some(module) = self.module(handle) else {
            return Vec::new();
        };
        module
            .exports()
            .map(|export| WasmExport {
                name: export.name().to_owned(),
                ty: WasmExternType::from_wasmi(export.ty()),
            })
            .collect()
    }

    /// WebAssembly.Module.customSections (wasm-js.cc
    /// WebAssemblyModuleCustomSections): the payload of every custom
    /// section named `name`, in module order.
    pub fn CustomSections(&self, handle: ModuleHandle, name: &str) -> Vec<Vec<u8>> {
        let Some(module) = self.module(handle) else {
            return Vec::new();
        };
        module
            .custom_sections()
            .filter(|section| section.name() == name)
            .map(|section| section.data().to_vec())
            .collect()
    }

    // --- Instances (WasmInstanceObject) -----------------------------------

    /// Instantiates `module` with one resolved object per module import, in
    /// import order, and runs its start function
    /// (module-instantiate.cc InstanceBuilder::Build).
    pub fn Instantiate(
        &self,
        module: ModuleHandle,
        imports: &[WasmExtern],
    ) -> Result<InstanceHandle, InstantiateError> {
        let module = self
            .module(module)
            .ok_or_else(|| InstantiateError::Link("invalid module".to_owned()))?;
        let externs = imports
            .iter()
            .map(|import| self.extern_of(*import))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| InstantiateError::Link("invalid import".to_owned()))?;
        let result = self.with_ctx(|mut ctx| Instance::new(&mut ctx, &module, &externs));
        match result {
            Ok(instance) => {
                let mut instances = self.instances.borrow_mut();
                instances.push((instance, module));
                Ok(InstanceHandle(instances.len() as u32 - 1))
            }
            Err(error) => {
                if error.downcast_ref::<WasmHostAbort>().is_some() {
                    Err(InstantiateError::Call(WasmCallError::Host))
                } else if let Some(code) = error.as_trap_code() {
                    Err(InstantiateError::Call(WasmCallError::Trap(Trap(code))))
                } else {
                    Err(InstantiateError::Link(error.to_string()))
                }
            }
        }
    }

    /// The instance's exports in module export order
    /// (module-instantiate.cc InstanceBuilder::ProcessExports).
    pub fn InstanceExports(&self, handle: InstanceHandle) -> Vec<(String, WasmExtern)> {
        let Some((instance, module)) = self.instances.borrow().get(handle.0 as usize).cloned()
        else {
            return Vec::new();
        };
        let found = self.with_ctx(|ctx| {
            module
                .exports()
                .filter_map(|export| {
                    instance
                        .get_export(ctx.as_context(), export.name())
                        .map(|value| (export.name().to_owned(), value))
                })
                .collect::<Vec<_>>()
        });
        found
            .into_iter()
            .map(|(name, value)| (name, self.intern_extern(value)))
            .collect()
    }

    fn intern_extern(&self, value: wasmi::Extern) -> WasmExtern {
        match value {
            wasmi::Extern::Func(f) => WasmExtern::Func(FuncHandle(self.shared.funcs.borrow_mut().intern(f))),
            wasmi::Extern::Table(t) => {
                WasmExtern::Table(TableHandle(self.shared.tables.borrow_mut().intern(t)))
            }
            wasmi::Extern::Memory(m) => {
                WasmExtern::Memory(MemoryHandle(self.shared.memories.borrow_mut().intern(m)))
            }
            wasmi::Extern::Global(g) => {
                WasmExtern::Global(GlobalHandle(self.shared.globals.borrow_mut().intern(g)))
            }
        }
    }

    fn extern_of(&self, value: WasmExtern) -> Option<wasmi::Extern> {
        Some(match value {
            WasmExtern::Func(h) => wasmi::Extern::Func(self.shared.funcs.borrow().get(h.0)?),
            WasmExtern::Table(h) => wasmi::Extern::Table(self.shared.tables.borrow().get(h.0)?),
            WasmExtern::Memory(h) => wasmi::Extern::Memory(self.shared.memories.borrow().get(h.0)?),
            WasmExtern::Global(h) => wasmi::Extern::Global(self.shared.globals.borrow().get(h.0)?),
        })
    }

    // --- Functions (WasmExportedFunction / WasmJSFunction) ----------------

    pub fn FuncType(&self, handle: FuncHandle) -> Option<WasmFuncType> {
        let func = self.shared.funcs.borrow().get(handle.0)?;
        Some(self.with_ctx(|ctx| WasmFuncType::from_wasmi(&func.ty(ctx.as_context()))))
    }

    /// Calls a function (the js-to-wasm wrapper's call,
    /// wasm-objects.cc WasmExportedFunction / Execution::Call).
    pub fn CallFunc(
        &self,
        handle: FuncHandle,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, WasmCallError> {
        let func = self
            .shared
            .funcs
            .borrow()
            .get(handle.0)
            .ok_or(WasmCallError::Trap(WasmTrap::Other("invalid function".to_owned())))?;
        let shared = self.shared.clone();
        self.with_ctx(|mut ctx| {
            let ty = func.ty(ctx.as_context());
            let mut inputs = Vec::with_capacity(ty.params().len());
            for (value, param) in args.iter().zip(ty.params()) {
                inputs.push(
                    to_val(&shared, &mut ctx, value, WasmValType::from_wasmi(*param))
                        .map_err(|error| WasmCallError::Trap(WasmTrap::Other(error)))?,
                );
            }
            let mut outputs: Vec<Val> =
                ty.results().iter().map(|result| Val::default_for_ty(*result)).collect();
            func.call(&mut ctx, &inputs, &mut outputs).map_err(CallError)?;
            Ok(outputs.iter().map(|value| from_val(&shared, &ctx, value)).collect())
        })
    }

    /// Creates a function of type `ty` whose calls reach
    /// [`WasmHostImports::CallImport`] with `import` (V8 compiles a
    /// wasm-to-js wrapper per imported callable,
    /// module-instantiate.cc ProcessImportedFunction).
    pub fn NewHostFunc(&self, ty: &WasmFuncType, import: u32) -> FuncHandle {
        let func_type = FuncType::new(
            ty.params.iter().map(|t| t.to_wasmi()).collect::<Vec<_>>(),
            ty.results.iter().map(|t| t.to_wasmi()).collect::<Vec<_>>(),
        );
        let results = ty.results.clone();
        let func = self.with_ctx(|ctx| {
            Func::new(
                ctx,
                func_type,
                move |caller: Caller<'_, HostState>, params: &[Val], outputs: &mut [Val]| {
                    dispatch(import, &results, caller, params, outputs)
                },
            )
        });
        FuncHandle(self.shared.funcs.borrow_mut().intern(func))
    }

    // --- Memories (WasmMemoryObject) --------------------------------------

    /// new WebAssembly.Memory (wasm-js.cc WebAssemblyMemoryImpl ->
    /// WasmMemoryObject::New), sizes in 64 KiB pages; `memory64` for the
    /// descriptor's `address: "i64"` (AddressType::kI64).
    pub fn NewMemory(
        &self,
        initial: u64,
        maximum: Option<u64>,
        memory64: bool,
    ) -> Result<MemoryHandle, String> {
        let mut builder = MemoryType::builder();
        builder.memory64(memory64).min(initial).max(maximum);
        let ty = builder.build().map_err(|error| error.to_string())?;
        let memory = self
            .with_ctx(|mut ctx| Memory::new(&mut ctx, ty))
            .map_err(|error| error.to_string())?;
        Ok(MemoryHandle(self.shared.memories.borrow_mut().intern(memory)))
    }

    fn memory(&self, handle: MemoryHandle) -> Option<Memory> {
        self.shared.memories.borrow().get(handle.0)
    }

    /// WasmMemoryObject::Grow: the previous size in pages.
    pub fn MemoryGrow(&self, handle: MemoryHandle, delta: u64) -> Result<u64, String> {
        let memory = self.memory(handle).ok_or("invalid memory")?;
        self.with_ctx(|mut ctx| memory.grow(&mut ctx, delta))
            .map_err(|error| error.to_string())
    }

    /// Whether the memory is a memory64 (WasmMemoryObject::address_type()
    /// is kI64).
    pub fn MemoryIs64(&self, handle: MemoryHandle) -> Option<bool> {
        let memory = self.memory(handle)?;
        Some(self.with_ctx(|ctx| memory.ty(ctx.as_context()).is_64()))
    }

    /// The linear memory's current bytes (its backing store's base and
    /// length). Valid until the memory grows or the engine is dropped; the
    /// host's ArrayBuffer aliases them (WasmMemoryObject's array_buffer).
    pub fn MemoryBytes(&self, handle: MemoryHandle) -> Option<(*mut u8, usize)> {
        let memory = self.memory(handle)?;
        Some(self.with_ctx(|ctx| {
            (memory.data_ptr(ctx.as_context()), memory.data_size(ctx.as_context()))
        }))
    }

    /// Current size and declared maximum, in pages.
    pub fn MemoryLimits(&self, handle: MemoryHandle) -> Option<(u64, Option<u64>)> {
        let memory = self.memory(handle)?;
        Some(self.with_ctx(|ctx| {
            (memory.size(ctx.as_context()), memory.ty(ctx.as_context()).maximum())
        }))
    }

    // --- Tables (WasmTableObject) -----------------------------------------

    /// new WebAssembly.Table (wasm-js.cc WebAssemblyTableImpl ->
    /// WasmTableObject::New) with every element `init`; `table64` for the
    /// descriptor's `address: "i64"`.
    pub fn NewTable(
        &self,
        element: WasmValType,
        initial: u64,
        maximum: Option<u64>,
        table64: bool,
        init: WasmValue,
    ) -> Result<TableHandle, String> {
        let ref_type = match element {
            WasmValType::FuncRef => RefType::Func,
            WasmValType::ExternRef => RefType::Extern,
            _ => return Err("table element type must be a reference type".to_owned()),
        };
        let ty = if table64 {
            TableType::new64(ref_type, initial, maximum)
        } else {
            let narrow = |size: u64| u32::try_from(size).map_err(|_| "table size out of range".to_owned());
            TableType::new(ref_type, narrow(initial)?, maximum.map(narrow).transpose()?)
        };
        let shared = self.shared.clone();
        let table = self.with_ctx(|mut ctx| {
            let init = to_ref(&shared, &mut ctx, &init, element)?;
            Table::new(&mut ctx, ty, init)
                .map_err(|error| error.to_string())
        })?;
        Ok(TableHandle(self.shared.tables.borrow_mut().intern(table)))
    }

    fn table(&self, handle: TableHandle) -> Option<Table> {
        self.shared.tables.borrow().get(handle.0)
    }

    /// The element type, current length and declared maximum.
    pub fn TableType(&self, handle: TableHandle) -> Option<(WasmValType, u64, Option<u64>)> {
        let table = self.table(handle)?;
        Some(self.with_ctx(|ctx| {
            let ty = table.ty(ctx.as_context());
            (
                WasmValType::from_ref_type(ty.element()),
                table.size(ctx.as_context()),
                ty.maximum(),
            )
        }))
    }

    /// Whether the table is a table64 (WasmTableObject::address_type() is
    /// kI64).
    pub fn TableIs64(&self, handle: TableHandle) -> Option<bool> {
        let table = self.table(handle)?;
        Some(self.with_ctx(|ctx| table.ty(ctx.as_context()).is_64()))
    }

    /// WasmTableObject::Get; `None` when `index` is out of bounds.
    pub fn TableGet(&self, handle: TableHandle, index: u64) -> Option<WasmValue> {
        let table = self.table(handle)?;
        let shared = self.shared.clone();
        self.with_ctx(|ctx| {
            let value = table.get(ctx.as_context(), index)?;
            Some(from_val(&shared, &ctx, &Val::from(value)))
        })
    }

    /// WasmTableObject::Set.
    pub fn TableSet(&self, handle: TableHandle, index: u64, value: WasmValue) -> Result<(), String> {
        let table = self.table(handle).ok_or("invalid table")?;
        let shared = self.shared.clone();
        self.with_ctx(|mut ctx| {
            let element = WasmValType::from_ref_type(table.ty(ctx.as_context()).element());
            let value = to_ref(&shared, &mut ctx, &value, element)?;
            table.set(&mut ctx, index, value).map_err(|error| error.to_string())
        })
    }

    /// WasmTableObject::Grow: the previous length.
    pub fn TableGrow(&self, handle: TableHandle, delta: u64, init: WasmValue) -> Result<u64, String> {
        let table = self.table(handle).ok_or("invalid table")?;
        let shared = self.shared.clone();
        self.with_ctx(|mut ctx| {
            let element = WasmValType::from_ref_type(table.ty(ctx.as_context()).element());
            let init = to_ref(&shared, &mut ctx, &init, element)?;
            table.grow(&mut ctx, delta, init).map_err(|error| error.to_string())
        })
    }

    // --- Globals (WasmGlobalObject) ---------------------------------------

    /// new WebAssembly.Global (wasm-js.cc WebAssemblyGlobalImpl ->
    /// WasmGlobalObject::New).
    pub fn NewGlobal(
        &self,
        content: WasmValType,
        mutable: bool,
        value: WasmValue,
    ) -> Result<GlobalHandle, String> {
        let shared = self.shared.clone();
        let global = self.with_ctx(|mut ctx| {
            let value = to_val(&shared, &mut ctx, &value, content)?;
            let mutability = if mutable { Mutability::Var } else { Mutability::Const };
            Ok::<_, String>(Global::new(&mut ctx, value, mutability))
        })?;
        Ok(GlobalHandle(self.shared.globals.borrow_mut().intern(global)))
    }

    fn global(&self, handle: GlobalHandle) -> Option<Global> {
        self.shared.globals.borrow().get(handle.0)
    }

    /// The value type and mutability.
    pub fn GlobalType(&self, handle: GlobalHandle) -> Option<(WasmValType, bool)> {
        let global = self.global(handle)?;
        Some(self.with_ctx(|ctx| {
            let ty = global.ty(ctx.as_context());
            (WasmValType::from_wasmi(ty.content()), ty.mutability().is_mut())
        }))
    }

    pub fn GlobalGet(&self, handle: GlobalHandle) -> Option<WasmValue> {
        let global = self.global(handle)?;
        let shared = self.shared.clone();
        Some(self.with_ctx(|ctx| {
            let value = global.get(ctx.as_context());
            from_val(&shared, &ctx, &value)
        }))
    }

    pub fn GlobalSet(&self, handle: GlobalHandle, value: WasmValue) -> Result<(), String> {
        let global = self.global(handle).ok_or("invalid global")?;
        let shared = self.shared.clone();
        self.with_ctx(|mut ctx| {
            let content = WasmValType::from_wasmi(global.ty(ctx.as_context()).content());
            let value = to_val(&shared, &mut ctx, &value, content)?;
            global.set(&mut ctx, value).map_err(|error| error.to_string())
        })
    }
}

/// V8's decoder error for a module without the magic word
/// (module-decoder-impl.h DecodeModuleHeader).
fn MagicError(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        "BufferSource argument is empty".to_owned()
    } else if bytes.len() < 4 {
        "expected 4 bytes, fell off end @+0".to_owned()
    } else {
        let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        format!("expected magic word 00 61 73 6d, found {:08x} @+0", word.swap_bytes())
    }
}

fn Trap(code: TrapCode) -> WasmTrap {
    match code {
        TrapCode::UnreachableCodeReached => WasmTrap::Unreachable,
        TrapCode::MemoryOutOfBounds => WasmTrap::MemoryOutOfBounds,
        TrapCode::TableOutOfBounds => WasmTrap::TableOutOfBounds,
        TrapCode::IndirectCallToNull => WasmTrap::NullFunction,
        TrapCode::BadSignature => WasmTrap::SignatureMismatch,
        TrapCode::IntegerDivisionByZero => WasmTrap::DivisionByZero,
        TrapCode::IntegerOverflow => WasmTrap::DivisionUnrepresentable,
        TrapCode::BadConversionToInteger => WasmTrap::FloatUnrepresentable,
        TrapCode::StackOverflow => WasmTrap::StackOverflow,
        #[allow(unreachable_patterns)]
        other => WasmTrap::Other(other.trap_message().to_owned()),
    }
}

fn CallError(error: wasmi::Error) -> WasmCallError {
    if error.downcast_ref::<WasmHostAbort>().is_some() {
        WasmCallError::Host
    } else if let Some(code) = error.as_trap_code() {
        WasmCallError::Trap(Trap(code))
    } else {
        WasmCallError::Trap(WasmTrap::Other(error.to_string()))
    }
}

/// A host import's call: converts the arguments, runs the host with this
/// caller as the innermost store context, and writes the results.
fn dispatch(
    import: u32,
    result_types: &[WasmValType],
    mut caller: Caller<'_, HostState>,
    params: &[Val],
    outputs: &mut [Val],
) -> Result<(), wasmi::Error> {
    let shared = caller.data().shared.clone();
    let args: Vec<WasmValue> = params.iter().map(|value| from_val(&shared, &caller, value)).collect();
    let host = shared
        .host
        .borrow()
        .as_ref()
        .and_then(Weak::upgrade)
        .ok_or_else(|| wasmi::Error::new("WebAssembly host realm is gone"))?;
    let outcome = {
        shared
            .active
            .borrow_mut()
            .push((&mut caller as *mut Caller<'_, HostState>).cast::<()>());
        let _active = ActiveCaller(&shared);
        host.CallImport(import, &args, result_types)
    };
    let values = outcome.map_err(wasmi::Error::host)?;
    if values.len() != outputs.len() {
        return Err(wasmi::Error::new("host import returned the wrong number of results"));
    }
    let mut ctx = caller.as_context_mut();
    for ((slot, value), ty) in outputs.iter_mut().zip(values.iter()).zip(result_types) {
        *slot = to_val(&shared, &mut ctx, value, *ty).map_err(wasmi::Error::new)?;
    }
    Ok(())
}

fn to_val(
    shared: &Shared,
    ctx: &mut StoreContextMut<'_, HostState>,
    value: &WasmValue,
    ty: WasmValType,
) -> Result<Val, String> {
    Ok(match (ty, *value) {
        (WasmValType::I32, WasmValue::I32(v)) => Val::from(v),
        (WasmValType::I64, WasmValue::I64(v)) => Val::from(v),
        (WasmValType::F32, WasmValue::F32(v)) => Val::from(v),
        (WasmValType::F64, WasmValue::F64(v)) => Val::from(v),
        (WasmValType::FuncRef, WasmValue::FuncRef(handle)) => Val::FuncRef(match handle {
            None => Nullable::Null,
            Some(handle) => Nullable::Val(
                shared.funcs.borrow().get(handle.0).ok_or("invalid function reference")?,
            ),
        }),
        (WasmValType::ExternRef, WasmValue::ExternRef(id)) => Val::ExternRef(match id {
            None => Nullable::Null,
            Some(id) => Nullable::Val(ExternRef::new(&mut *ctx, id)),
        }),
        (WasmValType::V128, _) => {
            return Err("type incompatibility when transforming from/to JS".to_owned())
        }
        _ => return Err("value does not match its WebAssembly type".to_owned()),
    })
}

fn to_ref(
    shared: &Shared,
    ctx: &mut StoreContextMut<'_, HostState>,
    value: &WasmValue,
    ty: WasmValType,
) -> Result<Ref, String> {
    match to_val(shared, ctx, value, ty)? {
        Val::FuncRef(func) => Ok(Ref::Func(func)),
        Val::ExternRef(extern_ref) => Ok(Ref::Extern(extern_ref)),
        _ => Err("table elements must be references".to_owned()),
    }
}

fn from_val(shared: &Shared, ctx: &impl AsContext<Data = HostState>, value: &Val) -> WasmValue {
    match value {
        Val::I32(v) => WasmValue::I32(*v),
        Val::I64(v) => WasmValue::I64(*v),
        Val::F32(v) => WasmValue::F32(v.to_float()),
        Val::F64(v) => WasmValue::F64(v.to_float()),
        Val::FuncRef(func) => WasmValue::FuncRef(match func {
            Nullable::Null => None,
            Nullable::Val(func) => Some(FuncHandle(shared.funcs.borrow_mut().intern(*func))),
        }),
        Val::ExternRef(extern_ref) => WasmValue::ExternRef(match extern_ref {
            Nullable::Null => None,
            Nullable::Val(extern_ref) => {
                extern_ref.data(ctx.as_context()).downcast_ref::<u64>().copied()
            }
        }),
        #[allow(unreachable_patterns)]
        _ => WasmValue::V128,
    }
}
