//! Renderer execution shared by window controllers. Chromium creates the
//! compositor thread in RenderThreadImpl::InitializeCompositorThread
//! (content/renderer/render_thread_impl.cc:802-838). Each widget still has
//! its own cc task queues and impl state (widget_base.cc:239).
use crate::{scheduler::Scheduler, MainThreadPolicy};
use std::{io, sync::Arc};

#[derive(Clone)]
pub(crate) struct RendererRuntime {
    pub(crate) main: Scheduler,
    pub(crate) compositor: Scheduler,
    pub(crate) raster: Arc<dyn executor::Executor>,
}

impl RendererRuntime {
    pub(crate) fn new(
        context: &browser::BrowserContext,
        policy: MainThreadPolicy,
    ) -> io::Result<Self> {
        let initialize = context.options.presentation_thread.clone();
        let layout_heap = context.memory_allocator.child("LayoutHeap");
        let user_agent = context.memory_allocator.child("UserAgentStyleSheets");
        let call_frames = context.memory_allocator.child("QuickJSCallFrames");
        let platform_init = initialize.clone();
        let document_init = Arc::new(move || {
            if layout_heap.is_enabled() {
                foundation::InitializeLayoutHeap(layout_heap.clone());
                browser::InitializeUserAgentStyleSheets(user_agent.clone());
                javascript::InitializeQuickJsCallFrames(call_frames.clone());
            }
            platform_init();
        });
        Ok(Self {
            main: Scheduler::main(policy, document_init),
            compositor: Scheduler::compositor(initialize)?,
            raster: context.threads.raster_executor.clone(),
        })
    }
}
