//! In-process backing for base/memory/discardable_memory.h:26-60 and
//! discardable_memory_allocator.h:35-70. The host shares one allocator across
//! clients. An unlocked allocation can lose its contents without a callback
//! into the client. Its original allocator still owns and accounts the bytes.
#![cfg_attr(test, feature(allocator_api))]

use memory_allocator::{ByteBuffer, MemoryAllocator, MemoryPressure};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

// components/discardable_memory/client/client_discardable_shared_memory_manager.h:91-99
const PURGE_INTERVAL: Duration = Duration::from_secs(60);
const MIN_AGE: Duration = Duration::from_secs(5 * 60);
// components/discardable_memory/service/discardable_shared_memory_manager.cc:217,651-662
const ENFORCE_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct DiscardableMemoryAllocator(Arc<Mutex<Pool>>);

type Key = (Instant, u64);
struct Pool {
    max_bytes: usize,
    limit: usize,
    allocated: usize,
    serial: u64,
    unlocked: BTreeMap<Key, Arc<ByteBuffer>>,
    next_purge: Option<Instant>,
    enforce: Option<Instant>,
}

impl Pool {
    // components/discardable_memory/service/discardable_shared_memory_manager.cc:558-622.
    // Locked blocks aren't in the queue. Drop payloads after releasing the
    // pool mutex, including on the allocation path before invoking the codec.
    fn reduce(&mut self, target: usize, expired: Option<Instant>) -> Vec<Arc<ByteBuffer>> {
        let mut removed = Vec::new();
        while let Some((&(since, _), _)) = self.unlocked.first_key_value() {
            if self.allocated <= target
                && !expired.is_some_and(|now| now.saturating_duration_since(since) >= MIN_AGE)
            {
                break;
            }
            let (_, block) = self.unlocked.pop_first().unwrap();
            self.allocated -= block.capacity();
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

    /// Allocate a locked block in the caller's allocation domain. The
    /// budget is shared even when different clients use different backends.
    // components/discardable_memory/service/discardable_shared_memory_manager.cc:487-532.
    pub fn allocate_locked_in(
        &self,
        bytes: usize,
        allocator: &MemoryAllocator,
    ) -> io::Result<DiscardableMemory> {
        if bytes == 0 || bytes > isize::MAX as usize {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut pool = self.0.lock().unwrap();
        let target = pool.limit.saturating_sub(bytes);
        let removed = pool.reduce(target, None);
        let Some(total) = pool.allocated.checked_add(bytes) else {
            drop(pool);
            return Err(io::ErrorKind::OutOfMemory.into());
        };
        pool.allocated = total;
        pool.schedule(Instant::now());
        drop(pool);
        // The block owns the reservation before any backend code runs.
        // On failure its Drop releases the charge. Never invoke a backend
        // with the budget mutex held.
        let mut block = DiscardableMemory {
            owner: self.clone(),
            bytes,
            data: None,
            key: None,
        };
        drop(removed);
        let storage = ByteBuffer::try_zeroed_in(bytes, allocator)?;
        debug_assert_eq!(storage.capacity(), bytes);
        block.data = Some(Arc::new(storage));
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
pub struct DiscardableMemory {
    owner: DiscardableMemoryAllocator,
    bytes: usize,
    data: Option<Arc<ByteBuffer>>,
    key: Option<Key>,
}

impl DiscardableMemory {
    pub fn data(&self) -> &Arc<ByteBuffer> {
        self.data.as_ref().expect("unlocked discardable memory")
    }

    /// Only a locked, exclusively held block can be written. A published
    /// reader never observes a subsequent producer modifying its bytes.
    pub fn data_mut(&mut self) -> Option<&mut [u8]> {
        Arc::get_mut(self.data.as_mut()?).map(|data| &mut data[..])
    }

    // components/discardable_memory/client/client_discardable_shared_memory_manager.cc:108-167.
    pub fn unlock(&mut self) {
        let data = self.data.take().expect("already unlocked");
        let mut pool = self.owner.0.lock().unwrap();
        pool.serial += 1;
        let key = (Instant::now(), pool.serial);
        pool.unlocked.insert(key, data);
        self.key = Some(key);
    }

    pub fn lock(&mut self) -> bool {
        let key = self.key.expect("already locked");
        let Some(block) = self.owner.0.lock().unwrap().unlocked.remove(&key) else {
            return false;
        };
        self.key = None;
        self.data = Some(block);
        true
    }
}

impl Drop for DiscardableMemory {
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

    fn block(pool: &DiscardableMemoryAllocator, size: usize) -> DiscardableMemory {
        pool.allocate_locked_in(size, &MemoryAllocator::default())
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
        let d = block(&pool, 4);
        assert!(weak.upgrade().is_none());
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

    struct Backend {
        pool: DiscardableMemoryAllocator,
        calls: Arc<std::sync::atomic::AtomicUsize>,
        fail: bool,
    }

    // SAFETY: every successful allocation and its matching release use Global.
    unsafe impl std::alloc::Allocator for Backend {
        fn allocate(
            &self,
            layout: std::alloc::Layout,
        ) -> Result<std::ptr::NonNull<[u8]>, std::alloc::AllocError> {
            // A backend can query the budget and must see the reservation.
            assert_eq!(self.pool.bytes_allocated(), layout.size());
            self.calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.fail {
                return Err(std::alloc::AllocError);
            }
            std::alloc::Global.allocate(layout)
        }

        unsafe fn deallocate(&self, ptr: std::ptr::NonNull<u8>, layout: std::alloc::Layout) {
            let _ = self.pool.bytes_allocated();
            self.calls
                .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            unsafe {
                std::alloc::Global.deallocate(ptr, layout);
            }
        }
    }

    #[test]
    fn clients_share_budget_but_supply_independent_storage() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        let pool = DiscardableMemoryAllocator::new(8);
        let calls = Arc::new(AtomicUsize::new(0));
        let a = MemoryAllocator::with_backend(
            "A",
            Backend {
                pool: pool.clone(),
                calls: calls.clone(),
                fail: false,
            },
        );
        let b = MemoryAllocator::new("B");
        let mut first = pool.allocate_locked_in(8, &a).unwrap();
        assert_eq!(calls.load(Relaxed), 1);
        first.data_mut().unwrap()[7] = 91;
        first.unlock();
        assert_eq!(a.stats().unwrap().live_bytes, 8);
        assert!(first.lock());
        assert_eq!(first.data()[7], 91);
        first.unlock();
        let second = pool.allocate_locked_in(8, &b).unwrap();
        assert!(!first.lock());
        assert_eq!(calls.load(Relaxed), 0);
        assert_eq!(a.stats().unwrap().live_bytes, 0);
        assert_eq!(b.stats().unwrap().live_bytes, 8);
        drop((first, second));
        assert_eq!(pool.bytes_allocated(), 0);
        assert_eq!(b.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn backend_failure_releases_reservation() {
        let pool = DiscardableMemoryAllocator::new(8);
        let owner = MemoryAllocator::with_backend(
            "failure",
            Backend {
                pool: pool.clone(),
                calls: Arc::default(),
                fail: true,
            },
        );
        let result = pool.allocate_locked_in(8, &owner);
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::OutOfMemory);
        assert_eq!(pool.bytes_allocated(), 0);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }
}
