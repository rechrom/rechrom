//! One output per local root. The layered engine owns the main-thread
//! layer tree. The embedder owns the display and the document callbacks.
//! A snapshot submits a picture directly into the borrowed target.
#![allow(non_snake_case)]

mod frame;
mod snapshot;
mod tree;

use foundation::LayoutOffset as Offset;
pub use frame::{
    FrameSink, FrameTarget, InitialCompositorViewport, SubmittedFrame, ViewportInsets,
};
use layerize::host::ILayerizeEngine;
use layerize::mutation::LayerizeMutation;
use memory_allocator::MemoryAllocator;
use raster::execution::engine::IRasterEngine;
use renderer::RenderUpdate;
use renderer_skia::PixelFormat;
pub use snapshot::{
    SharedRootPaintRecord, SnapshotCompositor, SnapshotFrame, SnapshotFrameBuilder,
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc};
pub use tree::LayerTreeView;

pub use layerize::host::MainFrameResult;

/// The ProxyMain -> ProxyImpl and ProxyImpl -> ProxyMain tasks and the posted
/// BeginMainFrameAndCommitState of the main family.
pub type MainToImplTask = layerize::commit::proxy::MainToImpl;
pub type ImplToMainTask = layerize::commit::proxy::ImplToMain;
pub type BeginMainFrameState = layerize::commit::proxy::BeginMainFrameAndCommitState;

pub type MainToImplQueue = layerize::commit::proxy::ProxyTaskQueue<MainToImplTask>;
pub type ImplToMainQueue = layerize::commit::proxy::ProxyTaskQueue<ImplToMainTask>;

type Artifact = Arc<paint::artifact::PaintArtifact>;
type ForeignLayer = Arc<dyn paint::artifact::ForeignLayer>;

pub fn NoLayers() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "this Page output has no layer tree",
    )
}

/// Borrowed only for the current operation. The widget retains the presenter
/// and video surfaces and receives the canvas records published by Layerize.
// Kept: LayerTreeViewDelegate, impl in browser.
pub trait LayerTreeViewDelegate {
    fn IsExternal(&self) -> bool;
    fn EnsureCompositor(&self) -> io::Result<()>;
    fn DrainPresenter(&self) -> io::Result<()>;
    fn Present(&self, artifact: &Artifact, target: FrameTarget<'_>) -> io::Result<RenderUpdate>;
    fn DidUpdatePaintArtifact(&self, records: Option<Arc<canvas::CanvasChildRecordPublication>>);
    fn SubmitVideoFrame(
        &self,
        node: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<ForeignLayer>;
}

/// Owns the output lifecycle for one local root. Implement Composite for a
/// standalone sink, or expose a shared cc host for layered input and updates.
pub trait ICompositorEngine {
    fn supports_interaction(&self) -> bool {
        self.Layers().is_some()
    }
    fn Attach(
        &mut self,
        _lcd: bool,
        _fonts: raster::FontRenderSettings,
        _allocator: MemoryAllocator,
    ) {
    }
    fn Composite(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Artifact,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate>;

    // The external runtime, input bridge and resident layer queries need the
    // concrete cc protocol. Lifecycle updates dispatch through this trait.
    fn Layers(&self) -> Option<&CompositorHost> {
        None
    }

    // Stateless outputs consume the latest artifact at Composite time.
    // Rejecting a direct property update asks the document to paint it.
    fn AfterPaint(
        &self,
        _client: &dyn LayerTreeViewDelegate,
        _artifact: &Artifact,
    ) -> io::Result<()> {
        Ok(())
    }
    fn Drain(&self, _client: &dyn LayerTreeViewDelegate) -> io::Result<()> {
        Ok(())
    }
    fn Shutdown(&self) {}
    fn SetVisible(&self, _visible: bool) {}
    fn UpdateProperties(
        &self,
        _update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        false
    }
    fn SetScrollOffset(&self, _element: foundation::CompositorElementId, _position: Offset) {}
    fn ApplyAnimation(
        &self,
        _client: &dyn LayerTreeViewDelegate,
        _mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) -> io::Result<bool> {
        Ok(false)
    }
    fn Mutate(
        &self,
        _client: &dyn LayerTreeViewDelegate,
        _mutation: LayerizeMutation<'_>,
    ) -> io::Result<()> {
        Err(NoLayers())
    }
    fn PublishVideoFrame(
        &self,
        _client: &dyn LayerTreeViewDelegate,
        _node: u64,
        _video: &image_resource::VideoFrameResource,
    ) -> io::Result<ForeignLayer> {
        Err(NoLayers())
    }
}

pub struct MainCompositor {
    host: CompositorHost,
}

/// Shared cc state used by input, the presenter and external frame sinks.
/// A standalone compositor never needs to allocate a host.
pub struct CompositorHost {
    raster: Option<Arc<dyn IRasterEngine>>,
    pub layer_tree: LayerTreeView,
}

/// A Page's RasterEngine (one command-buffer identity per engine).
pub fn NewPageRasterEngine(
    font_render: raster::FontRenderSettings,
    allocator: crate::MemoryAllocator,
) -> Arc<dyn IRasterEngine> {
    static NEXT_COMMAND_BUFFER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let command_buffer = NEXT_COMMAND_BUFFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Arc::new(raster::RasterEngine::new_in(
        command_buffer,
        64 * 1024 * 1024,
        font_render,
        allocator,
    ))
}

impl Default for MainCompositor {
    fn default() -> Self {
        Self {
            host: CompositorHost::new(
                Rc::new(RefCell::new(layerize::host::LayerizeEngine::default())),
                None,
            ),
        }
    }
}

impl CompositorHost {
    /// Called by the owning CompositorEngine once the widget has its font settings.
    pub fn Attach(
        &mut self,
        lcd: bool,
        fonts: raster::FontRenderSettings,
        allocator: MemoryAllocator,
    ) {
        self.layer_tree.lcd_enabled = lcd;
        self.raster
            .get_or_insert_with(|| NewPageRasterEngine(fonts, allocator));
    }

    pub fn Shutdown(&self) {
        // ProxyMain::Stop follows impl shutdown (proxy_main.cc:916-946).
        self.layer_tree.Shutdown();
    }

    pub fn Raster(&self) -> &Arc<dyn IRasterEngine> {
        self.raster
            .as_ref()
            .expect("widget attached before rendering")
    }

    pub fn new(
        layerize: Rc<RefCell<dyn ILayerizeEngine>>,
        raster: Option<Arc<dyn IRasterEngine>>,
    ) -> Self {
        Self {
            raster,
            layer_tree: LayerTreeView::new(layerize, false),
        }
    }
}

impl MainCompositor {
    /// Select the two resident engines for this local root.
    pub fn new(layerize: Rc<RefCell<dyn ILayerizeEngine>>, raster: Arc<dyn IRasterEngine>) -> Self {
        Self {
            host: CompositorHost::new(layerize, Some(raster)),
        }
    }
}

impl ICompositorEngine for MainCompositor {
    fn Attach(&mut self, lcd: bool, fonts: raster::FontRenderSettings, allocator: MemoryAllocator) {
        self.host.Attach(lcd, fonts, allocator);
    }

    fn Layers(&self) -> Option<&CompositorHost> {
        Some(&self.host)
    }

    fn Shutdown(&self) {
        self.host.Shutdown();
    }

    fn SetVisible(&self, visible: bool) {
        self.host.layer_tree.SetVisible(visible);
    }

    fn UpdateProperties(
        &self,
        update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        self.host
            .layer_tree
            .DirectlyUpdateCompositedAnimationProperties(update)
    }

    fn SetScrollOffset(&self, element: foundation::CompositorElementId, position: Offset) {
        self.host
            .layer_tree
            .DirectlySetScrollOffset(element, position);
    }

    fn Mutate(
        &self,
        client: &dyn LayerTreeViewDelegate,
        mutation: LayerizeMutation<'_>,
    ) -> io::Result<()> {
        client.EnsureCompositor()?;
        self.host.layer_tree.Mutate(mutation)
    }

    fn Drain(&self, client: &dyn LayerTreeViewDelegate) -> io::Result<()> {
        if client.IsExternal() {
            return Ok(());
        }
        client.DrainPresenter()
    }

    fn AfterPaint(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Artifact,
    ) -> io::Result<()> {
        let layer_tree = &self.host.layer_tree;
        if layer_tree.in_main_frame.get() || !layer_tree.HasHost() {
            return Ok(());
        }
        let Some((width, height, scale)) = layer_tree.PushedViewport() else {
            return Ok(());
        };
        self.host
            .PushPaintArtifactToCompositor(client, artifact, width, height, scale)
    }

    /// A KeyframeModel change on the main AnimationHost (`LayerTreeView::
    /// ApplyPropertyAnimation`). `false` when the external runtime has not
    /// started the main half yet: as in Blink without a compositor, the
    /// animation stays on the document thread.
    fn ApplyAnimation(
        &self,
        client: &dyn LayerTreeViewDelegate,
        mutation: layerize::commit::animation::PropertyAnimationMutation,
    ) -> io::Result<bool> {
        if client.IsExternal() {
            if !self.host.layer_tree.HasHost() {
                return Ok(false);
            }
        } else {
            client.EnsureCompositor()?;
        }
        self.host.layer_tree.ApplyPropertyAnimation(mutation);
        Ok(true)
    }

    /// WebMediaPlayerImpl -> VideoFrameCompositor -> VideoFrameSubmitter for
    /// the video element `node_id`: the frame's child Surface is published
    /// and its cc::SurfaceLayer returned for the element's paint owner.
    fn PublishVideoFrame(
        &self,
        client: &dyn LayerTreeViewDelegate,
        node_id: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<Arc<dyn paint::artifact::ForeignLayer>> {
        client.EnsureCompositor()?;
        client.SubmitVideoFrame(node_id, video)
    }

    fn Composite(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Artifact,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate> {
        if client.IsExternal() {
            return Err(io::Error::other(
                "external Page artifacts are pushed by ProxyMain::BeginMainFrame",
            ));
        }
        client.Present(artifact, target)
    }
}

impl CompositorHost {
    /// LocalFrameView::PushPaintArtifactToCompositor of `artifact` at the
    /// viewport; the canvas child records PAC published reach the local
    /// root's Document (HTMLCanvasElement's child paint records).
    pub fn PushPaintArtifactToCompositor(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        let records = self
            .layer_tree
            .UpdatePaintArtifact(artifact, width, height, scale)?;
        client.DidUpdatePaintArtifact(records);
        Ok(())
    }
}
