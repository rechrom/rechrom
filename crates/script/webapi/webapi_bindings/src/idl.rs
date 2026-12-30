//! Runtime support for the WebIDL code that `webidl_codegen` generates into
//! each area crate's OUT_DIR (Blink bindings/core/v8 native_value_traits.h,
//! idl_types.h, exception_state.h, and platform/bindings/
//! v8_interface_bridge / wrapper_type_info for the registration table).
//!
//! The bootstrap wrapper on the JavaScript side runs the ECMAScript half of
//! each Web IDL conversion (ToString / ToNumber with author hooks, receiver
//! brand checks) before it crosses the host boundary; the generated dispatch
//! converts the resulting primitive `HostValue`s into IDL Rust values with
//! the integer, floating-point, string, nullable, sequence, enum and
//! dictionary rules below, calls the area's `<Interface>Impl`, and returns
//! the IDL result (or exception) as a `HostResult`.

pub mod convert;
pub mod reflection;
pub mod registry;

pub use convert::*;
pub use reflection::*;
pub use registry::*;

// The generated code names one runtime path; re-export the host vocabulary
// it converts to and from.
pub use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptNull,
    JavaScriptUndefined,
};

/// Which host protocol entry reached the dispatch (Blink's generated
/// AttributeGetCallback / AttributeSetCallback / OperationCallback /
/// ConstructorCallback).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IDLOperation {
    Get,
    Set,
    Call,
    Construct,
}

/// A typed callback either declines a member or raises an exception.
/// Keep the payload out of IDLResult's success path. In particular the
/// common NotImplemented fallback and successful calls need no exception allocation.
#[derive(Clone, Debug, PartialEq)]
pub enum IDLException {
    NotImplemented,
    Raised(Box<IDLExceptionData>),
}

/// Blink ExceptionState::ThrowTypeError / ThrowRangeError / ThrowDOMException.
#[derive(Clone, Debug, PartialEq)]
pub enum IDLExceptionData {
    TypeError(String),
    RangeError(String),
    DOMException { name: String, message: String },
    /// An exception script already threw while the implementation ran it
    /// (an author callback's exception), or a script value the
    /// implementation throws as is (AbortSignal::throwIfAborted's reason):
    /// Blink's ExceptionState rethrowing the V8 exception.
    Script(ScriptException),
}

/// The thrown script value or engine exception of `IDLException::Script`.
#[derive(Clone)]
pub struct ScriptException {
    pub thrown: Option<HostValue>,
    pub exception: Option<javascript::javascript_runtime::JavaScriptException>,
}

impl std::fmt::Debug for ScriptException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptException")
            .field("exception", &self.exception)
            .finish_non_exhaustive()
    }
}

/// Script exceptions carry engine values without identity comparison.
impl PartialEq for ScriptException {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl IDLException {
    #[cold]
    pub fn TypeError(message: String) -> Self {
        Self::Raised(Box::new(IDLExceptionData::TypeError(message)))
    }

    #[cold]
    pub fn RangeError(message: String) -> Self {
        Self::Raised(Box::new(IDLExceptionData::RangeError(message)))
    }

    #[cold]
    pub fn Script(error: ScriptException) -> Self {
        Self::Raised(Box::new(IDLExceptionData::Script(error)))
    }

    #[cold]
    pub fn DOM(name: &str, message: impl Into<String>) -> Self {
        Self::Raised(Box::new(IDLExceptionData::DOMException {
            name: name.into(),
            message: message.into(),
        }))
    }

    pub fn Data(&self) -> Option<&IDLExceptionData> {
        match self {
            Self::NotImplemented => None,
            Self::Raised(data) => Some(data),
        }
    }

    pub fn IntoData(self) -> Option<IDLExceptionData> {
        match self {
            Self::NotImplemented => None,
            Self::Raised(data) => Some(*data),
        }
    }

    pub fn AsDOM(&self) -> Option<(&str, &str)> {
        match self.Data()? {
            IDLExceptionData::DOMException { name, message } => Some((name, message)),
            _ => None,
        }
    }

    /// Promise rejection preserves the original value, including its identity.
    pub fn IntoThrown(mut self) -> IDLResult<HostValue> {
        let Self::Raised(data) = &mut self else { return Err(self) };
        let IDLExceptionData::Script(error) = data.as_mut() else { return Err(self) };
        error.thrown.take().ok_or(self)
    }

    pub fn IntoHostResult(self) -> HostResult {
        use javascript::javascript_runtime::JavaScriptExceptionKind;
        let Some(data) = self.IntoData() else {
            return crate::host_result::unhandled();
        };
        match data {
            IDLExceptionData::TypeError(message) => {
                HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
            }
            IDLExceptionData::RangeError(message) => {
                HostResult::Failure(JavaScriptExceptionKind::kRangeError, message)
            }
            // The bootstrap wrapper rethrows the record as a DOMException.
            IDLExceptionData::DOMException { name, message } => {
                crate::dom_exception::DOMExceptionRecord(&name, &message)
            }
            IDLExceptionData::Script(ScriptException { thrown, exception }) => HostResult {
                thrown,
                exception,
                ..Default::default()
            },
        }
    }
}

pub type IDLResult<T> = Result<T, IDLException>;

/// An implementation that forwards to a native helper still answering with
/// a host result: its value, or its TypeError / RangeError / DOMException
/// record as the IDL exception.
pub fn FromHostResult(result: HostResult) -> IDLResult<HostValue> {
    use javascript::javascript_runtime::JavaScriptExceptionKind;
    if !result.handled {
        return Err(IDLException::NotImplemented);
    }
    if result.thrown.is_some() {
        return Err(IDLException::Script(ScriptException {
            thrown: result.thrown,
            exception: result.exception,
        }));
    }
    if let Some(exception) = result.exception {
        return Err(match exception.kind {
            JavaScriptExceptionKind::kRangeError => IDLException::RangeError(exception.message),
            JavaScriptExceptionKind::kTypeError => IDLException::TypeError(exception.message),
            _ => IDLException::Script(ScriptException {
                thrown: None,
                exception: Some(exception),
            }),
        });
    }
    if let HostValue::Record(fields) = &result.value {
        let field = |name: &str| {
            fields.iter().find(|(key, _)| key == name).and_then(|(_, value)| match value {
                HostValue::String(text) => Some(text.clone()),
                _ => None,
            })
        };
        if let Some(name) = field("exceptionName") {
            return Err(IDLException::DOM(&name, field("message").unwrap_or_default()));
        }
    }
    Ok(result.value)
}

/// Keep conversion errors and implementation errors in the same result
/// until the dispatch boundary. Only implementation errors are subject to
/// the member's [RaisesException] check.
#[inline(never)]
pub fn ReturnValue<T: IntoIDLValue>(result: IDLResult<T>, raises: bool) -> IDLResult<HostValue> {
    if let Err(error) = &result {
        // Conversions inside an implementation can still throw TypeErrors.
        debug_assert!(
            raises || error.AsDOM().is_none(),
            "a member without [RaisesException] threw {error:?}"
        );
    }
    result.map(IntoIDLValue::IntoIDLValue)
}

/// Materialize the host protocol result once, outside typed member callbacks.
#[inline(never)]
pub fn CompleteDispatch(result: IDLResult<HostValue>) -> HostResult {
    match result {
        Ok(value) => crate::host_result::value(value),
        Err(error) => error.IntoHostResult(),
    }
}

/// Finish a typed implementation directly when no generated dispatch follows.
pub fn Finish<T: IntoIDLValue>(result: IDLResult<T>, raises: bool) -> HostResult {
    CompleteDispatch(ReturnValue(result, raises))
}

/// A required, single-slot argument after the operation's arity check.
/// Optional arguments, variadics and multi-slot wires have distinct rules.
#[inline(never)]
pub fn ReadArgument<T: FromIDLValue>(
    arguments: &[HostValue],
    offset: usize,
    context: &IDLContext,
) -> IDLResult<T> {
    T::FromIDLValue(
        arguments.get(offset).unwrap_or(&HostValue::Undefined(JavaScriptUndefined)),
        context,
    )
}

/// A plain optional argument without a default treats undefined as absent.
#[inline(never)]
pub fn ReadOptionalArgument<T: FromIDLValue>(
    arguments: &[HostValue],
    offset: usize,
    context: &IDLContext,
) -> IDLResult<Option<T>> {
    if IsMissing(arguments, offset) {
        Ok(None)
    } else {
        T::FromIDLValue(&arguments[offset], context).map(Some)
    }
}

/// Where a conversion runs, for Blink's exception messages
/// ("Failed to execute 'substringData' on 'CharacterData': ...").
#[derive(Clone, Copy, Debug)]
pub struct IDLContext {
    pub interface: &'static str,
    pub member: &'static str,
    pub operation: IDLOperation,
    /// 1-based argument index for operations; 0 for attribute values.
    pub argument: usize,
    /// The IDL type name, for "is not of type 'X'".
    pub type_name: &'static str,
}

impl IDLContext {
    pub fn Prefix(&self) -> String {
        match self.operation {
            IDLOperation::Get => format!(
                "Failed to read the '{}' property from '{}'",
                self.member, self.interface
            ),
            IDLOperation::Set => format!(
                "Failed to set the '{}' property on '{}'",
                self.member, self.interface
            ),
            IDLOperation::Call => format!(
                "Failed to execute '{}' on '{}'",
                self.member, self.interface
            ),
            IDLOperation::Construct => {
                format!("Failed to construct '{}'", self.interface)
            }
        }
    }

    pub fn TypeError(&self, detail: &str) -> IDLException {
        IDLException::TypeError(format!("{}: {detail}", self.Prefix()))
    }

    pub fn NotOfType(&self) -> IDLException {
        if self.argument == 0 {
            self.TypeError(&format!(
                "The provided value is not of type '{}'.",
                self.type_name
            ))
        } else {
            self.TypeError(&format!(
                "parameter {} is not of type '{}'.",
                self.argument, self.type_name
            ))
        }
    }
}

/// Blink's "N argument(s) required, but only M present." check.
#[inline(never)]
pub fn CheckArity(
    arguments: &[HostValue],
    required: usize,
    context: &IDLContext,
) -> IDLResult<()> {
    if arguments.len() >= required {
        return Ok(());
    }
    Err(context.TypeError(&format!(
        "{required} argument{} required, but only {} present.",
        if required == 1 { "" } else { "s" },
        arguments.len()
    )))
}

/// An optional argument is "not passed" when missing or undefined.
pub fn IsMissing(arguments: &[HostValue], index: usize) -> bool {
    matches!(arguments.get(index), None | Some(HostValue::Undefined(_)))
}

pub fn IsNullish(value: &HostValue) -> bool {
    matches!(value, HostValue::Null(_) | HostValue::Undefined(_))
}
