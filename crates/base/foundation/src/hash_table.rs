// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink platform/wtf/hash_table.h. Some consumers observe bucket order,
//! including CSSAnimationUpdate's new and cancelled transitions. Ordinary
//! HashMap lookups can keep the standard storage in hash_containers.

/// The key's WTF HashTraits::GetHash (hash_table.h:538-542).
pub trait HashTableKey: Eq {
    fn GetHash(&self) -> u32;
}

enum Bucket<K, V> {
    Empty,
    Deleted,
    Occupied(K, V),
}

/// The strong-key, non-GC subset of WTF::HashTable. Rust owns the values.
/// Empty and deleted buckets need no sentinel values of the key type.
pub struct HashTable<K, V> {
    buckets: Vec<Bucket<K, V>>,
    keys: usize,
    deleted: usize,
}

impl<K, V> Default for HashTable<K, V> {
    fn default() -> Self {
        Self {
            buckets: Vec::new(),
            keys: 0,
            deleted: 0,
        }
    }
}

impl<K: HashTableKey, V> HashTable<K, V> {
    // hash_traits.h:173-182, hash_table.h:819-833,873-874.
    const MINIMUM_SIZE: usize = 8;
    const MAX_LOAD: usize = 2;
    const MIN_LOAD: usize = 6;

    // HashTable::insert (hash_table.h:1211-1257). Keep probing past a
    // deleted bucket for an existing key before reusing that bucket.
    fn Lookup(&self, key: &K) -> Result<usize, usize> {
        let mask = self.buckets.len() - 1;
        let mut index = key.GetHash() as usize & mask;
        let mut deleted = None;
        let mut probes = 0;
        loop {
            match &self.buckets[index] {
                Bucket::Empty => return Err(deleted.unwrap_or(index)),
                Bucket::Deleted => deleted = Some(index),
                Bucket::Occupied(current, _) if current == key => return Ok(index),
                Bucket::Occupied(..) => {}
            }
            probes += 1;
            index = (index + probes) & mask;
        }
    }

    pub fn IsEmpty(&self) -> bool {
        self.keys == 0
    }

    pub fn Get(&self, key: &K) -> Option<&V> {
        if self.IsEmpty() {
            return None;
        }
        let index = self.Lookup(key).ok()?;
        match &self.buckets[index] {
            Bucket::Occupied(_, value) => Some(value),
            _ => unreachable!(),
        }
    }

    // HashMap::Set and HashTable::insert (hash_table.h:1208-1296).
    pub fn Set(&mut self, key: K, value: V) {
        if self.buckets.is_empty() {
            self.Rehash(Self::MINIMUM_SIZE);
        }
        let index = match self.Lookup(&key) {
            Ok(index) => {
                self.buckets[index] = Bucket::Occupied(key, value);
                return;
            }
            Err(index) => index,
        };
        if matches!(self.buckets[index], Bucket::Deleted) {
            self.deleted -= 1;
        }
        self.buckets[index] = Bucket::Occupied(key, value);
        self.keys += 1;
        // Expand (hash_table.h:1614-1626). Tombstones alone can put a
        // table over the load threshold. Rebuild in place in that case.
        let size = self.buckets.len();
        if (self.keys + self.deleted) * Self::MAX_LOAD >= size {
            self.Rehash(if self.keys * Self::MIN_LOAD < size * 2 {
                size
            } else {
                size * 2
            });
        }
    }

    // HashTable::erase (hash_table.h:1446-1463).
    pub fn erase(&mut self, key: &K) {
        self.Take(key);
    }

    pub fn Take(&mut self, key: &K) -> Option<V> {
        if self.IsEmpty() {
            return None;
        }
        let index = self.Lookup(key).ok()?;
        let Bucket::Occupied(_, value) =
            std::mem::replace(&mut self.buckets[index], Bucket::Deleted)
        else {
            unreachable!()
        };
        self.keys -= 1;
        self.deleted += 1;
        let size = self.buckets.len();
        if self.keys * Self::MIN_LOAD < size && size > Self::MINIMUM_SIZE {
            self.Rehash(size / 2);
        }
        Some(value)
    }

    // RehashTo scans the old buckets in address order, including when two
    // keys collide in the new table (hash_table.h:1364-1384,1685-1724).
    fn Rehash(&mut self, size: usize) {
        let old = std::mem::take(&mut self.buckets);
        self.buckets.resize_with(size, || Bucket::Empty);
        self.deleted = 0;
        for bucket in old {
            if let Bucket::Occupied(key, value) = bucket {
                let index = self.Lookup(&key).expect_err("duplicate hash table key");
                self.buckets[index] = Bucket::Occupied(key, value);
            }
        }
    }

    // HashTableConstIterator::operator++ (hash_table.h:338-344).
    pub fn Entries(&self) -> impl Iterator<Item = (&K, &V)> {
        self.buckets.iter().filter_map(|bucket| match bucket {
            Bucket::Occupied(key, value) => Some((key, value)),
            _ => None,
        })
    }

    pub fn EntriesMut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.buckets.iter_mut().filter_map(|bucket| match bucket {
            Bucket::Occupied(key, value) => Some((&*key, value)),
            _ => None,
        })
    }

    pub fn IntoEntries(self) -> impl Iterator<Item = (K, V)> {
        self.buckets.into_iter().filter_map(|bucket| match bucket {
            Bucket::Occupied(key, value) => Some((key, value)),
            _ => None,
        })
    }
}
