//! The document-thread layerizer and the commit protocol driven by ProxyMain.
//! All reads borrow the installed instance. Callbacks may re-enter between
//! commit steps, so the proxy never keeps a borrow across a client call.
use super::LayerizeEngine as NativeLayerizeEngine;
use super::*;
use crate::mutation::{LayerizeMutation, LayerizeUpdateInput, LayerizeUpdateResult};
use foundation::LifecycleInvalidation;

/// Read-only access to the resident paint artifact and recording services.
pub trait LayerizeQueries {
    fn HasResidentPaintArtifact(&self) -> bool;
    fn HasComposited(&self, element: crate::commit::input_types::ElementId) -> bool;
    fn ShouldScrollOnMainThread(&self, element: crate::commit::input_types::ElementId) -> bool;
    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<::paint::artifact::PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord;
    fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices>;
}

impl LayerizeQueries for NativeLayerizeEngine {
    fn HasResidentPaintArtifact(&self) -> bool {
        self.Query().HasResidentPaintArtifact()
    }
    fn HasComposited(&self, element: crate::commit::input_types::ElementId) -> bool {
        self.Query().HasComposited(element)
    }
    fn ShouldScrollOnMainThread(&self, element: crate::commit::input_types::ElementId) -> bool {
        self.Query().ShouldScrollOnMainThread(element)
    }
    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<::paint::artifact::PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord {
        self.Query()
            .ConvertPaintArtifactSubsetToRecord(artifact, state)
    }
    fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices> {
        self.Query().PaintValues()
    }
}

/// The main-thread half of the cc commit protocol.
pub trait LayerTreeCommit {
    fn MainFrameLifecycle(&self) -> &MainFrameLifecycle;
    fn MainFrameLifecycleMut(&mut self) -> &mut MainFrameLifecycle;
    fn ApplyCompositorChanges(&mut self, data: &mut CompositorCommitData) -> Option<f32>;
    fn ApplyMutatorEvents(
        &mut self,
        events: Option<Box<MutatorEvents>>,
    ) -> Vec<scroll_animation::compositor_mutation::ScrollAnimationCompletion>;
    fn PopScrollEffect(&self) -> Option<PacScrollEffect>;
    fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects,
    );
    fn RecreateUIResources(&mut self);
    fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool;
    fn WillCommit(
        &mut self,
        has_updates: bool,
        owner: PropertyTreesOwnerId,
        completion: CompletionEvent,
        blocking: bool,
    ) -> Option<(CommitState, ProtectedCommitLease)>;
    fn LayerTreeId(&self) -> u64;
    fn SourceFrameNumber(&mut self) -> i32;
    fn CommitComplete(&self);
    fn TakeFinishedImageDecodes(
        &mut self,
        results: Vec<(i32, bool)>,
    ) -> Vec<(ImageDecodeCallback, bool)>;
    fn DidCompletePageScaleAnimation(&mut self);
    fn TakeDidCompleteScaleAnimation(&mut self) -> bool;
}

/// The instance exists before the widget supplies its task queues. Only the
/// native cc state depends on the attachment, not the choice of engine.
pub struct LayerizeEngine {
    // Drop the attachment before the supplied engines even without Shutdown.
    active: Option<NativeLayerizeEngine>,
    paint: Rc<dyn IMainPaintEngine>,
    host: Box<dyn IMainLayerTreeHostEngine>,
    compositor: Box<dyn IPaintArtifactCompositorEngine>,
}

impl Default for LayerizeEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(MainPaintEngine::default()),
            Box::new(MainLayerTreeHostEngine::default()),
            Box::new(PaintArtifactCompositorEngine::default()),
        )
    }
}

impl LayerizeEngine {
    pub fn new(
        paint: Rc<dyn IMainPaintEngine>,
        host: Box<dyn IMainLayerTreeHostEngine>,
        compositor: Box<dyn IPaintArtifactCompositorEngine>,
    ) -> Self {
        Self {
            paint,
            host,
            compositor,
            active: None,
        }
    }
    fn active(&self) -> &NativeLayerizeEngine {
        self.active.as_ref().expect("layer tree initialized")
    }
    fn active_mut(&mut self) -> &mut NativeLayerizeEngine {
        self.active.as_mut().expect("layer tree initialized")
    }
}

impl LayerTreeCommit for LayerizeEngine {
    fn MainFrameLifecycle(&self) -> &MainFrameLifecycle {
        NativeLayerizeEngine::MainFrameLifecycle(self.active())
    }
    fn MainFrameLifecycleMut(&mut self) -> &mut MainFrameLifecycle {
        NativeLayerizeEngine::MainFrameLifecycleMut(self.active_mut())
    }
    fn ApplyCompositorChanges(&mut self, data: &mut CompositorCommitData) -> Option<f32> {
        NativeLayerizeEngine::ApplyCompositorChanges(self.active_mut(), data)
    }
    fn ApplyMutatorEvents(
        &mut self,
        events: Option<Box<MutatorEvents>>,
    ) -> Vec<scroll_animation::compositor_mutation::ScrollAnimationCompletion> {
        NativeLayerizeEngine::ApplyMutatorEvents(self.active_mut(), events)
    }
    fn PopScrollEffect(&self) -> Option<PacScrollEffect> {
        NativeLayerizeEngine::PopScrollEffect(self.active())
    }
    fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects,
    ) {
        NativeLayerizeEngine::NotifyTransitionRequestsFinished(self.active_mut(), id, rects)
    }
    fn RecreateUIResources(&mut self) {
        NativeLayerizeEngine::RecreateUIResources(self.active_mut())
    }
    fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool {
        NativeLayerizeEngine::UpdateLayers(self.active_mut(), features)
    }
    fn WillCommit(
        &mut self,
        has_updates: bool,
        owner: PropertyTreesOwnerId,
        completion: CompletionEvent,
        blocking: bool,
    ) -> Option<(CommitState, ProtectedCommitLease)> {
        NativeLayerizeEngine::WillCommit(
            self.active_mut(),
            has_updates,
            owner,
            completion,
            blocking,
        )
    }
    fn LayerTreeId(&self) -> u64 {
        NativeLayerizeEngine::LayerTreeId(self.active())
    }
    fn SourceFrameNumber(&mut self) -> i32 {
        NativeLayerizeEngine::SourceFrameNumber(self.active_mut())
    }
    fn CommitComplete(&self) {
        NativeLayerizeEngine::CommitComplete(self.active())
    }
    fn TakeFinishedImageDecodes(
        &mut self,
        results: Vec<(i32, bool)>,
    ) -> Vec<(ImageDecodeCallback, bool)> {
        NativeLayerizeEngine::TakeFinishedImageDecodes(self.active_mut(), results)
    }
    fn DidCompletePageScaleAnimation(&mut self) {
        NativeLayerizeEngine::DidCompletePageScaleAnimation(self.active_mut())
    }
    fn TakeDidCompleteScaleAnimation(&mut self) -> bool {
        NativeLayerizeEngine::TakeDidCompleteScaleAnimation(self.active_mut())
    }
}

/// One layerizer per threaded host. The host owns the engine until shutdown.
pub trait ILayerizeEngine: LayerTreeCommit + 'static {
    fn Initialize(
        &mut self,
        config: &compositor_values::compositor_config::CompositorConfig,
        to_impl: crate::commit::proxy::ProxyTaskQueue<crate::commit::proxy::MainToImpl>,
        runner: crate::commit::main_callbacks::TaskRunner,
        allocator: memory_allocator::MemoryAllocator,
    ) -> std::io::Result<crate::host::ThreadedLayerTreeHost>;
    fn Query(&self) -> &dyn LayerizeQueries;
    fn CreateVideoSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer>;
    fn CreateEmbeddedSurfaceLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer>;
    fn Shutdown(&mut self);
    fn Apply(&mut self, mutation: LayerizeMutation<'_>) -> LifecycleInvalidation;
    fn Update(
        &mut self,
        input: LayerizeUpdateInput<'_>,
    ) -> Result<LayerizeUpdateResult, LayerizeError>;
}

impl ILayerizeEngine for LayerizeEngine {
    fn Initialize(
        &mut self,
        config: &compositor_values::compositor_config::CompositorConfig,
        to_impl: crate::commit::proxy::ProxyTaskQueue<crate::commit::proxy::MainToImpl>,
        runner: crate::commit::main_callbacks::TaskRunner,
        allocator: memory_allocator::MemoryAllocator,
    ) -> std::io::Result<crate::host::ThreadedLayerTreeHost> {
        if self.active.is_some() {
            return Err(std::io::Error::other("layer tree already initialized"));
        }
        let (active, threaded) = crate::runtime::main_host_params::CreateThreaded(
            Rc::clone(&self.paint),
            &mut *self.host,
            &mut *self.compositor,
            config,
            to_impl,
            runner,
            allocator,
        )?;
        self.active = Some(active);
        Ok(threaded)
    }

    fn Query(&self) -> &dyn LayerizeQueries {
        self.active()
    }
    fn CreateVideoSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        NativeLayerizeEngine::CreateVideoSurfaceForeignLayer(self.active_mut(), range)
    }
    fn CreateEmbeddedSurfaceLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        NativeLayerizeEngine::CreateEmbeddedSurfaceLayer(self.active_mut(), range)
    }
    fn Shutdown(&mut self) {
        if let Some(mut active) = self.active.take() {
            active.Shutdown();
        }
    }
    fn Apply(&mut self, mutation: LayerizeMutation<'_>) -> LifecycleInvalidation {
        NativeLayerizeEngine::Apply(self.active_mut(), mutation)
    }
    fn Update(
        &mut self,
        input: LayerizeUpdateInput<'_>,
    ) -> Result<LayerizeUpdateResult, LayerizeError> {
        NativeLayerizeEngine::Update(self.active_mut(), input)
    }
}
