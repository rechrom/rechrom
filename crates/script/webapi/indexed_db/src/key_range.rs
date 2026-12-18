//! The key range a request reads (IDBKeyRange, modules/indexeddb/
//! idb_key_range.cc, and blink::IndexedDBKeyRange at 6c1d401f) as a value.

use crate::key::IDBKey;
use std::cmp::Ordering;

/// A range of keys: absent bounds are unbounded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IDBKeyRange {
    pub lower: Option<IDBKey>,
    pub upper: Option<IDBKey>,
    pub lower_open: bool,
    pub upper_open: bool,
}

impl IDBKeyRange {
    /// Every key (a null / undefined query).
    pub fn Unbounded() -> Self {
        Self::default()
    }

    /// IDBKeyRange::only: the range of exactly `key`.
    pub fn Only(key: IDBKey) -> Self {
        Self {
            lower: Some(key.clone()),
            upper: Some(key),
            lower_open: false,
            upper_open: false,
        }
    }

    /// IDBKeyRange::IsOnlyKey (idb_key_range.cc:97-104).
    pub fn IsOnlyKey(&self) -> bool {
        if self.lower_open || self.upper_open {
            return false;
        }
        matches!((&self.lower, &self.upper), (Some(lower), Some(upper)) if lower.IsEqual(upper))
    }

    /// Whether `key` is above the lower bound.
    pub fn IsAboveLower(&self, key: &IDBKey) -> bool {
        match &self.lower {
            None => true,
            Some(lower) => match key.Compare(lower) {
                Ordering::Greater => true,
                Ordering::Equal => !self.lower_open,
                Ordering::Less => false,
            },
        }
    }

    /// Whether `key` is below the upper bound.
    pub fn IsBelowUpper(&self, key: &IDBKey) -> bool {
        match &self.upper {
            None => true,
            Some(upper) => match key.Compare(upper) {
                Ordering::Less => true,
                Ordering::Equal => !self.upper_open,
                Ordering::Greater => false,
            },
        }
    }

    /// IDBKeyRange::includes / "key is in range" (idb_key_range.cc:
    /// 145-171).
    pub fn Contains(&self, key: &IDBKey) -> bool {
        self.IsAboveLower(key) && self.IsBelowUpper(key)
    }
}
