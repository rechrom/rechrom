//! The operating system's entropy as the RustCrypto random source
//! (BoringSSL's RAND_bytes in Chromium's webcrypto, crypto::RandBytes).

use rand_core::{CryptoRng, RngCore};

pub struct SystemRandom;

/// crypto::RandBytes.
pub fn RandomBytes(length: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; length];
    SystemRandom.fill_bytes(&mut bytes);
    bytes
}

impl RngCore for SystemRandom {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0u8; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }
    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0u8; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        getrandom::fill(dest).expect("the system entropy source failed");
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl CryptoRng for SystemRandom {}
