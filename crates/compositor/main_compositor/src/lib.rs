//! Main-thread compositor for one local root. The layered engine owns
//! the layer tree and coordinates commits. The embedder supplies the
//! presentation services and document callbacks for each call.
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
use raster::IRasterEngine;
use renderer::RenderUpdate;
use software_renderer::PixelFormat;
pub use snapshot::{
    SharedRootPaintRecord, SnapshotCompositor, SnapshotFrame, SnapshotFrameBuilder,
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc};
pub use tree::{ILayerTreeView, LayerTreeInput};
use tree::LayerTreeView;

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
    /// Run the in-process impl until the pending frame has committed.
    fn CommitArtifact(
        &self,
        artifact: &Artifact,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()>;
    fn RenderToTarget(
        &self,
        target: FrameTarget<'_>,
        profile: Option<(std::time::Instant, std::time::Instant)>,
    ) -> io::Result<RenderUpdate>;
    fn DidUpdatePaintArtifact(
        &self,
        records: Option<Arc<canvas::CanvasChildRecordPublication>>,
    ) -> io::Result<()>;
    fn SubmitVideoFrame(
        &self,
        node: u64,
        video: &image_resource::VideoFrameResource,
    ) -> io::Result<ForeignLayer>;
}

/// Commands a local root can send to its selected compositor. Only the
/// layered implementation translates these to layer tree mutations.
pub enum ViewportMutation {
    TopOverscrollColor(Option<compositor_values::color4f::Color4f>),
    StartPageScaleAnimation {
        target_offset: compositor_tree::input_geometry::Point,
        use_anchor: bool,
        scale: f32,
        duration_milliseconds: i64,
    },
}

/// Owns the output lifecycle for one local root. Implement Composite for a
/// standalone sink, or implement the layered widget protocol for interactive output.
pub trait ICompositorEngine {
    fn supports_interaction(&self) -> bool {
        self.Layers().is_some()
    }
    fn Attach(&mut self, _lcd: bool) {}
    fn Composite(
        &self,
        client: &dyn LayerTreeViewDelegate,
        artifact: &Artifact,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate>;

    /// Only layered outputs offer the widget protocol. The implementation
    /// owns the tree and its resources for the lifetime of this local root.
    fn Layers(&self) -> Option<&dyn ILayerTreeView> {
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
    fn InvalidatePreparedArtifact(&self) {}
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
        _mutation: ViewportMutation,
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
    tree: LayerTreeView,
    // Separate from the layer tree's last push. A frame can be pushed
    // before the in-process display has successfully committed it.
    presented: RefCell<Option<frame::ArtifactKey>>,
}

pub type RasterFactory = fn(raster::FontRenderSettings, MemoryAllocator) -> Arc<dyn IRasterEngine>;

pub fn default_raster(fonts: raster::FontRenderSettings, allocator: MemoryAllocator) -> Arc<dyn IRasterEngine> {
    NewPageRasterEngine(raster::default_raster_components(fonts), allocator)
}

/// A Page's RasterEngine (one command-buffer identity per engine).
pub fn NewPageRasterEngine(
    components: raster::RasterComponents,
    allocator: crate::MemoryAllocator,
) -> Arc<dyn IRasterEngine> {
    static NEXT_COMMAND_BUFFER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let command_buffer = NEXT_COMMAND_BUFFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Arc::new(raster::RasterEngine::new(command_buffer, allocator, components))
}

impl MainCompositor {
    pub fn default_layerizer() -> Rc<RefCell<dyn ILayerizeEngine>> {
        Rc::new(RefCell::new(layerize::host::LayerizeEngine::default()))
    }

    pub fn default_in(fonts: raster::FontRenderSettings, allocator: MemoryAllocator) -> Self {
        Self::new(Self::default_layerizer(), default_raster(fonts, allocator))
    }

    /// Select the two resident engines for this local root.
    pub fn new(layerize: Rc<RefCell<dyn ILayerizeEngine>>, raster: Arc<dyn IRasterEngine>) -> Self {
        Self {
            presented: RefCell::new(None),
            tree: LayerTreeView::new(layerize, raster),
        }
    }
}

impl ICompositorEngine for MainCompositor {
    fn Attach(&mut self, lcd: bool) {
        self.tree.lcd_enabled = lcd;
    }

    fn Layers(&self) -> Option<&dyn ILayerTreeView> {
        Some(&self.tree)
    }

    fn Shutdown(&self) {
        self.tree.Shutdown();
    }

    fn InvalidatePreparedArtifact(&self) {
        self.presented.borrow_mut().take();
    }

    fn SetVisible(&self, visible: bool) {
        self.tree.SetVisible(visible);
    }

    fn UpdateProperties(
        &self,
        update: &paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        self.tree
            .DirectlyUpdateCompositedAnimationProperties(update)
    }

    fn SetScrollOffset(&self, element: foundation::CompositorElementId, position: Offset) {
        self.tree
            .DirectlySetScrollOffset(element, position);
    }

    fn Mutate(
        &self,
        client: &dyn LayerTreeViewDelegate,
        mutation: ViewportMutation,
    ) -> io::Result<()> {
        client.EnsureCompositor()?;
        self.tree.Mutate(match mutation {
            ViewportMutation::TopOverscrollColor(color) => {
                LayerizeMutation::SetTopOverscrollColor(color)
            }
            ViewportMutation::StartPageScaleAnimation {
                target_offset, use_anchor, scale, duration_milliseconds,
            } => LayerizeMutation::StartPageScaleAnimation {
                target_offset,
                use_anchor,
                scale,
                duration: scroll_animation::TimeDelta::Milliseconds(duration_milliseconds),
            },
        })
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
        let layer_tree = &self.tree;
        if layer_tree.in_main_frame.get() || !layer_tree.HasHost() {
            return Ok(());
        }
        let Some((width, height, scale)) = layer_tree.PushedViewport() else {
            return Ok(());
        };
        self.tree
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
            if !self.tree.HasHost() {
                return Ok(false);
            }
        } else {
            client.EnsureCompositor()?;
        }
        self.tree.ApplyPropertyAnimation(mutation);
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
        // WebFrameWidgetImpl::ApplyVisualProperties precedes the commit.
        // ProxyMain starts invisible (layer_tree_host.h:1109). Apply the
        // viewport before the synchronous presenter requests a BeginFrame.
        let started = browser_tracing::profile_input().then(std::time::Instant::now);
        let (width, height, scale) = (target.width, target.height, target.scale);
        let reusable = self
            .presented
            .borrow()
            .as_ref()
            .is_some_and(|frame| frame.matches(artifact, width, height, scale));
        if !reusable {
            client.EnsureCompositor()?;
            let tree = &self.tree;
            let (viewport, _) = tree.ViewportFor(artifact, width, height, scale)?;
            tree.SetViewport(viewport)?;
            client.CommitArtifact(artifact, width, height, scale)?;
            *self.presented.borrow_mut() =
                Some(frame::ArtifactKey::new(artifact, width, height, scale));
        }
        let profile = started.map(|start| (start, std::time::Instant::now()));
        client.RenderToTarget(target, profile)
    }
}
