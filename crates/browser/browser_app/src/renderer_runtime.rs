//! Renderer execution shared by window controllers. Chromium creates the
//! compositor thread in RenderThreadImpl::InitializeCompositorThread
//! (content/renderer/render_thread_impl.cc:802-838). Each widget still has
//! its own cc task queues and impl state (widget_base.cc:239).
//! MainThreadSchedulerImpl registers multiple Page schedulers on one
//! renderer main thread (third_party/blink/renderer/platform/scheduler/
//! main_thread/main_thread_scheduler_impl.cc:2515-2541, Chromium 6c1d401f).
use crate::{sequence_manager::SequenceThread, thread_stack, MainThreadPolicy};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub(crate) struct RendererRuntime {
    pub(crate) main: Arc<MainThreadScheduler>,
    pub(crate) compositor: SequenceThread,
    pub(crate) raster: Arc<dyn executor::Executor>,
}

impl RendererRuntime {
    pub(crate) fn new(
        context: &browser::BrowserContext,
        policy: MainThreadPolicy,
    ) -> io::Result<Self> {
        let initialize = context.platform.presentation_thread.clone();
        Ok(Self {
            compositor: SequenceThread::start(
                "page-compositor".into(),
                thread_stack::COMPOSITOR,
                initialize.clone(),
                false,
            )?,
            main: Arc::new(MainThreadScheduler {
                policy,
                initialize,
                threads: Mutex::new(BTreeMap::new()),
            }),
            raster: context.threads.raster_executor.clone(),
        })
    }
}

pub(crate) struct MainThreadScheduler {
    policy: MainThreadPolicy,
    initialize: platform::ThreadInitializer,
    threads: Mutex<BTreeMap<usize, SequenceThread>>,
}

impl MainThreadScheduler {
    // Placement is chosen once, before constructing the Page. A navigation
    // in the same tab keeps its lane. Browser controls are independent of
    // arbitrary synchronous guest script.
    pub(crate) fn thread_for(&self, tab: u64, controls: bool) -> io::Result<SequenceThread> {
        let slot = match self.policy {
            MainThreadPolicy::Dedicated => None,
            _ if controls => None,
            MainThreadPolicy::Shared => Some(0),
            MainThreadPolicy::FixedPool(count) => Some(tab as usize % count.get()),
        };
        let Some(slot) = slot else {
            return SequenceThread::start(
                format!("page-document-{tab}"),
                thread_stack::SCRIPT,
                self.initialize.clone(),
                true,
            );
        };
        let mut threads = self.threads.lock().unwrap();
        if let Some(thread) = threads.get(&slot) {
            return Ok(thread.clone());
        }
        let thread = SequenceThread::start(
            format!("renderer-main-{slot}"),
            thread_stack::SCRIPT,
            self.initialize.clone(),
            false,
        )?;
        threads.insert(slot, thread.clone());
        Ok(thread)
    }
}
