//! The scheduler chooses an owner when a queue is created. Only the
//! factory and commands cross threads. Page state stays on that owner.
//! Chromium 6c1d401f, third_party/blink/renderer/platform/scheduler/
//! main_thread/main_thread_scheduler_impl.cc:796-819,2515-2541.
mod sequence_manager;

use crate::{thread_stack, MainThreadPolicy};
use sequence_manager::SequenceManager;
use std::{
    collections::{btree_map::Entry, BTreeMap},
    io,
    sync::{Arc, Mutex},
};

pub(crate) use sequence_manager::{Next, TaskQueue, TaskRunner};

#[derive(Clone)]
pub(crate) struct Scheduler(Arc<Placement>);

enum Placement {
    Compositor(SequenceManager),
    Main {
        policy: MainThreadPolicy,
        initialize: platform::ThreadInitializer,
        threads: Mutex<BTreeMap<usize, SequenceManager>>,
    },
}

impl Scheduler {
    pub(crate) fn compositor(initialize: platform::ThreadInitializer) -> io::Result<Self> {
        let manager = SequenceManager::start(
            "page-compositor".into(),
            thread_stack::COMPOSITOR,
            initialize,
            false,
        )?;
        Ok(Self(Arc::new(Placement::Compositor(manager))))
    }

    pub(crate) fn main(policy: MainThreadPolicy, initialize: platform::ThreadInitializer) -> Self {
        Self(Arc::new(Placement::Main {
            policy,
            initialize,
            threads: Mutex::new(BTreeMap::new()),
        }))
    }

    pub(crate) fn create_queue<T>(&self, tab: u64, controls: bool) -> io::Result<TaskQueue<T>> {
        let (policy, initialize, threads) = match self.0.as_ref() {
            Placement::Compositor(manager) => return Ok(manager.create_queue()),
            Placement::Main {
                policy,
                initialize,
                threads,
            } => (policy, initialize, threads),
        };
        // Controls stay responsive during synchronous guest script. Reuse
        // the same pool slot for successive navigations in a content tab.
        let slot = match policy {
            MainThreadPolicy::Dedicated => None,
            _ if controls => None,
            MainThreadPolicy::Shared => Some(0),
            MainThreadPolicy::FixedPool(count) => Some(tab as usize % count.get()),
        };
        let Some(slot) = slot else {
            return Ok(SequenceManager::start(
                format!("page-document-{tab}"),
                thread_stack::SCRIPT,
                initialize.clone(),
                true,
            )?
            .create_queue());
        };
        let mut threads = threads.lock().unwrap();
        let owner = match threads.entry(slot) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(SequenceManager::start(
                format!("renderer-main-{slot}"),
                thread_stack::SCRIPT,
                initialize.clone(),
                false,
            )?),
        };
        Ok(owner.create_queue())
    }
}
