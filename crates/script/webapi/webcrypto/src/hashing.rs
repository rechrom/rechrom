//! The SHA digests and the hash-based algorithms over them
//! (components/webcrypto/algorithms/sha.cc, hmac.cc, pbkdf2.cc, hkdf.cc).

use digest::Digest;

/// The Web Crypto hash algorithms (blink::WebCryptoAlgorithmId kSha*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

macro_rules! with_digest {
    ($hash:expr, |$digest:ident| $body:expr) => {
        match $hash {
            HashAlgorithm::Sha1 => {
                type $digest = crate::sha1::Sha1;
                $body
            }
            HashAlgorithm::Sha256 => {
                type $digest = sha2::Sha256;
                $body
            }
            HashAlgorithm::Sha384 => {
                type $digest = sha2::Sha384;
                $body
            }
            HashAlgorithm::Sha512 => {
                type $digest = sha2::Sha512;
                $body
            }
        }
    };
}
pub(crate) use with_digest;

impl HashAlgorithm {
    /// The normalized algorithm name (normalize_algorithm.cc).
    pub fn FromName(name: &str) -> Option<Self> {
        match name {
            "SHA-1" => Some(Self::Sha1),
            "SHA-256" => Some(Self::Sha256),
            "SHA-384" => Some(Self::Sha384),
            "SHA-512" => Some(Self::Sha512),
            _ => None,
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha384 => "SHA-384",
            Self::Sha512 => "SHA-512",
        }
    }
    /// The digest length in bytes.
    pub fn OutputLength(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }
    /// The block size in bits (hmac.cc GetDigestBlockSizeBits: the default
    /// HMAC key length).
    pub fn BlockBits(self) -> u32 {
        match self {
            Self::Sha1 | Self::Sha256 => 512,
            Self::Sha384 | Self::Sha512 => 1024,
        }
    }
    fn BlockSize(self) -> usize {
        (self.BlockBits() / 8) as usize
    }
    /// sha.cc DigestImpl.
    pub fn Digest(self, data: &[u8]) -> Vec<u8> {
        with_digest!(self, |D| <D as Digest>::digest(data).to_vec())
    }
}

/// HMAC (RFC 2104) with its keyed inner and outer states computed once.
struct HmacKey<D: Digest + Clone> {
    inner: D,
    outer: D,
}

impl<D: Digest + Clone> HmacKey<D> {
    fn New(block_size: usize, key: &[u8]) -> Self {
        let mut padded = if key.len() > block_size {
            <D as Digest>::digest(key).to_vec()
        } else {
            key.to_vec()
        };
        padded.resize(block_size, 0);
        let inner_pad: Vec<u8> = padded.iter().map(|byte| byte ^ 0x36).collect();
        let outer_pad: Vec<u8> = padded.iter().map(|byte| byte ^ 0x5c).collect();
        let mut inner = <D as Digest>::new();
        Digest::update(&mut inner, &inner_pad);
        let mut outer = <D as Digest>::new();
        Digest::update(&mut outer, &outer_pad);
        Self { inner, outer }
    }

    fn Mac(&self, parts: &[&[u8]]) -> Vec<u8> {
        let mut inner = self.inner.clone();
        for part in parts {
            Digest::update(&mut inner, *part);
        }
        let inner_hash = inner.finalize();
        let mut outer = self.outer.clone();
        Digest::update(&mut outer, &inner_hash);
        outer.finalize().to_vec()
    }
}

/// hmac.cc SignHmac: HMAC of the concatenated `parts`.
pub fn Hmac(hash: HashAlgorithm, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let block_size = hash.BlockSize();
    with_digest!(hash, |D| HmacKey::<D>::New(block_size, key).Mac(parts))
}

/// pbkdf2.cc DeriveBits (PKCS5_PBKDF2_HMAC, RFC 8018 section 5.2).
pub fn Pbkdf2(
    hash: HashAlgorithm,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    length: usize,
) -> Vec<u8> {
    let block_size = hash.BlockSize();
    let output_length = hash.OutputLength();
    with_digest!(hash, |D| {
        let prf = HmacKey::<D>::New(block_size, password);
        let mut out = vec![0u8; length];
        for (index, chunk) in out.chunks_mut(output_length).enumerate() {
            let block_index = (index as u32 + 1).to_be_bytes();
            let mut u = prf.Mac(&[salt, &block_index]);
            let mut t = u.clone();
            for _ in 1..iterations {
                u = prf.Mac(&[&u]);
                for (accumulated, byte) in t.iter_mut().zip(&u) {
                    *accumulated ^= byte;
                }
            }
            chunk.copy_from_slice(&t[..chunk.len()]);
        }
        out
    })
}

/// hkdf.cc DeriveBits (HKDF, RFC 5869): extract, then expand to `length`
/// bytes. The caller checked `length` <= 255 * the hash length.
pub fn Hkdf(hash: HashAlgorithm, key: &[u8], salt: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let block_size = hash.BlockSize();
    with_digest!(hash, |D| {
        let pseudo_random_key = HmacKey::<D>::New(block_size, salt).Mac(&[key]);
        let expand = HmacKey::<D>::New(block_size, &pseudo_random_key);
        let mut out = Vec::with_capacity(length);
        let mut previous: Vec<u8> = Vec::new();
        let mut counter: u8 = 1;
        while out.len() < length {
            previous = expand.Mac(&[&previous, info, &[counter]]);
            let take = (length - out.len()).min(previous.len());
            out.extend_from_slice(&previous[..take]);
            counter = counter.wrapping_add(1);
        }
        out
    })
}

/// A constant-time comparison (CRYPTO_memcmp).
pub fn ConstantTimeEquals(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter().zip(right).fold(0u8, |difference, (a, b)| difference | (a ^ b)) == 0
}
