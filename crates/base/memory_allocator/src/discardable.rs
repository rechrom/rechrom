//! In-process backing for base/memory/discardable_memory.h:26-60 and
//! discardable_memory_allocator.h:35-70. The host shares one allocator across
//! clients. An unlocked allocation can lose its contents without a callback
//! into the client. Its original allocator still owns and accounts the bytes.
use std::{
    any::Any,
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Only report an explicit host signal. A large heap alone says nothing
/// about system pressure or the allocator's reusable free blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

// components/discardable_memory/client/client_discardable_shared_memory_manager.h:91-99
const PURGE_INTERVAL: Duration = Duration::from_secs(60);
const MIN_AGE: Duration = Duration::from_secs(5 * 60);
// components/discardable_memory/service/discardable_shared_memory_manager.cc:217,651-662
const ENFORCE_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct DiscardableMemoryAllocator(Arc<Mutex<Pool>>);

type Key = (Instant, u64);
struct Unlocked {
    bytes: usize,
    // Only the typed handle which deposited this value holds the key.
    data: Arc<dyn Any + Send + Sync>,
}

struct Pool {
    max_bytes: usize,
    limit: usize,
    allocated: usize,
    serial: u64,
    unlocked: BTreeMap<Key, Unlocked>,
    next_purge: Option<Instant>,
    enforce: Option<Instant>,
}

impl Pool {
    // components/discardable_memory/service/discardable_shared_memory_manager.cc:558-622.
    // Locked blocks aren't in the queue. Drop payloads after releasing the
    // pool mutex, including on the allocation path before invoking the codec.
    fn reduce(&mut self, target: usize, expired: Option<Instant>) -> Vec<Unlocked> {
        let mut removed = Vec::new();
        while let Some((&(since, _), _)) = self.unlocked.first_key_value() {
            if self.allocated <= target
                && !expired.is_some_and(|now| now.saturating_duration_since(since) >= MIN_AGE)
            {
                break;
            }
            let (_, block) = self.unlocked.pop_first().unwrap();
            self.allocated -= block.bytes;
            removed.push(block);
        }
        removed
    }

    fn schedule(&mut self, now: Instant) {
        if self.allocated > self.limit {
            self.enforce.get_or_insert(now + ENFORCE_DELAY);
        } else {
            self.enforce = None;
        }
        if self.allocated != 0 {
            self.next_purge.get_or_insert(now + PURGE_INTERVAL);
        } else {
            self.next_purge = None;
        }
    }
}

impl Default for DiscardableMemoryAllocator {
    fn default() -> Self {
        Self::for_system_memory(None)
    }
}

impl DiscardableMemoryAllocator {
    // components/discardable_memory/service/discardable_shared_memory_manager.cc:169-215,
    // base/features.cc:69-91, base/system/sys_info.cc:200-225. No shmem
    // files in this backing. An unknown physical size (Web) supplies no cap.
    pub fn for_system_memory(physical_bytes: Option<u64>) -> Self {
        const MIB: u64 = 1024 * 1024;
        let mut max = if cfg!(target_os = "android") {
            128
        } else {
            512
        } * MIB;
        if let Some(ram) = physical_bytes.filter(|&ram| ram > 0) {
            let threshold = if cfg!(any(target_os = "android", target_os = "ios")) {
                1024
            } else {
                2048
            } * MIB;
            if ram <= threshold {
                max /= 8;
            }
            max = max.min(ram / 4);
        }
        Self::new(max as usize)
    }

    pub fn new(max_bytes: usize) -> Self {
        Self(Arc::new(Mutex::new(Pool {
            max_bytes,
            limit: max_bytes,
            allocated: 0,
            serial: 0,
            unlocked: BTreeMap::new(),
            next_purge: None,
            enforce: None,
        })))
    }

    /// Reserve space before calling the producer, then adopt the result and
    /// its actual capacity without copying. Failure releases the reservation.
    // components/discardable_memory/service/discardable_shared_memory_manager.cc:487-532.
    pub fn allocate_locked<T: Send + Sync + 'static, E>(
        &self,
        requested: usize,
        produce: impl FnOnce() -> Result<(Arc<T>, usize), E>,
    ) -> Result<DiscardableMemory<T>, E> {
        let mut block = DiscardableMemory {
            owner: self.clone(),
            bytes: 0,
            data: None,
            key: None,
        };
        block.resize(requested);
        let (data, capacity) = produce()?;
        block.resize(capacity);
        block.data = Some(data);
        Ok(block)
    }

    pub fn bytes_allocated(&self) -> usize {
        self.0.lock().unwrap().allocated
    }

    /// Proactive release. Locked clients retain their data.
    pub fn purge_unlocked_memory(&self) {
        let removed = self.0.lock().unwrap().reduce(0, None);
        drop(removed);
    }

    /// Host timer deadline shared by all windows. Sampling platform facts
    /// must happen outside the mutex and outside allocation hooks.
    pub fn maintain_if_due(
        &self,
        now: Instant,
        pressure: impl FnOnce() -> Option<MemoryPressure>,
    ) -> Option<Instant> {
        let deadline = self.next_deadline()?;
        if now < deadline {
            return Some(deadline);
        }
        self.maintain(now, pressure());
        self.next_deadline()
    }

    fn next_deadline(&self) -> Option<Instant> {
        let pool = self.0.lock().unwrap();
        pool.next_purge.into_iter().chain(pool.enforce).min()
    }

    // components/discardable_memory/client/client_discardable_shared_memory_manager.cc:445-503,
    // service/discardable_shared_memory_manager.cc:674-705 and
    // base/memory_coordinator/memory_limit.h:30-43,92-94.
    pub fn maintain(&self, now: Instant, pressure: Option<MemoryPressure>) {
        let mut pool = self.0.lock().unwrap();
        if let Some(pressure) = pressure {
            pool.limit = match pressure {
                MemoryPressure::Normal => pool.max_bytes,
                MemoryPressure::Warning => pool.max_bytes / 2,
                MemoryPressure::Critical => 0,
            };
        }
        let expired = pool.next_purge.filter(|&deadline| now >= deadline);
        if expired.is_some() {
            pool.next_purge = None;
        }
        if pool.enforce.is_some_and(|deadline| now >= deadline) {
            pool.enforce = None;
        }
        let limit = pool.limit;
        let removed = pool.reduce(limit, expired.map(|_| now));
        pool.schedule(now);
        drop(pool);
        drop(removed);
    }
}

/// Only a locked block lends data. Unlock transfers its reference to the
/// pool. A failed re-lock leaves an empty handle for the client to replace.
pub struct DiscardableMemory<T: Send + Sync + 'static> {
    owner: DiscardableMemoryAllocator,
    bytes: usize,
    data: Option<Arc<T>>,
    key: Option<Key>,
}

impl<T: Send + Sync + 'static> DiscardableMemory<T> {
    fn resize(&mut self, bytes: usize) {
        if self.bytes == bytes {
            return;
        }
        let mut pool = self.owner.0.lock().unwrap();
        pool.allocated -= self.bytes;
        let target = pool.limit.saturating_sub(bytes);
        let removed = pool.reduce(target, None);
        pool.allocated = pool
            .allocated
            .checked_add(bytes)
            .expect("discardable allocation overflow");
        self.bytes = bytes;
        pool.schedule(Instant::now());
        drop(pool);
        drop(removed);
    }

    pub fn data(&self) -> &Arc<T> {
        self.data.as_ref().expect("unlocked discardable memory")
    }

    // components/discardable_memory/client/client_discardable_shared_memory_manager.cc:108-167.
    pub fn unlock(&mut self) {
        let data = self.data.take().expect("already unlocked");
        let mut pool = self.owner.0.lock().unwrap();
        pool.serial += 1;
        let key = (Instant::now(), pool.serial);
        pool.unlocked.insert(
            key,
            Unlocked {
                bytes: self.bytes,
                data,
            },
        );
        self.key = Some(key);
    }

    pub fn lock(&mut self) -> bool {
        let key = self.key.expect("already locked");
        let Some(block) = self.owner.0.lock().unwrap().unlocked.remove(&key) else {
            return false;
        };
        self.key = None;
        self.data = Some(block.data.downcast().expect("discardable handle type"));
        true
    }
}

impl<T: Send + Sync + 'static> Drop for DiscardableMemory<T> {
    fn drop(&mut self) {
        let mut pool = self.owner.0.lock().unwrap();
        let unlocked = self.key.and_then(|key| pool.unlocked.remove(&key));
        if self.key.is_none() || unlocked.is_some() {
            pool.allocated -= self.bytes;
        }
        drop(pool);
        drop(unlocked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(pool: &DiscardableMemoryAllocator, size: usize) -> DiscardableMemory<Vec<u8>> {
        pool.allocate_locked(size, || Ok::<_, ()>((Arc::new(vec![1; size]), size)))
            .unwrap()
    }

    #[test]
    fn shared_limit_reclaims_oldest_unlock_before_production() {
        let pool = DiscardableMemoryAllocator::new(12);
        let mut a = block(&pool, 4);
        let mut b = block(&pool, 4);
        let c = block(&pool, 4);
        let weak = Arc::downgrade(b.data());
        a.unlock();
        b.unlock();
        assert!(a.lock());
        a.unlock();
        let d = pool
            .clone()
            .allocate_locked(4, || {
                assert!(weak.upgrade().is_none());
                Ok::<_, ()>((Arc::new(42u32), 4))
            })
            .unwrap();
        assert!(!b.lock());
        assert!(a.lock());
        assert_eq!(c.data().len(), 4);
        assert_eq!(pool.bytes_allocated(), 12);
        drop((a, b, c, d));
        assert_eq!(pool.bytes_allocated(), 0);
    }

    #[test]
    fn purge_ages_from_last_unlock_and_stops_when_empty() {
        let pool = DiscardableMemoryAllocator::default();
        let mut a = block(&pool, 4);
        let mut b = block(&pool, 4);
        a.unlock();
        let since = a.key.unwrap().0;
        pool.maintain(since + MIN_AGE - PURGE_INTERVAL, None);
        assert_eq!(pool.bytes_allocated(), 8);
        pool.maintain(since + MIN_AGE, None);
        assert!(!a.lock());
        assert_eq!(b.data().len(), 4);
        b.unlock();
        pool.maintain(since + MIN_AGE + PURGE_INTERVAL, None);
        assert!(pool.next_deadline().is_none());
        assert!(!b.lock());
    }

    #[test]
    fn pressure_and_overcommit_never_discard_locked_data() {
        let pool = DiscardableMemoryAllocator::new(8);
        let mut a = block(&pool, 4);
        let mut b = block(&pool, 4);
        a.unlock();
        pool.maintain(Instant::now(), Some(MemoryPressure::Warning));
        assert!(!a.lock());
        pool.maintain(Instant::now(), Some(MemoryPressure::Critical));
        assert_eq!(b.data().len(), 4);
        b.unlock();
        pool.maintain(pool.next_deadline().unwrap(), None);
        assert!(!b.lock());
        assert_eq!(pool.bytes_allocated(), 0);
        pool.maintain(Instant::now(), Some(MemoryPressure::Normal));
        let mut c = block(&pool, 8);
        c.unlock();
        assert!(c.lock());
    }

    #[test]
    fn failure_and_actual_capacity_balance_reserved_bytes() {
        let pool = DiscardableMemoryAllocator::new(8);
        assert!(pool.allocate_locked::<u8, _>(4, || Err(())).is_err());
        assert_eq!(pool.bytes_allocated(), 0);
        let mut a = pool
            .allocate_locked(4, || Ok::<_, ()>((Arc::new([0u8; 8]), 8)))
            .unwrap();
        assert_eq!(pool.bytes_allocated(), 8);
        a.unlock();
        drop(a);
        assert_eq!(pool.bytes_allocated(), 0);
    }
}
