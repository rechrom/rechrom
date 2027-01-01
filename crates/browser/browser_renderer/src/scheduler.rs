//! PageThreadScheduler selects a thread when a Page requests a queue. Only the
//! factory and commands cross threads. Page state stays on that owner.
//! Chromium 6c1d401f, third_party/blink/renderer/platform/scheduler/
//! main_thread/main_thread_scheduler_impl.cc:796-819,2515-2541.
use crate::{sequence::SequenceManager, stack, TaskQueue};
use std::{
    collections::{btree_map::Entry, BTreeMap},
    io,
    sync::{Arc, Mutex},
};

/// Execution placement for Pages within one renderer. Each Page
/// keeps its own queues and stays on its owner thread until destruction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MainThreadPolicy {
    /// One main thread for all Pages.
    Shared,
    /// A separate main thread for each Page.
    #[default]
    Dedicated,
    /// Assign Pages to a bounded set of owner threads, started on first use.
    FixedPool(std::num::NonZeroUsize),
}

/// Select or start the thread for a Page. Shared and pool modes reuse the
/// same thread across navigations. Each document binds its own event loop
/// when the renderer registers its queue on that thread.
#[derive(Clone)]
pub struct PageThreadScheduler {
    policy: MainThreadPolicy,
    initialize: platform::ThreadInitializer,
    threads: Arc<Mutex<BTreeMap<usize, SequenceManager>>>,
}

impl PageThreadScheduler {
    pub fn new(policy: MainThreadPolicy, initialize: platform::ThreadInitializer) -> Self {
        Self {
            policy,
            initialize,
            threads: Arc::default(),
        }
    }

    pub(super) fn queue<T>(&self, owner: u64) -> io::Result<TaskQueue<T>> {
        let slot = match self.policy {
            MainThreadPolicy::Dedicated => None,
            MainThreadPolicy::Shared => Some(0),
            MainThreadPolicy::FixedPool(count) => Some(owner as usize % count.get()),
        };
        let Some(slot) = slot else {
            return Ok(SequenceManager::start(
                format!("page-document-{owner}"),
                stack::SCRIPT,
                self.initialize.clone(),
                true,
            )?
            .create_queue());
        };
        let mut threads = self.threads.lock().unwrap();
        let owner = match threads.entry(slot) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(SequenceManager::start(
                format!("renderer-main-{slot}"),
                stack::SCRIPT,
                self.initialize.clone(),
                false,
            )?),
        };
        Ok(owner.create_queue())
    }
}

/// One shared compositor thread per renderer with a queue for each widget.
#[derive(Clone)]
pub struct CompositorThread(Arc<SequenceManager>);

impl CompositorThread {
    pub fn new(initialize: platform::ThreadInitializer) -> io::Result<Self> {
        SequenceManager::start(
            "page-compositor".into(),
            stack::COMPOSITOR,
            initialize,
            false,
        )
        .map(|manager| Self(Arc::new(manager)))
    }

    pub(super) fn queue<T>(&self) -> TaskQueue<T> {
        self.0.create_queue()
    }
}
