//! `LayerizeEngine`: the owner of the main-thread compositor state.
//!
//! Chromium keeps the LayerTreeHost, PaintArtifactCompositor, the previously
//! pushed artifact, the cc::ScrollCallbacks client and the main-frame
//! deferral state on the main thread (local_frame_view.cc:3253,3348;
//! layer_tree_host.h:146-1198; proxy_main.cc:282-307,793-817). This engine owns
//! exactly those objects and the cc::Proxy of the LayerTreeHost.
//! During S1a the compositor's EngineCore holds it and calls it at the points
//! where it ran the main half itself, on the same thread and in the same
//! order. In S1b Page owns this engine.
use crate::cc::layers::layer::{LayerContext, MainLayerHostId};
use crate::{
    commit::{
        animation_host::AnimationHostOwner,
        commit_state::CommitState,
        completion_event::CompletionEvent,
        compositor_commit_data::CompositorCommitData,
        input_types::ElementId,
        layerize_error::{LayerizeError, LayerizeErrorKind},
        main_effects::{MainHostInit, PacScrollEffect},
        paint::canvas_child_record::CanvasChildRecordReplay,
        mutator_host::MutatorEvents,
        proxy::ProtectedCommitLease,
        property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
        skia_region::SkRegion,
        view_transition_request::ViewTransitionElementResourceRects,
    },
    runtime::{
        layer_tree_host_proxy::Proxy,
        main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics},
        main_frame_lifecycle::MainFrameLifecycle,
        main_host::LayerTreeHost,
        pac_scroll::{PacScrollCallbacks, PacScrollEffects},
        paint::{
            CpuPaintRecord, CpuPaintValueServices, NewMainPaintServicesIn, PaintArtifact,
            PaintChunkSubset, PaintConfigurationError, PaintInput, PropertyTreeState,
        },
        paint_services::MainPaintServices,
    },
    third_party::blink::renderer::platform::graphics::compositing::{
        paint_artifact_compositor::PaintArtifactCompositor, paint_chunks_to_cc_layer,
    },
};
use compositor_values::surface_id::SurfaceRange;
use std::{collections::HashMap, ptr::NonNull, sync::Arc};

/// LayerTreeHost::QueueImageDecode's base::OnceCallback<void(bool)>
/// (layer_tree_host.cc:2068-2083): run on the main thread with whether the
/// decode succeeded.
pub type ImageDecodeCallback = Box<dyn FnOnce(bool)>;

mod doors;
pub(crate) mod lifecycle;
#[cfg(test)]
mod paint_artifact_compositor_tests;

/// Owner of the main LayerTreeHost allocation. The protected commit lease
/// (`commit::proxy::ProtectedCommitLease`) and this owner derive their
/// accesses from the same pointer. Every owner-side access goes through the
/// single waiting accessor `Get` / `GetMut`, which first waits for the
/// protected sequence (LayerTreeHost::WaitForProtectedSequenceCompletion).
struct MainHostOwner(NonNull<LayerTreeHost>);
impl MainHostOwner {
    fn new(host: Box<LayerTreeHost>) -> Self {
        Self(NonNull::from(Box::leak(host)))
    }
    fn Wait(endpoint: &Proxy) {
        use crate::commit::protected_sequence_synchronizer::ProtectedSequenceSynchronizer;
        endpoint.WaitForProtectedSequenceCompletion();
        debug_assert!(endpoint.ImplOnOwnerSequence() || !endpoint.InProtectedSequence());
    }
    fn Get(&self, endpoint: &Proxy) -> &LayerTreeHost {
        Self::Wait(endpoint);
        // SAFETY: owned allocation; the impl side holds no lease after the
        // wait above.
        unsafe { self.0.as_ref() }
    }
    fn GetMut(&mut self, endpoint: &Proxy) -> &mut LayerTreeHost {
        Self::Wait(endpoint);
        // SAFETY: as in `Get`; `&mut self` excludes other owner-side borrows.
        unsafe { self.0.as_mut() }
    }
    fn Pointer(&self) -> NonNull<LayerTreeHost> {
        self.0
    }
}
impl Drop for MainHostOwner {
    fn drop(&mut self) {
        // SAFETY: allocated by `new`; LayerizeEngine::drop waited for any
        // outstanding commit lease first.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

// Compile-time thread-safety of the family-independent main-half owners the
// impl thread reads inside the protected sequence.
// The family-bound assertions are in the compositor, which names the family.
#[allow(dead_code)]
const _: () = {
    fn assert_send_sync<T: Send + Sync>() {}
    fn assertions() {
        assert_send_sync::<Proxy>();
        assert_send_sync::<MainPaintServices>();
    }
};

pub struct LayerizeEngine {
    // Immutable host identity. Reading it for a trace must not wait on a
    // protected commit lease held by the compositor.
    layer_tree_id: u64,
    main_frame_lifecycle: MainFrameLifecycle,
    paint: Arc<MainPaintServices>,
    pac: Option<PaintArtifactCompositor>,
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
    // The main LayerTreeHost (declared after PAC: its root is detached in
    // Shutdown after PAC destruction). A stable allocation: the protected
    // commit lease points at it.
    main: MainHostOwner,
    endpoint: Arc<Proxy>,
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
    /// Creates the main LayerTreeHost and the canonical PAC with its scroll
    /// callbacks. `PAC::RootLayer()` is attached by the first
    /// `UpdatePaintArtifact`.
    pub(crate) fn WithPaintServices(
        paint: Arc<MainPaintServices>,
        init: MainHostInit,
    ) -> Self {
        let endpoint = Arc::new(Proxy::new(init.sink, init.impl_on_owner_sequence));
        let mutator_host = init.mutator;
        let mut main = Box::new(LayerTreeHost::new(
            MainLayerHostId(init.id),
            init.owner,
            mutator_host.clone(),
            init.settings,
            init.threaded,
            endpoint.clone(),
        ));
        if let Some(color) = init.background_color {
            main.pending_commit_state_mut().background_color = color;
        }
        let scroll_effects = PacScrollEffects::default();
        let callbacks = PacScrollCallbacks::new(scroll_effects.clone());
        let pac = {
            let mut context = LayerContext::new(&mut main, &**paint.CcServices());
            paint.CreateCompositor(PacScrollCallbacks::Downgrade(&callbacks), &mut context)
        };
        // PAC::RootLayer() is attached by the first UpdatePaintArtifact
        // (LocalFrameView::PushPaintArtifactToCompositor ->
        // ChromeClient::AttachRootLayer). Until then LayerTreeHost has no
        // root and DoUpdateLayers returns early (layer_tree_host.cc:958-978),
        // so a BeginMainFrame before the first paint never walks a root
        // whose property-tree indices PAC::Update has not assigned.
        Self {
            layer_tree_id: init.id,
            main_frame_lifecycle: Default::default(),
            paint,
            pac: Some(pac),
            previous_artifact: None,
            _scroll_callbacks: callbacks,
            scroll_effects,
            main: MainHostOwner::new(main),
            endpoint,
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
    /// The main LayerTreeHost, for its plain LayerTreeHost setters/getters.
    pub(crate) fn Main(&self) -> &LayerTreeHost {
        self.main.Get(&self.endpoint)
    }
    pub(crate) fn MainMut(&mut self) -> &mut LayerTreeHost {
        self.main.GetMut(&self.endpoint)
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

    /// The main AnimationHost's SetNeedsCommit (MutatorHostClient ->
    /// LayerTreeHost -> ProxyMain::SetNeedsCommit).
    pub(crate) fn SetNeedsCommitFromMutatorHost(&self) {
        self.endpoint.SetNeedsCommit(false)
    }

    /// Validates all producer metadata once, before changing resident owner
    /// state; the same live input is carried through PAC update.
    pub(crate) fn PrepareInput(&self, artifact: Arc<PaintArtifact>) -> Result<PaintInput, LayerizeError> {
        Ok(self.paint.PrepareInput(artifact)?)
    }

    /// Source: third_party/blink/renderer/platform/graphics/compositing/
    /// paint_chunks_to_cc_layer.cc:1240-1247 PaintChunksToCcLayer::Convert over a whole
    /// artifact (the document-thread video/drag-image recording).
    pub(crate) fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord {
        let chunks = PaintChunkSubset::from_artifact(artifact);
        let state = PropertyTreeState::from_source(state);
        paint_chunks_to_cc_layer::Convert(&chunks, &state, None, self.paint.as_ref())
    }

    /// Blink's video ForeignLayer, created through the resident main host.
    pub fn CreateVideoSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        self.main.GetMut(&self.endpoint)
            .CreateSurfaceForeignLayer(&**self.paint.CcServices(), range, true, None)
    }

    /// Like DelegatedFrameHost::EmbedSurface, present at the child's own
    /// scale with a zero-frame deadline during a live resize.
    pub fn CreateEmbeddedSurfaceLayer(
        &mut self,
        range: SurfaceRange,
    ) -> Arc<dyn ::paint::artifact::ForeignLayer> {
        self.main.GetMut(&self.endpoint)
            .CreateSurfaceForeignLayer(&**self.paint.CcServices(), range, false, Some(0))
    }

    /// Main half of ProxyMain::BeginMainFrame's delta application
    /// (LayerTreeHost::ApplyCompositorChanges, layer_tree_host.cc:1207-1244).
    /// The client scroll state joins the same FIFO as PAC's offset callbacks,
    /// so it cannot overtake the final delta. Returns the main page scale
    /// factor when the viewport scale or inner viewport scroll changed.
    pub(crate) fn ApplyCompositorChanges(&mut self, data: &mut CompositorCommitData) -> Option<f32> {
        let scroll_state = self.main.GetMut(&self.endpoint).ApplyCompositorChanges(data);
        let viewport_changed =
            data.page_scale_delta != 1.0 || !data.inner_viewport_scroll.scroll_delta.IsZero();
        let scale = viewport_changed.then(|| self.main.GetMut(&self.endpoint).PageScaleFactor());
        self.scroll_effects
            .Push(PacScrollEffect::DidUpdateCompositorScrollState(scroll_state));
        scale
    }

    pub(crate) fn ApplyScrollbarPaintMutation(
        &mut self,
        element: ElementId,
        opacity: f32,
        thumb_width: i32,
        needs_repaint: bool,
    ) -> bool {
        let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
        self.pac.as_ref().is_some_and(|pac| {
            self.paint.ApplyScrollbarPaintMutation(
                pac,
                element,
                opacity,
                thumb_width,
                needs_repaint,
                &mut context,
            )
        })
    }

    /// PaintArtifactCompositor::DirectlySetScrollOffset
    /// (paint_artifact_compositor.cc:1520-1533) on the resident PAC and main
    /// LayerTreeHost. `false` when PAC has no root layer or no cc scroll node
    /// for `element`, or the host is inside WillCommit.
    pub(crate) fn DirectlySetScrollOffset(
        &mut self,
        element: ElementId,
        offset: &crate::commit::geometry::PointF,
    ) -> bool {
        let Some(pac) = self.pac.as_ref() else {
            return false;
        };
        let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
        pac.DirectlySetScrollOffset(element, offset, &mut context)
    }

    pub(crate) fn ApplyCompositedAnimationProperties(
        &mut self,
        update: &::paint::artifact::CompositedAnimationPropertyUpdate,
    ) -> bool {
        let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
        self.paint
            .ApplyCompositedAnimationProperties(self.pac.as_ref().unwrap(), update, &mut context)
    }

    /// The main AnimationHost. It is read by the impl side's
    /// MutatorHost::PushPropertiesTo inside the protected sequence, so this
    /// is a waiting accessor like `Main()` (decision D2; cc::AnimationHost
    /// waits through MutatorHostClient::WaitForProtectedSequenceCompletion).
    pub(crate) fn MutatorHost(&self) -> &AnimationHostOwner {
        MainHostOwner::Wait(&self.endpoint);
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
        if let (Some(element), Some(pac)) = (interrupted, self.pac.as_ref()) {
            let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
            pac.DropCompositorScrollDeltaNextCommit(element, &mut context);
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
        self.main.GetMut(&self.endpoint).NotifyTransitionRequestsFinished(id, rects)
    }

    pub(crate) fn RecreateUIResources(&mut self) {
        self.main.GetMut(&self.endpoint).RecreateUIResources();
    }

    /// LayerTreeHost::UpdateLayers (layer_tree_host.cc:958-972), run by
    /// ProxyMain::BeginMainFrame when the frame requested UPDATE_LAYERS
    /// (proxy_main.cc:441-455). Returns whether a layer's content updated.
    pub(crate) fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool {
        let main = self.main.GetMut(&self.endpoint);
        main.UpdateLayers(&**self.paint.CcServices(), features)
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
        let main = self.main.GetMut(&self.endpoint);
        main.WillCommit(&**self.paint.CcServices());
        let state = main.ActivateCommitState(owner);
        if !has_updates {
            let _trace =
                browser_tracing::span("layerize", "Layerize.LayerTreeHost.UnwindCommitState");
            main.UnwindCommitState(state);
            return None;
        }
        main.pending_commit_state_mut().source_frame_number += 1;
        let _trace =
            browser_tracing::span("layerize", "Layerize.LayerTreeHost.BeginProtectedSequence");
        self.endpoint.BeginProtectedSequence(completion.clone());
        self.endpoint.DidBeginCommit();
        let lease = ProtectedCommitLease::new(
            self.main.Pointer(),
            self.paint.CcServices().clone(),
            self.endpoint.clone(),
            completion,
            blocking,
        );
        Some((state, lease))
    }

    /// Same cc LayerTreeHost identity that the impl side reports.
    pub fn LayerTreeId(&self) -> u64 {
        self.layer_tree_id
    }

    /// LayerTreeHost::SourceFrameNumber.
    pub(crate) fn SourceFrameNumber(&mut self) -> i32 {
        self.main.GetMut(&self.endpoint).pending_commit_state().source_frame_number
    }

    /// LayerTreeHost::CommitComplete (layer_tree_host.cc:552-570): retires
    /// the signaled commit completion on the owner sequence.
    pub(crate) fn CommitComplete(&self) {
        self.endpoint.CommitComplete();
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
        let main = self.main.GetMut(&self.endpoint);
        main.pending_commit_state_mut()
            .queued_image_decodes
            .push((id, Box::new(image), speculative));
        self.pending_image_decodes.insert(id, (callback, speculative));
        self.main.GetMut(&self.endpoint).SetNeedsCommit();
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

    /// LayerTreeHost::RequestPresentationTimeForNextFrame /
    /// RequestSuccessfulPresentationTimeForNextFrame (layer_tree_host.cc:
    /// 1372-1382): the callback travels with the next commit's CommitState
    /// and runs when that frame's presentation feedback arrives.
    pub(crate) fn RequestPresentationTimeForNextFrame(
        &mut self,
        callback: crate::commit::presentation_time_callback::PresentationCallback,
    ) {
        self.main
            .GetMut(&self.endpoint)
            .pending_commit_state_mut()
            .pending_presentation_callbacks
            .push(callback);
    }
    pub(crate) fn RequestSuccessfulPresentationTimeForNextFrame(
        &mut self,
        callback: crate::commit::presentation_time_callback::SuccessfulPresentationCallback,
    ) {
        self.main
            .GetMut(&self.endpoint)
            .pending_commit_state_mut()
            .pending_successful_presentation_callbacks
            .push(callback);
    }

    /// Native child client finalization needs the current main tree; the
    /// main root is detached afterwards, before the host is dropped. Called
    /// after ProxyMain::Stop destroyed the impl half, so a commit it dropped
    /// is retired first instead of being reported as an impl failure.
    pub fn Shutdown(&mut self) {
        self.endpoint.WaitForCommitRelease();
        self.mutator_host.Clear();
        if let Some(pac) = self.pac.take() {
            let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
            pac.Destroy(&mut context);
        }
        self.main.GetMut(&self.endpoint)
            .SetRootLayer(None, &**self.paint.CcServices());
        // ~LayerTreeHost fails every pending image decode
        // (layer_tree_host.cc:291-294).
        for (_, (callback, _)) in std::mem::take(&mut self.pending_image_decodes) {
            callback(false);
        }
    }
}

impl Drop for LayerizeEngine {
    /// The main host may not be freed while the impl side holds the commit
    /// lease (ProxyMain::Stop waits for the impl thread, proxy_main.cc:916-946).
    fn drop(&mut self) {
        self.endpoint.WaitForCommitRelease();
    }
}

/// The canvas-child raster input (`CanvasChildRecordReplay`) is the CPU
/// SkRegion recording the raster package downcasts to.
impl LayerizeEngine {
    /// The default CPU main half: the Skia paint platform services
    /// (`NewMainPaintServices`) with the embedding's feature state, then
    /// the main host and PAC as in `WithPaintServices`.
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
        let paint = Arc::new(NewMainPaintServicesIn(features, diagnostics, allocator)?);
        Ok(Self::WithPaintServices(paint, init))
    }

    /// LocalFrameView::PushPaintArtifactToCompositor -> PAC::Update against
    /// the previously pushed artifact, then the publication of PAC's
    /// canvas-child recordings for this source frame. The artifact becomes
    /// the resident one.
    pub(crate) fn UpdatePaintArtifact(
        &mut self,
        artifact: &Arc<PaintArtifact>,
        input: PaintInput,
    ) -> Result<Option<Arc<canvas::CanvasChildRecordPublication>>, LayerizeError> {
        let prepare_trace =
            browser_tracing::span("layerize", "Layerize.UpdatePaintArtifact.Prepare");
        // ChromeClient::AttachRootLayer on the first push, before PAC::Update
        // (which returns while its root has no host).
        if self.main.GetMut(&self.endpoint).root_layer().is_none() {
            let root = self.pac.as_ref().unwrap().RootLayer().cloned();
            self.main
                .GetMut(&self.endpoint)
                .SetRootLayer(root, &**self.paint.CcServices());
        }
        let had_canvas_children = self.pac.as_ref().unwrap().CanvasChildIds().next().is_some();
        let source_frame = u64::try_from(self.main.GetMut(&self.endpoint).pending_commit_state().source_frame_number)
            .expect("source main-frame number is nonnegative");
        let mut context = LayerContext::new(self.main.GetMut(&self.endpoint), &**self.paint.CcServices());
        drop(prepare_trace);
        self.paint.UpdateCompositor(
            self.pac.as_mut().unwrap(),
            input,
            self.previous_artifact.as_ref(),
            Vec::new(),
            &mut context,
        )?;
        let _publication_trace =
            browser_tracing::span("layerize", "Layerize.UpdatePaintArtifact.CanvasPublication");
        let pac = self.pac.as_ref().unwrap();
        let publication = match artifact.canvas_document.clone() {
            Some(_) if !had_canvas_children && pac.CanvasChildIds().next().is_none() => None,
            Some(document) => {
                let mut records = Vec::new();
                for child in pac.CanvasChildIds() {
                    // Source getter may have no cached recording. It does not
                    // turn that case into an empty PaintRecord.
                    let Some(record) = pac.GetCanvasChildPaintRecordReadLease(child, &context)
                    else {
                        continue;
                    };
                    let canvas_id = u64::try_from(record.state.paint_state.canvas_node_id)
                        .map_err(|_| LayerizeError {
                            kind: LayerizeErrorKind::InvalidDomNodeId,
                            detail: "canvas child record has a negative canvas identity".into(),
                        })?;
                    let child_id = u64::try_from(child.0).map_err(|_| LayerizeError {
                        kind: LayerizeErrorKind::InvalidDomNodeId,
                        detail: "canvas child record has a negative element identity".into(),
                    })?;
                    records.push(canvas::draw_element_image::CanvasChildPaintRecord {
                        paint_state: record.state.paint_state.clone(),
                        record: Arc::new(CanvasChildRecordReplay {
                            list: record.list,
                            offset: record.offset,
                        }) as canvas::CanvasRecord,
                        canvas: document.Element(canvas_id),
                        element: document.Element(child_id),
                    });
                }
                Some(Arc::new(canvas::CanvasChildRecordPublication::new(
                    document,
                    source_frame,
                    records,
                )))
            }
            None => {
                if pac.CanvasChildIds().next().is_some() {
                    return Err(LayerizeError {
                        kind: LayerizeErrorKind::MissingCanvasDocument,
                        detail: "canvas child record publication requires its canonical document identity".into(),
                    });
                }
                None
            }
        };
        drop(context);
        self.previous_artifact = Some(artifact.clone());
        Ok(publication)
    }
}
