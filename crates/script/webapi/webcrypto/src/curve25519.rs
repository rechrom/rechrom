//! Ed25519 and X25519 (components/webcrypto/algorithms/ed25519.cc,
//! x25519.cc). A private key's material is its 32-byte seed (RFC 8032
//! private key / RFC 7748 scalar), a public key's its 32-byte encoding.
//! SPKI and PKCS#8 use the fixed RFC 8410 encodings.

use ed25519_dalek::{Signer, Verifier};

use crate::jwk::{self, JwkMembers};
use crate::rng::RandomBytes;
use crate::status::Status;
use crate::{KeyData, KeyType, Outcome};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Okp {
    Ed25519,
    X25519,
}

impl Okp {
    pub fn Name(self) -> &'static str {
        match self {
            Self::Ed25519 => "Ed25519",
            Self::X25519 => "X25519",
        }
    }
    /// id-Ed25519 (1.3.101.112) / id-X25519 (1.3.101.110).
    fn Oid(self) -> [u8; 3] {
        match self {
            Self::Ed25519 => [0x2b, 0x65, 0x70],
            Self::X25519 => [0x2b, 0x65, 0x6e],
        }
    }
    fn SpkiPrefix(self) -> Vec<u8> {
        let mut prefix = vec![0x30, 0x2a, 0x30, 0x05, 0x06, 0x03];
        prefix.extend_from_slice(&self.Oid());
        prefix.extend_from_slice(&[0x03, 0x21, 0x00]);
        prefix
    }
    fn Pkcs8Prefix(self) -> Vec<u8> {
        let mut prefix = vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03];
        prefix.extend_from_slice(&self.Oid());
        prefix.extend_from_slice(&[0x04, 0x22, 0x04, 0x20]);
        prefix
    }
    /// The public key of private `seed`.
    fn PublicOf(self, seed: &[u8; 32]) -> [u8; 32] {
        match self {
            Self::Ed25519 => ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes(),
            Self::X25519 => {
                let secret = x25519_dalek::StaticSecret::from(*seed);
                x25519_dalek::PublicKey::from(&secret).to_bytes()
            }
        }
    }
}

fn Key32(bytes: &[u8]) -> Option<[u8; 32]> {
    bytes.try_into().ok()
}

fn OkpKey(key_type: KeyType, material: Vec<u8>) -> KeyData {
    KeyData {
        key_type,
        material,
        length: None,
        modulus_length: None,
        public_exponent: None,
        named_curve: None,
    }
}

pub fn Generate(okp: Okp) -> (KeyData, KeyData) {
    let seed = Key32(&RandomBytes(32)).expect("32 random bytes");
    let public = okp.PublicOf(&seed);
    (OkpKey(KeyType::Public, public.to_vec()), OkpKey(KeyType::Private, seed.to_vec()))
}

/// ImportKey for "raw" (public), "spki", "pkcs8" and "jwk".
pub fn ImportKey(okp: Okp, format: &str, key_data: &[u8], members: &JwkMembers) -> Result<KeyData, Status> {
    match format {
        "raw" => {
            let public = Key32(key_data).ok_or_else(Status::DataError)?;
            Ok(OkpKey(KeyType::Public, public.to_vec()))
        }
        "spki" => {
            let prefix = okp.SpkiPrefix();
            if key_data.len() != prefix.len() + 32 || !key_data.starts_with(&prefix) {
                return Err(Status::DataError());
            }
            Ok(OkpKey(KeyType::Public, key_data[prefix.len()..].to_vec()))
        }
        "pkcs8" => {
            let prefix = okp.Pkcs8Prefix();
            if key_data.len() != prefix.len() + 32 || !key_data.starts_with(&prefix) {
                return Err(Status::DataError());
            }
            Ok(OkpKey(KeyType::Private, key_data[prefix.len()..].to_vec()))
        }
        "jwk" => {
            if members.Text("crv")? != okp.Name() {
                return Err(Status::ErrorJwkIncorrectCrv());
            }
            let x = members.Bytes("x")?;
            let public = Key32(&x).ok_or_else(|| Status::ErrorJwkOctetStringWrongLength("x", 32, x.len()))?;
            if !members.Has("d") {
                return Ok(OkpKey(KeyType::Public, public.to_vec()));
            }
            let d = members.Bytes("d")?;
            let seed = Key32(&d).ok_or_else(|| Status::ErrorJwkOctetStringWrongLength("d", 32, d.len()))?;
            if okp.PublicOf(&seed) != public {
                return Err(Status::DataError());
            }
            Ok(OkpKey(KeyType::Private, seed.to_vec()))
        }
        _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
    }
}

pub fn ExportKey(okp: Okp, key_type: KeyType, format: &str, material: &[u8]) -> Result<Outcome, Status> {
    let key = Key32(material).ok_or_else(Status::ErrorUnexpected)?;
    match format {
        "raw" if key_type == KeyType::Public => Ok(Outcome::Bytes(key.to_vec())),
        "spki" if key_type == KeyType::Public => {
            let mut der = okp.SpkiPrefix();
            der.extend_from_slice(&key);
            Ok(Outcome::Bytes(der))
        }
        "pkcs8" if key_type == KeyType::Private => {
            let mut der = okp.Pkcs8Prefix();
            der.extend_from_slice(&key);
            Ok(Outcome::Bytes(der))
        }
        "raw" | "spki" | "pkcs8" => Err(Status::ErrorUnexpectedKeyType()),
        "jwk" => {
            let mut members = vec![("kty", "OKP".to_owned()), ("crv", okp.Name().to_owned())];
            if key_type == KeyType::Private {
                members.push(("x", jwk::Encode(&okp.PublicOf(&key))));
                members.push(("d", jwk::Encode(&key)));
            } else {
                members.push(("x", jwk::Encode(&key)));
            }
            Ok(Outcome::Jwk(members))
        }
        _ => Err(Status::ErrorUnsupportedExportKeyFormat()),
    }
}

/// ed25519.cc Sign (ED25519_sign).
pub fn Ed25519Sign(material: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let seed = Key32(material).ok_or_else(Status::ErrorUnexpectedKeyType)?;
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
    Ok(signing.sign(data).to_bytes().to_vec())
}

/// ed25519.cc Verify (ED25519_verify): malformed keys or signatures do not
/// verify.
pub fn Ed25519Verify(material: &[u8], data: &[u8], signature: &[u8]) -> Result<bool, Status> {
    let public = Key32(material).ok_or_else(Status::ErrorUnexpectedKeyType)?;
    let Ok(verifying) = ed25519_dalek::VerifyingKey::from_bytes(&public) else {
        return Ok(false);
    };
    let Ok(signature) = ed25519_dalek::Signature::from_slice(signature) else {
        return Ok(false);
    };
    Ok(verifying.verify(data, &signature).is_ok())
}

/// x25519.cc DeriveBits (X25519): an all-zero shared secret (a small-order
/// public key) fails.
pub fn X25519Derive(private: &[u8], public: &[u8]) -> Result<Vec<u8>, Status> {
    let seed = Key32(private).ok_or_else(Status::ErrorUnexpectedKeyType)?;
    let public = Key32(public).ok_or_else(Status::ErrorUnexpectedKeyType)?;
    let secret = x25519_dalek::StaticSecret::from(seed);
    let shared = secret.diffie_hellman(&x25519_dalek::PublicKey::from(public));
    if shared.as_bytes().iter().all(|&byte| byte == 0) {
        return Err(Status::OperationError());
    }
    Ok(shared.as_bytes().to_vec())
}
