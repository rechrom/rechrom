//! Sparse internal ID tables. The hash table stores only slot numbers, so
//! probing and rehashing are shared across all payloads with the same key
//! and hash policy. Dense rows keep iteration proportional to the live count.
//! Each row repeats its ID to repair the index after swap removal. Prefer a
//! regular HashMap for tiny payloads or maps with custom allocators.

use std::collections::{hash_map::Entry, HashMap};
use std::hash::{BuildHasher, Hash, RandomState};

#[derive(Clone, Debug)]
pub struct IdMap<K, V, S = RandomState> {
    index: HashMap<K, usize, S>,
    rows: Vec<(K, V)>,
}

impl<K, V, S: Default> Default for IdMap<K, V, S> {
    fn default() -> Self {
        Self {
            index: HashMap::with_hasher(S::default()),
            rows: Vec::new(),
        }
    }
}

impl<K, V> IdMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }
}

impl<K, V, S> IdMap<K, V, S> {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn clear(&mut self) {
        self.index.clear();
        self.rows.clear();
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&K, &V)> {
        self.rows.iter().map(|(id, value)| (id, value))
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = &K> {
        self.rows.iter().map(|(id, _)| id)
    }

    pub fn into_values(self) -> impl ExactSizeIterator<Item = V> {
        self.rows.into_iter().map(|(_, value)| value)
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.rows.iter().map(|(_, value)| value)
    }
}

// Keep the insertion path independent of V even in size-optimized builds.
#[inline(never)]
fn slot_for_insert<K: Eq + Hash, S: BuildHasher>(
    index: &mut HashMap<K, usize, S>,
    key: K,
    next: usize,
) -> usize {
    *index.entry(key).or_insert(next)
}

impl<K: Copy + Eq + Hash, V, S: BuildHasher> IdMap<K, V, S> {
    pub fn contains_key(&self, key: &K) -> bool {
        self.index.contains_key(key)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let slot = *self.index.get(key)?;
        Some(&self.rows[slot].1)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let slot = *self.index.get(key)?;
        Some(&mut self.rows[slot].1)
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let slot = slot_for_insert(&mut self.index, key, self.rows.len());
        if slot == self.rows.len() {
            self.rows.push((key, value));
            None
        } else {
            Some(std::mem::replace(&mut self.rows[slot].1, value))
        }
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let slot = self.index.remove(key)?;
        let (_, value) = self.rows.swap_remove(slot);
        if let Some((moved, _)) = self.rows.get(slot) {
            *self.index.get_mut(moved).expect("missing moved ID") = slot;
        }
        Some(value)
    }

    /// Keep matching rows in place. As with remove, iteration order can change.
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        let mut slot = 0;
        while slot < self.rows.len() {
            let (key, value) = &mut self.rows[slot];
            if keep(key, value) {
                slot += 1;
            } else {
                // Repair the index before dropping the value. The last row
                // moved into this slot has not yet been visited.
                let id = *key;
                self.remove(&id);
            }
        }
    }

    pub fn entry(&mut self, key: K) -> IdEntry<'_, K, V> {
        IdEntry {
            slot: self.index.entry(key),
            rows: &mut self.rows,
        }
    }
}

pub struct IdEntry<'a, K, V> {
    slot: Entry<'a, K, usize>,
    rows: &'a mut Vec<(K, V)>,
}

impl<'a, K: Copy, V> IdEntry<'a, K, V> {
    pub fn or_default(self) -> &'a mut V
    where
        V: Default,
    {
        self.or_insert_with(V::default)
    }

    pub fn or_insert_with(self, make: impl FnOnce() -> V) -> &'a mut V {
        let slot = match self.slot {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let slot = self.rows.len();
                self.rows.push((*entry.key(), make()));
                entry.insert(slot);
                slot
            }
        };
        &mut self.rows[slot].1
    }
}
