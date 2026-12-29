// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Storage for the pseudo keys in Blink's RuleInvalidationData and StyleEngine.
//! Keep PseudoType order when visiting several changes in a single update.
use super::PseudoType;

const WORDS: usize = (PseudoType::kPseudoSkeleton as usize + 1).div_ceil(u64::BITS as usize);

/// Like base::EnumSet, only the bounded enum domain costs space. No allocation
/// during selector feature collection, including nested selector lists.
#[derive(Clone, Copy, Default)]
pub struct PseudoTypeSet([u64; WORDS]);

impl PseudoTypeSet {
    pub fn is_empty(&self) -> bool {
        self.0 == [0; WORDS]
    }

    pub fn contains(&self, key: &PseudoType) -> bool {
        let i = *key as usize;
        self.0[i / 64] & (1 << (i % 64)) != 0
    }

    pub fn insert(&mut self, key: PseudoType) {
        let i = key as usize;
        self.0[i / 64] |= 1 << (i % 64);
    }

    pub fn remove(&mut self, key: &PseudoType) {
        let i = *key as usize;
        self.0[i / 64] &= !(1 << (i % 64));
    }

    pub fn union_with(&mut self, other: Self) {
        for (word, bits) in self.0.iter_mut().zip(other.0) {
            *word |= bits;
        }
    }

    pub fn iter(self) -> impl Iterator<Item = PseudoType> {
        self.0.into_iter().enumerate().flat_map(|(i, mut word)| {
            std::iter::from_fn(move || {
                if word == 0 {
                    return None;
                }
                let bit = word.trailing_zeros();
                word &= word - 1;
                Some(PseudoType::from_bits(i as u32 * 64 + bit))
            })
        })
    }

    pub fn retain(&mut self, keep: impl Fn(PseudoType) -> bool) {
        for key in self.iter() {
            if !keep(key) {
                self.remove(&key);
            }
        }
    }
}

/// Payloads are sparse (usually only a few pseudo-classes per rule set).
/// Store them in enum order without reserving a slot per possible pseudo.
pub struct PseudoTypeMap<T>(Vec<(PseudoType, T)>);

impl<T> Default for PseudoTypeMap<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> PseudoTypeMap<T> {
    pub fn entries(&self) -> &[(PseudoType, T)] {
        &self.0
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn index(&self, key: &PseudoType) -> Result<usize, usize> {
        self.0.binary_search_by_key(key, |entry| entry.0)
    }

    pub fn get(&self, key: &PseudoType) -> Option<&T> {
        self.index(key).ok().map(|i| &self.0[i].1)
    }

    pub fn get_or_insert_with(&mut self, key: PseudoType, make: impl FnOnce() -> T) -> &mut T {
        let i = match self.index(&key) {
            Ok(i) => i,
            Err(i) => {
                self.0.insert(i, (key, make()));
                i
            }
        };
        &mut self.0[i].1
    }
}
