//! Default cc host. Keep the protected allocation, synchronizer and lease
//! construction private to this instance.
use super::*;
use layerize_commit::{
    cc::layers::layer::MainLayerHostId,
    runtime::{layer_tree_host_proxy::Proxy, main_host::LayerTreeHost},
};
use std::ptr::NonNull;

use std::rc::Rc;

pub struct MainLayerTreeHostEngine {
    updates: Rc<dyn ILayerUpdateEngine>,
    preparation: Rc<dyn ICommitPreparationEngine>,
}

impl MainLayerTreeHostEngine {
    pub fn new(
        updates: Rc<dyn ILayerUpdateEngine>,
        preparation: Rc<dyn ICommitPreparationEngine>,
    ) -> Self {
        Self {
            updates,
            preparation,
        }
    }
}

impl Default for MainLayerTreeHostEngine {
    fn default() -> Self {
        Self::new(Rc::new(LayerUpdateEngine), Rc::new(CommitPreparationEngine))
    }
}

impl IMainLayerTreeHostEngine for MainLayerTreeHostEngine {
    fn CreateLayerTreeHost(&mut self, init: MainLayerTreeHostInit) -> Box<dyn IMainLayerTreeHost> {
        Box::new(MainHost::new(init, self))
    }
}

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
        // SAFETY: allocated by `new`; MainHost::drop waited for any
        // outstanding commit lease first.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

// Compile-time thread-safety of the family-independent main-half owners the
// impl thread reads inside the protected sequence.
// The family-bound assertions are in the compositor, which names the family.
const _: fn() = || {
    fn send_sync<T: Send + Sync>() {}
    fn send<T: Send>() {}
    send_sync::<Proxy>();
    send_sync::<MainLayerServices>();
    send::<LayerTreeHost>();
};

struct MainHost {
    updates: Rc<dyn ILayerUpdateEngine>,
    preparation: Rc<dyn ICommitPreparationEngine>,
    main: MainHostOwner,
    endpoint: Arc<Proxy>,
    paint: Arc<MainLayerServices>,
}

impl MainHost {
    fn new(input: MainLayerTreeHostInit, engines: &MainLayerTreeHostEngine) -> Self {
        let MainLayerTreeHostInit {
            params: init,
            paint,
        } = input;
        let endpoint = Arc::new(Proxy::new(init.sink, init.impl_on_owner_sequence));
        let mutator_host = init.mutator;
        let mut main = Box::new(LayerTreeHost::new(
            MainLayerHostId(init.id),
            init.owner,
            mutator_host,
            init.settings,
            init.threaded,
            endpoint.clone(),
        ));
        if let Some(color) = init.background_color {
            main.pending_commit_state_mut().background_color = color;
        }

        Self {
            updates: Rc::clone(&engines.updates),
            preparation: Rc::clone(&engines.preparation),
            main: MainHostOwner::new(main),
            endpoint,
            paint,
        }
    }
}

impl IMainLayerTreeHost for MainHost {
    fn Apply(&mut self, mutation: MainHostMutation) {
        use MainHostMutation::*;
        let main = self.main.GetMut(&self.endpoint);
        match mutation {
            SetViewportRectAndScale(rect, scale, surface) => {
                main.SetViewportRectAndScale(rect, scale, surface)
            }
            SetVisualDeviceViewportSize(size) => main.SetVisualDeviceViewportSize(size),
            SetTopOverscrollColor(color) => main.SetTopOverscrollColor(color),
            SetPageScaleFactorAndLimits(scale, min, max) => {
                main.SetPageScaleFactorAndLimits(scale, min, max)
            }
            StartPageScaleAnimation(offset, anchor, scale, duration) => {
                main.StartPageScaleAnimation(offset, anchor, scale, duration)
            }
            SetHaveScrollEventHandlers(value) => main.SetHaveScrollEventHandlers(value),
            SetEventListenerProperties(class, properties) => {
                main.SetEventListenerProperties(class, properties)
            }
            QueueImageDecode(id, image, speculative) => {
                main.pending_commit_state_mut().queued_image_decodes.push((
                    id,
                    Box::new(image),
                    speculative,
                ));
                main.SetNeedsCommit();
            }
            RequestPresentationTimeForNextFrame(callback) => main
                .pending_commit_state_mut()
                .pending_presentation_callbacks
                .push(callback),
            RequestSuccessfulPresentationTimeForNextFrame(callback) => main
                .pending_commit_state_mut()
                .pending_successful_presentation_callbacks
                .push(callback),
        }
    }

    fn Layers(&mut self) -> LayerContext<'_> {
        LayerContext::new(self.main.GetMut(&self.endpoint), &self.paint)
    }

    fn HasRootLayer(&self) -> bool {
        self.main.Get(&self.endpoint).root_layer().is_some()
    }

    fn SetRootLayer(&mut self, root: Option<LayerRef>) {
        self.main
            .GetMut(&self.endpoint)
            .SetRootLayer(root, &self.paint);
    }

    // cc/trees/property_tree.cc:2972-2979. Get waits for any protected
    // commit before lending the property trees to this query.
    fn HasElement(&self, element: ElementId) -> bool {
        use layerize_commit::cc::layers::layer::MainLayerHostRead;
        self.main.Get(&self.endpoint).property_trees().HasElement(element)
    }

    fn ShouldScrollOnMainThread(&self, element: ElementId) -> bool {
        use layerize_commit::cc::layers::layer::MainLayerHostRead;
        self.main
            .Get(&self.endpoint)
            .property_trees()
            .scroll_tree()
            .FindNodeFromElementId(element)
            .is_none_or(|node| !node.main_thread_repaint_reasons.empty())
    }

    fn CreateSurfaceForeignLayer(
        &mut self,
        range: SurfaceRange,
        stretch: bool,
        deadline: Option<u32>,
    ) -> Arc<dyn paint_artifact::ForeignLayer> {
        self.main.GetMut(&self.endpoint).CreateSurfaceForeignLayer(
            &self.paint,
            range,
            stretch,
            deadline,
        )
    }

    fn ApplyCompositorChanges(
        &mut self,
        data: &mut CompositorCommitData,
    ) -> (
        crate::commit::main_effects::CompositorScrollState,
        Option<f32>,
    ) {
        let main = self.main.GetMut(&self.endpoint);
        let scroll_state = main.ApplyCompositorChanges(data);
        let viewport_changed =
            data.page_scale_delta != 1.0 || !data.inner_viewport_scroll.scroll_delta.IsZero();
        let scale = viewport_changed.then(|| main.PageScaleFactor());

        (scroll_state, scale)
    }

    fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects,
    ) {
        self.main
            .GetMut(&self.endpoint)
            .NotifyTransitionRequestsFinished(id, rects)
    }

    fn RecreateUIResources(&mut self) {
        self.main.GetMut(&self.endpoint).RecreateUIResources();
    }

    /// LayerTreeHost::UpdateLayers (layer_tree_host.cc:958-972), run by
    /// ProxyMain::BeginMainFrame when the frame requested UPDATE_LAYERS
    /// (proxy_main.cc:441-455). Returns whether a layer's content updated.
    fn UpdateLayers(&mut self, features: &dyn PropertyTreeFeatures) -> bool {
        let main = self.main.GetMut(&self.endpoint);
        let Some(root) = main.root_layer().map(LayerRef::borrow) else {
            main.property_trees_mut().clear();
            main.RegisterViewportPropertyIds(Default::default());
            return false;
        };
        // Source: cc/trees/layer_tree_host.cc:1093-1125,1830-1837.
        let viewport = main.pending_commit_state().viewport_property_ids;
        {
            let _trace =
                browser_tracing::span("layerize", "Layerize.LayerTreeHost.UpdatePropertyTrees");
            self.updates
                .UpdatePropertyTrees(main.property_trees_mut(), &viewport, features);
        }
        let updates = {
            let mut trace = browser_tracing::span(
                "layerize",
                "Layerize.LayerTreeHost.FindLayersThatNeedUpdates",
            );
            let host_id = main.identity();
            trace.set(
                "layers",
                main.thread_unsafe_commit_state().num_layers() as f64,
            );
            let context = LayerContext::new(main, &self.paint);
            let updates = self
                .updates
                .FindLayersThatNeedUpdates(root, host_id, &context);
            trace.set("updates", updates.len() as f64);
            updates
        };
        main.PaintContent(&self.paint, updates)
    }

    /// Source: cc/trees/layer_tree_host.cc:424-503 (LayerTreeHost::
    /// WillCommit with ActivateCommitState). Without updates the activation
    /// is unwound and `None` returned (:470-483); otherwise persistent source
    /// frame numbering advances after the activated commit took its value
    /// (:487), `completion` is stored, which opens the protected sequence
    /// (:501), and the returned lease is the `&unsafe_state` ProxyMain posts
    /// with NotifyReadyToCommitOnImpl (proxy_main.cc:474-477).
    fn WillCommit(
        &mut self,
        has_updates: bool,
        owner: PropertyTreesOwnerId,
        completion: CompletionEvent,
        blocking: bool,
    ) -> Option<(CommitState, ProtectedCommitLease)> {
        let main = self.main.GetMut(&self.endpoint);
        {
            let mut trace =
                browser_tracing::span("layerize", "Layerize.LayerTreeHost.CollectLayerUpdateRects");
            if let Some(root) = main.root_layer().map(LayerRef::borrow) {
                let rects = self
                    .preparation
                    .CollectLayerUpdateRects(root, &mut LayerContext::new(main, &self.paint));
                trace.set("update_rects", rects.len() as f64);
                // FlatMap orders the transferred entries by layer ID.
                main.pending_commit_state_mut().layer_update_rects = rects.into_iter().collect();
            } else {
                main.pending_commit_state_mut().layer_update_rects.clear();
            }
        }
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
            self.paint.clone(),
            self.endpoint.clone(),
            completion,
            blocking,
        );
        Some((state, lease))
    }
    /// LayerTreeHost::SourceFrameNumber.
    fn SourceFrameNumber(&mut self) -> i32 {
        self.main
            .GetMut(&self.endpoint)
            .pending_commit_state()
            .source_frame_number
    }

    /// LayerTreeHost::CommitComplete (layer_tree_host.cc:552-570): retires
    /// the signaled commit completion on the owner sequence.
    fn CommitComplete(&self) {
        self.endpoint.CommitComplete();
    }

    fn SetNeedsCommit(&self) {
        self.endpoint.SetNeedsCommit(false);
    }

    fn WaitForProtectedSequenceCompletion(&self) {
        MainHostOwner::Wait(&self.endpoint);
    }

    fn WaitForCommitRelease(&self) {
        self.endpoint.WaitForCommitRelease();
    }
}

impl Drop for MainHost {
    /// The main host may not be freed while the impl side holds the commit
    /// lease (ProxyMain::Stop waits for the impl thread, proxy_main.cc:916-946).
    fn drop(&mut self) {
        self.endpoint.WaitForCommitRelease();
    }
}
