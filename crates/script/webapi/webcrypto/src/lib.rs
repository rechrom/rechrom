//! Chromium components/webcrypto (algorithm_dispatch.cc and algorithms/*)
//! at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15: the Web Crypto backend
//! below Blink modules/crypto. Chromium runs it over BoringSSL on its
//! "WebCrypto" thread (webcrypto_impl.cc CryptoThreadPool); Rechrom runs it
//! over the pure-Rust RustCrypto crates on one "WebCrypto" thread
//! ([`Start`]).
//!
//! The bindings (Blink's SubtleCrypto, normalize_algorithm.cc and
//! CryptoKey) normalize the algorithm, check the key's algorithm and
//! usages, and hand one operation as flat owned [`Params`]: `op`, the
//! normalized algorithm `name` and its members (`iv`, `hash`, ...), the
//! key as `key.type` / `key.algorithm` / `key.material` / `key.hash` /
//! `key.namedCurve`, an ECDH / X25519 peer as `public.*`, the input
//! `data` / `signature`, the key `format` with `keyData` or the JWK's
//! members as `jwk.<member>`. The result is an owned [`Outcome`] or a
//! [`Status`].
//!
//! Supported (as Chromium, except P-521): SHA-1/256/384/512; HMAC;
//! AES-CBC, AES-CTR, AES-GCM, AES-KW (128 and 256 bit keys); PBKDF2; HKDF;
//! RSASSA-PKCS1-v1_5, RSA-PSS, RSA-OAEP; ECDSA and ECDH on P-256 / P-384;
//! Ed25519; X25519.
#![allow(non_snake_case)]

mod aes;
mod curve25519;
mod ec;
mod hashing;
mod jwk;
mod rng;
mod rsa_keys;
mod sha1;
mod status;

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

pub use hashing::HashAlgorithm;
pub use status::{ErrorType, Status};

use curve25519::Okp;
use ec::Curve;
use jwk::JwkMembers;

/// One parameter value as the bindings pass it.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Boolean(bool),
    Number(f64),
    Text(String),
    Bytes(Vec<u8>),
}

/// The flat parameters of one operation (see the crate documentation).
#[derive(Clone, Debug, Default)]
pub struct Params {
    values: HashMap<String, Value>,
}

impl Params {
    pub fn Insert(&mut self, name: String, value: Value) {
        self.values.insert(name, value);
    }
    pub fn Text(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(Value::Text(text)) => Some(text.as_str()),
            _ => None,
        }
    }
    pub fn Number(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(Value::Number(number)) => Some(*number),
            _ => None,
        }
    }
    pub fn Bytes(&self, name: &str) -> Option<&[u8]> {
        match self.values.get(name) {
            Some(Value::Bytes(bytes)) => Some(bytes.as_slice()),
            _ => None,
        }
    }
    fn BytesOrEmpty(&self, name: &str) -> &[u8] {
        self.Bytes(name).unwrap_or(&[])
    }
    fn Hash(&self, name: &str) -> Result<HashAlgorithm, Status> {
        self.Text(name)
            .and_then(HashAlgorithm::FromName)
            .ok_or_else(Status::ErrorUnexpected)
    }
    /// The key named by `prefix` (`key` or `public`).
    fn Key(&self, prefix: &str) -> Result<KeyRef<'_>, Status> {
        let key_type = match self.Text(&format!("{prefix}.type")) {
            Some("secret") => KeyType::Secret,
            Some("public") => KeyType::Public,
            Some("private") => KeyType::Private,
            _ => return Err(Status::ErrorUnexpected()),
        };
        Ok(KeyRef {
            key_type,
            algorithm: self.Text(&format!("{prefix}.algorithm")).unwrap_or(""),
            material: self.Bytes(&format!("{prefix}.material")).unwrap_or(&[]),
            hash: self.Text(&format!("{prefix}.hash")).and_then(HashAlgorithm::FromName),
            curve: self.Text(&format!("{prefix}.namedCurve")),
        })
    }
    /// The JWK's members (`jwk.<member>` strings).
    fn Jwk(&self) -> JwkMembers {
        JwkMembers(
            self.values
                .iter()
                .filter_map(|(name, value)| match (name.strip_prefix("jwk."), value) {
                    (Some(member), Value::Text(text)) => Some((member.to_owned(), text.clone())),
                    _ => None,
                })
                .collect(),
        )
    }
}

/// blink::WebCryptoKeyType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    Secret,
    Public,
    Private,
}

impl KeyType {
    pub fn Name(self) -> &'static str {
        match self {
            Self::Secret => "secret",
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

/// A key the bindings hold (a CryptoKey's [[handle]]).
struct KeyRef<'a> {
    key_type: KeyType,
    algorithm: &'a str,
    material: &'a [u8],
    hash: Option<HashAlgorithm>,
    curve: Option<&'a str>,
}

impl KeyRef<'_> {
    fn Hash(&self) -> Result<HashAlgorithm, Status> {
        self.hash.ok_or_else(Status::ErrorUnexpected)
    }
    fn Curve(&self) -> Result<Curve, Status> {
        Curve::FromName(self.curve.unwrap_or(""))
    }
}

/// A created key: its type, material and the key algorithm members the
/// key data determines (blink::WebCryptoKeyAlgorithm).
#[derive(Clone, Debug)]
pub struct KeyData {
    pub key_type: KeyType,
    pub material: Vec<u8>,
    /// AES / HMAC key length in bits.
    pub length: Option<u32>,
    pub modulus_length: Option<u32>,
    pub public_exponent: Option<Vec<u8>>,
    pub named_curve: Option<String>,
}

impl KeyData {
    fn Secret(material: Vec<u8>, length: Option<u32>) -> Self {
        Self {
            key_type: KeyType::Secret,
            material,
            length,
            modulus_length: None,
            public_exponent: None,
            named_curve: None,
        }
    }
}

/// The result of one operation.
#[derive(Clone, Debug)]
pub enum Outcome {
    Bytes(Vec<u8>),
    Boolean(bool),
    Key(KeyData),
    KeyPair { public: KeyData, private: KeyData },
    /// An exported JWK's key members (kty, k / n, e, ... / crv, x, y, d).
    Jwk(Vec<(&'static str, String)>),
}

/// Keep only the leading `bits` bits of `bytes` (webcrypto
/// TruncateToBitLength).
fn TruncateToBitLength(mut bytes: Vec<u8>, bits: usize) -> Vec<u8> {
    bytes.truncate(bits.div_ceil(8));
    if bits % 8 != 0 {
        if let Some(last) = bytes.last_mut() {
            *last &= 0xffu8 << (8 - bits % 8);
        }
    }
    bytes
}

/// algorithm_dispatch.cc: run one operation.
pub fn Run(params: &Params) -> Result<Outcome, Status> {
    let name = params.Text("name").unwrap_or("");
    match params.Text("op").unwrap_or("") {
        "digest" => {
            let hash = HashAlgorithm::FromName(name).ok_or_else(Status::ErrorUnsupported)?;
            Ok(Outcome::Bytes(hash.Digest(params.BytesOrEmpty("data"))))
        }
        "encrypt" => Cipher(true, name, params).map(Outcome::Bytes),
        "decrypt" => Cipher(false, name, params).map(Outcome::Bytes),
        "sign" => Sign(name, params).map(Outcome::Bytes),
        "verify" => Verify(name, params).map(Outcome::Boolean),
        "generateKey" => GenerateKey(name, params),
        "importKey" => ImportKey(name, params).map(Outcome::Key),
        "exportKey" => ExportKey(params),
        "deriveBits" => DeriveBits(name, params).map(Outcome::Bytes),
        _ => Err(Status::ErrorUnsupported()),
    }
}

fn Cipher(encrypt: bool, name: &str, params: &Params) -> Result<Vec<u8>, Status> {
    let key = params.Key("key")?;
    let data = params.BytesOrEmpty("data");
    match name {
        "AES-CBC" => {
            let iv = params.BytesOrEmpty("iv");
            if encrypt {
                aes::CbcEncrypt(key.material, iv, data)
            } else {
                aes::CbcDecrypt(key.material, iv, data)
            }
        }
        "AES-CTR" => aes::CtrCrypt(
            key.material,
            params.BytesOrEmpty("counter"),
            params.Number("length").unwrap_or(0.0),
            data,
        ),
        "AES-GCM" => {
            let iv = params.BytesOrEmpty("iv");
            let aad = params.BytesOrEmpty("additionalData");
            let tag = params.Number("tagLength").unwrap_or(128.0);
            if encrypt {
                aes::GcmEncrypt(key.material, iv, aad, tag, data)
            } else {
                aes::GcmDecrypt(key.material, iv, aad, tag, data)
            }
        }
        "AES-KW" => {
            if encrypt {
                aes::KeyWrap(key.material, data)
            } else {
                aes::KeyUnwrap(key.material, data)
            }
        }
        "RSA-OAEP" => {
            let label = params.BytesOrEmpty("label");
            if encrypt {
                rsa_keys::OaepEncrypt(key.material, key.Hash()?, label, data)
            } else {
                rsa_keys::OaepDecrypt(key.material, key.Hash()?, label, data)
            }
        }
        _ => Err(Status::ErrorUnsupported()),
    }
}

fn Sign(name: &str, params: &Params) -> Result<Vec<u8>, Status> {
    let key = params.Key("key")?;
    let data = params.BytesOrEmpty("data");
    match name {
        "HMAC" => Ok(hashing::Hmac(key.Hash()?, key.material, &[data])),
        "RSASSA-PKCS1-v1_5" => rsa_keys::Pkcs1Sign(key.material, key.Hash()?, data),
        "RSA-PSS" => rsa_keys::PssSign(
            key.material,
            key.Hash()?,
            params.Number("saltLength").unwrap_or(0.0),
            data,
        ),
        "ECDSA" => ec::Sign(key.Curve()?, key.material, params.Hash("hash")?, data),
        "Ed25519" => curve25519::Ed25519Sign(key.material, data),
        _ => Err(Status::ErrorUnsupported()),
    }
}

fn Verify(name: &str, params: &Params) -> Result<bool, Status> {
    let key = params.Key("key")?;
    let data = params.BytesOrEmpty("data");
    let signature = params.BytesOrEmpty("signature");
    match name {
        "HMAC" => Ok(hashing::ConstantTimeEquals(
            &hashing::Hmac(key.Hash()?, key.material, &[data]),
            signature,
        )),
        "RSASSA-PKCS1-v1_5" => rsa_keys::Pkcs1Verify(key.material, key.Hash()?, data, signature),
        "RSA-PSS" => rsa_keys::PssVerify(
            key.material,
            key.Hash()?,
            params.Number("saltLength").unwrap_or(0.0),
            data,
            signature,
        ),
        "ECDSA" => ec::Verify(key.Curve()?, key.material, params.Hash("hash")?, data, signature),
        "Ed25519" => curve25519::Ed25519Verify(key.material, data, signature),
        _ => Err(Status::ErrorUnsupported()),
    }
}

fn IsAes(name: &str) -> bool {
    matches!(name, "AES-CBC" | "AES-CTR" | "AES-GCM" | "AES-KW")
}

fn IsRsa(name: &str) -> bool {
    matches!(name, "RSASSA-PKCS1-v1_5" | "RSA-PSS" | "RSA-OAEP")
}

fn OkpOf(name: &str) -> Option<Okp> {
    match name {
        "Ed25519" => Some(Okp::Ed25519),
        "X25519" => Some(Okp::X25519),
        _ => None,
    }
}

fn GenerateKey(name: &str, params: &Params) -> Result<Outcome, Status> {
    if IsAes(name) {
        let bits = params.Number("length").unwrap_or(0.0);
        let bytes = aes::CheckGenerateKeyLength(bits)?;
        return Ok(Outcome::Key(KeyData::Secret(rng::RandomBytes(bytes), Some(bits as u32))));
    }
    if name == "HMAC" {
        // hmac.cc GenerateKey: the hash's block size by default.
        let hash = params.Hash("hash")?;
        let bits = params.Number("length").map_or(hash.BlockBits() as usize, |bits| bits as usize);
        if bits == 0 {
            return Err(Status::ErrorGenerateHmacKeyLengthZero());
        }
        let material = TruncateToBitLength(rng::RandomBytes(bits.div_ceil(8)), bits);
        return Ok(Outcome::Key(KeyData::Secret(material, Some(bits as u32))));
    }
    if IsRsa(name) {
        let (public, private) = rsa_keys::Generate(
            params.Number("modulusLength").unwrap_or(0.0),
            params.BytesOrEmpty("publicExponent"),
        )?;
        return Ok(Outcome::KeyPair { public, private });
    }
    if name == "ECDSA" || name == "ECDH" {
        let curve = Curve::FromName(params.Text("namedCurve").unwrap_or(""))?;
        let (public, private) = ec::Generate(curve);
        return Ok(Outcome::KeyPair { public, private });
    }
    if let Some(okp) = OkpOf(name) {
        let (public, private) = curve25519::Generate(okp);
        return Ok(Outcome::KeyPair { public, private });
    }
    Err(Status::ErrorUnsupported())
}

/// The secret key bytes of a "raw" or "jwk" import (the JWK's "k").
fn SecretKeyData(format: &str, params: &Params, members: &JwkMembers) -> Result<Vec<u8>, Status> {
    match format {
        "raw" => Ok(params.BytesOrEmpty("keyData").to_vec()),
        "jwk" => members.Bytes("k"),
        _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
    }
}

fn ImportKey(name: &str, params: &Params) -> Result<KeyData, Status> {
    let format = params.Text("format").unwrap_or("");
    let members = params.Jwk();
    let key_data = params.BytesOrEmpty("keyData");
    if IsAes(name) {
        let bytes = SecretKeyData(format, params, &members)?;
        if format == "jwk" && !matches!(bytes.len(), 16 | 24 | 32) {
            return Err(Status::ErrorJwkIncorrectKeyLength());
        }
        aes::CheckImportKeyLength(bytes.len())?;
        let bits = bytes.len() as u32 * 8;
        return Ok(KeyData::Secret(bytes, Some(bits)));
    }
    if name == "HMAC" {
        // hmac.cc ImportKey: a given length must be within the last byte.
        let bytes = SecretKeyData(format, params, &members)?;
        if bytes.is_empty() {
            return Err(Status::ErrorHmacImportEmptyKey());
        }
        let data_bits = bytes.len() * 8;
        let bits = match params.Number("length") {
            Some(length) => {
                let length = length as usize;
                if length > data_bits || length + 8 <= data_bits {
                    return Err(Status::ErrorHmacImportBadLength());
                }
                length
            }
            None => data_bits,
        };
        return Ok(KeyData::Secret(bytes, Some(bits as u32)));
    }
    if name == "PBKDF2" || name == "HKDF" {
        if format != "raw" {
            return Err(Status::ErrorUnsupportedImportKeyFormat());
        }
        return Ok(KeyData::Secret(key_data.to_vec(), None));
    }
    if IsRsa(name) {
        return match format {
            "spki" => rsa_keys::ImportSpki(key_data),
            "pkcs8" => rsa_keys::ImportPkcs8(key_data),
            "jwk" => rsa_keys::ImportJwk(&members),
            _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
        };
    }
    if name == "ECDSA" || name == "ECDH" {
        let curve = Curve::FromName(params.Text("namedCurve").unwrap_or(""))?;
        return ec::ImportKey(curve, format, key_data, &members);
    }
    if let Some(okp) = OkpOf(name) {
        return curve25519::ImportKey(okp, format, key_data, &members);
    }
    Err(Status::ErrorUnsupported())
}

fn ExportKey(params: &Params) -> Result<Outcome, Status> {
    let format = params.Text("format").unwrap_or("");
    let key = params.Key("key")?;
    let name = key.algorithm;
    if IsAes(name) || name == "HMAC" {
        return match format {
            "raw" => Ok(Outcome::Bytes(key.material.to_vec())),
            "jwk" => Ok(Outcome::Jwk(vec![
                ("kty", "oct".to_owned()),
                ("k", jwk::Encode(key.material)),
            ])),
            _ => Err(Status::ErrorUnsupportedExportKeyFormat()),
        };
    }
    if IsRsa(name) {
        return match format {
            "spki" => rsa_keys::ExportSpki(key.key_type, key.material).map(Outcome::Bytes),
            "pkcs8" => rsa_keys::ExportPkcs8(key.key_type, key.material).map(Outcome::Bytes),
            "jwk" => rsa_keys::ExportJwk(key.key_type, key.material).map(Outcome::Jwk),
            _ => Err(Status::ErrorUnsupportedExportKeyFormat()),
        };
    }
    if name == "ECDSA" || name == "ECDH" {
        return ec::ExportKey(key.Curve()?, key.key_type, format, key.material);
    }
    if let Some(okp) = OkpOf(name) {
        return curve25519::ExportKey(okp, key.key_type, format, key.material);
    }
    Err(Status::ErrorUnsupportedExportKeyFormat())
}

/// The requested length in bits, `None` for null.
fn RequestedLength(params: &Params) -> Option<usize> {
    params.Number("length").map(|length| length as usize)
}

fn DeriveBits(name: &str, params: &Params) -> Result<Vec<u8>, Status> {
    let key = params.Key("key")?;
    match name {
        "PBKDF2" => {
            let length = RequestedLength(params).ok_or_else(Status::ErrorPbkdf2DeriveBitsLengthNotSpecified)?;
            if length % 8 != 0 {
                return Err(Status::ErrorPbkdf2InvalidLength());
            }
            let iterations = params.Number("iterations").unwrap_or(0.0);
            if iterations < 1.0 {
                return Err(Status::ErrorPbkdf2Iterations0());
            }
            Ok(hashing::Pbkdf2(
                params.Hash("hash")?,
                key.material,
                params.BytesOrEmpty("salt"),
                iterations as u32,
                length / 8,
            ))
        }
        "HKDF" => {
            let length = RequestedLength(params).ok_or_else(Status::ErrorHkdfDeriveBitsLengthNotSpecified)?;
            if length % 8 != 0 {
                return Err(Status::ErrorHkdfLengthNotWholeByte());
            }
            let hash = params.Hash("hash")?;
            if length / 8 > 255 * hash.OutputLength() {
                return Err(Status::ErrorHkdfLengthTooLong());
            }
            Ok(hashing::Hkdf(
                hash,
                key.material,
                params.BytesOrEmpty("salt"),
                params.BytesOrEmpty("info"),
                length / 8,
            ))
        }
        "ECDH" => {
            let public = params.Key("public")?;
            if public.key_type != KeyType::Public {
                return Err(Status::ErrorEcdhPublicKeyWrongType());
            }
            if public.algorithm != "ECDH" {
                return Err(Status::ErrorEcdhPublicKeyWrongAlgorithm());
            }
            let curve = key.Curve()?;
            if public.Curve()? != curve {
                return Err(Status::ErrorEcdhCurveMismatch());
            }
            let secret = ec::Derive(curve, key.material, public.material)?;
            match RequestedLength(params) {
                None => Ok(secret),
                Some(length) if length > curve.FieldBits() => {
                    Err(Status::ErrorEcdhLengthTooBig(curve.FieldBits()))
                }
                Some(length) => Ok(TruncateToBitLength(secret, length)),
            }
        }
        "X25519" => {
            let public = params.Key("public")?;
            if public.key_type != KeyType::Public {
                return Err(Status::ErrorX25519PublicKeyWrongType());
            }
            if public.algorithm != "X25519" {
                return Err(Status::ErrorX25519PublicKeyWrongAlgorithm());
            }
            let secret = curve25519::X25519Derive(key.material, public.material)?;
            match RequestedLength(params) {
                None => Ok(secret),
                Some(length) if length > 256 => Err(Status::ErrorX25519LengthTooBig(256)),
                Some(length) => Ok(TruncateToBitLength(secret, length)),
            }
        }
        _ => Err(Status::ErrorUnsupported()),
    }
}

/// The completion of an operation, called on the WebCrypto thread.
pub type Completion = Box<dyn FnOnce(Result<Outcome, Status>) + Send>;

struct Job {
    params: Params,
    done: Completion,
}

fn RunJob(job: Job) {
    let params = job.params;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Run(&params)))
        .unwrap_or_else(|_| Err(Status::ErrorUnexpected()));
    (job.done)(result);
}

/// Post one operation to the WebCrypto thread (webcrypto_impl.cc
/// CryptoThreadPool::PostTask). `done` runs there with the result; the
/// caller posts it back to its context's task runner (the reply half of
/// PostTaskAndReply).
pub fn Start(params: Params, done: Completion) {
    static WORKER: OnceLock<Mutex<Option<mpsc::Sender<Job>>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("WebCrypto".into())
            .spawn(move || {
                while let Ok(job) = receiver.recv() {
                    RunJob(job);
                }
            });
        Mutex::new(spawned.ok().map(|_| sender))
    });
    let job = Job { params, done };
    let unsent = match worker.lock() {
        Ok(sender) => match &*sender {
            Some(sender) => sender.send(job).err().map(|error| error.0),
            None => Some(job),
        },
        Err(_) => Some(job),
    };
    // No WebCrypto thread: run here (the caller still settles in a task).
    if let Some(job) = unsent {
        RunJob(job);
    }
}
