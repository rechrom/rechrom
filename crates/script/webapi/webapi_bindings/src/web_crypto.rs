//! The native half of Blink modules/crypto shared by the Window and the
//! dedicated worker: SubtleCrypto's operation as it crosses from the
//! bindings (`subtle_crypto.js`) to components/webcrypto (the `webcrypto`
//! value root) and back.
//!
//! The bootstrap's native (`__webcrypto` on the Window, `__workerWebCrypto`
//! in a worker) receives the completion callback and the operation's flat
//! (name, value) pairs. [`StartCryptoOperation`] dispatches to the profile's
//! provider (Blink SubtleCrypto -> WebCryptoImpl). The result lands in the
//! [`CryptoResultSlot`] and the owner's wake runs. The global's task
//! runner then settles the promise in a task, as CryptoResultImpl's
//! reply (PostTaskAndReply back onto the context's task runner) does:
//! [`PendingCryptoOperation::Settlement`] is the callback and its (ok, value)
//! arguments.

use std::sync::{Arc, Mutex};

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction};
use webcrypto::{KeyData, Outcome, Params, Status, Value};

/// The SubtleCrypto / CryptoKey bindings: an installer expression taking
/// (global, native, isSecureContext).
pub const SUBTLE_CRYPTO_SOURCE: &str = include_str!("subtle_crypto.js");

/// The wake of the thread whose task runner settles the operation (the
/// Page's document thread wake, a worker's task runner wake).
pub type CryptoWake = Arc<dyn Fn() + Send + Sync>;

type CryptoResult = Result<Outcome, Status>;

/// Where the provider leaves an operation's result.
#[derive(Clone, Default)]
pub struct CryptoResultSlot(Arc<Mutex<Option<CryptoResult>>>);

impl CryptoResultSlot {
    /// Whether the result arrived (a poisoned slot settles too: its task
    /// reports the failure).
    pub fn IsReady(&self) -> bool {
        self.0.lock().map_or(true, |result| result.is_some())
    }
    fn Take(&self) -> Option<CryptoResult> {
        match self.0.lock() {
            Ok(mut result) => result.take(),
            Err(_) => Some(Err(Status::OperationError())),
        }
    }
}

/// One SubtleCrypto operation in flight (CryptoResultImpl).
pub struct PendingCryptoOperation {
    complete: JavaScriptFunction,
    slot: CryptoResultSlot,
}

impl PendingCryptoOperation {
    pub fn Slot(&self) -> CryptoResultSlot {
        self.slot.clone()
    }
    pub fn IsReady(&self) -> bool {
        self.slot.IsReady()
    }
    /// The bindings' completion callback and its (ok, value) arguments:
    /// the result value (an ArrayBuffer, a boolean, a key record, a key
    /// pair record or a JWK's members) or [error name, message]. `None`
    /// until the provider completes the operation.
    pub fn Settlement(self) -> Option<(JavaScriptFunction, Vec<HostValue>)> {
        let result = self.slot.Take()?;
        let arguments = match result {
            Ok(outcome) => vec![HostValue::Boolean(true), OutcomeValue(outcome)],
            Err(status) => vec![
                HostValue::Boolean(false),
                HostValue::Array(vec![
                    HostValue::String(status.error.Name().into()),
                    HostValue::String(status.message),
                ]),
            ],
        };
        Some((self.complete, arguments))
    }
}

fn ParamValue(value: &HostValue) -> Option<Value> {
    Some(match value {
        HostValue::Undefined(_) | HostValue::Null(_) => Value::Null,
        HostValue::Boolean(flag) => Value::Boolean(*flag),
        HostValue::Number(number) => Value::Number(*number),
        HostValue::String(text) => Value::Text(text.clone()),
        HostValue::String16(units) => Value::Text(String::from_utf16_lossy(units)),
        HostValue::Bytes(bytes) => Value::Bytes(bytes.to_vec()),
        _ => return None,
    })
}

fn ParamName(value: &HostValue) -> Option<String> {
    match value {
        HostValue::String(text) => Some(text.clone()),
        HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
        _ => None,
    }
}

fn KeyRecord(key: KeyData) -> HostValue {
    let mut members = vec![
        ("type".to_owned(), HostValue::String(key.key_type.Name().into())),
        ("material".to_owned(), HostValue::Bytes(Arc::from(key.material))),
    ];
    if let Some(length) = key.length {
        members.push(("length".to_owned(), HostValue::Number(f64::from(length))));
    }
    if let Some(modulus_length) = key.modulus_length {
        members.push(("modulusLength".to_owned(), HostValue::Number(f64::from(modulus_length))));
    }
    if let Some(public_exponent) = key.public_exponent {
        members.push(("publicExponent".to_owned(), HostValue::Bytes(Arc::from(public_exponent))));
    }
    if let Some(named_curve) = key.named_curve {
        members.push(("namedCurve".to_owned(), HostValue::String(named_curve)));
    }
    HostValue::Record(members)
}

fn OutcomeValue(outcome: Outcome) -> HostValue {
    match outcome {
        Outcome::Bytes(bytes) => HostValue::Bytes(Arc::from(bytes)),
        Outcome::Boolean(flag) => HostValue::Boolean(flag),
        Outcome::Key(key) => KeyRecord(key),
        Outcome::KeyPair { public, private } => HostValue::Record(vec![
            ("publicKey".to_owned(), KeyRecord(public)),
            ("privateKey".to_owned(), KeyRecord(private)),
        ]),
        Outcome::Jwk(members) => HostValue::Record(
            members
                .into_iter()
                .map(|(name, value)| (name.to_owned(), HostValue::String(value)))
                .collect(),
        ),
    }
}

/// The native's call: the completion callback, then (name, value) pairs.
/// The provider invokes `wake` after storing the result in the slot.
pub fn StartCryptoOperation(
    provider: &dyn webcrypto::CryptoProvider,
    arguments: &[HostValue],
    wake: Option<CryptoWake>,
) -> Result<PendingCryptoOperation, HostResult> {
    let invalid = || HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
    let Some(HostValue::JavaScriptFunction(complete)) = arguments.first() else {
        return Err(invalid());
    };
    let mut params = Params::default();
    for pair in arguments[1..].chunks(2) {
        let [name, value] = pair else {
            return Err(invalid());
        };
        let (Some(name), Some(value)) = (ParamName(name), ParamValue(value)) else {
            return Err(invalid());
        };
        params.Insert(name, value);
    }
    let slot = CryptoResultSlot::default();
    let completed = slot.clone();
    // Always use the owner's result queue, even if a provider completes
    // synchronously or conversion rejects an unsupported operation.
    let done: webcrypto::CryptoCompletion = Box::new(move |result| {
        if let Ok(mut stored) = completed.0.lock() {
            *stored = Some(result);
        }
        if let Some(wake) = wake {
            wake();
        }
    });
    match params.try_into() {
        Ok(operation) => provider.execute(operation, done),
        Err(error) => done(Err(error)),
    }
    Ok(PendingCryptoOperation {
        complete: complete.clone(),
        slot,
    })
}
