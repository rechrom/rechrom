//! Blink modules/crypto Crypto (crypto.cc:30-95; crypto.idl) as the
//! Window's `crypto` (window_or_worker_global_scope_crypto.idl, GlobalCrypto:
//! one Crypto per global, [SameObject]).
//!
//! `randomUUID` is the generated `CryptoImpl` member. `getRandomValues`
//! fills the caller's ArrayBufferView in place and returns that same view;
//! the generated buffer-source wire copies the view's bytes, so the member
//! cannot cross it. [`CheckRandomValuesView`] and [`FillRandomValues`] are
//! the native halves the facade's host member uses over the realm's typed
//! array (crypto.cc:50-74); `subtle` (SubtleCrypto) is not exposed.

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// The Window's Crypto (GlobalCrypto::crypto creates it once).
#[derive(Default)]
pub struct Crypto;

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
pub fn FillRandomValues(bytes: &mut [u8]) -> IDLResult<()> {
    getrandom::fill(bytes).map_err(|error| IDLException::DOMException {
        name: "OperationError".into(),
        message: error.to_string(),
    })
}

/// WTF CreateCanonicalUuidString (wtf/uuid.cc): a version 4, variant 1
/// UUID in lowercase canonical form.
pub fn CreateCanonicalUuidString() -> IDLResult<String> {
    let mut bytes = [0u8; 16];
    FillRandomValues(&mut bytes)?;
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
impl crate::idl::CryptoImpl for Crypto {
    /// crypto.cc:77-79 Crypto::randomUUID.
    fn randomUUID(&mut self) -> IDLResult<DOMString> {
        CreateCanonicalUuidString().map(DOMString::Text)
    }
}

/// Dispatch one generated Crypto member to the Window's Crypto. `None`
/// when Crypto binds no such member natively (getRandomValues stays the
/// facade's host member).
pub fn DispatchCrypto(
    crypto: &mut Crypto,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[javascript::javascript_runtime::HostValue],
) -> Option<javascript::javascript_runtime::HostResult> {
    crate::idl::DispatchCrypto(crypto, operation, member, arguments)
}
