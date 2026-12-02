//! The resident layer-list main-host subset required by PAC and TreeSynchronizer.
//! Source algorithms are identified individually; this is not a Proxy/platform
//! implementation. Request/sequence effects are independent injected capabilities.
//! Moved from compositor/src/runtime/main_host.rs; generic over the one `LayerizeFamily`.
use super::paint::{CpuForeignLayer, CpuPaintServices};
use crate::{
    adapter::main_layer::{
        LayerContext, MainLayerHost, MainLayerHostId, MainLayerHostRead, MainLayerHosts,
        MainLayerReadHosts, MainLayerServices,
    },
    cc::{
        input::layer_selection_bound::LayerSelection,
        layers::{
            layer::{Layer, LayerBorrow, LayerRef},
            layer_list_iterator::LayerListConstIterator,
        },
    },
    commit::{
        commit_state::{CommitState, ThreadUnsafeCommitState},
        compositor_commit_data::{CompositorCommitData, ScrollUpdateInfo},
        damage_reason::DamageReason,
        geometry::Rect,
        input_types::ElementId,
        layer_tree_debug_state::LayerTreeDebugState,
        layer_tree_settings::LayerTreeSettings,
        layerize_family::LayerizeFamily,
        main_callbacks::{MainViewTransitionRequest, TaskRunner},
        main_effects::{CompositorScrollState, LocalSurfaceId},
        property_ids::kInvalidPropertyNodeId,
        property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
        protected_sequence_synchronizer::ProtectedSequenceSynchronizer,
        scroll_source_type::ScrollSourceType,
        values::{UIResourceId, UIResourceRequestType},
        viewport_property_ids::ViewportPropertyIds,
        CommitTypes, PropertyTreesFor,
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
type ViewTransitionRequestOf<F> = <F as CommitTypes>::ViewTransitionRequest;
type ViewTransitionCaptureCallback<F> =
    <ViewTransitionRequestOf<F> as MainViewTransitionRequest>::FinishedCallback;
/// ViewTransitionElementResourceRects of the family's request type.
pub type ViewTransitionElementResourceRects<F> =
    <ViewTransitionRequestOf<F> as MainViewTransitionRequest>::ElementResourceRects;
/// Source effects at LayerTreeHost.cc:321-337,520-547,835-849,877-880.
/// The endpoint schedules actual embedding work and preserves monitor/metrics
/// notifications. It never owns a Layer, PAC, or this host. `Send + Sync`:
/// the impl thread reaches it through the main host inside the protected
/// sequence.
pub trait CpuMainHostEndpoint: ProtectedSequenceSynchronizer + Send + Sync {
    fn IsMainThread(&self) -> bool;
    fn CommitRequested(&self) -> bool;
    fn SetNeedsUpdateLayers(&self);
    fn SetNeedsCommit(&self, urgent: bool);
    fn NotifyLatencyInfoSwapPromiseMonitors(&self);
    fn SaveActiveEventMetrics(&self);
    fn TraceCommitRequest(&self, urgent: bool);
    fn SetTargetLocalSurfaceId(&self, id: LocalSurfaceId);
    fn IsRenderingPaused(&self) -> bool;
    fn NotifyNewLocalSurfaceIdExpectedWhilePaused(&self);
    fn UpdateDeferMainFrameUpdate(&self);
    fn MainThreadTaskRunner(&self) -> TaskRunner;
}
pub struct CpuMainLayerHost<F: LayerizeFamily> {
    // Source: cc/trees/layer_tree_host.h:1180-1188. Rust fields drop forward,
    // matching the callback-before-token-map C++ reverse declaration order.
    view_transition_callbacks: BTreeMap<u32, Option<ViewTransitionCaptureCallback<F>>>,
    view_transition_needs_new_lsid: BTreeMap<[u64; 2], bool>,
    // Source: cc/trees/layer_tree_host.h:1093-1095,1132,1146-1150.
    property_trees: PropertyTreesFor<F>,
    pending: CommitState<F>,
    unsafe_state: ThreadUnsafeCommitState<F>,
    element_layers: HashMap<ElementId, LayerBorrow<F>>,
    recording_scale_factor: f32,
    in_paint_layer_contents: bool,
    inside_will_commit: bool,
    next_ui_resource_id: i32,
    // Source: cc/trees/layer_tree_host.h:1097-1100,1129; source external Proxy/
    // task-runner effects are lent via one independent typed capability.
    settings: LayerTreeSettings,
    id: MainLayerHostId,
    threaded: bool,
    has_copy_request: bool,
    endpoint: Arc<dyn CpuMainHostEndpoint>,
}
impl<F: LayerizeFamily> CpuMainLayerHost<F> {
    // Source: cc/trees/layer_tree_host.cc:143-182. The caller supplies the
    // source global-sequence ID and actual executor mode; no thread is created.
    pub fn new(
        id: MainLayerHostId,
        owner: PropertyTreesOwnerId,
        mutator: F::MutatorHostHandle,
        settings: LayerTreeSettings,
        threaded: bool,
        endpoint: Arc<dyn CpuMainHostEndpoint>,
    ) -> Self {
        assert!(
            settings.use_layer_lists,
            "PAC main host requires native layer-list mode"
        );
        assert!(id.0 <= i32::MAX as u64, "native LayerTreeHost ID is int");
        let mut pending = CommitState::new(owner);
        pending.needs_gpu_rasterization_histogram = threaded;
        pending.needs_full_tree_sync = true;
        pending.debug_state = settings.initial_debug_state.clone();
        Self {
            view_transition_callbacks: BTreeMap::new(),
            view_transition_needs_new_lsid: BTreeMap::new(),
            property_trees: PropertyTreesFor::<F>::new(owner),
            pending,
            unsafe_state: ThreadUnsafeCommitState::new(mutator),
            element_layers: HashMap::new(),
            recording_scale_factor: 1.,
            in_paint_layer_contents: false,
            inside_will_commit: false,
            next_ui_resource_id: 1,
            settings,
            id,
            threaded,
            has_copy_request: false,
            endpoint,
        }
    }
    pub fn identity(&self) -> MainLayerHostId {
        self.id
    }

    /// Creates Blink's video ForeignLayer through the resident main-host
    /// context. Browser receives only Paint's type-erased layer handle; cc
    /// services, LayerContext and the concrete SurfaceLayer stay internal.
    pub fn CreateVideoSurfaceForeignLayer(
        &mut self,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
        range: <F as CommitTypes>::SurfaceRange,
    ) -> Arc<dyn paint::artifact::ForeignLayer> {
        let layer = crate::cc::layers::surface_layer::SurfaceLayer::<F>::Create(services);
        self.with_layer_context(services, derived, |c| {
            layer.SetSurfaceRange(range, None, c);
            // Blink's SurfaceLayerBridge stretches the child Surface into the
            // layer bounds.  Besides ordinary element resizing, this is what
            // maps a child frame expressed in CSS-pixel dimensions onto the
            // device-pixel bounds used at higher device scale factors.
            // Source: third_party/blink/renderer/platform/graphics/
            //         surface_layer_bridge.cc:126-143.
            layer.SetStretchContentToFillBounds(true, c);
            layer.SetIsDrawable(true, c);
            layer.SetHitTestable(true, c);
            Arc::new(CpuForeignLayer::new(layer, c)) as Arc<dyn paint::artifact::ForeignLayer>
        })
    }

    // Source: cc/trees/property_tree_layer_list_delegate.cc:53-110.
    // The native runtime always uses Chromium's layer-list delegate. Keep the
    // operation on the resident main PropertyTrees instead of exporting a
    // copied scroll snapshot through the Engine boundary.
    fn UpdateScrollOffsetFromImpl(&mut self, update: &ScrollUpdateInfo, source: ScrollSourceType) {
        let id = update.element_id;
        let (current, transform_id, realize_on_main) = {
            let (scroll_tree, _, state) = self.property_trees.scroll_tree_read_context();
            let current = scroll_tree.current_scroll_offset(id, state);
            let Some(node) = scroll_tree.FindNodeFromElementId(id) else {
                scroll_tree.NotifyDidCompositorScroll(
                    id,
                    &(current + update.scroll_delta),
                    source,
                    &update.snap_target_element_ids,
                    state,
                );
                return;
            };
            (
                current,
                node.transform_id,
                scroll_tree.ShouldRealizeScrollsOnMain(node),
            )
        };
        let new_offset = current + update.scroll_delta;
        if !new_offset.x().is_finite() || !new_offset.y().is_finite() {
            return;
        }
        let changed = {
            let (scroll_tree, _, state) = self.property_trees.scroll_tree_with_context();
            scroll_tree.SetScrollOffset(id, &new_offset, state)
        };
        if changed && transform_id != kInvalidPropertyNodeId {
            let (transform_tree, mut context) = self.property_trees.transform_tree_with_context();
            let transform = transform_tree.MutableNode(transform_id);
            if *transform.scroll_offset() != new_offset {
                transform.SetScrollOffset(&new_offset, DamageReason::kUntracked);
                transform.needs_local_transform_update = true;
                transform.SetTransformChanged(DamageReason::kUntracked);
                transform_tree.set_needs_update(true, &mut context);
            }
        }
        if changed {
            if realize_on_main {
                <Self as MainLayerHost<F>>::SetNeedsCommit(self);
            }
            <Self as MainLayerHost<F>>::SetNeedsUpdateLayers(self);
        }
        let (scroll_tree, _, state) = self.property_trees.scroll_tree_read_context();
        scroll_tree.NotifyDidCompositorScroll(
            id,
            &new_offset,
            source,
            &update.snap_target_element_ids,
            state,
        );
    }

    // Source: cc/trees/layer_tree_host.cc:1207-1244. Viewport scale/control
    // deltas are applied by their respective translated paths; this resident
    // layer-list host owns the ordinary scroll and scrollbar portions.
    pub fn ApplyCompositorChanges(
        &mut self,
        data: &mut CompositorCommitData,
    ) -> CompositorScrollState {
        if self.unsafe_state.root_layer.is_some() {
            // Source: cc/trees/layer_tree_host.cc:1129-1201. The translated
            // commit value already carries the inner viewport element id, so
            // the layer-list host can apply it through the same delegate path
            // even when Blink did not register a separate outer viewport.
            if data.inner_viewport_scroll.element_id.IsValid() {
                self.UpdateScrollOffsetFromImpl(
                    &data.inner_viewport_scroll,
                    ScrollSourceType::kNone,
                );
            }
            for scroll in &data.scrolls {
                let source = if scroll.element_id == data.scroll_latched_element_id {
                    data.scroll_type
                } else {
                    ScrollSourceType::kNone
                };
                self.UpdateScrollOffsetFromImpl(scroll, source);
            }
            let (scroll_tree, _, state) = self.property_trees.scroll_tree_read_context();
            for scrollbar in &data.scrollbars {
                scroll_tree.NotifyDidChangeScrollbarsHidden(
                    scrollbar.element_id,
                    scrollbar.hidden,
                    state,
                );
            }
        }
        // LayerTreeHost::ApplyPageScaleDeltaFromImplSide, cc:910-917,
        // SetPageScaleFromImplSide, cc:1865-1878. This is the same pending
        // factor committed back to the impl owner, never a second scale model.
        if data.page_scale_delta != 1.0 {
            self.pending.page_scale_factor *= data.page_scale_delta;
            self.SetPropertyTreesNeedRebuild();
        }
        // LayerTreeHost.cc:1240: after native scroll offsets/scrollbars, the
        // client receives the state belonging to this exact commit.
        CompositorScrollState {
            is_scroll_active: data.is_scroll_active,
            scroll_latched_element_id: data.scroll_latched_element_id,
            source_type: data.scroll_type,
            done_containers: data
                .scroll_end_data
                .done_containers
                .iter()
                .copied()
                .collect(),
        }
    }
    // Source: cc/trees/layer_tree_host.cc:1459-1475.
    pub fn SetHaveScrollEventHandlers(&mut self, value: bool) {
        if self.pending.have_scroll_event_handlers == value {
            return;
        }
        self.pending.have_scroll_event_handlers = value;
        self.SetNeedsCommit();
    }
    pub fn SetEventListenerProperties(
        &mut self,
        class: crate::commit::event_listener_properties::EventListenerClass,
        properties: crate::commit::event_listener_properties::EventListenerProperties,
    ) {
        let slot = &mut self.pending.event_listener_properties[class as usize];
        if *slot == properties {
            return;
        }
        *slot = properties;
        self.SetNeedsCommit();
    }
    pub fn pending_commit_state(&self) -> &CommitState<F> {
        &self.pending
    }
    pub fn pending_commit_state_mut(&mut self) -> &mut CommitState<F> {
        &mut self.pending
    }
    pub fn thread_unsafe_commit_state(&self) -> &ThreadUnsafeCommitState<F> {
        &self.unsafe_state
    }
    pub fn root_layer(&self) -> Option<&LayerRef<F>> {
        self.unsafe_state.root_layer.as_ref()
    }
    fn with_layer_context<T>(
        &mut self,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
        f: impl FnOnce(&mut LayerContext<'_, F>) -> T,
    ) -> T {
        let mut hosts = CpuMainLayerHosts { host: self };
        let mut context = LayerContext::new(&mut hosts, services).WithDerivedServices(derived);
        f(&mut context)
    }
    /// Lends the same resident main-thread state to Chromium's commit walk.
    /// `unsafe_state` is never cloned: the synchronization context resolves
    /// every main Layer through a read-only view over this host's disjoint
    /// fields for the duration of the call. The impl half wraps the lent
    /// read-only LayerContext in its TreeSynchronizer context.
    pub fn WithCommitContext<T>(
        &mut self,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
        f: impl FnOnce(&ThreadUnsafeCommitState<F>, &mut LayerContext<'_, F>, MainLayerHostId) -> T,
    ) -> T {
        let Self {
            property_trees,
            pending,
            unsafe_state,
            element_layers,
            recording_scale_factor,
            in_paint_layer_contents,
            inside_will_commit,
            settings,
            id,
            threaded,
            endpoint,
            ..
        } = self;
        let hosts = CpuMainLayerReadHosts {
            host: CpuMainLayerReadHost {
                property_trees,
                pending,
                unsafe_state,
                element_layers,
                recording_scale_factor: *recording_scale_factor,
                in_paint_layer_contents: *in_paint_layer_contents,
                inside_will_commit: *inside_will_commit,
                settings,
                id: *id,
                threaded: *threaded,
                endpoint,
            },
        };
        let mut layer = LayerContext::new_read_only(&hosts, services).WithDerivedServices(derived);
        f(unsafe_state, &mut layer, *id)
    }
    // Source: cc/trees/layer_tree_host.cc:1393-1407,1417. HUD ownership and
    // Proxy lifecycle are outside this explicitly selected layer-list owner.
    pub fn SetRootLayer(
        &mut self,
        root: Option<LayerRef<F>>,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
    ) {
        if self.unsafe_state.root_layer == root {
            return;
        }
        if let Some(old) = self.unsafe_state.root_layer.as_ref().map(LayerRef::borrow) {
            self.WaitForProtectedSequenceCompletion();
            self.with_layer_context(services, derived, |c| old.SetLayerTreeHost(None, c));
        }
        self.unsafe_state.root_layer = root;
        if let Some(root) = self.unsafe_state.root_layer.as_ref().map(LayerRef::borrow) {
            let id = self.id;
            self.with_layer_context(services, derived, |c| {
                root.WithSourceRef(c, |object, c| {
                    debug_assert!(object.base().parent(c).is_none())
                });
                root.SetLayerTreeHost(Some(id), c);
            });
        }
        self.SetNeedsFullTreeSync();
    }
    // Source: cc/trees/layer_tree_host.cc:504-517. This is the source's explicit
    // commit transfer: property-tree assignment, take change state, reset, then
    // move the commit and retain only its selective persistent constructor.
    pub fn ActivateCommitState(&mut self, owner: PropertyTreesOwnerId) -> CommitState<F> {
        debug_assert!(self.IsMainThread());
        // Chromium copies the main trees here (`pending_commit_state()->
        // property_trees = *property_trees();`, layer_tree_host.cc:509-511):
        // the main LayerTreeHost keeps its trees for the next incremental
        // PaintArtifactCompositor update, while the copy is locked in for
        // the impl thread. The copy is not a move.
        let mut trace =
            browser_tracing::span("layerize", "Layerize.LayerTreeHost.ActivateCommitState");
        if browser_tracing::enabled() {
            trace.set("transform_nodes", self.property_trees.transform_tree().size() as f64);
            trace.set("effect_nodes", self.property_trees.effect_tree().size() as f64);
            trace.set("clip_nodes", self.property_trees.clip_tree().size() as f64);
            trace.set("scroll_nodes", self.property_trees.scroll_tree().size() as f64);
        }
        {
            let _copy_trace = browser_tracing::span(
                "layerize",
                "Layerize.LayerTreeHost.ActivateCommitState.CopyPropertyTrees",
            );
            self.pending.property_trees.AssignFrom(&self.property_trees);
        }
        {
            let _change_trace = browser_tracing::span(
                "layerize",
                "Layerize.LayerTreeHost.ActivateCommitState.TakeChangeState",
            );
            self.pending
                .property_trees
                .TakeChangeStateFrom(&mut self.property_trees);
            self.property_trees.ResetAllChangeTracking();
        }
        let persistent = self.pending.CopyPersistent(owner);
        std::mem::replace(&mut self.pending, persistent)
    }
    /// Source: cc/trees/layer_tree_host.cc:470-483. WillCommit found no
    /// update: undo ActivateCommitState, keep the change tracking of the
    /// snapshot on the main property trees and advance the source frame.
    pub fn UnwindCommitState(&mut self, activated: CommitState<F>) {
        debug_assert!(self.IsMainThread());
        self.pending = activated;
        self.pending.source_frame_number += 1;
        self.property_trees
            .ApplyChangeStateFrom(&mut self.pending.property_trees);
        self.pending.property_trees.clear();
    }

    // Source: cc/trees/layer_tree_host.cc:421-441. Raster invalidation lives
    // on the resident main-thread Layer until WillCommit snapshots it into the
    // move-only CommitState consumed by the impl tree.
    pub fn WillCommit(
        &mut self,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
    ) {
        let mut trace =
            browser_tracing::span("layerize", "Layerize.LayerTreeHost.CollectLayerUpdateRects");
        let Some(root) = self.unsafe_state.root_layer.as_ref().map(LayerRef::borrow) else {
            self.pending.layer_update_rects.clear();
            return;
        };
        let mut update_rects = Vec::new();
        self.with_layer_context(services, derived, |context| {
            let mut iterator = LayerListConstIterator::new(Some(root), context);
            while let Some(layer) = iterator.Dereference().cloned() {
                layer.WithSource(context, |object, context| {
                    let layer = object.base();
                    let rect = *layer.update_rect(context);
                    if rect.IsEmpty() {
                        return;
                    }
                    layer.SetNeedsPushProperties(Layer::<F>::kChangedGeneralProperty, context);
                    update_rects.push((layer.id(), rect));
                    layer.ResetUpdateRect(context);
                });
                iterator.Increment(context);
            }
        });
        update_rects.sort_by_key(|(id, _)| *id);
        trace.set("update_rects", update_rects.len() as f64);
        self.pending.layer_update_rects = update_rects.into_iter().collect();
    }
    // Source: cc/trees/layer_tree_host.cc:1477-1530,1719-1771. Surface identity
    // remains an Engine-owned Viz protocol value; Page supplies no Host/tree
    // object. All Proxy side effects are emitted through the injected endpoint.
    pub fn SetViewportRectAndScale(
        &mut self,
        device_viewport_rect: Rect,
        device_scale_factor: f32,
        local_surface_id_from_parent: LocalSurfaceId,
    ) {
        use compositor_values::local_surface_id::LocalSurfaceId as _;

        let previous_local_surface_id = self.pending.local_surface_id_from_parent;
        self.SetLocalSurfaceIdFromParent(local_surface_id_from_parent);

        let device_viewport_rect_changed =
            self.pending.device_viewport_rect != device_viewport_rect;
        if device_viewport_rect_changed {
            self.pending.device_viewport_rect = device_viewport_rect;
        }

        let mut painted_device_scale_factor_changed = false;
        let mut device_scale_factor_changed = false;
        if self.settings.use_painted_device_scale_factor {
            debug_assert_eq!(self.pending.device_scale_factor, 1.0);
            if self.pending.painted_device_scale_factor != device_scale_factor {
                self.pending.painted_device_scale_factor = device_scale_factor;
                painted_device_scale_factor_changed = true;
            }
        } else {
            debug_assert_eq!(self.pending.painted_device_scale_factor, 1.0);
            if self.pending.device_scale_factor != device_scale_factor {
                self.pending.device_scale_factor = device_scale_factor;
                device_scale_factor_changed = true;
            }
        }

        if local_surface_id_from_parent.is_valid()
            && previous_local_surface_id != local_surface_id_from_parent
            && device_viewport_rect_changed
        {
            self.endpoint
                .SetTargetLocalSurfaceId(local_surface_id_from_parent);
        }

        if device_viewport_rect_changed
            || painted_device_scale_factor_changed
            || device_scale_factor_changed
        {
            self.SetPropertyTreesNeedRebuild();
            self.SetNeedsCommitUrgent();
        }
    }

    pub fn PageScaleFactor(&self) -> f32 {
        self.pending.page_scale_factor
    }
    // Source: cc/trees/layer_tree_host.cc:1592-1625.
    pub fn SetPageScaleFactorAndLimits(
        &mut self,
        mut page_scale_factor: f32,
        mut min_page_scale_factor: f32,
        max_page_scale_factor: f32,
    ) {
        if self.pending.page_scale_factor_limits_set
            && self.pending.page_scale_factor == page_scale_factor
            && self.pending.min_page_scale_factor == min_page_scale_factor
            && self.pending.max_page_scale_factor == max_page_scale_factor
        {
            return;
        }
        if page_scale_factor <= 0.0 {
            page_scale_factor = 1.0;
        }
        if min_page_scale_factor <= 0.0 {
            min_page_scale_factor = page_scale_factor;
        }
        debug_assert!(max_page_scale_factor >= min_page_scale_factor);
        debug_assert!(page_scale_factor >= min_page_scale_factor);
        debug_assert!(page_scale_factor <= max_page_scale_factor);
        debug_assert!(
            self.settings.is_for_scalable_page
                || page_scale_factor == self.pending.page_scale_factor
        );

        self.pending.page_scale_factor_limits_set = true;
        self.pending.page_scale_factor = page_scale_factor;
        self.pending.min_page_scale_factor = min_page_scale_factor;
        self.pending.max_page_scale_factor = max_page_scale_factor;
        self.SetPropertyTreesNeedRebuild();
        self.SetNeedsCommit();
    }
    // Source: cc/trees/layer_tree_host.cc:1627-1636. The animation rides the
    // next commit (CommitState::pending_page_scale_animation, pulled by
    // LayerTreeImpl::PullPropertiesFrom, layer_tree_impl.cc:919-921).
    pub fn StartPageScaleAnimation(
        &mut self,
        target_offset: compositor_tree::input_geometry::Point,
        use_anchor: bool,
        scale: f32,
        duration: scroll_animation::TimeDelta,
    ) {
        self.pending.pending_page_scale_animation = Some(Box::new(
            crate::commit::page_scale_animation::PendingPageScaleAnimation::new(
                &target_offset,
                use_anchor,
                scale,
                &duration,
            ),
        ));
        self.SetNeedsCommit();
    }

    // Source: cc/trees/layer_tree_host.cc:1719-1771.
    fn SetLocalSurfaceIdFromParent(&mut self, id: LocalSurfaceId) {
        if self.pending.local_surface_id_from_parent == id {
            return;
        }
        let current = self.pending.local_surface_id_from_parent;
        self.pending.local_surface_id_from_parent = id;
        if self.endpoint.IsRenderingPaused() {
            self.endpoint.NotifyNewLocalSurfaceIdExpectedWhilePaused();
        }
        if current.embed_token == id.embed_token
            && current.parent_sequence_number == id.parent_sequence_number
        {
            return;
        }
        self.endpoint.UpdateDeferMainFrameUpdate();
        self.SetNeedsCommit();
    }

    // Source: cc/trees/layer_tree_host.cc:1919-1922.
    fn SetPropertyTreesNeedRebuild(&mut self) {
        self.property_trees.set_needs_rebuild(true);
        self.SetNeedsUpdateLayers();
    }

    fn SetNeedsCommitUrgent(&mut self) {
        self.endpoint.TraceCommitRequest(true);
        debug_assert!(self.IsMainThread());
        self.endpoint.SetNeedsCommit(true);
        self.endpoint.NotifyLatencyInfoSwapPromiseMonitors();
        self.endpoint.SaveActiveEventMetrics();
    }
    // Source: cc/trees/layer_tree_host.cc:958-978,1093-1125,1830-1837.
    // HUD/client/benchmark timing hooks are embedding effects and surround this
    // method in EngineAssembly; all tree selection and Layer::Update dispatch
    // remains on the same resident main host here.
    pub fn UpdateLayers(
        &mut self,
        services: &dyn MainLayerServices,
        derived: &(dyn CpuPaintServices<F> + 'static),
        features: &dyn PropertyTreeFeatures,
    ) -> bool {
        if self.unsafe_state.root_layer.is_none() {
            self.property_trees.clear();
            self.pending.viewport_property_ids = ViewportPropertyIds::default();
            return false;
        }

        // Source: cc/trees/layer_tree_host.cc:1093-1125 ->
        // draw_property_utils::UpdatePropertyTrees (draw_property_utils.cc:
        // 1590-1605) over the main PropertyTrees.
        let ids = self.pending.viewport_property_ids;
        {
            let _trace =
                browser_tracing::span("layerize", "Layerize.LayerTreeHost.UpdatePropertyTrees");
            crate::commit::draw_property_utils::UpdatePropertyTrees(
                &mut self.property_trees,
                &ids,
                features,
            );
        }
        let mut find_trace = browser_tracing::span(
            "layerize",
            "Layerize.LayerTreeHost.FindLayersThatNeedUpdates",
        );
        let root = self
            .unsafe_state
            .root_layer
            .as_ref()
            .expect("source root Layer")
            .borrow();
        let root_id = root.id();
        let host_id = self.id;
        let mut updates = Vec::new();
        self.with_layer_context(services, derived, |context| {
            let mut iterator = LayerListConstIterator::new(Some(root), context);
            while let Some(layer) = iterator.Dereference().cloned() {
                layer.WithSourceRef(context, |object, context| {
                    let layer = object.base();
                    let trees = context.Host(host_id).property_trees();
                    let effect_id = layer.effect_tree_index(context);
                    let transform_id = layer.transform_tree_index(context);
                    let clip_id = layer.clip_tree_index(context);
                    let scroll_id = layer.scroll_tree_index(context);
                    trees.effect_tree().Node(effect_id);
                    trees.transform_tree().Node(transform_id);
                    trees.clip_tree().Node(clip_id);
                    trees.scroll_tree().Node(scroll_id);
                    let effect = trees.effect_tree().Node(effect_id);
                    let skip = layer.id() != root_id
                        && !(effect.HasRenderSurface() && effect.subtree_has_copy_request)
                        && (!trees
                            .transform_tree()
                            .Node(transform_id)
                            .node_and_ancestors_are_animated_or_invertible
                            || !effect.is_drawn);
                    if skip || !effect.is_drawn || !layer.draws_content(context) {
                        return;
                    }
                    if layer.bounds(context).IsEmpty() && !effect.filters.HasReferenceFilter() {
                        return;
                    }
                    // Source IsLayerBackFaceVisible returns false unconditionally
                    // for the main-thread path (draw_property_utils.cc:465-469).
                    updates.push(layer.id());
                });
                iterator.Increment(context);
            }
        });
        find_trace.set("layers", self.unsafe_state.num_layers() as f64);
        find_trace.set("updates", updates.len() as f64);
        drop(find_trace);

        let _paint_trace =
            browser_tracing::span("layerize", "Layerize.LayerTreeHost.PaintContent");
        self.in_paint_layer_contents = true;
        let mut updated = false;
        self.with_layer_context(services, derived, |context| {
            for id in updates {
                let layer = context
                    .Host(host_id)
                    .LayerById(id)
                    .expect("update list retains a live source Layer");
                updated |= layer.Update(context);
            }
        });
        self.in_paint_layer_contents = false;
        updated
    }
    // Source: cc/trees/layer_tree_host.cc:589-604. BindOnce copies only the
    // explicit callback map argument, exactly as the source posted task does.
    pub fn NotifyTransitionRequestsFinished(
        &mut self,
        id: u32,
        rects: &ViewTransitionElementResourceRects<F>,
    ) {
        debug_assert!(self.IsMainThread());
        if let Some(callback) = self
            .view_transition_callbacks
            .get_mut(&id)
            .and_then(Option::take)
        {
            let rects = rects.clone();
            self.endpoint
                .MainThreadTaskRunner()
                .PostTask(Box::new(move || callback(&rects)));
            self.view_transition_callbacks.remove(&id);
        }
    }
    // Source: cc/trees/layer_tree_host.cc:1800-1806.
    fn RequestNewLocalSurfaceId(&mut self) {
        if self.pending.new_local_surface_id_request {
            return;
        }
        self.pending.new_local_surface_id_request = true;
        self.SetNeedsCommit();
    }
}
impl<F: LayerizeFamily> ProtectedSequenceSynchronizer for CpuMainLayerHost<F> {
    // Source: cc/trees/layer_tree_host.cc:329-337,520-524.
    fn IsOwnerThread(&self) -> bool {
        self.endpoint.IsOwnerThread()
    }
    fn InProtectedSequence(&self) -> bool {
        self.endpoint.InProtectedSequence()
    }
    fn WaitForProtectedSequenceCompletion(&self) {
        if self.threaded {
            self.endpoint.WaitForProtectedSequenceCompletion();
        }
    }
}
impl<F: LayerizeFamily> MainLayerHostRead<F> for CpuMainLayerHost<F> {
    // Source: cc/trees/layer_tree_host.h:205-237,695-696,713-718,928-931;
    // cc/trees/layer_tree_host.cc:304-310,321-324,356-358,399-401,548-550.
    fn device_scale_factor(&self) -> f32 {
        self.pending.device_scale_factor
    }
    fn device_viewport_rect(&self) -> Rect {
        self.pending.device_viewport_rect
    }
    fn IsMainThread(&self) -> bool {
        self.endpoint.IsMainThread()
    }
    fn CommitRequested(&self) -> bool {
        debug_assert!(self.IsMainThread());
        self.endpoint.CommitRequested()
    }
    fn SourceFrameNumber(&self) -> i32 {
        self.pending.source_frame_number
    }
    fn GetId(&self) -> i32 {
        self.id.0 as i32
    }
    fn recording_scale_factor(&self) -> f32 {
        self.recording_scale_factor
    }
    fn GetSettings(&self) -> &LayerTreeSettings {
        &self.settings
    }
    fn GetDebugState(&self) -> &LayerTreeDebugState {
        &self.pending.debug_state
    }
    fn OuterViewportScrollElementId(&self) -> ElementId {
        let id = self.pending.viewport_property_ids.outer_scroll;
        if id != kInvalidPropertyNodeId {
            self.property_trees.scroll_tree().Node(id).element_id
        } else {
            ElementId::default()
        }
    }
    fn LayerByElementId(&self, id: ElementId) -> Option<LayerBorrow<F>> {
        debug_assert!(self.IsMainThread());
        self.element_layers.get(&id).cloned()
    }
    fn LayerById(&self, id: i32) -> Option<LayerBorrow<F>> {
        debug_assert!(self.IsMainThread());
        self.unsafe_state.LayerById(id)
    }
    fn IsUsingLayerLists(&self) -> bool {
        self.settings.use_layer_lists
    }
    fn in_paint_layer_contents(&self) -> bool {
        debug_assert!(self.IsMainThread());
        self.in_paint_layer_contents
    }
    fn in_will_commit(&self) -> bool {
        self.inside_will_commit
    }
    fn MainThreadTaskRunner(&self) -> TaskRunner {
        self.endpoint.MainThreadTaskRunner()
    }
    fn property_trees(&self) -> &PropertyTreesFor<F> {
        &self.property_trees
    }
    // Source: cc/trees/layer_tree_host.cc IsElementAnimating ->
    // mutator_host_->IsElementAnimating (the main AnimationHost, S1b-5).
    fn IsElementAnimating(&self, id: ElementId) -> bool {
        use crate::commit::main_mutator::MainMutatorHost;
        self.unsafe_state.mutator_host.IsElementAnimating(id)
    }
}
impl<F: LayerizeFamily> MainLayerHost<F> for CpuMainLayerHost<F> {
    fn CreateUIResource(
        &mut self,
        bitmap: <F as CommitTypes>::UIResourceBitmap,
    ) -> UIResourceId {
        let id = UIResourceId(self.next_ui_resource_id);
        self.next_ui_resource_id = self
            .next_ui_resource_id
            .checked_add(1)
            .expect("UIResourceId overflow");
        self.pending
            .ui_resource_sizes
            .insert(id, F::UIResourceBitmapSize(&bitmap));
        self.pending
            .ui_resource_request_queue
            .push(F::CreateUIResourceRequest(
                UIResourceRequestType::kCreate,
                id,
                bitmap,
            ));
        self.SetNeedsCommit();
        id
    }

    fn DeleteUIResource(&mut self, id: UIResourceId) {
        self.pending.ui_resource_sizes.remove(&id);
        // DELETE retains the source request shape. The bitmap payload is not
        // read by LayerTreeHostImpl for this request type.
        self.pending
            .ui_resource_request_queue
            .push(F::CreateUIResourceRequest(
                UIResourceRequestType::kDelete,
                id,
                F::EmptyUIResourceBitmap(),
            ));
        self.SetNeedsCommit();
    }

    // Source: cc/trees/layer_tree_host.cc:1044-1090.
    fn AddViewTransitionRequest(&mut self, mut request: Box<ViewTransitionRequestOf<F>>) {
        debug_assert!(!self
            .view_transition_callbacks
            .contains_key(&request.sequence_id()));
        if let Some(callback) = request.TakeFinishedCallback() {
            self.view_transition_callbacks
                .insert(request.sequence_id(), Some(callback));
        }
        if request.maybe_cross_frame_sink() {
            let token = request.token();
            if request.IsSave()
                && !self.view_transition_needs_new_lsid.contains_key(&token)
                && self.view_transition_needs_new_lsid.len() < 100
            {
                self.view_transition_needs_new_lsid.insert(token, true);
            }
            if request.IsAnimateRenderer()
                && self.view_transition_needs_new_lsid.contains_key(&token)
            {
                if self.view_transition_needs_new_lsid[&token] {
                    self.RequestNewLocalSurfaceId();
                }
                self.view_transition_needs_new_lsid.remove(&token);
            }
            assert_ne!(self.view_transition_needs_new_lsid.len(), 100);
            if self.view_transition_needs_new_lsid.len() == 100 {
                self.view_transition_needs_new_lsid.clear();
            }
        }
        self.pending.view_transition_requests.push(Some(request));
        self.SetNeedsCommit();
    }
    // Source: cc/trees/layer_tree_host.cc:1451-1457.
    fn RegisterSelection(&mut self, selection: LayerSelection) {
        if self.pending.selection == selection {
            return;
        }
        self.pending.selection = selection;
        self.SetNeedsCommit();
    }
    // Source: cc/trees/property_tree_layer_list_delegate.cc:112-119;
    // cc/trees/layer_tree_host.cc:1420-1427. The delegate is the fixed native
    // layer-list variant, so it owns no separate host backpointer.
    fn RegisterViewportPropertyIds(&mut self, ids: ViewportPropertyIds) {
        self.pending.viewport_property_ids = ids;
        debug_assert!(
            ids.inner_scroll != kInvalidPropertyNodeId
                || (ids.outer_scroll == kInvalidPropertyNodeId
                    && ids.outer_clip == kInvalidPropertyNodeId)
        );
    }
    // Source: cc/trees/layer_tree_host.cc:835-849.
    fn SetNeedsUpdateLayers(&mut self) {
        debug_assert!(self.IsMainThread());
        self.endpoint.SetNeedsUpdateLayers();
        self.endpoint.NotifyLatencyInfoSwapPromiseMonitors();
        self.endpoint.SaveActiveEventMetrics();
    }
    fn SetNeedsCommit(&mut self) {
        self.endpoint.TraceCommitRequest(false);
        debug_assert!(self.IsMainThread());
        self.endpoint.SetNeedsCommit(false);
        self.endpoint.NotifyLatencyInfoSwapPromiseMonitors();
        self.endpoint.SaveActiveEventMetrics();
    }
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor<F> {
        &mut self.property_trees
    }
    // Source: cc/trees/layer_tree_host.cc:1809-1823. allocation is the actual
    // most-derived raw pointer equivalence, not a reconstructed base owner.
    fn RegisterLayer(&mut self, layer: &Layer<F>, allocation: LayerBorrow<F>) {
        debug_assert!(self.IsMainThread());
        debug_assert!(!self.unsafe_state.layer_id_map.contains_key(&layer.id()));
        debug_assert!(!self.in_paint_layer_contents);
        assert!(allocation.MatchesBase(layer));
        self.unsafe_state
            .layer_id_map
            .insert(layer.id(), allocation);
    }
    fn UnregisterLayer(&mut self, layer: &Layer<F>) {
        debug_assert!(self.IsMainThread());
        debug_assert!(self.unsafe_state.layer_id_map.contains_key(&layer.id()));
        debug_assert!(!self.in_paint_layer_contents);
        self.pending
            .layer_ids_that_should_push_properties
            .remove(&layer.id());
        self.unsafe_state.layer_id_map.remove(&layer.id());
    }
    // Source: cc/trees/layer_tree_host.cc:1936-1965.
    fn RegisterElement(&mut self, id: ElementId, layer: &Layer<F>) {
        debug_assert!(self.IsMainThread());
        if let Some(old) = self.element_layers.get(&id) {
            if old.MatchesBase(layer) {
                return;
            }
            self.element_layers.remove(&id);
        }
        let allocation = self
            .unsafe_state
            .layer_id_map
            .get(&layer.id())
            .expect("source registered Layer allocation");
        assert!(allocation.MatchesBase(layer));
        self.element_layers.insert(id, allocation.clone());
    }
    fn UnregisterElement(&mut self, id: ElementId, layer: &Layer<F>) {
        debug_assert!(self.IsMainThread());
        if !self
            .element_layers
            .get(&id)
            .is_some_and(|old| old.MatchesBase(layer))
        {
            return;
        } /* Source: property_tree_layer_list_delegate.cc:121-123 native no-op. */
        self.element_layers.remove(&id);
    }
    // Source: cc/trees/layer_tree_host.cc:1860-1863,1909-1913,2132-2135,2186-2189.
    fn AddLayerShouldPushProperties(&mut self, layer: &Layer<F>) {
        self.pending
            .layer_ids_that_should_push_properties
            .insert(layer.id());
    }
    fn SetNeedsFullTreeSync(&mut self) {
        self.pending.needs_full_tree_sync = true;
        self.property_trees.set_needs_rebuild(true);
        self.SetNeedsCommit();
    }
    fn SetHasCopyRequest(&mut self, value: bool) {
        debug_assert!(self.IsMainThread());
        self.has_copy_request = value;
    }
    fn DropActiveScrollDeltaNextCommit(&mut self, id: ElementId) {
        self.pending.scrollers_clobbering_active_value.insert(id);
        self.SetNeedsCommit();
    }
}

/// Read-only phase view used only while the impl tree pulls a commit. The
/// fields are direct borrows of `CpuMainLayerHost`; this is a capability view,
/// not a copied host or a state snapshot.
struct CpuMainLayerReadHost<'a, F: LayerizeFamily> {
    property_trees: &'a PropertyTreesFor<F>,
    pending: &'a CommitState<F>,
    unsafe_state: &'a ThreadUnsafeCommitState<F>,
    element_layers: &'a HashMap<ElementId, LayerBorrow<F>>,
    recording_scale_factor: f32,
    in_paint_layer_contents: bool,
    inside_will_commit: bool,
    settings: &'a LayerTreeSettings,
    id: MainLayerHostId,
    threaded: bool,
    endpoint: &'a Arc<dyn CpuMainHostEndpoint>,
}
impl<F: LayerizeFamily> ProtectedSequenceSynchronizer for CpuMainLayerReadHost<'_, F> {
    fn IsOwnerThread(&self) -> bool {
        self.endpoint.IsOwnerThread()
    }
    fn InProtectedSequence(&self) -> bool {
        self.endpoint.InProtectedSequence()
    }
    fn WaitForProtectedSequenceCompletion(&self) {
        if self.threaded {
            self.endpoint.WaitForProtectedSequenceCompletion();
        }
    }
}
impl<F: LayerizeFamily> MainLayerHostRead<F> for CpuMainLayerReadHost<'_, F> {
    fn device_scale_factor(&self) -> f32 {
        self.pending.device_scale_factor
    }
    fn device_viewport_rect(&self) -> Rect {
        self.pending.device_viewport_rect
    }
    fn IsMainThread(&self) -> bool {
        self.endpoint.IsMainThread()
    }
    fn CommitRequested(&self) -> bool {
        debug_assert!(self.IsMainThread());
        self.endpoint.CommitRequested()
    }
    fn SourceFrameNumber(&self) -> i32 {
        self.pending.source_frame_number
    }
    fn GetId(&self) -> i32 {
        self.id.0 as i32
    }
    fn recording_scale_factor(&self) -> f32 {
        self.recording_scale_factor
    }
    fn GetSettings(&self) -> &LayerTreeSettings {
        self.settings
    }
    fn GetDebugState(&self) -> &LayerTreeDebugState {
        &self.pending.debug_state
    }
    fn OuterViewportScrollElementId(&self) -> ElementId {
        let id = self.pending.viewport_property_ids.outer_scroll;
        if id != kInvalidPropertyNodeId {
            self.property_trees.scroll_tree().Node(id).element_id
        } else {
            ElementId::default()
        }
    }
    fn LayerByElementId(&self, id: ElementId) -> Option<LayerBorrow<F>> {
        debug_assert!(self.IsMainThread());
        self.element_layers.get(&id).cloned()
    }
    fn LayerById(&self, id: i32) -> Option<LayerBorrow<F>> {
        debug_assert!(self.IsMainThread());
        self.unsafe_state.LayerById(id)
    }
    fn IsUsingLayerLists(&self) -> bool {
        self.settings.use_layer_lists
    }
    fn in_paint_layer_contents(&self) -> bool {
        debug_assert!(self.IsMainThread());
        self.in_paint_layer_contents
    }
    fn in_will_commit(&self) -> bool {
        self.inside_will_commit
    }
    fn MainThreadTaskRunner(&self) -> TaskRunner {
        self.endpoint.MainThreadTaskRunner()
    }
    fn property_trees(&self) -> &PropertyTreesFor<F> {
        self.property_trees
    }
    // Source: cc/trees/layer_tree_host.cc IsElementAnimating ->
    // mutator_host_->IsElementAnimating (the main AnimationHost, S1b-5).
    fn IsElementAnimating(&self, id: ElementId) -> bool {
        use crate::commit::main_mutator::MainMutatorHost;
        self.unsafe_state.mutator_host.IsElementAnimating(id)
    }
}
struct CpuMainLayerReadHosts<'a, F: LayerizeFamily> {
    host: CpuMainLayerReadHost<'a, F>,
}
impl<F: LayerizeFamily> MainLayerReadHosts<F> for CpuMainLayerReadHosts<'_, F> {
    fn Host(&self, id: MainLayerHostId) -> &dyn MainLayerHostRead<F> {
        assert_eq!(id, self.host.id);
        &self.host
    }
}

pub struct CpuMainLayerHosts<'a, F: LayerizeFamily> {
    pub host: &'a mut CpuMainLayerHost<F>,
}
impl<F: LayerizeFamily> MainLayerReadHosts<F> for CpuMainLayerHosts<'_, F> {
    fn Host(&self, id: MainLayerHostId) -> &dyn MainLayerHostRead<F> {
        assert_eq!(id, self.host.id);
        self.host
    }
}
impl<F: LayerizeFamily> MainLayerHosts<F> for CpuMainLayerHosts<'_, F> {
    fn HostMut(&mut self, id: MainLayerHostId) -> &mut dyn MainLayerHost<F> {
        assert_eq!(id, self.host.id);
        self.host
    }
}
impl<F: LayerizeFamily> Drop for CpuMainLayerHost<F> {
    fn drop(&mut self) {
        assert!(
            self.unsafe_state.root_layer.is_none(),
            "detach the native root with SetRootLayer(None, live context) before main-host destruction"
        );
    }
}
