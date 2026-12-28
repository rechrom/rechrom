//! The WebAssembly JavaScript API (WebAssembly JS API spec; V8
//! v8/src/wasm/wasm-js.cc) on QuickJS, over the realm's `wasm_engine`.
//!
//! When enabled, install the `WebAssembly` namespace on every context
//! (WasmJs::Install), natively and cheaply. Here the interface objects are
//! JavaScript (`wasm.js`, the wasm-js.cc constructors and methods with
//! their argument checks and messages), so a realm gets only a lazy
//! `WebAssembly` property at creation: its first read evaluates `wasm.js`
//! and replaces the property with the namespace object, and the provider
//! creates the engine on the first operation that needs it.
//! Realms that never touch WebAssembly pay one accessor pair.
//!
//! This module is the native half `wasm.js` calls: compilation,
//! instantiation, the ToWebAssemblyValue / ToJSValue conversions, exported
//! functions (WasmExportedFunction, the js-to-wasm wrapper), imported
//! JavaScript functions (the wasm-to-js wrapper, `WasmHostImports`) and the
//! memory buffers aliasing linear memory (WasmMemoryObject::array_buffer).
use super::adapter::*;
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Arc,
};
use wasm_engine::{
    FuncHandle, GlobalHandle, InstantiateError, MemoryHandle, ModuleHandle, TableHandle,
    WasmCallError, WasmEngine, WasmExtern, WasmExternType, WasmHostAbort, WasmHostImports,
    WasmProvider, WasmTrap, WasmValType, WasmValue, WasmiProvider,
};

/// wasm-js.cc / wasm-objects.cc kTypeIncompatibility wording
/// (MessageTemplate::kWasmTrapJSTypeError).
const TYPE_INCOMPATIBLE: &str = "type incompatibility when transforming from/to JS";

/// The error constructors and helpers `wasm.js` hands over first
/// (`setIntrinsics`).
#[derive(Clone, Copy)]
enum Intrinsic {
    CompileError = 0,
    LinkError = 1,
    RuntimeError = 2,
    /// `v => [...v]` for multi-value results (the spec's
    /// IterableToList(GetIterator(ret))).
    ToList = 3,
}

struct WasmRealm {
    /// The realm itself, for the exported functions it creates and the
    /// engine's host link.
    this: Weak<WasmRealm>,
    /// Created by the first operation that compiles, instantiates or
    /// creates a WebAssembly object.
    engine: OnceCell<Box<dyn WasmEngine>>,
    provider: Arc<dyn WasmProvider>,
    context: WeakContext,
    intrinsics: RefCell<Vec<Value>>,
    /// Imported JavaScript callables, by `NewHostFunc` import id.
    imports: RefCell<Vec<Value>>,
    /// Host values carried by externref, by id (V8 keeps the JS object
    /// itself in the reference slot; wasmi keeps the id).
    externrefs: RefCell<Vec<Value>>,
    externref_ids: RefCell<HashMap<(usize, usize), u64>>,
    /// One JS function per engine function (WasmInternalFunction's
    /// external), and the way back.
    functions: RefCell<HashMap<u32, JsObject>>,
    function_handles: RefCell<HashMap<(usize, usize), u32>>,
    /// Each memory's current buffer and the bytes it aliases.
    buffers: RefCell<HashMap<u32, (usize, usize, Value)>>,
    /// The exception an imported function threw, rethrown where the Wasm
    /// call returns to JavaScript.
    pending: RefCell<Option<Value>>,
}

/// A Wasm provider paired with this runtime's JS binding. Capturing the
/// installer here keeps even the bootstrap script unreachable in builds
/// that never construct a provider. Embedders supply only the engine.
#[derive(Clone)]
pub struct Wasm {
    provider: Arc<dyn WasmProvider>,
    install: fn(&mut Context, Arc<dyn WasmProvider>) -> JsResult<()>,
}

impl Wasm {
    pub fn new(provider: Arc<dyn WasmProvider>) -> Self {
        Self { provider, install }
    }

    /// Other script runtimes can supply their own JS bindings to this engine.
    pub fn provider(&self) -> &Arc<dyn WasmProvider> {
        &self.provider
    }

    pub(super) fn install(&self, context: &mut Context) {
        (self.install)(context, self.provider.clone()).expect("WebAssembly installation");
    }
}

impl Default for Wasm {
    fn default() -> Self {
        Self::new(Arc::new(WasmiProvider))
    }
}

/// Defines the lazy `WebAssembly` property on the realm's global object:
/// an accessor pair with V8's data-property attributes otherwise
/// (configurable, non-enumerable). Reading it materializes the namespace
/// and redefines the property as a writable, configurable, non-enumerable
/// data property holding it (V8's attributes); writing it first redefines
/// it as that data property holding the written value, without
/// materializing anything. Until the first read,
/// Object.getOwnPropertyDescriptor reports the accessor pair: QuickJS's
/// own lazily initialized data properties (JS_PROP_AUTOINIT) are not
/// open to embedders.
fn install(ctx: &mut Context, provider: Arc<dyn WasmProvider>) -> JsResult<()> {
    let state = Rc::new(RefCell::new(None::<Value>));
    let getter = ctx.new_host_function(
        Rc::new(LazyNamespace {
            state: state.clone(),
            provider: provider.clone(),
            set: false,
        }),
        Vec::new(),
        "get WebAssembly",
        0,
    );
    let setter = ctx.new_host_function(
        Rc::new(LazyNamespace { state, provider, set: true }),
        Vec::new(),
        "set WebAssembly",
        1,
    );
    let global = ctx.global();
    let key = PropKey::from_string(&ctx.intern("WebAssembly"));
    ctx.define_own(
        &global,
        key,
        Property::accessor(
            Some(Value::Object(getter)),
            Some(Value::Object(setter)),
            PropFlags::CONFIGURABLE,
        ),
    );
    Ok(())
}

/// The lazy `WebAssembly` accessor's getter (`set == false`) and setter.
struct LazyNamespace {
    provider: Arc<dyn WasmProvider>,
    state: Rc<RefCell<Option<Value>>>,
    set: bool,
}

impl HostCallable for LazyNamespace {
    fn call(
        &self,
        ctx: &mut Context,
        _this: &Value,
        args: &[Value],
        _data: &[Value],
        _new_target: &Value,
    ) -> JsResult<Value> {
        if self.set {
            let value = args.first().cloned().unwrap_or(Value::Undefined);
            let global = ctx.global();
            ctx.define_value(&global, "WebAssembly", value, PropFlags::C_W);
            return Ok(Value::Undefined);
        }
        if let Some(namespace) = self.state.borrow().as_ref() {
            return Ok(namespace.clone());
        }
        let namespace = materialize(ctx, self.provider.clone())?;
        *self.state.borrow_mut() = Some(namespace.clone());
        Ok(namespace)
    }
}

/// WasmJs::Install's work, done on first use: the realm's native half and
/// `wasm.js`, which defines `WebAssembly` as a data property and returns
/// the namespace.
fn materialize(ctx: &mut Context, provider: Arc<dyn WasmProvider>) -> JsResult<Value> {
    let realm = Rc::new_cyclic(|this| WasmRealm {
        this: this.clone(),
        engine: OnceCell::new(),
        provider,
        context: ctx.Downgrade(),
        intrinsics: RefCell::new(Vec::new()),
        imports: RefCell::new(Vec::new()),
        // Id 0 is undefined, the externref default.
        externrefs: RefCell::new(vec![Value::Undefined]),
        externref_ids: RefCell::new(HashMap::new()),
        functions: RefCell::new(HashMap::new()),
        function_handles: RefCell::new(HashMap::new()),
        buffers: RefCell::new(HashMap::new()),
        pending: RefCell::new(None),
    });
    let native = ctx.new_object();
    for (name, op, length) in OPERATIONS {
        let function = ctx.new_host_function(
            Rc::new(Service {
                realm: realm.clone(),
                op: *op,
            }),
            Vec::new(),
            name,
            *length,
        );
        ctx.define_value(&native, name, Value::Object(function), PropFlags::C_W);
    }
    let factory = ctx.eval(include_str!("wasm.js"))?;
    ctx.call(factory, Value::Undefined, &[Value::Object(native)])
}
#[derive(Clone, Copy)]
enum Op {
    SetIntrinsics,
    Validate,
    Compile,
    Imports,
    Exports,
    CustomSections,
    Instantiate,
    InstanceExports,
    MemoryNew,
    MemoryBuffer,
    MemoryIs64,
    MemoryGrow,
    TableNew,
    TableIs64,
    TableLength,
    TableGet,
    TableSet,
    TableGrow,
    GlobalNew,
    GlobalGet,
    GlobalSet,
}

const OPERATIONS: &[(&str, Op, u32)] = &[
    ("setIntrinsics", Op::SetIntrinsics, 4),
    ("validate", Op::Validate, 1),
    ("compile", Op::Compile, 1),
    ("imports", Op::Imports, 1),
    ("exports", Op::Exports, 1),
    ("customSections", Op::CustomSections, 2),
    ("instantiate", Op::Instantiate, 3),
    ("instanceExports", Op::InstanceExports, 1),
    ("memoryNew", Op::MemoryNew, 3),
    ("memoryBuffer", Op::MemoryBuffer, 1),
    ("memoryIs64", Op::MemoryIs64, 1),
    ("memoryGrow", Op::MemoryGrow, 2),
    ("tableNew", Op::TableNew, 6),
    ("tableIs64", Op::TableIs64, 1),
    ("tableLength", Op::TableLength, 1),
    ("tableGet", Op::TableGet, 2),
    ("tableSet", Op::TableSet, 4),
    ("tableGrow", Op::TableGrow, 4),
    ("globalNew", Op::GlobalNew, 4),
    ("globalGet", Op::GlobalGet, 1),
    ("globalSet", Op::GlobalSet, 2),
];

struct Service {
    realm: Rc<WasmRealm>,
    op: Op,
}

fn handle(value: &Value) -> u32 {
    value.as_f64().map_or(u32::MAX, |n| n as u32)
}

fn string(ctx: &mut Context, text: &str) -> Value {
    Value::Str(ctx.intern(text))
}

fn array(ctx: &mut Context, values: Vec<Value>) -> JsResult<Value> {
    let array = ctx.try_new_array()?;
    for (index, value) in values.into_iter().enumerate() {
        ctx.define_own(
            &array,
            PropKey::Index(index as u32),
            Property::data(value, PropFlags::C_W_E),
        );
    }
    Ok(Value::Object(array))
}

/// An address or size `wasm.js` already range-checked: a Number for an
/// `i32` address type, a BigInt for `i64` (the memory64 JS API's
/// AddressValue).
fn address(ctx: &mut Context, value: &Value) -> JsResult<u64> {
    if ctx.is_bigint(value) {
        Ok(ctx.to_bigint64(value)? as u64)
    } else {
        Ok(ctx.to_number(value)? as u64)
    }
}

/// ToJSValue of an AddressValue: a BigInt for an `i64` address type, a
/// Number otherwise (wasm-js.cc AddressValueFromUnsigned).
fn address_value(ctx: &mut Context, value: u64, is64: bool) -> JsResult<Value> {
    if is64 {
        ctx.new_bigint64(value as i64)
    } else {
        Ok(Value::number(value as f64))
    }
}

fn element(ctx: &mut Context, list: &Value, index: u32) -> JsResult<Value> {
    ctx.get_property(list, &PropKey::Index(index))
}

fn value_type(ctx: &mut Context, value: &Value) -> JsResult<WasmValType> {
    Ok(match ctx.to_rust_string(value)?.as_str() {
        "i32" => WasmValType::I32,
        "i64" => WasmValType::I64,
        "f32" => WasmValType::F32,
        "f64" => WasmValType::F64,
        "externref" => WasmValType::ExternRef,
        "anyfunc" | "funcref" => WasmValType::FuncRef,
        _ => return Err(ctx.type_error("invalid WebAssembly value type")),
    })
}

/// V8's trap messages (message-template.h kWasmTrap*).
fn trap_message(trap: &WasmTrap) -> &str {
    match trap {
        WasmTrap::Unreachable => "unreachable",
        WasmTrap::MemoryOutOfBounds => "memory access out of bounds",
        WasmTrap::TableOutOfBounds => "table index is out of bounds",
        WasmTrap::NullFunction | WasmTrap::SignatureMismatch => {
            "null function or function signature mismatch"
        }
        WasmTrap::DivisionByZero => "divide by zero",
        WasmTrap::DivisionUnrepresentable => "divide result unrepresentable",
        WasmTrap::FloatUnrepresentable => "float unrepresentable in integer range",
        WasmTrap::StackOverflow => "Maximum call stack size exceeded",
        WasmTrap::Other(message) => message,
    }
}

impl WasmRealm {
    /// The realm's engine, created on first use with this realm as the host
    /// of its imported functions.
    fn engine(&self) -> &dyn WasmEngine {
        self.engine
            .get_or_init(|| {
                let engine = self.provider.create();
                engine.SetHost(self.this.clone());
                engine
            })
            .as_ref()
    }

    fn intrinsic(&self, which: Intrinsic) -> Option<Value> {
        self.intrinsics.borrow().get(which as usize).cloned()
    }

    /// A new CompileError / LinkError / RuntimeError (wasm-js.cc
    /// ErrorThrower's constructors).
    fn error(&self, ctx: &mut Context, which: Intrinsic, message: &str) -> Value {
        let message = string(ctx, message);
        match self.intrinsic(which) {
            Some(constructor) => ctx
                .construct(&constructor, &constructor, &[message])
                .unwrap_or_else(|exception| exception),
            None => ctx.make_plain_error("WebAssembly error"),
        }
    }

    /// The exception a Wasm call that ended abruptly throws: the imported
    /// function's own exception, RangeError for stack exhaustion (V8's
    /// StackOverflow), RuntimeError for every other trap.
    fn call_error(&self, ctx: &mut Context, error: WasmCallError) -> Value {
        match error {
            WasmCallError::Host => match self.pending.borrow_mut().take() {
                Some(exception) => exception,
                None => self.error(ctx, Intrinsic::RuntimeError, "imported function failed"),
            },
            WasmCallError::Trap(WasmTrap::StackOverflow) => {
                ctx.range_error(trap_message(&WasmTrap::StackOverflow))
            }
            WasmCallError::Trap(trap) => self.error(ctx, Intrinsic::RuntimeError, trap_message(&trap)),
        }
    }

    // --- Values -----------------------------------------------------------

    fn externref(&self, value: &Value) -> u64 {
        if matches!(value, Value::Undefined) {
            return 0;
        }
        let identity = value.as_object().map(JsObject::identity);
        if let Some(identity) = identity {
            if let Some(&id) = self.externref_ids.borrow().get(&identity) {
                return id;
            }
        }
        let mut values = self.externrefs.borrow_mut();
        let id = values.len() as u64;
        values.push(value.clone());
        if let Some(identity) = identity {
            self.externref_ids.borrow_mut().insert(identity, id);
        }
        id
    }

    /// DefaultValue(type): undefined for externref (V8
    /// WasmTableObject / WasmGlobalObject defaults), null for funcref.
    fn default_value(&self, ty: WasmValType) -> WasmValue {
        match ty {
            WasmValType::ExternRef => WasmValue::ExternRef(Some(self.externref(&Value::Undefined))),
            other => WasmValue::Zero(other),
        }
    }

    fn function_handle(&self, value: &Value) -> Option<FuncHandle> {
        let object = value.as_object()?;
        self.function_handles
            .borrow()
            .get(&object.identity())
            .map(|&handle| FuncHandle(handle))
    }

    /// ToWebAssemblyValue (JS API 4.4).
    fn to_wasm(&self, ctx: &mut Context, value: &Value, ty: WasmValType) -> JsResult<WasmValue> {
        Ok(match ty {
            WasmValType::I32 => WasmValue::I32(ctx.to_int32(value)?),
            WasmValType::I64 => WasmValue::I64(ctx.to_bigint64(value)?),
            WasmValType::F32 => WasmValue::F32(ctx.to_number(value)? as f32),
            WasmValType::F64 => WasmValue::F64(ctx.to_number(value)?),
            WasmValType::V128 => return Err(ctx.type_error(TYPE_INCOMPATIBLE)),
            WasmValType::ExternRef => {
                WasmValue::ExternRef((!value.is_null()).then(|| self.externref(value)))
            }
            WasmValType::FuncRef => {
                if value.is_null() {
                    WasmValue::FuncRef(None)
                } else {
                    match self.function_handle(value) {
                        Some(handle) => WasmValue::FuncRef(Some(handle)),
                        None => return Err(ctx.type_error(TYPE_INCOMPATIBLE)),
                    }
                }
            }
        })
    }

    /// ToJSValue (JS API 4.4).
    fn to_js(&self, ctx: &mut Context, value: &WasmValue) -> JsResult<Value> {
        Ok(match *value {
            WasmValue::I32(v) => Value::Int(v),
            WasmValue::I64(v) => ctx.new_bigint64(v)?,
            WasmValue::F32(v) => Value::number(f64::from(v)),
            WasmValue::F64(v) => Value::number(v),
            WasmValue::V128 => return Err(ctx.type_error(TYPE_INCOMPATIBLE)),
            WasmValue::ExternRef(None) | WasmValue::FuncRef(None) => Value::Null,
            WasmValue::ExternRef(Some(id)) => self
                .externrefs
                .borrow()
                .get(id as usize)
                .cloned()
                .unwrap_or(Value::Undefined),
            WasmValue::FuncRef(Some(handle)) => Value::Object(self.function_object(ctx, handle)?),
        })
    }

    /// The exported function object of `handle`, created once (JS API
    /// "a new Exported Function"; wasm-objects.cc
    /// WasmInternalFunction::GetOrCreateExternal). Its name is the function
    /// handle as V8 names it by function index.
    fn function_object(&self, ctx: &mut Context, handle: FuncHandle) -> JsResult<JsObject> {
        if let Some(object) = self.functions.borrow().get(&handle.0) {
            return Ok(object.clone());
        }
        let ty = self
            .engine()
            .FuncType(handle)
            .ok_or_else(|| ctx.type_error("invalid WebAssembly function"))?;
        let realm = self
            .this
            .upgrade()
            .ok_or_else(|| ctx.type_error("WebAssembly realm is gone"))?;
        let object = ctx.new_host_function(
            Rc::new(ExportedFunction {
                realm,
                func: handle,
            }),
            Vec::new(),
            &handle.0.to_string(),
            ty.params.len() as u32,
        );
        self.functions.borrow_mut().insert(handle.0, object.clone());
        self.function_handles.borrow_mut().insert(object.identity(), handle.0);
        Ok(object)
    }

    // --- Memory buffers ---------------------------------------------------

    /// Detaches every buffer whose memory moved or changed size since it
    /// was created: a grow from WebAssembly (memory.grow) refreshes the
    /// memory's buffer before JavaScript can observe it (JS API "refresh
    /// the memory buffer"; V8 WasmMemoryObject::Grow detaches the old
    /// buffer).
    fn refresh_buffers(&self, ctx: &mut Context) {
        let stale: Vec<(u32, Value)> = self
            .buffers
            .borrow()
            .iter()
            .filter(|(memory, (data, length, _))| {
                self.engine().MemoryBytes(MemoryHandle(**memory)).map(|(p, l)| (p as usize, l))
                    != Some((*data, *length))
            })
            .map(|(memory, (_, _, buffer))| (*memory, buffer.clone()))
            .collect();
        for (memory, buffer) in stale {
            self.buffers.borrow_mut().remove(&memory);
            ctx.detach_array_buffer(&buffer);
        }
    }

    fn detach_buffer(&self, ctx: &mut Context, memory: MemoryHandle) {
        let buffer = self.buffers.borrow_mut().remove(&memory.0);
        if let Some((_, _, buffer)) = buffer {
            ctx.detach_array_buffer(&buffer);
        }
    }

    /// Memory.prototype.buffer: one ArrayBuffer aliasing the linear memory
    /// until the memory grows (WasmMemoryObject::array_buffer).
    fn memory_buffer(&self, ctx: &mut Context, memory: MemoryHandle) -> JsResult<Value> {
        self.refresh_buffers(ctx);
        if let Some((_, _, buffer)) = self.buffers.borrow().get(&memory.0) {
            return Ok(buffer.clone());
        }
        let (data, length) = self
            .engine()
            .MemoryBytes(memory)
            .ok_or_else(|| ctx.type_error("invalid WebAssembly.Memory"))?;
        // SAFETY: the engine keeps these bytes until the memory grows, and
        // every grow detaches this buffer (`refresh_buffers` after each
        // Wasm call, `detach_buffer` after Memory.grow) before JavaScript
        // runs again; the engine outlives the realm's script.
        let buffer = unsafe { ctx.new_external_array_buffer(data, length)? };
        self.buffers
            .borrow_mut()
            .insert(memory.0, (data as usize, length, buffer.clone()));
        Ok(buffer)
    }

    // --- Instantiation ----------------------------------------------------

    /// Instantiates with the imports `wasm.js` read ("read the imports"):
    /// `[0, handle]` for a WebAssembly object, `[1, value]` for a callable
    /// or a global's number / BigInt / reference value.
    fn instantiate(
        &self,
        ctx: &mut Context,
        module: ModuleHandle,
        entries: &Value,
        api: &str,
    ) -> JsResult<Value> {
        let imports = self.engine().ModuleImports(module);
        let mut resolved = Vec::with_capacity(imports.len());
        for (index, import) in imports.iter().enumerate() {
            let entry = element(ctx, entries, index as u32)?;
            let tag = element(ctx, &entry, 0)?;
            let payload = element(ctx, &entry, 1)?;
            let by_handle = tag.as_f64() == Some(0.0);
            let link_error = |realm: &Self, ctx: &mut Context, what: &str| {
                let message = format!(
                    "{api}: Import #{index} \"{}\" \"{}\": {what}",
                    import.module, import.name
                );
                realm.error(ctx, Intrinsic::LinkError, &message)
            };
            resolved.push(match &import.ty {
                WasmExternType::Func(ty) => {
                    if !ctx.is_callable(&payload) {
                        return Err(link_error(self, ctx, "function import requires a callable"));
                    }
                    match self.function_handle(&payload) {
                        Some(func) => WasmExtern::Func(func),
                        None => {
                            let id = {
                                let mut callables = self.imports.borrow_mut();
                                callables.push(payload.clone());
                                callables.len() as u32 - 1
                            };
                            WasmExtern::Func(self.engine().NewHostFunc(ty, id))
                        }
                    }
                }
                WasmExternType::Memory { .. } if by_handle => {
                    WasmExtern::Memory(MemoryHandle(handle(&payload)))
                }
                WasmExternType::Table { .. } if by_handle => {
                    WasmExtern::Table(TableHandle(handle(&payload)))
                }
                WasmExternType::Global { .. } if by_handle => {
                    WasmExtern::Global(GlobalHandle(handle(&payload)))
                }
                WasmExternType::Global { content, mutable } => {
                    if *mutable {
                        return Err(link_error(
                            self,
                            ctx,
                            "imported mutable global must be a WebAssembly.Global object",
                        ));
                    }
                    let value = self.to_wasm(ctx, &payload, *content)?;
                    match self.engine().NewGlobal(*content, false, value) {
                        Ok(global) => WasmExtern::Global(global),
                        Err(message) => return Err(link_error(self, ctx, &message)),
                    }
                }
                WasmExternType::Memory { .. } => {
                    return Err(link_error(
                        self,
                        ctx,
                        "memory import must be a WebAssembly.Memory object",
                    ))
                }
                WasmExternType::Table { .. } => {
                    return Err(link_error(self, ctx, "table import requires a WebAssembly.Table"))
                }
            });
        }
        let result = self.engine().Instantiate(module, &resolved);
        self.refresh_buffers(ctx);
        match result {
            Ok(instance) => Ok(Value::Int(instance.0 as i32)),
            Err(InstantiateError::Link(message)) => {
                Err(self.error(ctx, Intrinsic::LinkError, &format!("{api}: {message}")))
            }
            Err(InstantiateError::Call(error)) => Err(self.call_error(ctx, error)),
        }
    }

    fn reference_or_default(
        &self,
        ctx: &mut Context,
        has_value: &Value,
        value: &Value,
        ty: WasmValType,
    ) -> JsResult<WasmValue> {
        if has_value.to_boolean() {
            self.to_wasm(ctx, value, ty)
        } else {
            Ok(self.default_value(ty))
        }
    }
}

impl WasmHostImports for WasmRealm {
    /// The wasm-to-js wrapper: ToJSValue on each argument, Call(callable,
    /// undefined, args), then ToWebAssemblyValue on the result (or each
    /// element of IterableToList(result) for several results), JS API
    /// "run a host function".
    fn CallImport(
        &self,
        import: u32,
        args: &[WasmValue],
        results: &[WasmValType],
    ) -> Result<Vec<WasmValue>, WasmHostAbort> {
        let Some(mut ctx) = self.context.Upgrade() else {
            return Err(WasmHostAbort);
        };
        self.refresh_buffers(&mut ctx);
        match self.call_import(&mut ctx, import, args, results) {
            Ok(values) => Ok(values),
            Err(exception) => {
                *self.pending.borrow_mut() = Some(exception);
                Err(WasmHostAbort)
            }
        }
    }
}

impl WasmRealm {
    fn call_import(
        &self,
        ctx: &mut Context,
        import: u32,
        args: &[WasmValue],
        results: &[WasmValType],
    ) -> JsResult<Vec<WasmValue>> {
        let callable = self
            .imports
            .borrow()
            .get(import as usize)
            .cloned()
            .unwrap_or(Value::Undefined);
        // The wasm-to-js wrapper of a v128 signature throws without calling
        // (V8 compiles kJSFunctionTypeMismatch wrappers for such imports).
        if args.iter().any(|value| matches!(value, WasmValue::V128))
            || results.contains(&WasmValType::V128)
        {
            return Err(ctx.type_error(TYPE_INCOMPATIBLE));
        }
        let mut js_args = Vec::with_capacity(args.len());
        for arg in args {
            js_args.push(self.to_js(ctx, arg)?);
        }
        let returned = ctx.call(callable, Value::Undefined, &js_args)?;
        match results {
            [] => Ok(Vec::new()),
            [ty] => Ok(vec![self.to_wasm(ctx, &returned, *ty)?]),
            types => {
                let to_list = self.intrinsic(Intrinsic::ToList).unwrap_or(Value::Undefined);
                let list = ctx.call(to_list, Value::Undefined, &[returned])?;
                let length_key = PropKey::from_string(&ctx.intern("length"));
                let length = ctx.get_property(&list, &length_key)?;
                if length.as_f64() != Some(types.len() as f64) {
                    return Err(ctx.type_error("multi-return length mismatch"));
                }
                let mut values = Vec::with_capacity(types.len());
                for (index, ty) in types.iter().enumerate() {
                    let item = element(ctx, &list, index as u32)?;
                    values.push(self.to_wasm(ctx, &item, *ty)?);
                }
                Ok(values)
            }
        }
    }
}

/// An exported WebAssembly function (JS API "call an Exported Function";
/// V8's js-to-wasm wrapper).
struct ExportedFunction {
    realm: Rc<WasmRealm>,
    func: FuncHandle,
}

impl HostCallable for ExportedFunction {
    fn call(
        &self,
        ctx: &mut Context,
        _this: &Value,
        args: &[Value],
        _data: &[Value],
        new_target: &Value,
    ) -> JsResult<Value> {
        if !matches!(new_target, Value::Undefined) {
            return Err(ctx.type_error("WebAssembly function is not a constructor"));
        }
        let realm = &self.realm;
        let ty = realm
            .engine()
            .FuncType(self.func)
            .ok_or_else(|| ctx.type_error("invalid WebAssembly function"))?;
        // The js-to-wasm wrapper of a signature with v128 throws before
        // the call (wasm::IsJSCompatibleSignature; SIMD values have no JS
        // representation).
        if ty.params.iter().chain(ty.results.iter()).any(|t| *t == WasmValType::V128) {
            return Err(ctx.type_error(TYPE_INCOMPATIBLE));
        }
        let mut values = Vec::with_capacity(ty.params.len());
        for (index, param) in ty.params.iter().enumerate() {
            let arg = args.get(index).cloned().unwrap_or(Value::Undefined);
            values.push(realm.to_wasm(ctx, &arg, *param)?);
        }
        let result = realm.engine().CallFunc(self.func, &values);
        realm.refresh_buffers(ctx);
        match result {
            Ok(results) => match results.as_slice() {
                [] => Ok(Value::Undefined),
                [single] => realm.to_js(ctx, single),
                several => {
                    let mut out = Vec::with_capacity(several.len());
                    for value in several {
                        out.push(realm.to_js(ctx, value)?);
                    }
                    array(ctx, out)
                }
            },
            Err(error) => Err(realm.call_error(ctx, error)),
        }
    }
}

impl HostCallable for Service {
    fn call(
        &self,
        ctx: &mut Context,
        _this: &Value,
        args: &[Value],
        _data: &[Value],
        _new_target: &Value,
    ) -> JsResult<Value> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        let realm = &self.realm;
        if let Op::SetIntrinsics = self.op {
            *realm.intrinsics.borrow_mut() = (0..4).map(arg).collect();
            return Ok(Value::Undefined);
        }
        let engine = realm.engine();
        match self.op {
            Op::SetIntrinsics => Ok(Value::Undefined),
            Op::Validate => {
                let bytes = bytes(ctx, &arg(0))?;
                Ok(Value::Bool(engine.Validate(&bytes).is_ok()))
            }
            Op::Compile => {
                let bytes = bytes(ctx, &arg(0))?;
                Ok(match engine.Compile(&bytes) {
                    Ok(module) => Value::Int(module.0 as i32),
                    Err(message) => string(ctx, &message),
                })
            }
            Op::Imports => {
                let mut out = Vec::new();
                for import in engine.ModuleImports(ModuleHandle(handle(&arg(0)))) {
                    let (ty, mutable) = match &import.ty {
                        WasmExternType::Global { content, mutable } => {
                            (string(ctx, content.Name()), Value::Bool(*mutable))
                        }
                        _ => (Value::Undefined, Value::Bool(false)),
                    };
                    let entry = vec![
                        string(ctx, &import.module),
                        string(ctx, &import.name),
                        string(ctx, import.ty.Kind()),
                        ty,
                        mutable,
                    ];
                    out.push(array(ctx, entry)?);
                }
                array(ctx, out)
            }
            Op::Exports => {
                let mut out = Vec::new();
                for export in engine.ModuleExports(ModuleHandle(handle(&arg(0)))) {
                    let entry = vec![string(ctx, &export.name), string(ctx, export.ty.Kind())];
                    out.push(array(ctx, entry)?);
                }
                array(ctx, out)
            }
            Op::CustomSections => {
                let name = ctx.to_rust_string(&arg(1))?;
                let mut out = Vec::new();
                for section in engine.CustomSections(ModuleHandle(handle(&arg(0))), &name) {
                    out.push(ctx.new_array_buffer_copy(&section)?);
                }
                array(ctx, out)
            }
            Op::Instantiate => {
                let api = ctx.to_rust_string(&arg(2))?;
                realm.instantiate(ctx, ModuleHandle(handle(&arg(0))), &arg(1), &api)
            }
            Op::InstanceExports => {
                let mut out = Vec::new();
                for (name, value) in engine.InstanceExports(wasm_engine::InstanceHandle(handle(&arg(0)))) {
                    let (kind, value) = match value {
                        WasmExtern::Func(func) => {
                            ("function", Value::Object(realm.function_object(ctx, func)?))
                        }
                        WasmExtern::Table(table) => ("table", Value::Int(table.0 as i32)),
                        WasmExtern::Memory(memory) => ("memory", Value::Int(memory.0 as i32)),
                        WasmExtern::Global(global) => ("global", Value::Int(global.0 as i32)),
                    };
                    let entry = vec![string(ctx, &name), string(ctx, kind), value];
                    out.push(array(ctx, entry)?);
                }
                array(ctx, out)
            }
            Op::MemoryNew => {
                let initial = address(ctx, &arg(0))?;
                let maximum = match arg(1) {
                    Value::Undefined => None,
                    value => Some(address(ctx, &value)?),
                };
                let memory64 = arg(2).to_boolean();
                match engine.NewMemory(initial, maximum, memory64) {
                    Ok(memory) => Ok(Value::Int(memory.0 as i32)),
                    Err(_) => Err(ctx.range_error("WebAssembly.Memory(): could not allocate memory")),
                }
            }
            Op::MemoryBuffer => realm.memory_buffer(ctx, MemoryHandle(handle(&arg(0)))),
            Op::MemoryIs64 => engine
                .MemoryIs64(MemoryHandle(handle(&arg(0))))
                .map(Value::Bool)
                .ok_or_else(|| ctx.type_error("invalid WebAssembly.Memory")),
            Op::MemoryGrow => {
                let memory = MemoryHandle(handle(&arg(0)));
                let delta = address(ctx, &arg(1))?;
                let memory64 = engine.MemoryIs64(memory).unwrap_or(false);
                match engine.MemoryGrow(memory, delta) {
                    Ok(previous) => {
                        // "refresh the memory buffer" also for delta 0.
                        realm.detach_buffer(ctx, memory);
                        address_value(ctx, previous, memory64)
                    }
                    Err(_) => {
                        Err(ctx.range_error("WebAssembly.Memory.grow(): Maximum memory size exceeded"))
                    }
                }
            }
            Op::TableNew => {
                let ty = value_type(ctx, &arg(0))?;
                let initial = address(ctx, &arg(1))?;
                let maximum = match arg(2) {
                    Value::Undefined => None,
                    value => Some(address(ctx, &value)?),
                };
                let init = realm.reference_or_default(ctx, &arg(3), &arg(4), ty)?;
                let table64 = arg(5).to_boolean();
                match engine.NewTable(ty, initial, maximum, table64, init) {
                    Ok(table) => Ok(Value::Int(table.0 as i32)),
                    Err(_) => Err(ctx.range_error("WebAssembly.Table(): could not allocate table")),
                }
            }
            Op::TableIs64 => engine
                .TableIs64(TableHandle(handle(&arg(0))))
                .map(Value::Bool)
                .ok_or_else(|| ctx.type_error("invalid WebAssembly.Table")),
            Op::TableLength => {
                let table = TableHandle(handle(&arg(0)));
                let (_, length, _) = engine
                    .TableType(table)
                    .ok_or_else(|| ctx.type_error("invalid WebAssembly.Table"))?;
                address_value(ctx, length, engine.TableIs64(table).unwrap_or(false))
            }
            Op::TableGet => {
                let table = TableHandle(handle(&arg(0)));
                let index = address(ctx, &arg(1))?;
                match engine.TableGet(table, index) {
                    Some(value) => realm.to_js(ctx, &value),
                    None => Err(table_range_error(ctx, engine, table, "get", index)),
                }
            }
            Op::TableSet => {
                let table = TableHandle(handle(&arg(0)));
                let index = address(ctx, &arg(1))?;
                let (ty, length, _) = engine
                    .TableType(table)
                    .ok_or_else(|| ctx.type_error("invalid WebAssembly.Table"))?;
                if index >= length {
                    return Err(table_range_error(ctx, engine, table, "set", index));
                }
                let value = realm.reference_or_default(ctx, &arg(2), &arg(3), ty)?;
                engine
                    .TableSet(table, index, value)
                    .map_err(|message| ctx.range_error(&message))?;
                Ok(Value::Undefined)
            }
            Op::TableGrow => {
                let table = TableHandle(handle(&arg(0)));
                let delta = address(ctx, &arg(1))?;
                let (ty, _, _) = engine
                    .TableType(table)
                    .ok_or_else(|| ctx.type_error("invalid WebAssembly.Table"))?;
                let init = realm.reference_or_default(ctx, &arg(2), &arg(3), ty)?;
                let table64 = engine.TableIs64(table).unwrap_or(false);
                match engine.TableGrow(table, delta, init) {
                    Ok(previous) => address_value(ctx, previous, table64),
                    Err(_) => Err(ctx.range_error(&format!(
                        "WebAssembly.Table.grow(): failed to grow table by {delta}"
                    ))),
                }
            }
            Op::GlobalNew => {
                let ty = value_type(ctx, &arg(0))?;
                let mutable = arg(1).to_boolean();
                let value = realm.reference_or_default(ctx, &arg(2), &arg(3), ty)?;
                match engine.NewGlobal(ty, mutable, value) {
                    Ok(global) => Ok(Value::Int(global.0 as i32)),
                    Err(message) => Err(ctx.type_error(&message)),
                }
            }
            Op::GlobalGet => {
                let value = engine
                    .GlobalGet(GlobalHandle(handle(&arg(0))))
                    .ok_or_else(|| ctx.type_error("invalid WebAssembly.Global"))?;
                realm.to_js(ctx, &value)
            }
            Op::GlobalSet => {
                let global = GlobalHandle(handle(&arg(0)));
                let (ty, mutable) = engine
                    .GlobalType(global)
                    .ok_or_else(|| ctx.type_error("invalid WebAssembly.Global"))?;
                if !mutable {
                    return Err(ctx.type_error("Can't set the value of an immutable global."));
                }
                let value = realm.to_wasm(ctx, &arg(1), ty)?;
                engine
                    .GlobalSet(global, value)
                    .map_err(|message| ctx.type_error(&message))?;
                Ok(Value::Undefined)
            }
        }
    }
}

/// The bytes of the Uint8Array `wasm.js` passes for a BufferSource (the
/// JS API copies them when the call starts).
fn bytes(ctx: &mut Context, value: &Value) -> JsResult<Vec<u8>> {
    ctx.read_typed_array(value)
        .ok_or_else(|| ctx.type_error("Argument 0 must be a buffer source"))
}

/// wasm-js.cc WebAssemblyTableGetImpl / SetImpl's out-of-range message.
fn table_range_error(
    ctx: &mut Context,
    engine: &dyn WasmEngine,
    table: TableHandle,
    method: &str,
    index: u64,
) -> Value {
    let (ty, length, _) = engine
        .TableType(table)
        .unwrap_or((WasmValType::FuncRef, 0, None));
    let kind = if ty == WasmValType::ExternRef { "externref" } else { "funcref" };
    ctx.range_error(&format!(
        "WebAssembly.Table.{method}(): invalid address {index} in {kind} table of size {length}"
    ))
}
