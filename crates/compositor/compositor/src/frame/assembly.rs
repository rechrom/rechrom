//! Impl sequence assembly. The host owns its trees and services, and the
//! scheduler is created only after the input handler has been bound.
use super::{
    BeginFrameArgs, BeginFrameId, IDrawEngine, IFrameEngine, IImageDecodeCacheEngine,
    IRasterBufferProviderEngine, IResourcePoolEngine, ISchedulerEngine, ISharedImageEngine,
    ITileEngine, ITreeSyncEngine,
};
use crate::{
    input::{CompositorInput, ICompositorInputEngine},
    mutation::CompositorFrameTimingDetails,
    output::{CompositorError, CompositorOutput},
    resources::RasterReturnedResource,
    CompositorConfig, CompositorServices, ImplToMainTask, MainToImplTask,
};
use std::{rc::Rc, sync::Arc};

pub use crate::runtime::engine_factory::LayerTreeHostEngine;
pub use compositor_trees::host_engines::HostEngines;
pub use compositor_values::scheduler_settings::SchedulerSettings;
pub use layerize_commit::mutator_host::MutatorHost;
pub type ImplToMainQueue = layerize_commit::proxy::ProxyTaskQueue<ImplToMainTask>;

/// One attachment. The exclusive host components move back on shutdown.
/// Shared handles refer to the same engines on each attachment.
pub struct LayerTreeHostInit {
    pub config: CompositorConfig,
    pub owner: u64,
    pub services: CompositorServices,
    pub to_main: ImplToMainQueue,
    pub paint_values: Arc<dyn super::image_decode::CpuPaintValueServices>,
    pub animations: MutatorHost,
    pub host_engines: HostEngines,
    pub image_decode: Rc<dyn IImageDecodeCacheEngine>,
    pub pools: Rc<dyn IResourcePoolEngine>,
    pub shared_images: Rc<dyn ISharedImageEngine>,
    pub buffers: Rc<dyn IRasterBufferProviderEngine>,
    pub tiles: Rc<dyn ITileEngine>,
    pub tree_sync: Rc<dyn ITreeSyncEngine>,
    pub draw: Rc<dyn IDrawEngine>,
    pub frame: Rc<dyn IFrameEngine>,
}

/// On failure return the host components and release the attachment's handles.
// Kept: LayerTreeHost::CreateLayerTreeHostImpl, cc/trees/proxy_impl.cc:141.
pub trait ILayerTreeHostEngine {
    fn CreateLayerTreeHostImpl(
        &mut self,
        init: LayerTreeHostInit,
    ) -> Result<Box<dyn ILayerTreeHostImpl>, (CompositorError, HostEngines)>;
}

/// A live host, still inaccessible to scheduled actions. Starting the
/// scheduler consumes the host and binds its own reporting controller.
// Kept: cc/trees/proxy_impl.cc:141-155.
pub trait ILayerTreeHostImpl {
    fn BindInput(&mut self, input: &mut dyn ICompositorInputEngine);
    fn ToSchedulerSettings(&self) -> SchedulerSettings;
    fn CreateScheduler(
        self: Box<Self>,
        engine: Rc<dyn ISchedulerEngine>,
        settings: &SchedulerSettings,
    ) -> Box<dyn IProxyImpl>;
}

/// Only available while attached. The facade routes mutations and performs
/// one owner turn after each scheduler operation. Input replies synchronously.
// Kept: cc/trees/proxy_impl.cc:157-183 and ProxyImpl's impl-thread task handlers.
pub trait IProxyImpl {
    fn RunMainThreadTask(&mut self, task: MainToImplTask);
    fn BeginFrame(&mut self, args: BeginFrameArgs);
    fn HasLateDeadline(&self, id: BeginFrameId) -> bool;
    fn RequestRedraw(&mut self);
    fn DidReceiveFrameAck(&mut self);
    fn DidPresentFrame(&mut self, token: u32, details: CompositorFrameTimingDetails);
    fn ReclaimResources(&mut self, resources: Vec<RasterReturnedResource>);
    fn Poll(&mut self) -> Result<CompositorOutput, CompositorError>;
    fn NonBlockingTouchActionAt(
        &mut self,
        input: &mut dyn ICompositorInputEngine,
        x: f64,
        y: f64,
    ) -> Option<crate::input::TouchAction>;
    fn Input(
        &mut self,
        input: Option<&mut (dyn ICompositorInputEngine + 'static)>,
        event: CompositorInput,
    ) -> Result<CompositorOutput, CompositorError>;
    /// Stop scheduling, release the sink, tear down reporting and destroy
    /// the host before the scheduler. Return the original exclusive engines.
    fn Shutdown(self: Box<Self>) -> HostEngines;
}
