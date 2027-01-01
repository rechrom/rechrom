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
pub use sequence::{Next, OwnerTask, TaskRunner};

use std::{io, sync::Arc};

/// Creates the two independent queues for each Page. The window passes
/// the same renderer to each Page, including pending navigations.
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

    /// Reserve the document owner first. If it fails, there is no
    /// compositor queue to register or tear down for this Page.
    pub fn page<D, C>(&self, owner: u64) -> io::Result<PageQueues<D, C>> {
        Ok(PageQueues {
            document: self.page_threads.queue(owner)?,
            compositor: self.compositor.queue(),
            raster: self.raster.clone(),
        })
    }
}

pub trait PageClient: Clone + Send + 'static {
    const PANIC_ERROR: sequence::PanicHandler;
    fn after_detach();
    fn failed(&self, stage: &'static str, error: io::Error);
}

/// The window can attach routes before startup, but only the renderer
/// registers the two owners and controls their shutdown order.
pub struct PageQueues<D, C> {
    document: TaskQueue<D>,
    compositor: TaskQueue<C>,
    raster: Arc<dyn Executor>,
}

impl<D: DocumentCommand + Send + 'static, C: CompositorCommand> PageQueues<D, C> {
    pub fn runners(&self) -> (TaskRunner<D>, TaskRunner<C>) {
        (self.document.runner(), self.compositor.runner())
    }

    pub fn start<P: PageClient, F, G>(
        self,
        target_id: u64,
        page: MemoryAllocator,
        client: P,
        widget: impl FnOnce(CompositorQueue<C>, TaskRunner<C>, Arc<dyn Executor>, MemoryAllocator) -> F
            + Send
            + 'static,
        document: impl FnOnce(DocumentSequence<D>, TaskRunner<D>, TaskRunner<C>, MemoryAllocator, P) -> io::Result<G>
            + Send
            + 'static,
    ) -> io::Result<()>
    where
        F: FnMut() -> io::Result<Next> + 'static,
        G: FnMut() -> io::Result<Next> + 'static,
    {
        let compositor = self.compositor.runner();
        let raster = page.child("CompositorRaster");
        let on_failure = client.clone();
        self.compositor
            .register(
                target_id,
                P::PANIC_ERROR,
                move |receiver, sender| {
                    let queue = CompositorQueue::new(receiver, sender.clone());
                    let executor = queue.raster_executor(self.raster);
                    Ok(widget(queue, sender, executor, raster))
                },
                move |result| {
                    if let Err(error) = result {
                        on_failure.failed("compositor", error);
                    }
                },
            )
            .inspect_err(|e| client.failed("compositor", io::Error::other(e.to_string())))?;

        let shutdown = compositor.clone();
        let on_failure = client.clone();
        let page_client = client.clone();
        self.document
            .register(
                target_id,
                P::PANIC_ERROR,
                move |receiver, sender| {
                    let engine = Box::new(EventLoopEngine::new_in(page.child("EventLoop")));
                    document(
                        DocumentSequence::new(receiver, engine),
                        sender,
                        compositor,
                        page,
                        page_client,
                    )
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
            .inspect_err(|e| client.failed("document", io::Error::other(e.to_string())))
    }
}
