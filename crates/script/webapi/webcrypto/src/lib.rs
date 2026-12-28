//! Chromium components/webcrypto (algorithm_dispatch.cc and algorithms/*)
//! at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15: the Web Crypto backend
//! below Blink modules/crypto. Chromium runs it over BoringSSL on its
//! "WebCrypto" thread (webcrypto_impl.cc CryptoThreadPool); Rechrom runs it
//! over the pure-Rust RustCrypto crates on one "WebCrypto" thread
//! via [`DefaultCryptoProvider`].
//!
//! The bindings (Blink's SubtleCrypto, normalize_algorithm.cc and
//! CryptoKey) normalize the algorithm, check the key's algorithm and
//! usages, and hand one operation as flat owned [`Params`]: `op`, the
//! normalized algorithm `name` and its members (`iv`, `hash`, ...), the
//! key as `key.type` / `key.algorithm` / `key.material` / `key.hash` /
//! `key.namedCurve`, an ECDH / X25519 peer as `public.*`, the input
//! `data` / `signature`, the key `format` with `keyData` or the JWK's
//! members as `jwk.<member>`. The adapter turns these pairs into a typed
//! [`CryptoOperation`] before calling [`CryptoProvider::execute`]. The
//! result is an owned [`Outcome`] or a [`Status`].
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
mod params;
mod provider;
mod rng;
mod rsa_keys;
mod sha1;
mod status;

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

pub use hashing::HashAlgorithm;
pub use params::{Params, Value};
pub use provider::*;
pub use status::{ErrorType, Status};

use curve25519::Okp;
use ec::Curve;
use jwk::JwkMembers;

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

impl Key {
    fn Hash(&self) -> Result<HashAlgorithm, Status> {
        self.hash.ok_or_else(Status::ErrorUnexpected)
    }
    fn Curve(&self) -> Result<Curve, Status> {
        Curve::FromName(self.curve.as_deref().unwrap_or(""))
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
    KeyPair {
        public: KeyData,
        private: KeyData,
    },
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

/// Synchronous entry for existing users of the flat binding format.
pub fn Run(params: &Params) -> Result<Outcome, Status> {
    run_operation(params.clone().try_into()?)
}

/// components/webcrypto/algorithm_dispatch.cc. Keep the algorithms and
/// their input validation on the implementation side of the boundary.
fn run_operation(operation: CryptoOperation) -> Result<Outcome, Status> {
    use CryptoOperation::*;
    match operation {
        Digest { algorithm, data } => Ok(Outcome::Bytes(algorithm.Digest(&data))),
        Encrypt(request) => Cipher(true, request).map(Outcome::Bytes),
        Decrypt(request) => Cipher(false, request).map(Outcome::Bytes),
        Sign(request) => crate::Sign(request).map(Outcome::Bytes),
        Verify { request, signature } => crate::Verify(request, &signature).map(Outcome::Boolean),
        GenerateKey(algorithm) => crate::GenerateKey(&algorithm),
        ImportKey {
            algorithm,
            format,
            data,
            jwk,
        } => crate::ImportKey(&algorithm, &format, &data, &JwkMembers(jwk)).map(Outcome::Key),
        ExportKey { format, key } => crate::ExportKey(&format, &key),
        DeriveBits(request) => crate::DeriveBits(request).map(Outcome::Bytes),
    }
}

fn Cipher(encrypt: bool, request: CipherRequest) -> Result<Vec<u8>, Status> {
    use CipherAlgorithm::*;
    let CipherRequest {
        key,
        data,
        algorithm,
    } = request;
    let material = key.material.as_slice();
    match algorithm {
        AesCbc { iv } => {
            if encrypt {
                aes::CbcEncrypt(material, &iv, &data)
            } else {
                aes::CbcDecrypt(material, &iv, &data)
            }
        }
        AesCtr { counter, length } => aes::CtrCrypt(material, &counter, length.into(), &data),
        AesGcm {
            iv,
            additional_data,
            tag_length,
        } => {
            if encrypt {
                aes::GcmEncrypt(material, &iv, &additional_data, tag_length.into(), &data)
            } else {
                aes::GcmDecrypt(material, &iv, &additional_data, tag_length.into(), &data)
            }
        }
        AesKw => {
            if encrypt {
                aes::KeyWrap(material, &data)
            } else {
                aes::KeyUnwrap(material, &data)
            }
        }
        RsaOaep { label } => {
            if encrypt {
                rsa_keys::OaepEncrypt(material, key.Hash()?, &label, &data)
            } else {
                rsa_keys::OaepDecrypt(material, key.Hash()?, &label, &data)
            }
        }
    }
}

fn Sign(request: SignatureRequest) -> Result<Vec<u8>, Status> {
    use SignatureAlgorithm::*;
    let SignatureRequest {
        key,
        data,
        algorithm,
    } = request;
    let material = key.material.as_slice();
    match algorithm {
        Hmac => Ok(hashing::Hmac(key.Hash()?, material, &[&data])),
        RsassaPkcs1V15 => rsa_keys::Pkcs1Sign(material, key.Hash()?, &data),
        RsaPss { salt_length } => {
            rsa_keys::PssSign(material, key.Hash()?, salt_length.into(), &data)
        }
        Ecdsa { hash } => ec::Sign(key.Curve()?, material, hash, &data),
        Ed25519 => curve25519::Ed25519Sign(material, &data),
    }
}

fn Verify(request: SignatureRequest, signature: &[u8]) -> Result<bool, Status> {
    use SignatureAlgorithm::*;
    let SignatureRequest {
        key,
        data,
        algorithm,
    } = request;
    let material = key.material.as_slice();
    match algorithm {
        Hmac => Ok(hashing::ConstantTimeEquals(
            &hashing::Hmac(key.Hash()?, material, &[&data]),
            signature,
        )),
        RsassaPkcs1V15 => rsa_keys::Pkcs1Verify(material, key.Hash()?, &data, signature),
        RsaPss { salt_length } => {
            rsa_keys::PssVerify(material, key.Hash()?, salt_length.into(), &data, signature)
        }
        Ecdsa { hash } => ec::Verify(key.Curve()?, material, hash, &data, signature),
        Ed25519 => curve25519::Ed25519Verify(material, &data, signature),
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

fn GenerateKey(params: &KeyAlgorithm) -> Result<Outcome, Status> {
    let name = params.name.as_str();
    if IsAes(name) {
        let bits = f64::from(params.length.unwrap_or_default());
        let bytes = aes::CheckGenerateKeyLength(bits)?;
        return Ok(Outcome::Key(KeyData::Secret(
            rng::RandomBytes(bytes),
            Some(bits as u32),
        )));
    }
    if name == "HMAC" {
        // hmac.cc GenerateKey: the hash's block size by default.
        let hash = params.hash.ok_or_else(Status::ErrorUnexpected)?;
        let bits = params
            .length
            .map_or(hash.BlockBits() as usize, |bits| bits as usize);
        if bits == 0 {
            return Err(Status::ErrorGenerateHmacKeyLengthZero());
        }
        let material = TruncateToBitLength(rng::RandomBytes(bits.div_ceil(8)), bits);
        return Ok(Outcome::Key(KeyData::Secret(material, Some(bits as u32))));
    }
    if IsRsa(name) {
        let (public, private) = rsa_keys::Generate(
            f64::from(params.modulus_length.unwrap_or_default()),
            &params.public_exponent,
        )?;
        return Ok(Outcome::KeyPair { public, private });
    }
    if name == "ECDSA" || name == "ECDH" {
        let curve = Curve::FromName(params.named_curve.as_deref().unwrap_or(""))?;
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
fn SecretKeyData(format: &str, key_data: &[u8], members: &JwkMembers) -> Result<Vec<u8>, Status> {
    match format {
        "raw" => Ok(key_data.to_vec()),
        "jwk" => members.Bytes("k"),
        _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
    }
}

fn ImportKey(
    params: &KeyAlgorithm,
    format: &str,
    key_data: &[u8],
    members: &JwkMembers,
) -> Result<KeyData, Status> {
    let name = params.name.as_str();
    if IsAes(name) {
        let bytes = SecretKeyData(format, key_data, members)?;
        if format == "jwk" && !matches!(bytes.len(), 16 | 24 | 32) {
            return Err(Status::ErrorJwkIncorrectKeyLength());
        }
        aes::CheckImportKeyLength(bytes.len())?;
        let bits = bytes.len() as u32 * 8;
        return Ok(KeyData::Secret(bytes, Some(bits)));
    }
    if name == "HMAC" {
        // hmac.cc ImportKey: a given length must be within the last byte.
        let bytes = SecretKeyData(format, key_data, members)?;
        if bytes.is_empty() {
            return Err(Status::ErrorHmacImportEmptyKey());
        }
        let data_bits = bytes.len() * 8;
        let bits = match params.length {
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
            "jwk" => rsa_keys::ImportJwk(members),
            _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
        };
    }
    if name == "ECDSA" || name == "ECDH" {
        let curve = Curve::FromName(params.named_curve.as_deref().unwrap_or(""))?;
        return ec::ImportKey(curve, format, key_data, members);
    }
    if let Some(okp) = OkpOf(name) {
        return curve25519::ImportKey(okp, format, key_data, members);
    }
    Err(Status::ErrorUnsupported())
}

fn ExportKey(format: &str, key: &Key) -> Result<Outcome, Status> {
    let name = key.algorithm.as_str();
    if IsAes(name) || name == "HMAC" {
        return match format {
            "raw" => Ok(Outcome::Bytes(key.material.to_vec())),
            "jwk" => Ok(Outcome::Jwk(vec![
                ("kty", "oct".to_owned()),
                ("k", jwk::Encode(&key.material)),
            ])),
            _ => Err(Status::ErrorUnsupportedExportKeyFormat()),
        };
    }
    if IsRsa(name) {
        return match format {
            "spki" => rsa_keys::ExportSpki(key.key_type, &key.material).map(Outcome::Bytes),
            "pkcs8" => rsa_keys::ExportPkcs8(key.key_type, &key.material).map(Outcome::Bytes),
            "jwk" => rsa_keys::ExportJwk(key.key_type, &key.material).map(Outcome::Jwk),
            _ => Err(Status::ErrorUnsupportedExportKeyFormat()),
        };
    }
    if name == "ECDSA" || name == "ECDH" {
        return ec::ExportKey(key.Curve()?, key.key_type, format, &key.material);
    }
    if let Some(okp) = OkpOf(name) {
        return curve25519::ExportKey(okp, key.key_type, format, &key.material);
    }
    Err(Status::ErrorUnsupportedExportKeyFormat())
}

fn DeriveBits(request: DeriveRequest) -> Result<Vec<u8>, Status> {
    let DeriveRequest {
        key,
        length,
        algorithm,
    } = request;
    match algorithm {
        DeriveAlgorithm::Pbkdf2 {
            hash,
            salt,
            iterations,
        } => {
            let length = length.ok_or_else(Status::ErrorPbkdf2DeriveBitsLengthNotSpecified)?;
            if length % 8 != 0 {
                return Err(Status::ErrorPbkdf2InvalidLength());
            }
            if iterations == 0 {
                return Err(Status::ErrorPbkdf2Iterations0());
            }
            Ok(hashing::Pbkdf2(
                hash,
                &key.material,
                &salt,
                iterations,
                length / 8,
            ))
        }
        DeriveAlgorithm::Hkdf { hash, salt, info } => {
            let length = length.ok_or_else(Status::ErrorHkdfDeriveBitsLengthNotSpecified)?;
            if length % 8 != 0 {
                return Err(Status::ErrorHkdfLengthNotWholeByte());
            }
            if length / 8 > 255 * hash.OutputLength() {
                return Err(Status::ErrorHkdfLengthTooLong());
            }
            Ok(hashing::Hkdf(hash, &key.material, &salt, &info, length / 8))
        }
        DeriveAlgorithm::Ecdh { public } => {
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
            let secret = ec::Derive(curve, &key.material, &public.material)?;
            match length {
                None => Ok(secret),
                Some(length) if length > curve.FieldBits() => {
                    Err(Status::ErrorEcdhLengthTooBig(curve.FieldBits()))
                }
                Some(length) => Ok(TruncateToBitLength(secret, length)),
            }
        }
        DeriveAlgorithm::X25519 { public } => {
            if public.key_type != KeyType::Public {
                return Err(Status::ErrorX25519PublicKeyWrongType());
            }
            if public.algorithm != "X25519" {
                return Err(Status::ErrorX25519PublicKeyWrongAlgorithm());
            }
            let secret = curve25519::X25519Derive(&key.material, &public.material)?;
            match length {
                None => Ok(secret),
                Some(length) if length > 256 => Err(Status::ErrorX25519LengthTooBig(256)),
                Some(length) => Ok(TruncateToBitLength(secret, length)),
            }
        }
    }
}

pub type Completion = CryptoCompletion;

struct Job {
    operation: CryptoOperation,
    done: Completion,
}

fn RunJob(job: Job) {
    let operation = job.operation;
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_operation(operation)))
            .unwrap_or_else(|_| Err(Status::ErrorUnexpected()));
    (job.done)(result);
}

/// Post one operation to the WebCrypto thread (webcrypto_impl.cc
/// CryptoThreadPool::PostTask). `done` runs there with the result; the
/// caller posts it back to its context's task runner (the reply half of
/// PostTaskAndReply).
pub fn Start(params: Params, done: Completion) {
    match params.try_into() {
        Ok(operation) => post(operation, done),
        Err(error) => done(Err(error)),
    }
}

fn post(operation: CryptoOperation, done: Completion) {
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
    let job = Job { operation, done };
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
