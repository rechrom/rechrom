//! The RSA algorithms of components/webcrypto/algorithms (rsa.cc,
//! rsa_ssa.cc, rsa_pss.cc, rsa_oaep.cc, rsa_sign.cc) over the `rsa` crate. A
//! private key's material is its PKCS#8 DER, a public key's its SPKI DER
//! (the forms Chromium serializes keys in).

use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BigUint, Oaep, Pkcs1v15Sign, Pss, RsaPrivateKey, RsaPublicKey};

use crate::hashing::HashAlgorithm;
use crate::jwk::{self, JwkMembers};
use crate::rng::SystemRandom;
use crate::status::Status;
use crate::{KeyData, KeyType};

/// The DER DigestInfo prefix of an EMSA-PKCS1-v1_5 signature (RFC 8017
/// section 9.2, note 1).
fn DigestInfoPrefix(hash: HashAlgorithm) -> &'static [u8] {
    match hash {
        HashAlgorithm::Sha1 => &[
            0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
        ],
        HashAlgorithm::Sha256 => &[
            0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01,
            0x05, 0x00, 0x04, 0x20,
        ],
        HashAlgorithm::Sha384 => &[
            0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02,
            0x05, 0x00, 0x04, 0x30,
        ],
        HashAlgorithm::Sha512 => &[
            0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03,
            0x05, 0x00, 0x04, 0x40,
        ],
    }
}

fn Pkcs1v15(hash: HashAlgorithm) -> Pkcs1v15Sign {
    Pkcs1v15Sign {
        hash_len: Some(hash.OutputLength()),
        prefix: DigestInfoPrefix(hash).into(),
    }
}

fn PssScheme(hash: HashAlgorithm, salt_length: usize) -> Pss {
    crate::hashing::with_digest!(hash, |D| Pss::new_with_salt::<D>(salt_length))
}

fn OaepScheme(hash: HashAlgorithm, label: &[u8]) -> Result<Oaep, Status> {
    if label.is_empty() {
        return Ok(crate::hashing::with_digest!(hash, |D| Oaep::new::<D>()));
    }
    // rsa::Oaep carries its label as a String.
    let label = String::from_utf8(label.to_vec()).map_err(|_| Status::ErrorRsaOaepNonUtf8Label())?;
    Ok(crate::hashing::with_digest!(hash, |D| Oaep::new_with_label::<D, String>(label)))
}

pub fn PrivateKey(material: &[u8]) -> Result<RsaPrivateKey, Status> {
    RsaPrivateKey::from_pkcs8_der(material).map_err(|_| Status::ErrorUnexpectedKeyType())
}

pub fn PublicKey(material: &[u8]) -> Result<RsaPublicKey, Status> {
    RsaPublicKey::from_public_key_der(material).map_err(|_| Status::ErrorUnexpectedKeyType())
}

fn PrivateMaterial(key: &RsaPrivateKey) -> Result<Vec<u8>, Status> {
    key.to_pkcs8_der()
        .map(|document| document.as_bytes().to_vec())
        .map_err(|_| Status::OperationError())
}

fn PublicMaterial(key: &RsaPublicKey) -> Result<Vec<u8>, Status> {
    key.to_public_key_der()
        .map(|document| document.as_bytes().to_vec())
        .map_err(|_| Status::OperationError())
}

/// The key algorithm's modulusLength and publicExponent
/// (RsaHashedKeyAlgorithm).
fn WithInfo(key_type: KeyType, material: Vec<u8>, public: &RsaPublicKey) -> KeyData {
    KeyData {
        key_type,
        material,
        length: None,
        modulus_length: Some(public.n().bits() as u32),
        public_exponent: Some(public.e().to_bytes_be()),
        named_curve: None,
    }
}

/// rsa.cc RsaHashedAlgorithm::GenerateKey.
pub fn Generate(modulus_length: f64, public_exponent: &[u8]) -> Result<(KeyData, KeyData), Status> {
    if modulus_length.fract() != 0.0
        || modulus_length < 256.0
        || modulus_length > 16384.0
        || (modulus_length as u32) % 8 != 0
    {
        return Err(Status::ErrorGenerateRsaUnsupportedModulus());
    }
    let exponent = BigUint::from_bytes_be(public_exponent);
    if exponent != BigUint::from(3u32) && exponent != BigUint::from(65537u32) {
        return Err(Status::ErrorGenerateKeyPublicExponent());
    }
    let private = RsaPrivateKey::new_with_exp(&mut SystemRandom, modulus_length as usize, &exponent)
        .map_err(|_| Status::OperationError())?;
    let public = private.to_public_key();
    Ok((
        WithInfo(KeyType::Public, PublicMaterial(&public)?, &public),
        WithInfo(KeyType::Private, PrivateMaterial(&private)?, &public),
    ))
}

/// rsa.cc ImportKey for "spki" and "pkcs8".
pub fn ImportSpki(der: &[u8]) -> Result<KeyData, Status> {
    let public = RsaPublicKey::from_public_key_der(der).map_err(|_| Status::DataError())?;
    Ok(WithInfo(KeyType::Public, PublicMaterial(&public)?, &public))
}

pub fn ImportPkcs8(der: &[u8]) -> Result<KeyData, Status> {
    let private = RsaPrivateKey::from_pkcs8_der(der).map_err(|_| Status::DataError())?;
    private.validate().map_err(|_| Status::DataError())?;
    let public = private.to_public_key();
    Ok(WithInfo(KeyType::Private, PrivateMaterial(&private)?, &public))
}

/// jwk.cc ReadRsaKeyJwk + rsa.cc ImportRsaPrivateKey / ImportRsaPublicKey.
pub fn ImportJwk(members: &JwkMembers) -> Result<KeyData, Status> {
    if members.Has("oth") {
        return Err(Status::ErrorJwkUnsupportedOth());
    }
    let n = BigUint::from_bytes_be(&jwk::BigInteger(members, "n")?);
    let e = BigUint::from_bytes_be(&jwk::BigInteger(members, "e")?);
    if !members.Has("d") {
        let public = RsaPublicKey::new(n, e).map_err(|_| Status::DataError())?;
        return Ok(WithInfo(KeyType::Public, PublicMaterial(&public)?, &public));
    }
    let d = BigUint::from_bytes_be(&jwk::BigInteger(members, "d")?);
    let p = BigUint::from_bytes_be(&jwk::BigInteger(members, "p")?);
    let q = BigUint::from_bytes_be(&jwk::BigInteger(members, "q")?);
    let dp = BigUint::from_bytes_be(&jwk::BigInteger(members, "dp")?);
    let dq = BigUint::from_bytes_be(&jwk::BigInteger(members, "dq")?);
    let qi = BigUint::from_bytes_be(&jwk::BigInteger(members, "qi")?);
    let private = RsaPrivateKey::from_components(n, e, d, vec![p.clone(), q.clone()])
        .map_err(|_| Status::DataError())?;
    private.validate().map_err(|_| Status::DataError())?;
    // RSA_check_key: the CRT parameters must agree with the key.
    let (expected_dp, expected_dq, expected_qi) = CrtParameters(&private);
    if expected_dp != dp || expected_dq != dq || expected_qi != qi {
        return Err(Status::DataError());
    }
    let public = private.to_public_key();
    Ok(WithInfo(KeyType::Private, PrivateMaterial(&private)?, &public))
}

/// d mod (p - 1), d mod (q - 1) and q^-1 mod p (p prime, so q^(p-2)).
fn CrtParameters(private: &RsaPrivateKey) -> (BigUint, BigUint, BigUint) {
    let primes = private.primes();
    let p = &primes[0];
    let q = &primes[1];
    let one = BigUint::from(1u32);
    let two = BigUint::from(2u32);
    let d = private.d();
    let dp = d % &(p - &one);
    let dq = d % &(q - &one);
    let qi = q.modpow(&(p - &two), p);
    (dp, dq, qi)
}

pub fn ExportSpki(key_type: KeyType, material: &[u8]) -> Result<Vec<u8>, Status> {
    if key_type != KeyType::Public {
        return Err(Status::ErrorUnexpectedKeyType());
    }
    PublicMaterial(&PublicKey(material)?)
}

pub fn ExportPkcs8(key_type: KeyType, material: &[u8]) -> Result<Vec<u8>, Status> {
    if key_type != KeyType::Private {
        return Err(Status::ErrorUnexpectedKeyType());
    }
    PrivateMaterial(&PrivateKey(material)?)
}

/// jwk.cc WriteRsaPublicKeyJwk / WriteRsaPrivateKeyJwk (kty, n, e and the
/// private members; alg, key_ops and ext are the bindings').
pub fn ExportJwk(key_type: KeyType, material: &[u8]) -> Result<Vec<(&'static str, String)>, Status> {
    let mut members = vec![("kty", "RSA".to_owned())];
    if key_type == KeyType::Public {
        let public = PublicKey(material)?;
        members.push(("n", jwk::Encode(&public.n().to_bytes_be())));
        members.push(("e", jwk::Encode(&public.e().to_bytes_be())));
        return Ok(members);
    }
    let private = PrivateKey(material)?;
    if private.primes().len() != 2 {
        return Err(Status::ErrorUnsupported());
    }
    let (dp, dq, qi) = CrtParameters(&private);
    members.push(("n", jwk::Encode(&private.n().to_bytes_be())));
    members.push(("e", jwk::Encode(&private.e().to_bytes_be())));
    members.push(("d", jwk::Encode(&private.d().to_bytes_be())));
    members.push(("p", jwk::Encode(&private.primes()[0].to_bytes_be())));
    members.push(("q", jwk::Encode(&private.primes()[1].to_bytes_be())));
    members.push(("dp", jwk::Encode(&dp.to_bytes_be())));
    members.push(("dq", jwk::Encode(&dq.to_bytes_be())));
    members.push(("qi", jwk::Encode(&qi.to_bytes_be())));
    Ok(members)
}

/// rsa_ssa.cc / rsa_sign.cc Sign (RSASSA-PKCS1-v1_5).
pub fn Pkcs1Sign(material: &[u8], hash: HashAlgorithm, data: &[u8]) -> Result<Vec<u8>, Status> {
    let private = PrivateKey(material)?;
    private
        .sign(Pkcs1v15(hash), &hash.Digest(data))
        .map_err(|_| Status::OperationError())
}

pub fn Pkcs1Verify(material: &[u8], hash: HashAlgorithm, data: &[u8], signature: &[u8]) -> Result<bool, Status> {
    let public = PublicKey(material)?;
    Ok(public.verify(Pkcs1v15(hash), &hash.Digest(data), signature).is_ok())
}

/// rsa_pss.cc Sign / Verify.
pub fn PssSign(material: &[u8], hash: HashAlgorithm, salt_length: f64, data: &[u8]) -> Result<Vec<u8>, Status> {
    let private = PrivateKey(material)?;
    private
        .sign_with_rng(&mut SystemRandom, PssScheme(hash, salt_length as usize), &hash.Digest(data))
        .map_err(|_| Status::OperationError())
}

pub fn PssVerify(
    material: &[u8],
    hash: HashAlgorithm,
    salt_length: f64,
    data: &[u8],
    signature: &[u8],
) -> Result<bool, Status> {
    let public = PublicKey(material)?;
    Ok(public
        .verify(PssScheme(hash, salt_length as usize), &hash.Digest(data), signature)
        .is_ok())
}

/// rsa_oaep.cc Encrypt / Decrypt.
pub fn OaepEncrypt(material: &[u8], hash: HashAlgorithm, label: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let public = PublicKey(material)?;
    public
        .encrypt(&mut SystemRandom, OaepScheme(hash, label)?, data)
        .map_err(|_| Status::OperationError())
}

pub fn OaepDecrypt(material: &[u8], hash: HashAlgorithm, label: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let private = PrivateKey(material)?;
    private
        .decrypt(OaepScheme(hash, label)?, data)
        .map_err(|_| Status::OperationError())
}
