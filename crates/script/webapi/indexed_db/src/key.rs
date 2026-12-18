//! IDBKey (third_party/blink/renderer/modules/indexeddb/idb_key.{h,cc} and
//! third_party/blink/public/mojom/indexeddb/indexeddb.mojom IDBKeyType at
//! 6c1d401f): a valid key and its total order.

use std::cmp::Ordering;

/// mojom::IDBKeyType of a valid key. Keys of different types order by the
/// type: Number < Date < String < Binary < Array (IDBKey::Compare,
/// idb_key.cc:147-181: `type_ > other->type_ ? -1 : 1` over the mojom order
/// Array=1, Binary=2, String=3, Date=4, Number=5).
#[derive(Clone, Debug)]
pub enum IDBKey {
    Number(f64),
    /// Milliseconds since the epoch.
    Date(f64),
    /// UTF-16 code units (CodeUnitCompare).
    String(Vec<u16>),
    Binary(Vec<u8>),
    Array(Vec<IDBKey>),
}

impl IDBKey {
    /// The mojom type rank (larger sorts first).
    fn TypeRank(&self) -> u8 {
        match self {
            IDBKey::Array(_) => 1,
            IDBKey::Binary(_) => 2,
            IDBKey::String(_) => 3,
            IDBKey::Date(_) => 4,
            IDBKey::Number(_) => 5,
        }
    }

    /// IDBKey::Compare (idb_key.cc:147-181).
    pub fn Compare(&self, other: &IDBKey) -> Ordering {
        let (rank, other_rank) = (self.TypeRank(), other.TypeRank());
        if rank != other_rank {
            return if rank > other_rank { Ordering::Less } else { Ordering::Greater };
        }
        match (self, other) {
            (IDBKey::Array(a), IDBKey::Array(b)) => {
                for (left, right) in a.iter().zip(b.iter()) {
                    let result = left.Compare(right);
                    if result != Ordering::Equal {
                        return result;
                    }
                }
                a.len().cmp(&b.len())
            }
            (IDBKey::Binary(a), IDBKey::Binary(b)) => a.cmp(b),
            (IDBKey::String(a), IDBKey::String(b)) => a.cmp(b),
            (IDBKey::Date(a), IDBKey::Date(b)) | (IDBKey::Number(a), IDBKey::Number(b)) => {
                // Valid keys hold no NaN.
                a.partial_cmp(b).unwrap_or(Ordering::Equal)
            }
            _ => unreachable!("keys of one type rank"),
        }
    }

    pub fn IsEqual(&self, other: &IDBKey) -> bool {
        self.Compare(other) == Ordering::Equal
    }

    /// IDBKey::ToMultiEntryArray (idb_key.cc:237-259): the distinct
    /// subkeys of an array key, sorted (a multiEntry index's keys). A
    /// non-array key is its own single entry.
    pub fn ToMultiEntryArray(self) -> Vec<IDBKey> {
        let IDBKey::Array(items) = self else {
            return vec![self];
        };
        let mut keys = items;
        keys.sort();
        keys.dedup_by(|a, b| a.IsEqual(b));
        keys
    }

    /// IDBKey::SizeEstimate (idb_key.cc), for the put size limit.
    pub fn SizeEstimate(&self) -> usize {
        const OVERHEAD: usize = 16;
        OVERHEAD
            + match self {
                IDBKey::Number(_) | IDBKey::Date(_) => 8,
                IDBKey::String(units) => units.len() * 2,
                IDBKey::Binary(bytes) => bytes.len(),
                IDBKey::Array(items) => items.iter().map(IDBKey::SizeEstimate).sum(),
            }
    }
}

impl PartialEq for IDBKey {
    fn eq(&self, other: &Self) -> bool {
        self.IsEqual(other)
    }
}
impl Eq for IDBKey {}
impl PartialOrd for IDBKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.Compare(other))
    }
}
impl Ord for IDBKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.Compare(other)
    }
}

/// The largest integer a key generator produces (2^53, the spec's "key
/// generator" limit; IndexedDB's kMaxGeneratorValue).
pub const MAX_GENERATED_KEY: f64 = 9007199254740992.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> IDBKey {
        IDBKey::String(s.encode_utf16().collect())
    }

    #[test]
    fn orders_types_number_date_string_binary_array() {
        let keys = [
            IDBKey::Number(5.0),
            IDBKey::Date(1.0),
            text("a"),
            IDBKey::Binary(vec![0]),
            IDBKey::Array(vec![]),
        ];
        for pair in keys.windows(2) {
            assert_eq!(pair[0].Compare(&pair[1]), Ordering::Less);
        }
        assert!(IDBKey::Array(vec![IDBKey::Number(1.0)]) > IDBKey::Array(vec![]));
        assert!(text("ab") > text("a"));
    }

    #[test]
    fn multi_entry_keys_are_sorted_and_distinct() {
        let key = IDBKey::Array(vec![text("b"), text("a"), text("b")]);
        assert_eq!(key.ToMultiEntryArray(), vec![text("a"), text("b")]);
    }
}
