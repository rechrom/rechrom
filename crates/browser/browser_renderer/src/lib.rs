//! Renderer execution shared by window controllers. Chromium creates the
//! compositor thread in RenderThreadImpl::InitializeCompositorThread
//! (content/renderer/render_thread_impl.cc:802-838). Each widget still has
//! its own cc task queues and impl state (widget_base.cc:239).
mod compositor;
mod document;
mod scheduler;
mod sequence;
pub mod stack;

pub use compositor::{CompositorCommand, CompositorQueue, TaskKind};
pub use document::{DocumentCommand, DocumentSequence, DocumentTask, TaskSource};
use event_loop::EventLoopEngine;
pub use executor::{Executor, Task as ExecutorTask};
use memory_allocator::MemoryAllocator;
pub use scheduler::{CompositorThread, MainThreadPolicy, PageThreadScheduler};
use sequence::TaskQueue;
pub use event_loop::OwnerTask;
pub use sequence::{Next, TaskRunner};

use std::{io, sync::Arc};

/// The host binds both queues to one Page. Both owners report failure
/// through that same connection, including during registration.
pub trait PageClient: Send + Sync + 'static {
    const PANIC_ERROR: sequence::PanicHandler;
    fn after_detach();
    fn failed(&self, stage: &'static str, error: io::Error);
}

/// Pending and committed Pages share the renderer, never their queues.
#[derive(Clone)]
pub struct BrowserRenderer {
    page_threads: PageThreadScheduler,
    compositor: CompositorThread,
    raster: Arc<dyn Executor>,
}

impl BrowserRenderer {
    pub fn new(
        page_threads: PageThreadScheduler,
        compositor: CompositorThread,
        raster: Arc<dyn Executor>,
    ) -> Self {
        Self {
            page_threads,
            compositor,
            raster,
        }
    }

    /// Bind the routes before registering either owner. Both factories and
    /// the caller get the same client, so their queue identities cannot drift.
    pub fn start_page<D, C, P, F, G>(
        &self,
        owner: u64,
        target_id: u64,
        page: MemoryAllocator,
        connect: impl FnOnce(TaskRunner<D>, TaskRunner<C>) -> P,
        widget: impl FnOnce(Arc<P>, CompositorQueue<C>, Arc<dyn Executor>, MemoryAllocator) -> F
            + Send
            + 'static,
        document: impl FnOnce(Arc<P>, DocumentSequence<D>, MemoryAllocator) -> io::Result<G>
            + Send
            + 'static,
    ) -> io::Result<Arc<P>>
    where
        D: DocumentCommand + Send + 'static,
        C: CompositorCommand,
        P: PageClient,
        F: FnMut() -> io::Result<Next> + 'static,
        G: FnMut() -> io::Result<Next> + 'static,
    {
        let main = self.page_threads.queue(owner)?;
        let compositor = self.compositor.queue();
        let shutdown = compositor.runner();
        let client = Arc::new(connect(main.runner(), shutdown.clone()));
        let raster_executor = self.raster.clone();
        let raster = page.child("CompositorRaster");
        let on_failure = client.clone();
        let widget_client = client.clone();
        compositor
            .register(
                target_id,
                P::PANIC_ERROR,
                move |receiver, sender| {
                    let queue = CompositorQueue::new(receiver, sender);
                    let executor = queue.raster_executor(raster_executor);
                    Ok(widget(widget_client, queue, executor, raster))
                },
                move |result| {
                    if let Err(error) = result {
                        on_failure.failed("compositor", error);
                    }
                },
            )
            .inspect_err(|e| client.failed("compositor", io::Error::other(e.to_string())))?;

        let on_failure = client.clone();
        let page_client = client.clone();
        main.register(
            target_id,
            P::PANIC_ERROR,
            move |receiver, _| {
                let engine = Box::new(EventLoopEngine::new_in(page.child("EventLoop")));
                document(page_client, DocumentSequence::new(receiver, engine), page)
            },
            move |result| {
                // SequenceManager drops the Page on its owner before this callback.
                let _ = shutdown.send(C::STOP);
                let detached = std::panic::catch_unwind(P::after_detach).map_err(P::PANIC_ERROR);
                if let Err(error) = result.and(detached) {
                    on_failure.failed("document", error);
                }
            },
        )
        .inspect_err(|e| client.failed("document", io::Error::other(e.to_string())))?;
        Ok(client)
    }
}
