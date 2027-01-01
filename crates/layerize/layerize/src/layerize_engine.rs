//! `LayerizeEngine`: the owner of the main-thread compositor state.
//!
//! Chromium keeps the LayerTreeHost, PaintArtifactCompositor, the previously
//! pushed artifact, the cc::ScrollCallbacks client and the main-frame
//! deferral state on the main thread (local_frame_view.cc:3253,3348;
//! layer_tree_host.h:146-1198; proxy_main.cc:282-307,793-817). This engine owns
//! exactly those objects and the cc::Proxy of the LayerTreeHost.
pub mod assembly;
use crate::{
    commit::{
        animation_host::AnimationHostOwner,
        commit_state::CommitState,
        completion_event::CompletionEvent,
        compositor_commit_data::CompositorCommitData,
        input_types::ElementId,
        layerize_error::LayerizeError,
        main_effects::{MainHostInit, PacScrollEffect},
        mutator_host::MutatorEvents,
        property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
        proxy::ProtectedCommitLease,
        view_transition_request::ViewTransitionElementResourceRects,
    },
    runtime::{main_frame_lifecycle::MainFrameLifecycle, pac_scroll::PacScrollEffects},
};
use assembly::*;
use compositor_values::surface_id::SurfaceRange;
use std::{collections::HashMap, rc::Rc, sync::Arc};

/// LayerTreeHost::QueueImageDecode's base::OnceCallback<void(bool)>
/// (layer_tree_host.cc:2068-2083): run on the main thread with whether the
/// decode succeeded.
pub type ImageDecodeCallback = Box<dyn FnOnce(bool)>;

#[cfg(test)]
mod assembly_tests;
mod doors;
pub(crate) mod lifecycle;
#[cfg(test)]
mod paint_artifact_compositor_tests;

pub struct LayerizeEngine {
    // Immutable host identity. Reading it for a trace must not wait on a
    // protected commit lease held by the compositor.
    layer_tree_id: u64,
    main_frame_lifecycle: MainFrameLifecycle,
    paint_engine: Rc<dyn IMainPaintEngine>,
    paint: Arc<MainPaintServices>,
    pac: Option<Box<dyn IPaintArtifactCompositor>>,
    // Blink classifies each producer replacement against the artifact that
    // populated the resident PAC (LocalFrameView::PaintTree's
    // previous_artifact, local_frame_view.cc:3189-3226). This is the
    // immutable engine input itself, not a copied snapshot; PendingLayer's
    // PaintChunkSubset and RasterInvalidator::old_paint_artifact_ retain the
    // same object, as in Chromium. Paint's commit writes only an artifact it
    // has just recorded (still unshared), so holding this costs no per-frame
    // copy: a frame without repaint pushes this very Arc again (identity =
    // "not repainted"); only resource and retained-scroll updates version it.
    previous_artifact: Option<Arc<PaintArtifact>>,
    // PAC stores only Weak. Retaining this exact strong owner is required for
    // source scroll/snap/scrollbar-hidden delivery throughout PAC's lifetime.
    _scroll_callbacks: Arc<PacScrollCallbacks>,
    scroll_effects: PacScrollEffects,
    host: Box<dyn IMainLayerTreeHost>,
    // The main cc::AnimationHost (AnimationHost::CreateMainInstance), owned
    // here as Blink's LayerTreeView owns animation_host_; the main host holds
    // the same instance as ThreadUnsafeCommitState::mutator_host, which the
    // impl side reads inside the protected sequence (MutatorHost::
    // PushPropertiesTo, layer_tree_impl.cc:814-817). S1b-5.
    mutator_host: AnimationHostOwner,
    // LayerTreeHost::pending_image_decodes_ (layer_tree_host.h): request id
    // -> (callback, speculative). Kept beside the host rather than in it:
    // the host allocation is lent to the impl thread inside the protected
    // sequence (it is Send), while these callbacks are main-thread closures
    // the impl side never reads.
    pending_image_decodes: HashMap<i32, (ImageDecodeCallback, bool)>,
    // LayerTreeHost::did_complete_scale_animation_ (layer_tree_host.cc:
    // 573-576,1007-1010), set by ProxyMain::DidCompletePageScaleAnimation
    // and reported by the next CommitComplete.
    did_complete_scale_animation: bool,
}

impl LayerizeEngine {
    /// One attachment on the document thread. The host exists before PAC.
    /// Only a successful first paint preparation may attach the PAC root.
    pub(crate) fn Attach(
        paint_engine: Rc<dyn IMainPaintEngine>,
        paint: Arc<MainPaintServices>,
        init: MainHostInit,
        host_engine: &mut dyn IMainLayerTreeHostEngine,
        compositor_engine: &mut dyn IPaintArtifactCompositorEngine,
    ) -> Self {
        let layer_tree_id = init.id;
        let mutator_host = init.mutator.clone();
        let mut host = host_engine.CreateLayerTreeHost(MainLayerTreeHostInit {
            params: init,
            paint: Arc::clone(paint.CcServices()),
        });
        let scroll_effects = PacScrollEffects::default();
        let callbacks = PacScrollCallbacks::new(scroll_effects.clone());

        let pac = compositor_engine.CreateCompositor(PaintArtifactCompositorInit {
            callbacks: PacScrollCallbacks::Downgrade(&callbacks),
            layer: host.Layers(),
            paint: paint.clone(),
        });
        // PAC::RootLayer() is attached by the first UpdatePaintArtifact
        // (LocalFrameView::PushPaintArtifactToCompositor ->
        // ChromeClient::AttachRootLayer). Until then LayerTreeHost has no
        // root and DoUpdateLayers returns early (layer_tree_host.cc:958-978),
        // so a BeginMainFrame before the first paint never walks a root
        // whose property-tree indices PAC::Update has not assigned.
        Self {
            layer_tree_id,
            main_frame_lifecycle: Default::default(),
            paint_engine,
            paint,
            pac: Some(pac),
            previous_artifact: None,
            _scroll_callbacks: callbacks,
            scroll_effects,
            host,
            mutator_host,
            pending_image_decodes: HashMap::new(),
            did_complete_scale_animation: false,
        }
    }
    /// The shared cc/paint value capability the impl half's tile, raster and
    /// image-decode owners replay committed records with.
    pub(crate) fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices> {
        self.paint.PaintValues()
    }
    pub(crate) fn MainFrameLifecycle(&self) -> &MainFrameLifecycle {
        &self.main_frame_lifecycle
    }
    pub(crate) fn MainFrameLifecycleMut(&mut self) -> &mut MainFrameLifecycle {
        &mut self.main_frame_lifecycle
    }
    pub(crate) fn HasResidentPaintArtifact(&self) -> bool {
        self.previous_artifact.is_some()
    }

    // PaintArtifactCompositor::HasComposited, paint_artifact_compositor.cc:672-682.
    pub(crate) fn HasComposited(&self, element: ElementId) -> bool {
        self.HasResidentPaintArtifact() && self.host.HasElement(element)
    }

    pub(crate) fn ShouldScrollOnMainThread(&self, element: ElementId) -> bool {
        !self.HasResidentPaintArtifact() || self.host.ShouldScrollOnMainThread(element)
    }

    /// The main AnimationHost's SetNeedsCommit (MutatorHostClient ->
    /// LayerTreeHost -> ProxyMain::SetNeedsCommit).
    pub(crate) fn SetNeedsCommitFromMutatorHost(&self) {
        self.host.SetNeedsCommit()
    }

    /// Source: third_party/blink/renderer/platform/graphics/compositing/
    /// paint_chunks_to_cc_layer.cc:1240-1247 PaintChunksToCcLayer::Convert over a whole
    /// artifact (the document-thread video/drag-image recording).
    pub(crate) fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord {
        self.paint_engine
            .ConvertPaintArtifactSubsetToRecord(&self.paint, artifact, state)
    }

    /// Blink's video ForeignLayer, created through the resident main host.
    pub fn CreateVideoSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        self.host.CreateSurfaceForeignLayer(range, true, None)
    }

    /// Like DelegatedFrameHost::EmbedSurface, present at the child's own
    /// scale with a zero-frame deadline during a live resize.
    pub fn CreateEmbeddedSurfaceLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        self.host.CreateSurfaceForeignLayer(range, false, Some(0))
    }

    /// Main half of ProxyMain::BeginMainFrame's delta application
    /// (LayerTreeHost::ApplyCompositorChanges, layer_tree_host.cc:1207-1244).
    /// The client scroll state joins the same FIFO as PAC's offset callbacks,
    /// so it cannot overtake the final delta. Returns the main page scale
    /// factor when the viewport scale or inner viewport scroll changed.
    pub(crate) fn ApplyCompositorChanges(
        &mut self,
        data: &mut CompositorCommitData,
    ) -> Option<f32> {
        let (scroll_state, scale) = self.host.ApplyCompositorChanges(data);
        self.scroll_effects
            .Push(PacScrollEffect::DidUpdateCompositorScrollState(
                scroll_state,
            ));
        scale
    }

    fn ApplyToCompositor(&mut self, mutation: PaintArtifactMutation<'_>) -> bool {
        self.pac
            .as_mut()
            .is_some_and(|pac| pac.Apply(mutation, self.host.Layers()))
    }

    /// The main AnimationHost. It is read by the impl side's
    /// MutatorHost::PushPropertiesTo inside the protected sequence, so this
    /// waits for release just like the host (cc::AnimationHost
    /// waits through MutatorHostClient::WaitForProtectedSequenceCompletion).
    pub(crate) fn MutatorHost(&self) -> &AnimationHostOwner {
        self.host.WaitForProtectedSequenceCompletion();
        &self.mutator_host
    }

    /// Blink CompositorAnimation updates of the main AnimationHost, then
    /// MutatorHostClient::SetMutatorsNeedCommit -> LayerTreeHost::
    /// SetNeedsCommit.
    pub(crate) fn ApplySourcePropertyAnimation(
        &mut self,
        mutation: compositor_animation::compositor_mutation::PropertyAnimationMutation,
    ) {
        let animations = self.MutatorHost();
        animations.ApplySourcePropertyAnimation(mutation);
        if animations.TakeNeedsCommit() {
            self.SetNeedsCommitFromMutatorHost();
        }
    }

    pub(crate) fn ApplySourceScrollAnimation(
        &mut self,
        mutation: scroll_animation::compositor_mutation::ScrollAnimationMutation,
    ) {
        let animations = self.MutatorHost();
        let interrupted = animations.ApplySourceScrollAnimation(mutation);
        let needs_commit = animations.TakeNeedsCommit();
        // ScrollAnimatorCompositorCoordinator::RemoveAnimation: a replacement
        // offset must not inherit an interrupted impl animation's delta.

        if let Some(element) = interrupted {
            self.ApplyToCompositor(PaintArtifactMutation::DropScrollDeltaNextCommit(element));
        }
        if needs_commit {
            self.SetNeedsCommitFromMutatorHost();
        }
    }

    /// Source: cc/trees/layer_tree_host.cc:1254-1266
    /// (LayerTreeHost::ApplyMutatorEvents -> AnimationHost::
    /// SetAnimationEvents), called by ProxyMain::BeginMainFrame
    /// (proxy_main.cc:351-352). Returns the AnimationDelegate notifications
    /// of finished source scroll animations for the embedder.
    pub(crate) fn ApplyMutatorEvents(
        &mut self,
        events: Option<Box<MutatorEvents>>,
    ) -> Vec<scroll_animation::compositor_mutation::ScrollAnimationCompletion> {
        let animations = self.MutatorHost();
        if let Some(events) = events {
            animations.ApplySourceAnimationEvents(events);
        }
        animations.TakeSourceScrollCompletions()
    }

    pub(crate) fn PopScrollEffect(&self) -> Option<PacScrollEffect> {
        self.scroll_effects.Pop()
    }

    pub(crate) fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects,
    ) {
        self.host.NotifyTransitionRequestsFinished(id, rects)
    }

    pub(crate) fn RecreateUIResources(&mut self) {
        self.host.RecreateUIResources();
    }

    /// LayerTreeHost::UpdateLayers (layer_tree_host.cc:958-972), run by
    /// ProxyMain::BeginMainFrame when the frame requested UPDATE_LAYERS
    /// (proxy_main.cc:441-455). Returns whether a layer's content updated.
    pub(crate) fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool {
        self.host.UpdateLayers(features)
    }

    /// Source: cc/trees/layer_tree_host.cc:424-503 (LayerTreeHost::
    /// WillCommit with ActivateCommitState). Without updates the activation
    /// is unwound and `None` returned (:470-483); otherwise persistent source
    /// frame numbering advances after the activated commit took its value
    /// (:487), `completion` is stored, which opens the protected sequence
    /// (:501), and the returned lease is the `&unsafe_state` ProxyMain posts
    /// with NotifyReadyToCommitOnImpl (proxy_main.cc:474-477).
    pub(crate) fn WillCommit(
        &mut self,
        has_updates: bool,
        owner: PropertyTreesOwnerId,
        completion: CompletionEvent,
        blocking: bool,
    ) -> Option<(CommitState, ProtectedCommitLease)> {
        self.host
            .WillCommit(has_updates, owner, completion, blocking)
    }

    /// Same cc LayerTreeHost identity that the impl side reports.
    pub fn LayerTreeId(&self) -> u64 {
        self.layer_tree_id
    }

    /// LayerTreeHost::SourceFrameNumber.
    pub(crate) fn SourceFrameNumber(&mut self) -> i32 {
        self.host.SourceFrameNumber()
    }

    /// LayerTreeHost::CommitComplete (layer_tree_host.cc:552-570): retires
    /// the signaled commit completion on the owner sequence.
    pub(crate) fn CommitComplete(&self) {
        self.host.CommitComplete();
    }

    /// Source: cc/trees/layer_tree_host.cc:2068-2083
    /// (LayerTreeHost::QueueImageDecode). kSendExplicitDecodeRequestsImmediately
    /// is not taken: ProxyImpl has no QueueImageDecodeOnImpl task yet, so the
    /// request travels in the pending CommitState's queued_image_decodes
    /// (LayerTreeHostImpl::FinishCommit queues it on the impl side) and the
    /// result comes back in the next BeginMainFrameAndCommitState's
    /// completed_image_decode_requests.
    pub(crate) fn QueueImageDecode(
        &mut self,
        image: crate::commit::paint::DrawImage,
        callback: ImageDecodeCallback,
        speculative: bool,
    ) {
        // base::AtomicSequenceNumber s_image_decode_sequence_number
        // (layer_tree_host.cc), process-wide.
        static IMAGE_DECODE_SEQUENCE_NUMBER: std::sync::atomic::AtomicI32 =
            std::sync::atomic::AtomicI32::new(0);
        let _trace = browser_tracing::span("layerize", "Layerize.LayerTreeHost.QueueImageDecode");
        let id = IMAGE_DECODE_SEQUENCE_NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        self.pending_image_decodes
            .insert(id, (callback, speculative));
        self.host
            .Apply(MainHostMutation::QueueImageDecode(id, image, speculative));
    }

    /// LayerTreeHost::ImageDecodesFinished / NotifyImageDecodeFinished
    /// (layer_tree_host.cc:413-418,579-587): the stored callbacks of the
    /// finished requests, removed from the pending map. The caller runs them
    /// after releasing its borrow of this engine.
    pub(crate) fn TakeFinishedImageDecodes(
        &mut self,
        results: Vec<(i32, bool)>,
    ) -> Vec<(ImageDecodeCallback, bool)> {
        results
            .into_iter()
            .map(|(request_id, decode_succeeded)| {
                // CHECK(it != pending_image_decodes_.end()).
                let (callback, _speculative) = self
                    .pending_image_decodes
                    .remove(&request_id)
                    .expect("image decode request was queued by this LayerTreeHost");
                (callback, decode_succeeded)
            })
            .collect()
    }

    /// LayerTreeHost::DidCompletePageScaleAnimation (layer_tree_host.cc:
    /// 1007-1010).
    pub(crate) fn DidCompletePageScaleAnimation(&mut self) {
        self.did_complete_scale_animation = true;
    }
    /// The flag LayerTreeHost::CommitComplete reports and clears
    /// (layer_tree_host.cc:573-576).
    pub(crate) fn TakeDidCompleteScaleAnimation(&mut self) -> bool {
        std::mem::take(&mut self.did_complete_scale_animation)
    }

    /// Native child client finalization needs the current main tree; the
    /// main root is detached afterwards, before the host is dropped. Called
    /// after ProxyMain::Stop destroyed the impl half, so a commit it dropped
    /// is retired first instead of being reported as an impl failure.
    pub fn Shutdown(&mut self) {
        let Some(pac) = self.pac.take() else { return };
        self.host.WaitForCommitRelease();
        self.mutator_host.Clear();
        pac.Destroy(self.host.Layers());
        self.host.SetRootLayer(None);
        self.previous_artifact = None;
        // ~LayerTreeHost fails every pending image decode
        // (layer_tree_host.cc:291-294).
        for (_, (callback, _)) in std::mem::take(&mut self.pending_image_decodes) {
            callback(false);
        }
    }
}

impl Drop for LayerizeEngine {
    fn drop(&mut self) {
        self.Shutdown();
    }
}

impl LayerizeEngine {
    /// The default CPU main half: the Skia paint platform services
    /// (`NewMainPaintServices`) with the embedding's feature state, then
    /// the main host and PAC as in `Attach`.
    pub fn new(
        features: PaintFeatureValues,
        diagnostics: SkiaPaintDiagnostics,
        init: MainHostInit,
    ) -> Result<Self, PaintConfigurationError> {
        Self::new_in(features, diagnostics, init, Default::default())
    }

    pub fn new_in(
        features: PaintFeatureValues,
        diagnostics: SkiaPaintDiagnostics,
        init: MainHostInit,
        allocator: memory_allocator::MemoryAllocator,
    ) -> Result<Self, PaintConfigurationError> {
        let engine = Rc::new(MainPaintEngine::default());
        let paint = engine.CreatePaintServices(MainPaintInit {
            features,
            diagnostics,
            allocator,
        })?;
        Ok(Self::Attach(
            engine,
            paint,
            init,
            &mut MainLayerTreeHostEngine::default(),
            &mut PaintArtifactCompositorEngine::default(),
        ))
    }
}
