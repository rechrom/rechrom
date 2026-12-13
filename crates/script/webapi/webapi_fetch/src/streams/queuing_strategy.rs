//! CountQueuingStrategy and ByteLengthQueuingStrategy (Blink core/streams/
//! count_queuing_strategy.cc and byte_length_queuing_strategy.cc at
//! 6c1d401f) behind their generated traits (idl/count_queuing_strategy.idl,
//! idl/byte_length_queuing_strategy.idl, idl/queuing_strategy_init.idl).
//!
//! Each strategy keeps its highWaterMark; `size` is the realm's one size
//! function per strategy class (GetCachedSizeFunction caches it on the
//! global), a native function created in the realm the first time a
//! strategy of that class is constructed.

use crate::idl::{ByteLengthQueuingStrategyImpl, CountQueuingStrategyImpl, QueuingStrategyInit};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptNativeFunction,
};
use std::{any::Any, cell::RefCell, rc::Rc};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Count,
    ByteLength,
}

/// A CountQueuingStrategy or ByteLengthQueuingStrategy (their
/// `high_water_mark_`).
pub struct QueuingStrategy {
    kind: Kind,
    high_water_mark: f64,
}

impl ScriptNativeObject for QueuingStrategy {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        match self.kind {
            Kind::Count => "CountQueuingStrategy",
            Kind::ByteLength => "ByteLengthQueuingStrategy",
        }
    }
}

/// CountQueuingStrategySizeFunction::CallRaw (count_queuing_strategy.cc:
/// 40-46): 1.
struct CountQueuingStrategySizeFunction;

impl JavaScriptNativeFunction for CountQueuingStrategySizeFunction {
    fn Call(
        &self,
        _runtime: &mut dyn JavaScriptHostRuntime,
        _receiver: &HostValue,
        _arguments: &[HostValue],
    ) -> HostResult {
        HostResult {
            value: HostValue::Number(1.0),
            ..Default::default()
        }
    }
}

/// ByteLengthQueuingStrategySizeFunction::CallRaw
/// (byte_length_queuing_strategy.cc:42-76): ? GetV(chunk, "byteLength").
struct ByteLengthQueuingStrategySizeFunction;

impl JavaScriptNativeFunction for ByteLengthQueuingStrategySizeFunction {
    fn Call(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        _receiver: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult {
        let chunk = arguments.first().cloned().unwrap_or_default();
        // 2. Let O be ? ToObject(V) (a TypeError for undefined and null).
        if runtime.IsUndefined(&chunk) || runtime.IsNull(&chunk) {
            return runtime.NewTypeError(
                &"Cannot convert undefined or null to object".encode_utf16().collect::<Vec<_>>(),
            );
        }
        // 3. Return ? O.[[Get]](P, V).
        runtime.GetProperty(&chunk, "byteLength")
    }
}

/// The realm's cached size functions (V8PrivateProperty
/// kCountQueuingStrategySizeFunction / kByteLengthQueuingStrategySizeFunction
/// on the global).
#[derive(Default)]
pub struct QueuingStrategyState {
    count_size: RefCell<Option<JavaScriptFunction>>,
    byte_length_size: RefCell<Option<JavaScriptFunction>>,
}

impl QueuingStrategyState {
    fn Cache(&self, kind: Kind) -> &RefCell<Option<JavaScriptFunction>> {
        match kind {
            Kind::Count => &self.count_size,
            Kind::ByteLength => &self.byte_length_size,
        }
    }
}

/// Whether `interface` is one of the queuing strategies.
pub fn IsQueuingStrategy(interface: &str) -> bool {
    matches!(interface, "CountQueuingStrategy" | "ByteLengthQueuingStrategy")
}

/// The receiver of one generated queuing strategy member: wrapper
/// `receiver` of the Window's store (0 for the constructor), with the
/// call's realm runtime (the size function is created there).
pub struct QueuingStrategyBinding<'a> {
    pub state: &'a QueuingStrategyState,
    pub store: &'a dyn FetchBindingsHost,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub receiver: u64,
}

impl QueuingStrategyBinding<'_> {
    fn Native(&self, kind: Kind) -> IDLResult<Rc<QueuingStrategy>> {
        NativeFromValue::<QueuingStrategy>(
            self.store,
            &HostValue::Object(HostObjectRef { id: self.receiver }),
        )
        .filter(|strategy| strategy.kind == kind)
        .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }

    /// CountQueuingStrategy::Create / ByteLengthQueuingStrategy::Create, and
    /// the realm's size function of `kind` (GetCachedSizeFunction's
    /// CreateFunction) when this realm has none yet.
    fn Construct(&mut self, kind: Kind, init: QueuingStrategyInit) -> IDLResult<HostObjectRef> {
        if self.state.Cache(kind).borrow().is_none() {
            let callback: Rc<dyn JavaScriptNativeFunction> = match kind {
                Kind::Count => Rc::new(CountQueuingStrategySizeFunction),
                Kind::ByteLength => Rc::new(ByteLengthQueuingStrategySizeFunction),
            };
            let created = self.runtime.CreateNativeFunction(callback);
            if created.thrown.is_some() || created.exception.is_some() {
                return Err(IDLException::Script(ScriptException {
                    thrown: created.thrown,
                    exception: created.exception,
                }));
            }
            let HostValue::JavaScriptFunction(function) = created.value else {
                return Err(IDLException::TypeError("The size function could not be created".into()));
            };
            *self.state.Cache(kind).borrow_mut() = Some(function);
        }
        let strategy = Rc::new(QueuingStrategy {
            kind,
            high_water_mark: init.highWaterMark,
        });
        let id = self.store.EnsureObject(strategy);
        Ok(HostObjectRef { id })
    }

    /// CountQueuingStrategy::size / ByteLengthQueuingStrategy::size: the
    /// realm's cached size function.
    fn Size(&self, kind: Kind) -> IDLResult<HostValue> {
        self.Native(kind)?;
        self.state
            .Cache(kind)
            .borrow()
            .clone()
            .map(HostValue::JavaScriptFunction)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
}

// cpp: third_party/blink/renderer/core/streams/count_queuing_strategy.cc
impl CountQueuingStrategyImpl for QueuingStrategyBinding<'_> {
    fn Constructor(&mut self, init: QueuingStrategyInit) -> IDLResult<HostObjectRef> {
        self.Construct(Kind::Count, init)
    }
    fn highWaterMark(&self) -> IDLResult<f64> {
        Ok(self.Native(Kind::Count)?.high_water_mark)
    }
    fn size(&self) -> IDLResult<HostValue> {
        self.Size(Kind::Count)
    }
}

// cpp: third_party/blink/renderer/core/streams/byte_length_queuing_strategy.cc
impl ByteLengthQueuingStrategyImpl for QueuingStrategyBinding<'_> {
    fn Constructor(&mut self, init: QueuingStrategyInit) -> IDLResult<HostObjectRef> {
        self.Construct(Kind::ByteLength, init)
    }
    fn highWaterMark(&self) -> IDLResult<f64> {
        Ok(self.Native(Kind::ByteLength)?.high_water_mark)
    }
    fn size(&self) -> IDLResult<HostValue> {
        self.Size(Kind::ByteLength)
    }
}

/// Dispatch `member` of CountQueuingStrategy / ByteLengthQueuingStrategy on
/// wrapper `binding.receiver`. `None` when the interface binds no such
/// member for `operation`.
pub fn DispatchQueuingStrategy(
    binding: &mut QueuingStrategyBinding<'_>,
    interface: &str,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "CountQueuingStrategy" => {
            crate::idl::DispatchCountQueuingStrategy(binding, operation, member, arguments)
        }
        "ByteLengthQueuingStrategy" => {
            crate::idl::DispatchByteLengthQueuingStrategy(binding, operation, member, arguments)
        }
        _ => None,
    }
}
