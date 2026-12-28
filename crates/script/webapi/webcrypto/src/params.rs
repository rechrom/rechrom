//! Convert normalized Blink parameters at the boundary. Providers receive
//! owned operations with no references to a realm or a JS object.
use crate::{
    CipherAlgorithm, CipherRequest, CryptoOperation, DeriveAlgorithm, DeriveRequest, HashAlgorithm,
    Key, KeyAlgorithm, KeyType, SignatureAlgorithm, SignatureRequest, Status,
};
use std::collections::HashMap;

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

    fn take_bytes(&mut self, name: &str) -> Vec<u8> {
        match self.values.remove(name) {
            Some(Value::Bytes(bytes)) => bytes,
            _ => Vec::new(),
        }
    }

    fn key(&mut self, prefix: &str) -> Result<Key, Status> {
        let key_type = match self.Text(&format!("{prefix}.type")) {
            Some("secret") => KeyType::Secret,
            Some("public") => KeyType::Public,
            Some("private") => KeyType::Private,
            _ => return Err(Status::ErrorUnexpected()),
        };
        Ok(Key {
            key_type,
            algorithm: self
                .Text(&format!("{prefix}.algorithm"))
                .unwrap_or("")
                .to_owned(),
            material: self.take_bytes(&format!("{prefix}.material")),
            hash: self
                .Text(&format!("{prefix}.hash"))
                .and_then(HashAlgorithm::FromName),
            curve: self
                .Text(&format!("{prefix}.namedCurve"))
                .map(str::to_owned),
        })
    }

    fn hash(&self) -> Result<HashAlgorithm, Status> {
        self.Text("hash")
            .and_then(HashAlgorithm::FromName)
            .ok_or_else(Status::ErrorUnexpected)
    }

    fn key_algorithm(&mut self, name: String) -> KeyAlgorithm {
        KeyAlgorithm {
            name,
            hash: self.Text("hash").and_then(HashAlgorithm::FromName),
            length: self.Number("length").map(|n| n as u32),
            modulus_length: self.Number("modulusLength").map(|n| n as u32),
            public_exponent: self.take_bytes("publicExponent"),
            named_curve: self.Text("namedCurve").map(str::to_owned),
        }
    }
}

impl TryFrom<Params> for CryptoOperation {
    type Error = Status;

    fn try_from(mut p: Params) -> Result<Self, Status> {
        let name = p.Text("name").unwrap_or("").to_owned();
        match p.Text("op").unwrap_or("") {
            "digest" => Ok(Self::Digest {
                algorithm: HashAlgorithm::FromName(&name).ok_or_else(Status::ErrorUnsupported)?,
                data: p.take_bytes("data"),
            }),
            "encrypt" | "decrypt" => {
                use CipherAlgorithm::*;
                let algorithm = match name.as_str() {
                    "AES-CBC" => AesCbc {
                        iv: p.take_bytes("iv"),
                    },
                    "AES-CTR" => AesCtr {
                        counter: p.take_bytes("counter"),
                        length: p.Number("length").unwrap_or(0.0) as u8,
                    },
                    "AES-GCM" => AesGcm {
                        iv: p.take_bytes("iv"),
                        additional_data: p.take_bytes("additionalData"),
                        tag_length: p.Number("tagLength").unwrap_or(128.0) as u8,
                    },
                    "AES-KW" => AesKw,
                    "RSA-OAEP" => RsaOaep {
                        label: p.take_bytes("label"),
                    },
                    _ => return Err(Status::ErrorUnsupported()),
                };
                let request = CipherRequest {
                    key: p.key("key")?,
                    data: p.take_bytes("data"),
                    algorithm,
                };
                Ok(if p.Text("op") == Some("encrypt") {
                    Self::Encrypt(request)
                } else {
                    Self::Decrypt(request)
                })
            }
            "sign" | "verify" => {
                use SignatureAlgorithm::*;
                let algorithm = match name.as_str() {
                    "HMAC" => Hmac,
                    "RSASSA-PKCS1-v1_5" => RsassaPkcs1V15,
                    "RSA-PSS" => RsaPss {
                        salt_length: p.Number("saltLength").unwrap_or(0.0) as u32,
                    },
                    "ECDSA" => Ecdsa { hash: p.hash()? },
                    "Ed25519" => Ed25519,
                    _ => return Err(Status::ErrorUnsupported()),
                };
                let request = SignatureRequest {
                    key: p.key("key")?,
                    data: p.take_bytes("data"),
                    algorithm,
                };
                Ok(if p.Text("op") == Some("sign") {
                    Self::Sign(request)
                } else {
                    Self::Verify {
                        request,
                        signature: p.take_bytes("signature"),
                    }
                })
            }
            "generateKey" => Ok(Self::GenerateKey(p.key_algorithm(name))),
            "importKey" => Ok(Self::ImportKey {
                algorithm: p.key_algorithm(name),
                format: p.Text("format").unwrap_or("").to_owned(),
                data: p.take_bytes("keyData"),
                jwk: p
                    .values
                    .into_iter()
                    .filter_map(|(key, value)| {
                        let Value::Text(value) = value else {
                            return None;
                        };
                        Some((key.strip_prefix("jwk.")?.to_owned(), value))
                    })
                    .collect(),
            }),
            "exportKey" => Ok(Self::ExportKey {
                format: p.Text("format").unwrap_or("").to_owned(),
                key: p.key("key")?,
            }),
            "deriveBits" => {
                use DeriveAlgorithm::*;
                let algorithm = match name.as_str() {
                    "PBKDF2" => Pbkdf2 {
                        hash: p.hash()?,
                        salt: p.take_bytes("salt"),
                        iterations: p.Number("iterations").unwrap_or(0.0) as u32,
                    },
                    "HKDF" => Hkdf {
                        hash: p.hash()?,
                        salt: p.take_bytes("salt"),
                        info: p.take_bytes("info"),
                    },
                    "ECDH" => Ecdh {
                        public: p.key("public")?,
                    },
                    "X25519" => X25519 {
                        public: p.key("public")?,
                    },
                    _ => return Err(Status::ErrorUnsupported()),
                };
                Ok(Self::DeriveBits(DeriveRequest {
                    key: p.key("key")?,
                    length: p.Number("length").map(|n| n as usize),
                    algorithm,
                }))
            }
            _ => Err(Status::ErrorUnsupported()),
        }
    }
}
