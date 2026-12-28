//! Blink modules/crypto Crypto (crypto.cc:30-95; crypto.idl) as the
//! Window's `crypto` (window_or_worker_global_scope_crypto.idl, GlobalCrypto:
//! one Crypto per global, [SameObject]).
//!
//! `randomUUID` and `getRandomValues` are the generated `CryptoImpl`
//! members. getRandomValues is a [ViewReference] operation: the caller's
//! view crosses as itself, and the native reads its type and length and
//! fills it in place through the realm runtime (crypto.cc:50-74).
//! `subtle` (SubtleCrypto, [SecureContext]) is installed by the Window bootstrap
//! (`webapi_bindings::web_crypto`) over the realm global's `__webcrypto`
//! native when the profile supplies a provider.

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptHostRuntime};
use webapi_bindings::webcrypto::{self, CryptoProvider};
use webapi_bindings::idl::{DOMString, IDLBufferView, IDLException, IDLOperation, IDLResult};

/// The Window's Crypto (GlobalCrypto::crypto creates it once). It holds no
/// state of its own; a member call lends the realm runtime when it runs in
/// a script invocation (getRandomValues writes into the caller's view).
pub struct Crypto<'a> {
    pub provider: Option<&'a dyn CryptoProvider>,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
}

/// crypto.cc:36-48 IsIntegerArray over the view's type name, then the
/// 65536-byte quota (crypto.cc:56-71).
pub fn CheckRandomValuesView(type_name: &str, byte_length: usize) -> IDLResult<()> {
    let integer = matches!(
        type_name,
        "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
            | "Uint32Array"
            | "BigInt64Array"
            | "BigUint64Array"
    );
    if !integer {
        return Err(IDLException::DOMException {
            name: "TypeMismatchError".into(),
            message: format!(
                "The provided ArrayBufferView is of type '{type_name}', which is not an integer array type."
            ),
        });
    }
    if byte_length > 65536 {
        return Err(IDLException::DOMException {
            name: "QuotaExceededError".into(),
            message: format!(
                "The ArrayBufferView's byte length ({byte_length}) exceeds the number of bytes of entropy available via this API (65536)."
            ),
        });
    }
    Ok(())
}

/// crypto::RandBytes over the view's bytes (crypto.cc:72).
fn FillRandomValues(provider: Option<&dyn CryptoProvider>, bytes: &mut [u8]) -> IDLResult<()> {
    webcrypto::fill_random(provider, bytes).map_err(|error| IDLException::DOMException {
        name: error.error.Name().into(),
        message: error.message,
    })
}

/// WTF CreateCanonicalUuidString (wtf/uuid.cc): a version 4, variant 1
/// UUID in lowercase canonical form.
fn CreateCanonicalUuidString(provider: Option<&dyn CryptoProvider>) -> IDLResult<String> {
    let mut bytes = [0u8; 16];
    FillRandomValues(provider, &mut bytes)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

// cpp: third_party/blink/renderer/modules/crypto/crypto.cc
impl crate::idl::CryptoImpl for Crypto<'_> {
    /// crypto.cc:50-74 Crypto::getRandomValues: an integer typed array of at
    /// most 65536 bytes is filled with random bytes and returned. The
    /// bootstrap checked it is an ArrayBufferView; any view the runtime does
    /// not report as a typed array is a DataView (DOMDataView::TypeName).
    fn getRandomValues(&mut self, array: IDLBufferView) -> IDLResult<IDLBufferView> {
        let Some(runtime) = self.runtime.as_deref_mut() else {
            return Err(IDLException::TypeError(
                "getRandomValues requires a script invocation".into(),
            ));
        };
        let (type_name, byte_length) = runtime.TypedArrayInfo(&array.0).unwrap_or(("DataView", 0));
        CheckRandomValuesView(type_name, byte_length)?;
        let mut bytes = vec![0u8; byte_length];
        FillRandomValues(self.provider, &mut bytes)?;
        if !runtime.WriteTypedArray(&array.0, &bytes) {
            return Err(IDLException::TypeError("The ArrayBufferView is detached.".into()));
        }
        Ok(array)
    }
    /// crypto.cc:77-79 Crypto::randomUUID.
    fn randomUUID(&mut self) -> IDLResult<DOMString> {
        CreateCanonicalUuidString(self.provider).map(DOMString::Text)
    }
}

/// Dispatch one generated Crypto member to the Window's Crypto.
pub fn DispatchCrypto(
    crypto: &mut Crypto<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchCrypto(crypto, operation, member, arguments)
}
