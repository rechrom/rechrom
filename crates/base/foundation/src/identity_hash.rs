//! Hash containers for engine-internal keys.
//!
//! Blink's WTF hash tables hash pointer, integer and AtomicString keys with the
//! compact functions in `wtf/hash_functions.h` (and the string's cached hash,
//! `wtf/text/atomic_string_hash.h`), never with a keyed cryptographic hash.
//! Rust's default `HashMap` uses a keyed SipHash-1-3 hasher, which costs a
//! measurable share of style matching and recalc for keys produced inside the
//! rendering lifecycle: resident pointers, node indices, sheet identities,
//! interned atoms and the short strings the selector document interns. These
//! maps are internal to the engine, so HashDoS resistance buys nothing.
//!
//! The hasher is the multiply-rotate scheme of rustc's FxHasher (the same
//! family WTF's `HashInt`/`PtrHash` belong to): each word is folded in with one
//! rotate, xor and multiply, byte input is consumed eight bytes at a time, and
//! `finish` rotates the product so the well-mixed high bits reach the low bits
//! hashbrown selects buckets with. Equality remains the final authority in
//! `HashMap`/`HashSet`.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[allow(non_upper_case_globals)]
const kSeed: u64 = 0x9e37_79b1_85eb_ca87;

#[derive(Default, Clone, Copy)]
pub struct TrustedIdentityHasher(u64);

impl TrustedIdentityHasher {
    #[inline]
    fn add_to_hash(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(kSeed);
    }
}

impl Hasher for TrustedIdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        // Pointer and page-aligned keys have zero low bits, and a product's
        // low bits depend only on the operand's low bits. Bring the high bits
        // (which depend on every input bit) down to the bucket index.
        self.0.rotate_left(26)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.add_to_hash(u64::from_le_bytes(chunk.try_into().unwrap()));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rest.len()].copy_from_slice(rest);
            // Fold the tail length in so "a" and "a\0" stay distinct.
            self.add_to_hash(u64::from_le_bytes(tail) ^ ((rest.len() as u64) << 56));
        }
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.add_to_hash(u64::from(value));
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.add_to_hash(u64::from(value));
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.add_to_hash(u64::from(value));
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.add_to_hash(value);
    }

    #[inline]
    fn write_u128(&mut self, value: u128) {
        self.add_to_hash(value as u64);
        self.add_to_hash((value >> 64) as u64);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.add_to_hash(value as u64);
    }
}

pub type TrustedIdentityBuildHasher = BuildHasherDefault<TrustedIdentityHasher>;
pub type TrustedIdentityHashMap<K, V> = HashMap<K, V, TrustedIdentityBuildHasher>;
pub type TrustedIdentityHashSet<K> = HashSet<K, TrustedIdentityBuildHasher>;

/// Shared index for sparse engine-owned ID tables with distinct payloads.
pub type TrustedIdMap<K, V> = base_containers::IdMap<K, V, TrustedIdentityBuildHasher>;
