//! The AES modes of components/webcrypto/algorithms (aes_cbc.cc, aes_ctr.cc,
//! aes_gcm.cc, aes_kw.cc) over the AES block cipher. Chromium supports only
//! 128- and 256-bit AES keys (aes.cc: 192-bit keys are rejected).

use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::{Aes128, Aes256, Block};
use ghash::universal_hash::generic_array::GenericArray;
use ghash::universal_hash::{KeyInit as _, UniversalHash};
use ghash::GHash;

use crate::hashing::ConstantTimeEquals;
use crate::status::Status;

enum AesCipher {
    Aes128(Aes128),
    Aes256(Aes256),
}

impl AesCipher {
    fn New(key: &[u8]) -> Result<Self, Status> {
        match key.len() {
            16 => Aes128::new_from_slice(key)
                .map(Self::Aes128)
                .map_err(|_| Status::ErrorUnexpected()),
            32 => Aes256::new_from_slice(key)
                .map(Self::Aes256)
                .map_err(|_| Status::ErrorUnexpected()),
            24 => Err(Status::ErrorAes192BitUnsupported()),
            _ => Err(Status::ErrorImportAesKeyLength()),
        }
    }
    fn Encrypt(&self, block: &mut [u8; 16]) {
        let block = Block::from_mut_slice(block);
        match self {
            Self::Aes128(cipher) => cipher.encrypt_block(block),
            Self::Aes256(cipher) => cipher.encrypt_block(block),
        }
    }
    fn Decrypt(&self, block: &mut [u8; 16]) {
        let block = Block::from_mut_slice(block);
        match self {
            Self::Aes128(cipher) => cipher.decrypt_block(block),
            Self::Aes256(cipher) => cipher.decrypt_block(block),
        }
    }
}

/// aes.cc VerifyAesKeyLengthForImport.
pub fn CheckImportKeyLength(length: usize) -> Result<(), Status> {
    match length {
        16 | 32 => Ok(()),
        24 => Err(Status::ErrorAes192BitUnsupported()),
        _ => Err(Status::ErrorImportAesKeyLength()),
    }
}

/// aes.cc GetAesKeyGenLengthInBits.
pub fn CheckGenerateKeyLength(bits: f64) -> Result<usize, Status> {
    if bits == 128.0 || bits == 256.0 {
        Ok(bits as usize / 8)
    } else if bits == 192.0 {
        Err(Status::ErrorAes192BitUnsupported())
    } else {
        Err(Status::ErrorGenerateAesKeyLength())
    }
}

fn Block16(bytes: &[u8]) -> [u8; 16] {
    let mut block = [0u8; 16];
    block.copy_from_slice(&bytes[..16]);
    block
}

/// aes_cbc.cc AesCbcEncryptDecrypt (encrypt): PKCS#7 padding.
pub fn CbcEncrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    if iv.len() != 16 {
        return Err(Status::ErrorIncorrectSizeAesCbcIv());
    }
    let padding = 16 - data.len() % 16;
    let mut padded = data.to_vec();
    padded.extend(std::iter::repeat(padding as u8).take(padding));
    let mut previous = Block16(iv);
    let mut out = Vec::with_capacity(padded.len());
    for chunk in padded.chunks(16) {
        let mut block = [0u8; 16];
        for index in 0..16 {
            block[index] = chunk[index] ^ previous[index];
        }
        cipher.Encrypt(&mut block);
        out.extend_from_slice(&block);
        previous = block;
    }
    Ok(out)
}

/// aes_cbc.cc AesCbcEncryptDecrypt (decrypt): a length that is not a
/// positive multiple of the block size or bad padding fails the operation.
pub fn CbcDecrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    if iv.len() != 16 {
        return Err(Status::ErrorIncorrectSizeAesCbcIv());
    }
    if data.is_empty() || data.len() % 16 != 0 {
        return Err(Status::OperationError());
    }
    let mut previous = Block16(iv);
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let ciphertext = Block16(chunk);
        let mut block = ciphertext;
        cipher.Decrypt(&mut block);
        for index in 0..16 {
            block[index] ^= previous[index];
        }
        out.extend_from_slice(&block);
        previous = ciphertext;
    }
    let padding = *out.last().unwrap_or(&0) as usize;
    if padding == 0 || padding > 16 || out[out.len() - padding..].iter().any(|&byte| byte as usize != padding) {
        return Err(Status::OperationError());
    }
    out.truncate(out.len() - padding);
    Ok(out)
}

/// aes_ctr.cc AesCtrEncryptDecrypt: the rightmost `length_bits` bits of
/// `counter` are the block counter, which wraps within those bits; an input
/// that would reuse a counter value fails.
pub fn CtrCrypt(key: &[u8], counter: &[u8], length_bits: f64, data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    if counter.len() != 16 {
        return Err(Status::ErrorIncorrectSizeAesCtrCounter());
    }
    if !(1.0..=128.0).contains(&length_bits) {
        return Err(Status::ErrorInvalidAesCtrCounterLength());
    }
    let length_bits = length_bits as u32;
    let blocks = data.len().div_ceil(16) as u128;
    if length_bits < 128 && blocks > (1u128 << length_bits) {
        return Err(Status::ErrorAesCtrInputTooLongCounterRepeated());
    }
    let mask = if length_bits == 128 {
        u128::MAX
    } else {
        (1u128 << length_bits) - 1
    };
    let initial = u128::from_be_bytes(Block16(counter));
    let nonce = initial & !mask;
    let mut count = initial & mask;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut keystream = (nonce | count).to_be_bytes();
        cipher.Encrypt(&mut keystream);
        out.extend(chunk.iter().zip(keystream).map(|(byte, key)| byte ^ key));
        count = count.wrapping_add(1) & mask;
    }
    Ok(out)
}

/// The GCM tag lengths Web Crypto allows (aes_gcm.cc).
fn GcmTagBytes(tag_bits: f64) -> Result<usize, Status> {
    match tag_bits as u32 {
        bits @ (32 | 64 | 96 | 104 | 112 | 120 | 128) if tag_bits.fract() == 0.0 => Ok(bits as usize / 8),
        _ => Err(Status::ErrorInvalidAesGcmTagLength()),
    }
}

/// GCM (NIST SP 800-38D) over AES: the keystream XOR of `input` from
/// inc32(J0) and the full authentication tag over the ciphertext.
fn GcmCore(cipher: &AesCipher, iv: &[u8], aad: &[u8], input: &[u8], encrypt: bool) -> (Vec<u8>, [u8; 16]) {
    let mut hash_key = [0u8; 16];
    cipher.Encrypt(&mut hash_key);
    let j0 = if iv.len() == 12 {
        let mut block = [0u8; 16];
        block[..12].copy_from_slice(iv);
        block[15] = 1;
        block
    } else {
        let mut ghash = GHash::new(GenericArray::from_slice(&hash_key));
        ghash.update_padded(iv);
        let mut lengths = [0u8; 16];
        lengths[8..].copy_from_slice(&((iv.len() as u64) * 8).to_be_bytes());
        ghash.update(&[GenericArray::clone_from_slice(&lengths)]);
        let mut block = [0u8; 16];
        block.copy_from_slice(&ghash.finalize());
        block
    };
    let mut counter = j0;
    let mut output = Vec::with_capacity(input.len());
    for chunk in input.chunks(16) {
        let value = u32::from_be_bytes([counter[12], counter[13], counter[14], counter[15]]).wrapping_add(1);
        counter[12..].copy_from_slice(&value.to_be_bytes());
        let mut keystream = counter;
        cipher.Encrypt(&mut keystream);
        output.extend(chunk.iter().zip(keystream).map(|(byte, key)| byte ^ key));
    }
    let ciphertext: &[u8] = if encrypt { &output } else { input };
    let mut ghash = GHash::new(GenericArray::from_slice(&hash_key));
    ghash.update_padded(aad);
    ghash.update_padded(ciphertext);
    let mut lengths = [0u8; 16];
    lengths[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
    lengths[8..].copy_from_slice(&((ciphertext.len() as u64) * 8).to_be_bytes());
    ghash.update(&[GenericArray::clone_from_slice(&lengths)]);
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&ghash.finalize());
    let mut mask = j0;
    cipher.Encrypt(&mut mask);
    for (byte, key) in tag.iter_mut().zip(mask) {
        *byte ^= key;
    }
    (output, tag)
}

/// aes_gcm.cc (encrypt): the ciphertext followed by the tag.
pub fn GcmEncrypt(key: &[u8], iv: &[u8], aad: &[u8], tag_bits: f64, data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    let tag_bytes = GcmTagBytes(tag_bits)?;
    if iv.is_empty() {
        return Err(Status::OperationError());
    }
    let (mut out, tag) = GcmCore(&cipher, iv, aad, data, true);
    out.extend_from_slice(&tag[..tag_bytes]);
    Ok(out)
}

/// aes_gcm.cc (decrypt): the trailing tag must authenticate the rest.
pub fn GcmDecrypt(key: &[u8], iv: &[u8], aad: &[u8], tag_bits: f64, data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    let tag_bytes = GcmTagBytes(tag_bits)?;
    if iv.is_empty() || data.len() < tag_bytes {
        return Err(Status::OperationError());
    }
    let (ciphertext, expected) = data.split_at(data.len() - tag_bytes);
    let (plaintext, tag) = GcmCore(&cipher, iv, aad, ciphertext, false);
    if !ConstantTimeEquals(&tag[..tag_bytes], expected) {
        return Err(Status::OperationError());
    }
    Ok(plaintext)
}

const KEY_WRAP_IV: [u8; 8] = [0xA6; 8];

/// aes_kw.cc (wrap, RFC 3394 section 2.2.1).
pub fn KeyWrap(key: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    if data.len() < 16 {
        return Err(Status::ErrorDataTooSmall());
    }
    if data.len() % 8 != 0 {
        return Err(Status::ErrorInvalidAesKwDataLength());
    }
    let count = data.len() / 8;
    let mut a = KEY_WRAP_IV;
    let mut r: Vec<[u8; 8]> = data
        .chunks(8)
        .map(|chunk| {
            let mut word = [0u8; 8];
            word.copy_from_slice(chunk);
            word
        })
        .collect();
    for j in 0..6 {
        for i in 0..count {
            let mut block = [0u8; 16];
            block[..8].copy_from_slice(&a);
            block[8..].copy_from_slice(&r[i]);
            cipher.Encrypt(&mut block);
            let t = ((count * j + i + 1) as u64).to_be_bytes();
            for index in 0..8 {
                a[index] = block[index] ^ t[index];
            }
            r[i].copy_from_slice(&block[8..]);
        }
    }
    let mut out = a.to_vec();
    for word in r {
        out.extend_from_slice(&word);
    }
    Ok(out)
}

/// aes_kw.cc (unwrap, RFC 3394 section 2.2.2): the integrity check value
/// must come back.
pub fn KeyUnwrap(key: &[u8], data: &[u8]) -> Result<Vec<u8>, Status> {
    let cipher = AesCipher::New(key)?;
    if data.len() < 24 {
        return Err(Status::ErrorDataTooSmall());
    }
    if data.len() % 8 != 0 {
        return Err(Status::ErrorInvalidAesKwDataLength());
    }
    let count = data.len() / 8 - 1;
    let mut a = [0u8; 8];
    a.copy_from_slice(&data[..8]);
    let mut r: Vec<[u8; 8]> = data[8..]
        .chunks(8)
        .map(|chunk| {
            let mut word = [0u8; 8];
            word.copy_from_slice(chunk);
            word
        })
        .collect();
    for j in (0..6).rev() {
        for i in (0..count).rev() {
            let t = ((count * j + i + 1) as u64).to_be_bytes();
            let mut block = [0u8; 16];
            for index in 0..8 {
                block[index] = a[index] ^ t[index];
            }
            block[8..].copy_from_slice(&r[i]);
            cipher.Decrypt(&mut block);
            a.copy_from_slice(&block[..8]);
            r[i].copy_from_slice(&block[8..]);
        }
    }
    if !ConstantTimeEquals(&a, &KEY_WRAP_IV) {
        return Err(Status::OperationError());
    }
    Ok(r.concat())
}
