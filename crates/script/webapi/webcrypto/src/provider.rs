//! Browser-side equivalent of Blink's WebCrypto service. Only normalized,
//! owned values cross the boundary. The binding retains the JS callback.
use crate::{HashAlgorithm, KeyType, Outcome, Status};

pub type CryptoError = Status;
pub type CryptoCompletion = Box<dyn FnOnce(Result<Outcome, CryptoError>) + Send>;

pub trait CryptoProvider: Send + Sync {
    /// Fill the entire slice from a cryptographically secure source or fail.
    fn fill_random(&self, output: &mut [u8]) -> Result<(), CryptoError>;

    /// Complete exactly once, on any thread. The execution context schedules
    /// settlement on its own task runner even for an inline completion.
    fn execute(&self, operation: CryptoOperation, completion: CryptoCompletion);
}

/// Web API entropy is always available. A selected provider's failure
/// must reach the caller without retrying through another source.
pub fn fill_random(
    provider: Option<&dyn CryptoProvider>,
    output: &mut [u8],
) -> Result<(), CryptoError> {
    match provider {
        Some(provider) => provider.fill_random(output),
        None => system_random(output),
    }
}

fn system_random(output: &mut [u8]) -> Result<(), CryptoError> {
    getrandom::fill(output).map_err(|_| Status::OperationError())
}

/// The default RustCrypto implementation, selected only by the embedding.
#[derive(Default)]
pub struct DefaultCryptoProvider;

impl CryptoProvider for DefaultCryptoProvider {
    fn fill_random(&self, output: &mut [u8]) -> Result<(), CryptoError> {
        system_random(output)
    }

    fn execute(&self, operation: CryptoOperation, completion: CryptoCompletion) {
        crate::post(operation, completion);
    }
}

/// Blink's normalized operations. The bindings already compose wrapKey,
/// unwrapKey and deriveKey out of these steps. Do not log key material.
pub enum CryptoOperation {
    Digest {
        algorithm: HashAlgorithm,
        data: Vec<u8>,
    },
    Encrypt(CipherRequest),
    Decrypt(CipherRequest),
    Sign(SignatureRequest),
    Verify {
        request: SignatureRequest,
        signature: Vec<u8>,
    },
    GenerateKey(KeyAlgorithm),
    ImportKey {
        algorithm: KeyAlgorithm,
        format: String,
        data: Vec<u8>,
        jwk: Vec<(String, String)>,
    },
    ExportKey {
        format: String,
        key: Key,
    },
    DeriveBits(DeriveRequest),
}

/// An input CryptoKey's serialized handle, in the binding's existing
/// structured-clone format. KeyData describes newly created keys instead.
pub struct Key {
    pub key_type: KeyType,
    pub algorithm: String,
    pub material: Vec<u8>,
    pub hash: Option<HashAlgorithm>,
    pub curve: Option<String>,
}

pub struct CipherRequest {
    pub key: Key,
    pub data: Vec<u8>,
    pub algorithm: CipherAlgorithm,
}

pub enum CipherAlgorithm {
    AesCbc {
        iv: Vec<u8>,
    },
    AesCtr {
        counter: Vec<u8>,
        length: u8,
    },
    AesGcm {
        iv: Vec<u8>,
        additional_data: Vec<u8>,
        tag_length: u8,
    },
    AesKw,
    RsaOaep {
        label: Vec<u8>,
    },
}

pub struct SignatureRequest {
    pub key: Key,
    pub data: Vec<u8>,
    pub algorithm: SignatureAlgorithm,
}

pub enum SignatureAlgorithm {
    Hmac,
    RsassaPkcs1V15,
    RsaPss { salt_length: u32 },
    Ecdsa { hash: HashAlgorithm },
    Ed25519,
}

pub struct KeyAlgorithm {
    pub name: String,
    pub length: Option<u32>,
    pub hash: Option<HashAlgorithm>,
    pub modulus_length: Option<u32>,
    pub public_exponent: Vec<u8>,
    pub named_curve: Option<String>,
}

pub struct DeriveRequest {
    pub key: Key,
    pub length: Option<usize>,
    pub algorithm: DeriveAlgorithm,
}

pub enum DeriveAlgorithm {
    Pbkdf2 {
        hash: HashAlgorithm,
        salt: Vec<u8>,
        iterations: u32,
    },
    Hkdf {
        hash: HashAlgorithm,
        salt: Vec<u8>,
        info: Vec<u8>,
    },
    Ecdh {
        public: Key,
    },
    X25519 {
        public: Key,
    },
}
