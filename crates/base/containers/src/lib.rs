//! Chromium base/containers/flat_map.h and flat_set.h. Keep small ordered
//! indices contiguous. Insertions and removals move the suffix, so prefer
//! bulk construction for large inputs and trees for high-churn collections.

mod id_map;
pub use id_map::{IdEntry, IdMap};
mod stable_sort;
pub use stable_sort::StableSort;

use std::ops::Index;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatMap<K, V>(Vec<(K, V)>);

impl<K, V> Default for FlatMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> FlatMap<K, V> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> + ExactSizeIterator {
        self.0.iter().map(|(key, value)| (key, value))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.0.iter_mut().map(|(key, value)| (&*key, value))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + ExactSizeIterator {
        self.0.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator {
        self.0.iter().map(|(_, value)| value)
    }

    pub fn into_values(self) -> impl DoubleEndedIterator<Item = V> + ExactSizeIterator {
        self.0.into_iter().map(|(_, value)| value)
    }

    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> + ExactSizeIterator {
        self.0.iter_mut().map(|(_, value)| value)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        self.0.retain_mut(|(key, value)| keep(key, value));
    }
}

impl<K: Ord, V> FlatMap<K, V> {
    fn find(&self, key: &K) -> Result<usize, usize> {
        self.0.binary_search_by(|(k, _)| k.cmp(key))
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_ok()
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.find(key).ok().map(|i| &self.0[i].1)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.find(key).ok().map(|i| &mut self.0[i].1)
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        // Publishing a map in key order (e.g. pending scroll offsets)
        // should only append, with no search or shifting.
        if self.0.last().is_none_or(|(last, _)| *last < key) {
            self.0.push((key, value));
            return None;
        }
        match self.find(&key) {
            Ok(i) => Some(std::mem::replace(&mut self.0[i].1, value)),
            Err(i) => {
                self.0.insert(i, (key, value));
                None
            }
        }
    }

    pub fn get_or_insert_with(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        let i = match self.find(&key) {
            Ok(i) => i,
            Err(i) => {
                self.0.insert(i, (key, make()));
                i
            }
        };
        &mut self.0[i].1
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.find(key).ok().map(|i| self.0.remove(i).1)
    }
}

impl<K: Ord, V> Index<&K> for FlatMap<K, V> {
    type Output = V;
    fn index(&self, key: &K) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

impl<K: Ord, V> FromIterator<(K, V)> for FlatMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut rows: Vec<_> = iter.into_iter().collect();
        rows.stable_sort_by(|a, b| a.0.cmp(&b.0));
        // Vec::dedup_by presents the later item first. Keep the original
        // key and the last value, just like repeated map insertion.
        rows.dedup_by(|later, first| {
            if later.0 != first.0 {
                return false;
            }
            std::mem::swap(&mut first.1, &mut later.1);
            true
        });
        Self(rows)
    }
}

impl<K, V> IntoIterator for FlatMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<Self::Item>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatSet<T>(Vec<T>);

impl<T> Default for FlatSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> FlatSet<T> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
}

impl<T: Ord> FlatSet<T> {
    pub fn contains(&self, key: &T) -> bool {
        self.0.binary_search(key).is_ok()
    }

    pub fn insert(&mut self, key: T) -> bool {
        if self.0.last().is_none_or(|last| *last < key) {
            self.0.push(key);
            return true;
        }
        let Err(i) = self.0.binary_search(&key) else {
            return false;
        };
        self.0.insert(i, key);
        true
    }

    pub fn remove(&mut self, key: &T) -> bool {
        let Ok(i) = self.0.binary_search(key) else {
            return false;
        };
        self.0.remove(i);
        true
    }

    /// Merge sorted IDs in one pass instead of shifting the suffix per insertion.
    pub fn union_with(&mut self, other: &Self)
    where
        T: Copy,
    {
        let Some(first) = other.0.first() else { return };
        if self.0.last().is_none_or(|last| last < first) {
            self.0.extend_from_slice(&other.0);
            return;
        }
        let mut merged = Vec::with_capacity(self.len() + other.len());
        let mut remaining = other.0.as_slice();
        for &key in &self.0 {
            while remaining.first().is_some_and(|item| *item < key) {
                merged.push(remaining[0]);
                remaining = &remaining[1..];
            }
            if remaining.first() == Some(&key) {
                remaining = &remaining[1..];
            }
            merged.push(key);
        }
        merged.extend_from_slice(remaining);
        self.0 = merged;
    }

    pub fn difference<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a T> {
        let mut rest = other.0.as_slice();
        self.iter().filter(move |&key| {
            while rest.first().is_some_and(|v| v < key) {
                rest = &rest[1..];
            }
            rest.first() != Some(key)
        })
    }
}

impl<T: Ord> FromIterator<T> for FlatSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut values: Vec<_> = iter.into_iter().collect();
        values.stable_sort_by(T::cmp);
        values.dedup();
        Self(values)
    }
}

impl<T> IntoIterator for FlatSet<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a FlatSet<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
