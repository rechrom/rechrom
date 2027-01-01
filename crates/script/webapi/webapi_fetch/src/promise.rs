//! Promise-returning members of this area (Blob.text / arrayBuffer, the
//! Body mixin): Blink's ScriptPromiseResolver
//! (platform/bindings/script_promise_resolver.h) over the realm runtime.
//!
//! The generator passes a `Promise<T>` result as the host value the
//! implementation returns. An implementation creates the promise in the
//! current realm and settles it in the call: these bodies and Blobs are
//! held in memory, so the bytes are complete when the member runs. Web IDL
//! (3.2.24 / 3.7.4 "Promise types") turns an exception of a
//! promise-returning operation into a rejected promise; the generated
//! dispatch would throw it, so these members reject instead
//! ([`Rejected`]).
//!
//! JSON parsing and serialization are V8's (`v8::JSON::Parse` /
//! `Stringify`, unhookable by author code); the runtime has no such entry,
//! so the facade lends them through [`ScriptJSON`].

use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
};
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

/// The realm's JSON entries (v8::JSON::Parse / v8::JSON::Stringify), which
/// the facade implements with the realm's intrinsic JSON functions.
pub trait ScriptJSON {
    /// JSON.parse of `text`: the value, or the thrown SyntaxError.
    fn ParseJSON(&self, runtime: &mut dyn JavaScriptHostRuntime, text: &str) -> HostResult;
    /// JSON.stringify of `value`: the string, `undefined` (an
    /// unserializable value such as a function) or the thrown exception.
    fn StringifyJSON(&self, runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue)
        -> HostResult;
}

/// The value of a runtime call, or the exception it threw.
pub fn Completed(result: HostResult) -> IDLResult<HostValue> {
    if result.thrown.is_some() || result.exception.is_some() {
        return Err(IDLException::Script(ScriptException {
            thrown: result.thrown,
            exception: result.exception,
        }));
    }
    Ok(result.value)
}

/// ScriptPromiseResolver::Resolve on a new resolver: a promise resolved
/// with `value` (Promise.resolve in the current realm; a `Bytes` value
/// becomes a new ArrayBuffer).
pub fn Resolved(runtime: &mut dyn JavaScriptHostRuntime, value: HostValue) -> IDLResult<HostValue> {
    Completed(runtime.PromiseResolve(&value))
}

/// BodyUint8ArrayConsumer (core/fetch/body.cc:141-150) and
/// BlobFileReaderClient (core/fileapi/blob.cc:119-125) resolve with a new
/// Uint8Array spanning the complete buffer, including a zero-length one.
pub fn ResolveBytes(runtime: &mut dyn JavaScriptHostRuntime, bytes: &[u8]) -> IDLResult<HostValue> {
    let array = Completed(runtime.CreateTypedArray("Uint8Array", bytes))?;
    Resolved(runtime, array)
}

/// ScriptPromiseResolver::Reject on a new resolver: a promise rejected
/// with `reason`.
pub fn RejectedWith(
    runtime: &mut dyn JavaScriptHostRuntime,
    reason: HostValue,
) -> IDLResult<HostValue> {
    let capability = runtime.NewPromiseCapability().map_err(|exception| {
        IDLException::Script(ScriptException {
            thrown: None,
            exception: Some(exception),
        })
    })?;
    Completed(runtime.CallValue(
        &HostValue::JavaScriptFunction(capability.reject.clone()),
        &HostValue::default(),
        &[reason],
    ))?;
    Ok(capability.promise)
}

/// A promise rejected with a new `kind` error (V8ThrowException::Create*).
pub fn Rejected(
    runtime: &mut dyn JavaScriptHostRuntime,
    kind: JavaScriptExceptionKind,
    message: &str,
) -> IDLResult<HostValue> {
    let reason = runtime.NewError(kind, message);
    RejectedWith(runtime, reason)
}

/// UTF-8 decode (Encoding Standard), as TextResourceDecoderOptions::
/// CreateUTF8Decode reads a body or a Blob as text: a leading BOM is
/// dropped and invalid sequences become U+FFFD.
pub fn UTF8Decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
