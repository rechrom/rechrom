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
pub use document::{DocumentCommand, DocumentScheduler, DocumentTask};
pub use executor::{Executor, Task as ExecutorTask};
pub use scheduler::{CompositorScheduler, MainScheduler, MainThreadPolicy};
pub use sequence::{Next, TaskQueue, TaskRunner};

use std::{io, sync::Arc};

/// Creates the two independent queues for each Page. The window passes
/// the same renderer to each Page, including pending navigations.
#[derive(Clone)]
pub struct BrowserRenderer {
    main: MainScheduler,
    compositor: CompositorScheduler,
    raster: Arc<dyn Executor>,
}

impl BrowserRenderer {
    pub fn new(
        main: MainScheduler,
        compositor: CompositorScheduler,
        raster: Arc<dyn Executor>,
    ) -> Self {
        Self {
            main,
            compositor,
            raster,
        }
    }

    /// Reserve the document owner first. If it fails, there is no
    /// compositor queue to register or tear down for this Page.
    pub fn queues<D, C>(
        &self,
        tab: u64,
        controls: bool,
    ) -> io::Result<(TaskQueue<D>, TaskQueue<C>)> {
        let document = self.main.queue(tab, controls)?;
        Ok((document, self.compositor.queue()))
    }

    pub fn raster_executor(&self) -> Arc<dyn Executor> {
        self.raster.clone()
    }
}
