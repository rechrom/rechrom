//! The scheduler chooses an owner when a queue is created. Only the
//! factory and commands cross threads. Page state stays on that owner.
//! Chromium 6c1d401f, third_party/blink/renderer/platform/scheduler/
//! main_thread/main_thread_scheduler_impl.cc:796-819,2515-2541.
use crate::{sequence::SequenceManager, stack, TaskQueue};
use std::{
    collections::{btree_map::Entry, BTreeMap},
    io,
    sync::{Arc, Mutex},
};

/// Execution placement for content Pages within one renderer. Each Page
/// keeps its own queues and stays on its owner thread until destruction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MainThreadPolicy {
    /// One main thread for all content Pages.
    Shared,
    /// A separate main thread for each Page.
    #[default]
    Dedicated,
    /// Assign tabs to a bounded set of owner threads, started on first use.
    FixedPool(std::num::NonZeroUsize),
}

/// Each tab keeps its document owner across navigations in shared or pool mode.
#[derive(Clone)]
pub struct MainScheduler {
    policy: MainThreadPolicy,
    initialize: platform::ThreadInitializer,
    threads: Arc<Mutex<BTreeMap<usize, SequenceManager>>>,
}

impl MainScheduler {
    pub fn new(policy: MainThreadPolicy, initialize: platform::ThreadInitializer) -> Self {
        Self {
            policy,
            initialize,
            threads: Arc::default(),
        }
    }

    pub(super) fn queue<T>(&self, tab: u64, controls: bool) -> io::Result<TaskQueue<T>> {
        // Controls stay responsive during synchronous guest script. Reuse
        // the same pool slot for successive navigations in a content tab.
        let slot = match self.policy {
            MainThreadPolicy::Dedicated => None,
            _ if controls => None,
            MainThreadPolicy::Shared => Some(0),
            MainThreadPolicy::FixedPool(count) => Some(tab as usize % count.get()),
        };
        let Some(slot) = slot else {
            return Ok(SequenceManager::start(
                format!("page-document-{tab}"),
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

/// One compositor sequence manager per renderer, one queue per widget.
#[derive(Clone)]
pub struct CompositorScheduler(Arc<SequenceManager>);

impl CompositorScheduler {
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
