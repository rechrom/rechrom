//! The EC algorithms of components/webcrypto/algorithms (ec.cc, ecdsa.cc,
//! ecdh.cc) over the RustCrypto NIST curves. A private key's material is
//! its scalar, a public key's its uncompressed SEC1 point. P-521 has no
//! locked crate: it is not supported.

use crate::hashing::HashAlgorithm;
use crate::jwk::{self, JwkMembers};
use crate::rng::SystemRandom;
use crate::status::Status;
use crate::{KeyData, KeyType};

macro_rules! nist_curve {
    ($module:ident, $krate:ident, $field_bytes:expr) => {
        pub mod $module {
            use super::*;
            use $krate::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
            use $krate::ecdsa::{Signature, SigningKey, VerifyingKey};
            use $krate::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
            use $krate::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
            use $krate::{EncodedPoint, FieldBytes, PublicKey, SecretKey};

            pub const FIELD_BYTES: usize = $field_bytes;

            pub fn Secret(material: &[u8]) -> Result<SecretKey, Status> {
                if material.len() != FIELD_BYTES {
                    return Err(Status::ErrorUnexpectedKeyType());
                }
                SecretKey::from_bytes(FieldBytes::from_slice(material)).map_err(|_| Status::ErrorUnexpectedKeyType())
            }
            pub fn Public(material: &[u8]) -> Result<PublicKey, Status> {
                PublicKey::from_sec1_bytes(material).map_err(|_| Status::ErrorUnexpectedKeyType())
            }
            fn PublicMaterial(public: &PublicKey) -> Vec<u8> {
                public.to_encoded_point(false).as_bytes().to_vec()
            }
            fn SecretMaterial(secret: &SecretKey) -> Vec<u8> {
                secret.to_bytes().to_vec()
            }

            /// ec.cc EcAlgorithm::GenerateKey.
            pub fn Generate() -> (Vec<u8>, Vec<u8>) {
                let secret = SecretKey::random(&mut SystemRandom);
                (PublicMaterial(&secret.public_key()), SecretMaterial(&secret))
            }
            /// ImportRawKey: an (uncompressed or compressed) SEC1 point.
            pub fn ImportRaw(bytes: &[u8]) -> Option<Vec<u8>> {
                PublicKey::from_sec1_bytes(bytes).ok().map(|public| PublicMaterial(&public))
            }
            pub fn ImportSpki(der: &[u8]) -> Option<Vec<u8>> {
                PublicKey::from_public_key_der(der).ok().map(|public| PublicMaterial(&public))
            }
            pub fn ImportPkcs8(der: &[u8]) -> Option<Vec<u8>> {
                SecretKey::from_pkcs8_der(der).ok().map(|secret| SecretMaterial(&secret))
            }
            /// ec.cc ReadJwkKey: x and y (and d) of exactly the field size;
            /// the private scalar must match the point (EC_KEY_check_key).
            pub fn ImportJwk(members: &JwkMembers) -> Result<KeyData, Status> {
                let x = members.Bytes("x")?;
                if x.len() != FIELD_BYTES {
                    return Err(Status::ErrorJwkOctetStringWrongLength("x", FIELD_BYTES, x.len()));
                }
                let y = members.Bytes("y")?;
                if y.len() != FIELD_BYTES {
                    return Err(Status::ErrorJwkOctetStringWrongLength("y", FIELD_BYTES, y.len()));
                }
                let point = EncodedPoint::from_affine_coordinates(
                    FieldBytes::from_slice(&x),
                    FieldBytes::from_slice(&y),
                    false,
                );
                let public: Option<PublicKey> = PublicKey::from_encoded_point(&point).into();
                let public = public.ok_or_else(Status::ErrorEcKeyInvalid)?;
                if !members.Has("d") {
                    return Ok(KeyData::Ec(KeyType::Public, PublicMaterial(&public)));
                }
                let d = members.Bytes("d")?;
                if d.len() != FIELD_BYTES {
                    return Err(Status::ErrorJwkOctetStringWrongLength("d", FIELD_BYTES, d.len()));
                }
                let secret = SecretKey::from_bytes(FieldBytes::from_slice(&d))
                    .map_err(|_| Status::ErrorEcKeyInvalid())?;
                if secret.public_key() != public {
                    return Err(Status::ErrorEcKeyInvalid());
                }
                Ok(KeyData::Ec(KeyType::Private, SecretMaterial(&secret)))
            }
            pub fn ExportSpki(material: &[u8]) -> Result<Vec<u8>, Status> {
                Public(material)?
                    .to_public_key_der()
                    .map(|document| document.as_bytes().to_vec())
                    .map_err(|_| Status::OperationError())
            }
            pub fn ExportPkcs8(material: &[u8]) -> Result<Vec<u8>, Status> {
                Secret(material)?
                    .to_pkcs8_der()
                    .map(|document| document.as_bytes().to_vec())
                    .map_err(|_| Status::OperationError())
            }
            /// ec.cc WriteJwkKey: x, y and, for a private key, d.
            pub fn ExportJwk(key_type: KeyType, material: &[u8]) -> Result<(String, String, Option<String>), Status> {
                let (public, d) = if key_type == KeyType::Private {
                    let secret = Secret(material)?;
                    (secret.public_key(), Some(jwk::Encode(&secret.to_bytes())))
                } else {
                    (Public(material)?, None)
                };
                let point = public.to_encoded_point(false);
                let x = point.x().ok_or_else(Status::ErrorUnexpected)?;
                let y = point.y().ok_or_else(Status::ErrorUnexpected)?;
                Ok((jwk::Encode(x), jwk::Encode(y), d))
            }
            /// ecdsa.cc Sign: the signature in IEEE P1363 form (r || s).
            pub fn Sign(material: &[u8], hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, Status> {
                let signing = SigningKey::from(Secret(material)?);
                let prehash = super::Prehash(hash.Digest(data), FIELD_BYTES);
                let signature: Signature = signing.sign_prehash(&prehash).map_err(|_| Status::OperationError())?;
                Ok(signature.to_bytes().to_vec())
            }
            /// ecdsa.cc Verify: a signature of the wrong length is invalid.
            pub fn Verify(material: &[u8], hash: HashAlgorithm, data: &[u8], signature: &[u8]) -> Result<bool, Status> {
                let verifying = VerifyingKey::from(Public(material)?);
                if signature.len() != 2 * FIELD_BYTES {
                    return Ok(false);
                }
                let Ok(signature) = Signature::from_slice(signature) else {
                    return Ok(false);
                };
                let prehash = super::Prehash(hash.Digest(data), FIELD_BYTES);
                Ok(verifying.verify_prehash(&prehash, &signature).is_ok())
            }
            /// ecdh.cc DeriveBits: the shared point's x coordinate.
            pub fn Derive(private: &[u8], public: &[u8]) -> Result<Vec<u8>, Status> {
                let secret = Secret(private)?;
                let public = Public(public)?;
                let shared = $krate::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine());
                Ok(shared.raw_secret_bytes().to_vec())
            }
        }
    };
}

nist_curve!(p256_curve, p256, 32);
nist_curve!(p384_curve, p384, 48);

/// A digest shorter than the field is the same integer left-padded with
/// zeros (ECDSA's bits2int); a longer one is truncated by the signer.
fn Prehash(digest: Vec<u8>, field_bytes: usize) -> Vec<u8> {
    if digest.len() >= field_bytes {
        return digest;
    }
    let mut padded = vec![0u8; field_bytes - digest.len()];
    padded.extend_from_slice(&digest);
    padded
}

/// The supported named curves (blink::WebCryptoNamedCurve).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
}

impl Curve {
    pub fn FromName(name: &str) -> Result<Self, Status> {
        match name {
            "P-256" => Ok(Self::P256),
            "P-384" => Ok(Self::P384),
            _ => Err(Status::ErrorUnsupportedNamedCurve()),
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::P256 => "P-256",
            Self::P384 => "P-384",
        }
    }
    pub fn FieldBits(self) -> usize {
        match self {
            Self::P256 => p256_curve::FIELD_BYTES * 8,
            Self::P384 => p384_curve::FIELD_BYTES * 8,
        }
    }
    fn Other(self) -> Self {
        match self {
            Self::P256 => Self::P384,
            Self::P384 => Self::P256,
        }
    }
}

impl KeyData {
    fn Ec(key_type: KeyType, material: Vec<u8>) -> Self {
        KeyData {
            key_type,
            material,
            length: None,
            modulus_length: None,
            public_exponent: None,
            named_curve: None,
        }
    }
}

fn WithCurve(mut key: KeyData, curve: Curve) -> KeyData {
    key.named_curve = Some(curve.Name().to_owned());
    key
}

pub fn Generate(curve: Curve) -> (KeyData, KeyData) {
    let (public, private) = match curve {
        Curve::P256 => p256_curve::Generate(),
        Curve::P384 => p384_curve::Generate(),
    };
    (
        WithCurve(KeyData::Ec(KeyType::Public, public), curve),
        WithCurve(KeyData::Ec(KeyType::Private, private), curve),
    )
}

fn ImportWith(curve: Curve, der: &[u8], spki: bool) -> Option<Vec<u8>> {
    match (curve, spki) {
        (Curve::P256, true) => p256_curve::ImportSpki(der),
        (Curve::P256, false) => p256_curve::ImportPkcs8(der),
        (Curve::P384, true) => p384_curve::ImportSpki(der),
        (Curve::P384, false) => p384_curve::ImportPkcs8(der),
    }
}

/// ec.cc ImportKeySpki / ImportKeyPkcs8: a key of another curve is
/// reported as such.
fn ImportDer(curve: Curve, der: &[u8], spki: bool) -> Result<KeyData, Status> {
    let key_type = if spki { KeyType::Public } else { KeyType::Private };
    match ImportWith(curve, der, spki) {
        Some(material) => Ok(WithCurve(KeyData::Ec(key_type, material), curve)),
        None if ImportWith(curve.Other(), der, spki).is_some() => {
            Err(Status::ErrorImportedEcKeyIncorrectCurve())
        }
        None => Err(Status::DataError()),
    }
}

pub fn ImportKey(curve: Curve, format: &str, key_data: &[u8], members: &JwkMembers) -> Result<KeyData, Status> {
    match format {
        "raw" => {
            let material = match curve {
                Curve::P256 => p256_curve::ImportRaw(key_data),
                Curve::P384 => p384_curve::ImportRaw(key_data),
            };
            material
                .map(|material| WithCurve(KeyData::Ec(KeyType::Public, material), curve))
                .ok_or_else(Status::DataError)
        }
        "spki" => ImportDer(curve, key_data, true),
        "pkcs8" => ImportDer(curve, key_data, false),
        "jwk" => {
            if members.Text("crv")? != curve.Name() {
                return Err(Status::ErrorJwkIncorrectCrv());
            }
            let key = match curve {
                Curve::P256 => p256_curve::ImportJwk(members)?,
                Curve::P384 => p384_curve::ImportJwk(members)?,
            };
            Ok(WithCurve(key, curve))
        }
        _ => Err(Status::ErrorUnsupportedImportKeyFormat()),
    }
}

pub fn ExportKey(curve: Curve, key_type: KeyType, format: &str, material: &[u8]) -> Result<crate::Outcome, Status> {
    let expect = |expected: KeyType| {
        if key_type == expected {
            Ok(())
        } else {
            Err(Status::ErrorUnexpectedKeyType())
        }
    };
    let bytes = match format {
        "raw" => {
            expect(KeyType::Public)?;
            material.to_vec()
        }
        "spki" => {
            expect(KeyType::Public)?;
            match curve {
                Curve::P256 => p256_curve::ExportSpki(material)?,
                Curve::P384 => p384_curve::ExportSpki(material)?,
            }
        }
        "pkcs8" => {
            expect(KeyType::Private)?;
            match curve {
                Curve::P256 => p256_curve::ExportPkcs8(material)?,
                Curve::P384 => p384_curve::ExportPkcs8(material)?,
            }
        }
        "jwk" => {
            let (x, y, d) = match curve {
                Curve::P256 => p256_curve::ExportJwk(key_type, material)?,
                Curve::P384 => p384_curve::ExportJwk(key_type, material)?,
            };
            let mut members = vec![
                ("kty", "EC".to_owned()),
                ("crv", curve.Name().to_owned()),
                ("x", x),
                ("y", y),
            ];
            if let Some(d) = d {
                members.push(("d", d));
            }
            return Ok(crate::Outcome::Jwk(members));
        }
        _ => return Err(Status::ErrorUnsupportedExportKeyFormat()),
    };
    Ok(crate::Outcome::Bytes(bytes))
}

pub fn Sign(curve: Curve, material: &[u8], hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, Status> {
    match curve {
        Curve::P256 => p256_curve::Sign(material, hash, data),
        Curve::P384 => p384_curve::Sign(material, hash, data),
    }
}

pub fn Verify(curve: Curve, material: &[u8], hash: HashAlgorithm, data: &[u8], signature: &[u8]) -> Result<bool, Status> {
    match curve {
        Curve::P256 => p256_curve::Verify(material, hash, data, signature),
        Curve::P384 => p384_curve::Verify(material, hash, data, signature),
    }
}

pub fn Derive(curve: Curve, private: &[u8], public: &[u8]) -> Result<Vec<u8>, Status> {
    match curve {
        Curve::P256 => p256_curve::Derive(private, public),
        Curve::P384 => p384_curve::Derive(private, public),
    }
}
