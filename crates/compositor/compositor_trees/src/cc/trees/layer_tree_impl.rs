
pub mod services;
use base_containers::FlatMap;
#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::TracedValue as _;
use layerize_commit::property_tree_services::PropertyTreeTransform as _;
use layerize_commit::property_types::PropertyTrace as _;
use compositor_draw::swap_promise::{
    BreakSwapPromises as BreakSwapPromisesPolicy, ClearSwapPromises as ClearSwapPromisesPolicy,
    FinishSwapPromises as FinishSwapPromisesPolicy, PassSwapPromises as PassSwapPromisesPolicy,
};
// Translation status: complete
// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/layer_tree_impl.h:1-69;
//         cc/trees/layer_tree_impl.cc:1-73.
// Includes/namespaces/export guards become Rust imports. External live service
// types retain their native owner; no FramePlan or copied tree state is used.
use super::{
    browser_controls_params::BrowserControlsParams,
    clip_node::ClipNode,
    damage_reason::DamageReason,
    property_ids::{kContentsRootPropertyNodeId, kInvalidPropertyNodeId, kRootPropertyNodeId},
    property_tree::{PropertyTrees, ScrollTree},
    scroll_node::ScrollNode,
    transform_node::TransformNode,
    viewport_property_ids::ViewportPropertyIds,
};
use compositor_input::input_types::ElementId;
use compositor_scheduler::begin_frame::BeginFrameArgs;
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use crate::cc::trees::layer_tree_impl::services::*;
use layerize_commit::property_tree_services::PropertyTreeRenderSurfaceFactory;
use layerize_commit::property_tree_services::PropertyTreeScrollLayerTree;
use layerize_commit::property_tree_services::PropertyTreesOwnerId;
use crate::cc::{
    base::{
        region::Region,
        synced_property::{AdditionGroup, ScaleGroup, SyncedProperty},
    },
    input::{
        event_listener_properties::{
            kEventListenerClassCount, EventListenerClass, EventListenerProperties,
        },
        layer_selection_bound::LayerSelection,
        overscroll_behavior::OverscrollBehavior,
        scrollbar::ScrollbarOrientation,
    },
};
use std::{
    cell::{Ref, RefCell, RefMut},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

// Source: cc/trees/layer_tree_impl.h:70-71.
pub type SyncedScale = SyncedProperty<ScaleGroup>;
pub type SyncedBrowserControls = SyncedProperty<AdditionGroup<f32>>;
// Source: cc/trees/layer_tree_impl.h:73-100.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LifecycleState {
    #[default]
    kNotSyncing,
    kBeginningSync,
    kSyncedPropertyTrees,
    kSyncedLayerProperties,
}
impl LifecycleState {
    pub const kLastSyncState: Self = Self::kSyncedLayerProperties;
}
#[derive(Default)]
pub struct LayerTreeLifecycle {
    state_: LifecycleState,
}
impl LayerTreeLifecycle {
    // Source: cc/trees/layer_tree_impl.cc:138-151.
    pub fn AdvanceTo(&mut self, next: LifecycleState) {
        match next {
            LifecycleState::kNotSyncing => {
                debug_assert_eq!(self.state_, LifecycleState::kLastSyncState)
            }
            LifecycleState::kBeginningSync
            | LifecycleState::kSyncedPropertyTrees
            | LifecycleState::kSyncedLayerProperties => {
                debug_assert_eq!(self.state_ as u8 + 1, next as u8)
            }
        }
        self.state_ = next;
    }
    // Source: cc/trees/layer_tree_impl.h:91-96.
    pub fn AllowsPropertyTreeAccess(&self) -> bool {
        self.state_ == LifecycleState::kNotSyncing
            || self.state_ >= LifecycleState::kSyncedPropertyTrees
    }
    pub fn AllowsLayerPropertyAccess(&self) -> bool {
        self.state_ == LifecycleState::kNotSyncing
            || self.state_ >= LifecycleState::kSyncedLayerProperties
    }
}
// Source: cc/trees/layer_tree_impl.h:278-283.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyMutation {
    kTransform = 0,
    kOpacity = 1,
    kFilter = 2,
    kBackdropFilter = 3,
}
impl PropertyMutation {
    pub const kMaxValue: Self = Self::kBackdropFilter;
}
// Source: cc/trees/layer_tree_impl.h:966-969 (moved with the LayerImpl facets).
pub use compositor_layers::cc::layers::layer_impl::layer_tree_impl::ScrollbarLayerIds;

/// Live non-owning host access. Canonical host owns active/pending/recycle trees;
/// this borrow only exposes the source host services during a method call.
/// 'f and 'c are the host facade's own field and context lifetimes.
pub struct LayerTreeContext<'a, 'f, 'c> {
    pub host: &'a mut crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'f, 'c>,
}
// Source: cc/trees/layer_tree_impl.h:895-1064.
pub struct LayerTreeImpl {
    pub id: LayerTreeId,
    host_impl_: LayerTreeHostId,
    pub last_frame_begin_frame_args: BeginFrameArgs,
    created_begin_frame_args_: BeginFrameArgs,
    source_frame_number_: i32,
    trace_id_: compositor_tree::commit_types::BeginMainFrameTraceId,
    hud_layer_: Option<i32>,
    property_trees_: PropertyTreesFor,
    background_color_: Color4f,
    top_overscroll_color_: Option<Color4f>,
    viewport_property_ids_: ViewportPropertyIds,
    selection_: LayerSelection,
    page_scale_factor_: Rc<RefCell<SyncedScale>>,
    page_scale_factor_limits_set_: bool,
    min_page_scale_factor_: f32,
    max_page_scale_factor_: f32,
    external_page_scale_factor_: f32,
    device_scale_factor_: f32,
    painted_device_scale_factor_: f32,
    display_color_spaces_: compositor_values::display_color_spaces::RasterDisplayColorSpaces,
    local_surface_id_from_parent_: compositor_values::surface_id::LocalSurfaceId,
    new_local_surface_id_request_: bool,
    needs_update_draw_properties_: bool,
    needs_update_tiles_: bool,
    needs_full_tree_sync_: bool,
    needs_surface_ranges_sync_: bool,
    next_activation_forces_redraw_: bool,
    handle_visibility_changed_: bool,
    have_scroll_event_handlers_: bool,
    did_raster_inducing_scroll_: bool,
    device_viewport_rect_changed_: bool,
    force_send_metadata_request_: bool,
    is_animating_hud_contents_: bool,
    property_change_forces_commit_criteria_: PropertyChangeForcesCommitCriteria,
    device_viewport_rect_: Rect,
    max_safe_area_inset_bottom_: f32,
    layer_list_: crate::cc::layers::layer_collections::OwnedLayerImplList,
    element_id_to_scrollbar_layer_ids_: FlatMap<ElementId, ScrollbarLayerIds>,
    show_scrollbar_requests_: BTreeSet<ElementId>,
    surface_layer_ranges_: BTreeSet<compositor_values::surface_id::SurfaceRange>,
    render_surface_list_: Vec<i32>,
    unoccluded_screen_space_region_: Region,
    swap_promise_list_: Vec<Option<Box<layerize_commit::swap_promise::SwapPromise>>>,
    pinned_swap_promise_list_: Vec<Option<Box<layerize_commit::swap_promise::SwapPromise>>>,
    ui_resource_request_queue_: Vec<layerize_commit::ui_resource::UIResourceRequest>,
    event_listener_properties_: [EventListenerProperties; kEventListenerClassCount],
    browser_controls_params_: BrowserControlsParams,
    overscroll_behavior_: OverscrollBehavior,
    top_controls_shown_ratio_: Rc<RefCell<SyncedBrowserControls>>,
    bottom_controls_shown_ratio_: Rc<RefCell<SyncedBrowserControls>>,
    pending_page_scale_animation_:
        Option<Box<crate::cc::input::page_scale_animation::PendingPageScaleAnimation>>,
    lifecycle_: LayerTreeLifecycle,
    display_transform_hint_: OverlayTransform,
    // Rust's forward field drop preserves C++ reverse-member callback
    // cancellation by listing this owning pair in reverse source order.
    // Source: cc/trees/layer_tree_impl.h:1044-1045.
    successful_presentation_callbacks_: Vec<layerize_commit::presentation_time_callback::SuccessfulPresentationCallback>,
    // Source: cc/trees/layer_tree_impl.h:1043.
    presentation_callbacks_: Vec<layerize_commit::presentation_time_callback::PresentationCallback>,
    events_metrics_from_main_thread_: Vec<compositor_values::event_metrics::EventMetrics>,
    event_metrics_from_raster_thread_: Vec<compositor_values::event_metrics::EventMetrics>,
    delegated_ink_metadata_: Option<Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>>,
    view_transition_requests_: Vec<Box<layerize_commit::view_transition_request::ViewTransitionRequest>>,
    screenshot_destination_: UnguessableToken,
    primary_main_frame_item_sequence_number_: i64,
    discardable_image_map_updater_: Option<DiscardableImageMapUpdaterMarker>,
}
impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:154-174; cc/trees/layer_tree_impl.h:895-1064.
    pub fn new(
        id: LayerTreeId,
        property_owner: PropertyTreesOwnerId,
        host: LayerTreeHostId,
        begin_frame_args: BeginFrameArgs,
        page_scale_factor: Rc<RefCell<SyncedScale>>,
        top_controls_shown_ratio: Rc<RefCell<SyncedBrowserControls>>,
        bottom_controls_shown_ratio: Rc<RefCell<SyncedBrowserControls>>,
    ) -> Self {
        let mut tree = Self {
            id,
            host_impl_: host,
            last_frame_begin_frame_args: BeginFrameArgs::default(),
            created_begin_frame_args_: begin_frame_args,
            source_frame_number_: -1,
            trace_id_: compositor_tree::commit_types::BeginMainFrameTraceId(0),
            hud_layer_: None,
            property_trees_: PropertyTrees::new(property_owner),
            background_color_: Color4f::default(),
            top_overscroll_color_: None,
            viewport_property_ids_: ViewportPropertyIds::default(),
            selection_: LayerSelection::default(),
            page_scale_factor_: page_scale_factor,
            page_scale_factor_limits_set_: false,
            min_page_scale_factor_: 1.0,
            max_page_scale_factor_: 1.0,
            external_page_scale_factor_: 1.0,
            device_scale_factor_: 1.0,
            painted_device_scale_factor_: 1.0,
            display_color_spaces_: compositor_values::display_color_spaces::RasterDisplayColorSpaces::default(),
            local_surface_id_from_parent_: compositor_values::surface_id::LocalSurfaceId::default(),
            new_local_surface_id_request_: false,
            needs_update_draw_properties_: true,
            needs_update_tiles_: false,
            needs_full_tree_sync_: true,
            needs_surface_ranges_sync_: false,
            next_activation_forces_redraw_: false,
            handle_visibility_changed_: false,
            have_scroll_event_handlers_: false,
            did_raster_inducing_scroll_: false,
            device_viewport_rect_changed_: false,
            force_send_metadata_request_: false,
            is_animating_hud_contents_: false,
            property_change_forces_commit_criteria_: PropertyChangeForcesCommitCriteria::kNone,
            device_viewport_rect_: Rect::default(),
            max_safe_area_inset_bottom_: 0.0,
            layer_list_: crate::cc::layers::layer_collections::OwnedLayerImplList::default(),
            element_id_to_scrollbar_layer_ids_: FlatMap::new(),
            show_scrollbar_requests_: BTreeSet::new(),
            surface_layer_ranges_: BTreeSet::new(),
            render_surface_list_: Vec::new(),
            unoccluded_screen_space_region_: Region::default(),
            swap_promise_list_: Vec::new(),
            pinned_swap_promise_list_: Vec::new(),
            ui_resource_request_queue_: Vec::new(),
            event_listener_properties_: [EventListenerProperties::kNone; kEventListenerClassCount],
            browser_controls_params_: BrowserControlsParams::default(),
            overscroll_behavior_: OverscrollBehavior::default(),
            top_controls_shown_ratio_: top_controls_shown_ratio,
            bottom_controls_shown_ratio_: bottom_controls_shown_ratio,
            pending_page_scale_animation_: None,
            lifecycle_: LayerTreeLifecycle::default(),
            display_transform_hint_: OverlayTransform::None,
            presentation_callbacks_: Vec::new(),
            successful_presentation_callbacks_: Vec::new(),
            events_metrics_from_main_thread_: Vec::new(),
            event_metrics_from_raster_thread_: Vec::new(),
            delegated_ink_metadata_: None,
            view_transition_requests_: Vec::new(),
            screenshot_destination_: UnguessableToken::default(),
            primary_main_frame_item_sequence_number_: -1,
            discardable_image_map_updater_: None,
        };
        tree.property_trees_.set_is_main_thread(false);
        tree
    }
    // Source: cc/trees/layer_tree_impl.cc:182-187.
    pub fn Shutdown(
        &mut self,
        context: &mut LayerTreeContext<'_, '_, '_>,
        destroy_layers: impl FnOnce(crate::cc::layers::layer_collections::OwnedLayerImplList),
    ) {
        self.ShutdownWithHost(
            context.host.identity(),
            |id| context.host.IsActiveTree(id),
            || context.host.MonotonicTimeNow(),
            destroy_layers,
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:182-187.
    // Rust borrow split: destruction only needs owner identity, the current
    // active-allocation query and live clock, not the whole host interface.
    pub fn ShutdownWithHost(
        &mut self,
        owner: LayerTreeHostId,
        is_active: impl FnOnce(LayerTreeId) -> bool,
        now: impl FnOnce() -> compositor_scheduler::TimeTicks,
        destroy_layers: impl FnOnce(crate::cc::layers::layer_collections::OwnedLayerImplList),
    ) {
        // DetachLayers' returned unique owners are destroyed here in C++.
        // Rust supplies the call-scoped most-derived destructor dispatcher.
        destroy_layers(self.DetachLayers());
        self.FinishShutdownWithHost(owner, is_active, now);
    }
    // Source: cc/trees/layer_tree_impl.cc:184-187. Shared continuation after
    // the returned detached layer owners have completed their destructors.
    pub fn FinishShutdownWithHost(
        &mut self,
        owner: LayerTreeHostId,
        is_active: impl FnOnce(LayerTreeId) -> bool,
        now: impl FnOnce() -> compositor_scheduler::TimeTicks,
    ) {
        debug_assert_eq!(self.host_impl_, owner);
        let reason = if is_active(self.id) {
            DidNotSwapReason::SWAP_FAILS
        } else {
            DidNotSwapReason::ACTIVATION_FAILS
        };
        self.BreakSwapPromisesAt(reason, now());
        debug_assert!(self.LayerListIsEmpty());
    }
    // Source: cc/trees/layer_tree_impl.cc:189-215.
    pub fn ReleaseResources(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.ForEachLayerWithContext(false, context, |layer, context| {
            layer.ReleaseResources(context)
        });
    }
    pub fn OnPurgeMemory(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.ForEachLayerWithContext(false, context, |layer, context| {
            layer.OnPurgeMemory(context)
        });
    }
    pub fn ReleaseTileResources(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.ForEachLayerWithContext(false, context, |layer, context| {
            layer.ReleaseTileResources(context)
        });
    }
    pub fn RecreateTileResources(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.ForEachLayerWithContext(false, context, |layer, context| {
            layer.RecreateTileResources(context)
        });
    }
    pub fn SetVisible(&mut self, visible: bool) {
        if !visible {
            for layer in self.layer_list_.iter_mut() {
                layer.SetInInvisibleLayerTree();
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.h:222-269.
    // Native IteratorAdapter is expressed by the backend's borrowed iterator GATs;
    // iteration dereferences the owned layer handles, without allocating a list.
    pub fn root_layer(&self) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.layer_list_.iter().next()
    }
    /// Borrow the actual resident owner table for a render-pass call scope.
    /// This is the source layer_list_ pointer's Rust borrow projection.
    pub fn LayersForRead(&self) -> &crate::cc::layers::layer_collections::OwnedLayerImplList {
        &self.layer_list_
    }
    /// Source layer_list_ pointees are mutable during native resource traversal.
    /// This lends the same owner for the call scope and copies no index or layer.
    pub fn LayersForMutable(&mut self) -> &mut crate::cc::layers::layer_collections::OwnedLayerImplList {
        &mut self.layer_list_
    }
    pub fn num_layers(&self) -> usize {
        self.layer_list_.len()
    }
    pub fn begin(&self) -> crate::cc::layers::layer_collections::LayerVectorIterator<'_> {
        self.layer_list_.iter()
    }
    // Source: cc/trees/layer_tree_impl.h:261 (iterator over mutable LayerImpl pointees).
    // Pure resident layer-list reborrow; unlike RenderPassState this is also
    // valid before pending-tree draw properties have been updated.
    pub fn begin_mut(&mut self) -> crate::cc::layers::layer_collections::LayerVectorIteratorMut<'_> {
        self.layer_list_.iter_mut()
    }
    pub fn rbegin(&self) -> std::iter::Rev<crate::cc::layers::layer_collections::LayerVectorIterator<'_>> {
        self.layer_list_.iter().rev()
    }
    // Source iterator semantics: cc/layers/effect_tree_layer_list_iterator.cc.
    // Rust borrow bridge: retain only the reverse offset, then reborrow the
    // resident layer in O(1) without holding or copying the whole tree.
    pub fn LayerAtReverseIndex(&self, index: usize) -> Option<&crate::runtime::layer::CompositorLayer> {
        let len = self.layer_list_.len();
        (index < len).then(|| self.layer_list_.LayerAt(len - index - 1))
    }
    // Rust live-borrow bridge for cc/trees/layer_tree_host_impl.cc:1108-1585.
    // The source iterator holds pointers into these same resident fields; no
    // layer, property tree, surface list, or region is copied here.
    pub fn RenderPassState(
        &mut self,
    ) -> crate::cc::trees::layer_tree_host_impl::services::RenderPassState<'_> {
        debug_assert!(!self.needs_update_draw_properties_);
        crate::cc::trees::layer_tree_host_impl::services::RenderPassState {
            tree_id: self.id,
            layer_list: &mut self.layer_list_,
            property_trees: &mut self.property_trees_,
            render_surface_list: &self.render_surface_list_,
            unoccluded_screen_space_region: &self.unoccluded_screen_space_region_,
        }
    }
    // Source scoped_refptr getters used by ResetTreesForTesting. These clone
    // only the shared source value, never a tree or a property snapshot.
    pub fn SharedPageScaleFactor(&self) -> Rc<RefCell<SyncedScale>> {
        Rc::clone(&self.page_scale_factor_)
    }
    pub fn SharedTopControlsShownRatio(&self) -> Rc<RefCell<SyncedBrowserControls>> {
        Rc::clone(&self.top_controls_shown_ratio_)
    }
    pub fn SharedBottomControlsShownRatio(&self) -> Rc<RefCell<SyncedBrowserControls>> {
        Rc::clone(&self.bottom_controls_shown_ratio_)
    }
    // Source: cc/trees/layer_tree_impl.h:216-224.
    pub fn property_trees(&self) -> &PropertyTreesFor {
        &self.property_trees_
    }
    pub fn property_trees_mut(&mut self) -> &mut PropertyTreesFor {
        &mut self.property_trees_
    }
}
// Source: cc/trees/layer_tree_impl.cc:176-180.
impl Drop for LayerTreeImpl {
    fn drop(&mut self) {
        debug_assert!(self.LayerListIsEmpty());
    }
}

// Source: cc/trees/layer_tree_impl.cc:126-134.
fn GetVisibleSelectionEndPoints(rect: &RectF, top: &PointF, bottom: &PointF) -> (PointF, PointF) {
    let start = PointF::new(
        top.x().clamp(rect.x(), rect.right()),
        top.y().clamp(rect.y(), rect.bottom()),
    );
    let end = start + (*bottom - *top);
    (start, end)
}

// This is a split borrow of the canonical tree, not an additional tree/domain.
// Scroll callbacks borrow its other fields while the resident ScrollTree is
// executing; its source algorithms remain below in this translated file.
struct LayerTreeScrollFacade<'a, H: mutation::LayerTreeScrollHost + ?Sized> {
    id: LayerTreeId,
    host: &'a mut H,
    layer_list: &'a mut dyn LayerTreeScrollStore,
    scrollbar_ids: &'a FlatMap<ElementId, ScrollbarLayerIds>,
    viewport: &'a ViewportPropertyIds,
    page_scale: &'a Rc<RefCell<SyncedScale>>,
    needs_update_draw_properties: &'a mut bool,
    show_requests: &'a mut BTreeSet<ElementId>,
}
impl<'a, H: mutation::LayerTreeScrollHost + ?Sized>
    LayerTreeScrollFacade<'a, H>
{
    // Source: cc/trees/layer_tree_impl.cc:217-293.
    fn DidUpdateScrollOffsetCore(
        &mut self,
        id: ElementId,
        pushed: bool,
        scroll_tree: &ScrollTree,
        context: &mut super::property_tree::ScrollTreeMutationContext<'_, layerize_commit::transform::Transform>,
    ) {
        let active = self.host.IsActiveTree(self.id);
        let Some(node) = scroll_tree.FindNodeFromElementId(id) else {
            debug_assert!(!active);
            return;
        };
        let active_realize = scroll_tree.CanRealizeScrollsOnActiveTree(node);
        let pending_realize = scroll_tree.CanRealizeScrollsOnPendingTree(node);
        let mut realize_now = active_realize;
        if !active {
            realize_now |= pending_realize;
        }
        if realize_now {
            assert_ne!(node.transform_id, kInvalidPropertyNodeId);
            let offset = scroll_tree.current_scroll_offset(id, context.state);
            let transform_node = context.transform_tree.MutableNode(node.transform_id);
            if *transform_node.scroll_offset() != offset {
                transform_node.SetScrollOffset(&offset, DamageReason::kCompositorScroll);
                transform_node.needs_local_transform_update = true;
                let mut transform_context = super::property_tree::TransformTreeContext {
                    owner: context.owner,
                    scroll_tree,
                    clip_tree: context.clip_tree,
                    state: context.state,
                    cached_data: context.cached_data,
                };
                context
                    .transform_tree
                    .set_needs_update(true, &mut transform_context);
            }
            context
                .transform_tree
                .MutableNode(node.transform_id)
                .SetTransformChanged(DamageReason::kCompositorScroll);
            context.state.set_changed(true);
            *self.needs_update_draw_properties = true;
        }
        if pending_realize {
            self.host
                .RequestImplSideInvalidationForRasterInducingScroll(id);
        }
        if active {
            if self.host.HasPendingTree() && !pushed {
                self.host.PendingTreeDidUpdateScrollOffset(id, pushed);
            }
            if self.host.HasRecycleTree() {
                self.host.RecycleTreeDidUpdateScrollOffset(id, pushed);
            }
            if !pushed {
                if node.id == self.viewport.inner_scroll || node.id == self.viewport.outer_scroll {
                    self.UpdateViewportScrollbarGeometries(scroll_tree, context.state);
                } else {
                    self.UpdateScrollbarGeometries(node, scroll_tree, context.state);
                }
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:311-321.
    fn UpdateViewportScrollbarGeometries(
        &mut self,
        scroll_tree: &ScrollTree,
        state: &super::property_tree::PropertyTreesState,
    ) {
        if !self.host.IsActiveTree(self.id) {
            return;
        }
        if self.viewport.inner_scroll != kInvalidPropertyNodeId {
            self.UpdateScrollbarGeometries(
                scroll_tree.Node(self.viewport.inner_scroll),
                scroll_tree,
                state,
            );
        }
        if self.viewport.outer_scroll != kInvalidPropertyNodeId {
            self.UpdateScrollbarGeometries(
                scroll_tree.Node(self.viewport.outer_scroll),
                scroll_tree,
                state,
            );
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:323-380.
    fn UpdateScrollbarGeometries(
        &mut self,
        node: &ScrollNode,
        scroll_tree: &ScrollTree,
        state: &super::property_tree::PropertyTreesState,
    ) {
        debug_assert!(self.host.IsActiveTree(self.id));
        let mut offset = scroll_tree.current_scroll_offset(node.element_id, state);
        let mut scrolling_size =
            SizeF::new(node.bounds.width() as f32, node.bounds.height() as f32);
        let mut bounds = scroll_tree.container_bounds(node.id, state);
        let viewport =
            node.id == self.viewport.inner_scroll || node.id == self.viewport.outer_scroll;
        if viewport {
            offset = PointF::default();
            if self.viewport.inner_scroll != kInvalidPropertyNodeId
                && self.viewport.outer_scroll != kInvalidPropertyNodeId
            {
                offset = PointF::new(0.0, 0.0)
                    + scroll_tree
                        .current_scroll_offset(
                            scroll_tree.Node(self.viewport.inner_scroll).element_id,
                            state,
                        )
                        .OffsetFromOrigin()
                    + scroll_tree
                        .current_scroll_offset(
                            scroll_tree.Node(self.viewport.outer_scroll).element_id,
                            state,
                        )
                        .OffsetFromOrigin();
            }
            let mut viewport_bounds = SizeF::new(bounds.width() as f32, bounds.height() as f32);
            let page_scale = self
                .page_scale
                .borrow()
                .Current(self.host.IsActiveTree(self.id));
            if node.id == self.viewport.inner_scroll {
                if self.viewport.outer_scroll == kInvalidPropertyNodeId {
                    return;
                }
                let outer = scroll_tree.Node(self.viewport.outer_scroll);
                let outer_bounds = scroll_tree.container_bounds(outer.id, state);
                viewport_bounds = SizeF::new(
                    (viewport_bounds.width() / page_scale).min(outer_bounds.width() as f32),
                    (viewport_bounds.height() / page_scale).min(outer_bounds.height() as f32),
                );
                scrolling_size =
                    SizeF::new(outer.bounds.width() as f32, outer.bounds.height() as f32);
            } else {
                debug_assert_eq!(node.id, self.viewport.outer_scroll);
                if self.viewport.inner_scroll == kInvalidPropertyNodeId {
                    return;
                }
                let inner = scroll_tree.Node(self.viewport.inner_scroll);
                let inner_bounds = scroll_tree.container_bounds(inner.id, state);
                viewport_bounds = SizeF::new(
                    viewport_bounds
                        .width()
                        .min(inner_bounds.width() as f32 / page_scale),
                    viewport_bounds
                        .height()
                        .min(inner_bounds.height() as f32 / page_scale),
                );
            }
            bounds = Size::new(
                viewport_bounds.width().ceil() as i32,
                viewport_bounds.height().ceil() as i32,
            );
        }
        if let Some(ids) = self.scrollbar_ids.get(&node.element_id) {
            for id in [ids.horizontal, ids.vertical] {
                if id == -1 {
                    continue;
                }
                let tree_id = self.id;
                let host = &mut *self.host;
                let needs_draw = &mut *self.needs_update_draw_properties;
                let show_requests = &mut *self.show_requests;
                self.layer_list
                    .WithScrollbarGeometry(id, &mut |scrollbar, push| {
                        let mut context = LayerTreeGeometryContext {
                            id: tree_id,
                            host,
                            push,
                            needs_draw,
                            show_requests,
                        };
                        if scrollbar.orientation() == ScrollbarOrientation::kHorizontal {
                            scrollbar.SetCurrentPos(offset.x(), &mut context);
                            scrollbar.SetClipLayerLength(bounds.width() as f32, &mut context);
                            scrollbar.SetScrollLayerLength(scrolling_size.width(), &mut context);
                        } else {
                            scrollbar.SetCurrentPos(offset.y(), &mut context);
                            scrollbar.SetClipLayerLength(bounds.height() as f32, &mut context);
                            scrollbar.SetScrollLayerLength(scrolling_size.height(), &mut context);
                        }
                        if viewport {
                            scrollbar.SetVerticalAdjust(
                                state.inner_viewport_container_bounds_delta().y(),
                                &mut context,
                            );
                        }
                    });
            }
        }
    }
}
impl<H: mutation::LayerTreeScrollHost + ?Sized>
    PropertyTreeScrollLayerTree<layerize_commit::transform::Transform> for LayerTreeScrollFacade<'_, H>
{
    fn DidUpdateScrollOffset(
        &mut self,
        id: ElementId,
        pushed: bool,
        scroll_tree: &ScrollTree,
        context: &mut super::property_tree::ScrollTreeMutationContext<'_, layerize_commit::transform::Transform>,
    ) {
        self.DidUpdateScrollOffsetCore(id, pushed, scroll_tree, context);
    }
    fn DidAnimateScrollOffset(&mut self) {
        self.host.DidAnimateScrollOffset();
    }
}
impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:217-293.
    pub fn DidUpdateScrollOffset(
        &mut self,
        id: ElementId,
        pushed: bool,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.DidUpdateScrollOffsetWithHost(id, pushed, context.host)
    }
    // Source: cc/trees/layer_tree_impl.cc:217-293.
    pub fn DidUpdateScrollOffsetWithHost<H: mutation::LayerTreeScrollHost + ?Sized>(
        &mut self,
        id: ElementId,
        pushed: bool,
        host: &mut H,
    ) {
        let (layers, mut fields) = self.SplitLayerTreeFields();
        fields.DidUpdateScrollOffsetWithStore(
            id,
            pushed,
            host,
            &mut LayerTreeWholeScrollStore(layers),
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:295-309.
    fn UpdateAllScrollbarGeometries(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        if !self.IsActiveTree(context) {
            return;
        }
        debug_assert!(self.lifecycle_.AllowsPropertyTreeAccess());
        debug_assert!(self.lifecycle_.AllowsLayerPropertyAccess());
        let (scroll_tree, _, state) = self.property_trees_.scroll_tree_read_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host: context.host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut self.layer_list_),
            scrollbar_ids: &self.element_id_to_scrollbar_layer_ids_,
            viewport: &self.viewport_property_ids_,
            page_scale: &self.page_scale_factor_,
            needs_update_draw_properties: &mut self.needs_update_draw_properties_,
            show_requests: &mut self.show_scrollbar_requests_,
        };
        for (id, _) in self.element_id_to_scrollbar_layer_ids_.iter() {
            if let Some(node) = scroll_tree.FindNodeFromElementId(*id) {
                facade.UpdateScrollbarGeometries(node, scroll_tree, state);
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:311-321. Its source callers
    // (cc:580, cc:1642) call this host-borrowing entry.
    pub fn UpdateViewportScrollbarGeometriesWithHost<
        H: mutation::LayerTreeScrollHost + ?Sized,
    >(
        &mut self,
        host: &mut H,
    ) {
        let (scroll_tree, _, state) = self.property_trees_.scroll_tree_read_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut self.layer_list_),
            scrollbar_ids: &self.element_id_to_scrollbar_layer_ids_,
            viewport: &self.viewport_property_ids_,
            page_scale: &self.page_scale_factor_,
            needs_update_draw_properties: &mut self.needs_update_draw_properties_,
            show_requests: &mut self.show_scrollbar_requests_,
        };
        facade.UpdateViewportScrollbarGeometries(scroll_tree, state);
    }
    // Source: cc/trees/layer_tree_impl.cc:382-400.
    pub fn RootRenderSurface(&self) -> Option<&crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        Self::RootRenderSurfaceForPropertyTrees(&self.property_trees_)
    }
    // Same source body; permits the scoped occlusion context to query this
    // owner's actual tree without retaining a reverse LayerTreeImpl pointer.
    pub fn RootRenderSurfaceForPropertyTrees(
        trees: &PropertyTreesFor,
    ) -> Option<&crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        let effects = trees.effect_tree();
        if effects.size() > kContentsRootPropertyNodeId as usize
            && (kContentsRootPropertyNodeId as usize) < effects.num_render_surfaces()
        {
            effects.GetRenderSurface(kContentsRootPropertyNodeId)
        } else {
            None
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:402-404.
    pub fn LayerListIsEmpty(&self) -> bool {
        self.layer_list_.is_empty()
    }
    // Source: cc/trees/layer_tree_impl.cc:406-414.
    pub fn SetRootLayerForTesting(
        &mut self,
        layer: Option<Box<crate::runtime::layer::CompositorLayer>>,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.DetachLayers();
        if let Some(layer) = layer {
            let id = layer.id();
            self.AddLayer(layer);
            self.layer_list_.AddLayerShouldPushProperties(id);
        }
        context.host.OnCanDrawStateChangedForTree(self);
    }
    // Source: cc/trees/layer_tree_impl.cc:416-418.
    pub fn OnCanDrawStateChangedForTree(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        context.host.OnCanDrawStateChangedForTree(self);
    }
    // Source: cc/trees/layer_tree_impl.cc:420-453.
    pub fn InvalidateRegionForImages(
        &mut self,
        images: &compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageIdFlatSet,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(self.IsSyncTree(context));
        let (mut no_images_count, mut no_invalidation_count, mut invalidated_count) =
            (0usize, 0usize, 0usize);
        if !images.is_empty() {
            crate::runtime::layer_context::WithPictureLayersContext(self, context.host, |layers, layer_context| {
                let _ = layers.ForEachPictureLayer(&mut |layer| {
                    match layer.InvalidateRegionForImages(images, &mut layer_context.Picture()) {
                        ImageInvalidationResult::kNoImages => no_images_count += 1,
                        ImageInvalidationResult::kNoInvalidation => no_invalidation_count += 1,
                        ImageInvalidationResult::kInvalidated => invalidated_count += 1,
                    }
                    std::ops::ControlFlow::Continue(())
                });
            });
        }
        context.host.TraceImageInvalidationCounts(
            no_images_count,
            no_invalidation_count,
            invalidated_count,
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:455-466.
    pub fn InvalidateRasterInducingScrolls(
        &mut self,
        scrolls: &BTreeSet<ElementId>,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        let is_sync_tree = self.IsSyncTree(context);
        self.InvalidateRasterInducingScrollsWithPictureHost(scrolls, is_sync_tree, context.host)
    }
    // Same source body with only its actual Picture factory dependency. The
    // client commit caller separately lends its resident pending scroll set.
    pub fn InvalidateRasterInducingScrollsWithPictureHost(
        &mut self,
        scrolls: &BTreeSet<ElementId>,
        is_sync_tree: bool,
        host: &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost,
    ) {
        debug_assert!(is_sync_tree);
        if scrolls.is_empty() {
            self.did_raster_inducing_scroll_ = false;
            return;
        }
        self.did_raster_inducing_scroll_ = true;
        crate::runtime::layer_context::WithPictureLayersContext(self, host, |layers, layer_context| {
            let _ = layers.ForEachPictureLayer(&mut |layer| {
                layer.InvalidateRasterInducingScrolls(scrolls, &mut layer_context.Picture());
                std::ops::ControlFlow::Continue(())
            });
        });
    }
}

// Source: cc/trees/layer_tree_impl.cc:75-123.
// Non-owning node pointers are stable node identities for this synchronous scope.
struct ViewportAnchor {
    inner_: i32,
    outer_: Option<i32>,
    viewport_in_content_coordinates_: Vector2dF,
}
impl ViewportAnchor {
    fn new(inner: i32, outer: Option<i32>, tree: &LayerTreeImpl) -> Self {
        let (scroll, _, state) = tree.property_trees_.scroll_tree_read_context();
        let mut point = scroll
            .current_scroll_offset(scroll.Node(inner).element_id, state)
            .OffsetFromOrigin();
        if let Some(outer) = outer {
            point += scroll
                .current_scroll_offset(scroll.Node(outer).element_id, state)
                .OffsetFromOrigin();
        }
        Self {
            inner_: inner,
            outer_: outer,
            viewport_in_content_coordinates_: point,
        }
    }
    fn ResetViewportToAnchoredPosition<H: mutation::LayerTreeScrollHost + ?Sized>(
        &self,
        tree: &mut LayerTreeImpl,
        host: &mut H,
    ) {
        let outer = self.outer_.expect("source DCHECK outer viewport");
        tree.ClampScrollNodeToMaxScrollOffsetWithHost(self.inner_, host);
        tree.ClampScrollNodeToMaxScrollOffsetWithHost(outer, host);
        let (scroll, _, state) = tree.property_trees_.scroll_tree_read_context();
        let location = scroll
            .current_scroll_offset(scroll.Node(self.inner_).element_id, state)
            .OffsetFromOrigin()
            + scroll
                .current_scroll_offset(scroll.Node(outer).element_id, state)
                .OffsetFromOrigin();
        let delta = self.viewport_in_content_coordinates_ - location;
        let delta = tree.ScrollNodeByWithHost(self.inner_, &delta, host);
        tree.ScrollNodeByWithHost(outer, &delta, host);
    }
}
impl LayerTreeImpl {
    pub fn ScrollNodeBy(
        &mut self,
        id: i32,
        scroll: &Vector2dF,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Vector2dF {
        self.ScrollNodeByWithHost(id, scroll, context.host)
    }
    // Borrow-only capability entry; the source body is shared with the context entry.
    // Source: cc/trees/property_tree.cc:2371-2395.
    pub fn ScrollNodeByWithHost<H: mutation::LayerTreeScrollHost + ?Sized>(
        &mut self,
        id: i32,
        scroll: &Vector2dF,
        host: &mut H,
    ) -> Vector2dF {
        let (layers, mut fields) = self.SplitLayerTreeFields();
        fields.ScrollNodeByWithStore(
            id,
            scroll,
            host,
            &mut LayerTreeWholeScrollStore(layers),
        )
    }
    pub fn ClampScrollNodeToMaxScrollOffset(
        &mut self,
        id: i32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Vector2dF {
        self.ClampScrollNodeToMaxScrollOffsetWithHost(id, context.host)
    }
    // Borrow-only capability entry; the source body is shared with the context entry.
    // Source: cc/trees/property_tree.cc:1946-1956.
    pub fn ClampScrollNodeToMaxScrollOffsetWithHost<
        H: mutation::LayerTreeScrollHost + ?Sized,
    >(
        &mut self,
        id: i32,
        host: &mut H,
    ) -> Vector2dF {
        let (tree, mut mutation) = self.property_trees_.scroll_tree_mutation_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host: host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut self.layer_list_),
            scrollbar_ids: &self.element_id_to_scrollbar_layer_ids_,
            viewport: &self.viewport_property_ids_,
            page_scale: &self.page_scale_factor_,
            needs_update_draw_properties: &mut self.needs_update_draw_properties_,
            show_requests: &mut self.show_scrollbar_requests_,
        };
        tree.ClampScrollToMaxScrollOffsetById(id, &mut facade, &mut mutation)
    }
    // Source caller: cc/trees/layer_tree_host_impl.cc:5996-6012.
    // Source algorithm: cc/trees/property_tree.cc:1867-1885.
    // Rust borrow split preserves the resident ScrollTree and sibling mutation
    // context; no owner/tree reference or independent scroll state is retained.
    pub fn OnScrollOffsetAnimated(
        &mut self,
        id: ElementId,
        node_id: i32,
        offset: &PointF,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert_eq!(self.host_impl_, context.host.identity());
        let (tree, mut mutation) = self.property_trees_.scroll_tree_mutation_context();
        debug_assert_eq!(tree.Node(node_id).element_id, id);
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host: context.host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut self.layer_list_),
            scrollbar_ids: &self.element_id_to_scrollbar_layer_ids_,
            viewport: &self.viewport_property_ids_,
            page_scale: &self.page_scale_factor_,
            needs_update_draw_properties: &mut self.needs_update_draw_properties_,
            show_requests: &mut self.show_scrollbar_requests_,
        };
        tree.OnScrollOffsetAnimated(id, node_id, offset, &mut facade, &mut mutation);
    }
    // Source: cc/trees/layer_tree_impl.cc:468-581.
    pub fn UpdateViewportContainerSizes(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.UpdateViewportContainerSizesWithHost(context.host)
    }
    // Borrow-only capability entry; the source body is shared with the context entry.
    // Source: cc/trees/layer_tree_impl.cc:468-581.
    pub fn UpdateViewportContainerSizesWithHost<H: mutation::LayerTreeScaleHost + ?Sized>(
        &mut self,
        host: &mut H,
    ) {
        let ids = self.viewport_property_ids_;
        if ids.inner_scroll == kInvalidPropertyNodeId || ids.outer_scroll == kInvalidPropertyNodeId
        {
            return;
        }
        let anchor = ViewportAnchor::new(ids.inner_scroll, Some(ids.outer_scroll), self);
        let active = host.IsActiveTree(self.id);
        let top_ratio = self.top_controls_shown_ratio_.borrow().Current(active);
        let bottom_ratio = self.bottom_controls_shown_ratio_.borrow().Current(active);
        let top_layout = if self.browser_controls_shrink_blink_size() {
            self.top_controls_height()
        } else {
            self.top_controls_min_height()
        };
        let top_offset = if self.top_controls_height() > 0.0 {
            self.top_controls_height() * top_ratio
        } else {
            0.0
        };
        let mut delta = top_layout - top_offset;
        let bottom_layout = if self.browser_controls_shrink_blink_size() {
            self.bottom_controls_height()
        } else {
            self.bottom_controls_min_height()
        };
        let bottom_offset = if self.bottom_controls_height() > 0.0 {
            self.bottom_controls_height() * bottom_ratio
        } else {
            0.0
        };
        delta += bottom_layout - bottom_offset;
        let blink_offset = bottom_offset
            - self.bottom_controls_height() * self.bottom_controls_shown_ratio_.borrow().Delta();
        let real_saib = (self.max_safe_area_inset_bottom() - bottom_offset).max(0.0);
        let blink_saib = (self.max_safe_area_inset_bottom() - blink_offset).max(0.0);
        let mut safe_delta = -(real_saib - blink_saib);
        debug_assert!(self.min_page_scale_factor() > 0.0);
        safe_delta /= self.min_page_scale_factor();
        if self
            .property_trees_
            .transform_delta_by_safe_area_inset_bottom()
            != safe_delta
        {
            self.property_trees_
                .SetTransformDeltaBySafeAreaInsetBottom(safe_delta);
        }
        let bounds_delta = Vector2dF::new(0.0, delta);
        if self.property_trees_.inner_viewport_container_bounds_delta() == bounds_delta {
            return;
        }
        self.property_trees_
            .SetInnerViewportContainerBoundsDelta(bounds_delta);
        let mut scaled_delta = bounds_delta;
        if self.min_page_scale_factor() > 0.0 {
            scaled_delta.ScaleUniform(1.0 / self.min_page_scale_factor());
        }
        self.property_trees_
            .SetOuterViewportContainerBoundsDelta(scaled_delta);
        debug_assert_eq!(
            scaled_delta,
            self.property_trees_.inner_viewport_scroll_bounds_delta()
        );
        if ids.outer_clip != kInvalidPropertyNodeId {
            let height = self
                .property_trees_
                .scroll_tree()
                .Node(ids.outer_scroll)
                .container_bounds
                .height() as f32
                + scaled_delta.y();
            let clips = self.property_trees_.clip_tree_mutable();
            clips.MutableNode(ids.outer_clip).clip.set_height(height);
            let mut ancestor = clips.Node(ids.outer_clip).parent_id;
            while ancestor != kInvalidPropertyNodeId && ancestor != kRootPropertyNodeId {
                let clip = clips.Node(ids.outer_clip).clip;
                clips.MutableNode(ancestor).clip.Union(clip);
                ancestor = clips.Node(ancestor).parent_id;
            }
        }
        anchor.ResetViewportToAnchoredPosition(self, host);
        self.property_trees_
            .clip_tree_mutable()
            .set_needs_update(true);
        self.property_trees_.set_full_tree_damaged(true);
        self.set_needs_update_draw_properties();
        self.UpdateViewportScrollbarGeometriesWithHost(host);
    }
    // Source: cc/trees/layer_tree_impl.cc:583-585.
    pub fn IsRootLayer(&self, layer: &crate::runtime::layer::CompositorLayer) -> bool {
        self.root_layer()
            .is_some_and(|root| std::ptr::eq(root, layer))
    }
    // Source: cc/trees/layer_tree_impl.cc:587-612.
    pub fn TotalScrollOffset(&self) -> PointF {
        let mut offset = Vector2dF::default();
        let (scroll, _, state) = self.property_trees_.scroll_tree_read_context();
        if let (Some(inner), Some(outer)) = (
            self.InnerViewportScrollNode(),
            self.OuterViewportScrollNode(),
        ) {
            offset += scroll
                .current_scroll_offset(inner.element_id, state)
                .OffsetFromOrigin()
                + scroll
                    .current_scroll_offset(outer.element_id, state)
                    .OffsetFromOrigin();
        }
        PointF::new(0.0, 0.0) + offset
    }
    // Source: cc/trees/layer_tree_impl.cc:587-612.
    pub fn TotalScrollOffsetForElement(&self, id: ElementId) -> PointF {
        let mut offset = Vector2dF::default();
        let (scroll, _, state) = self.property_trees_.scroll_tree_read_context();
        if let Some(node) = scroll.FindNodeFromElementId(id) {
            offset = scroll
                .current_scroll_offset(node.element_id, state)
                .OffsetFromOrigin();
        }
        PointF::new(0.0, 0.0) + offset
    }
    // Source: cc/trees/layer_tree_impl.cc:614-641.
    pub fn TotalMaxScrollOffset(&self) -> PointF {
        let mut offset = Vector2dF::default();
        let (scroll, transforms, state) = self.property_trees_.scroll_tree_read_context();
        if self.viewport_property_ids_.inner_scroll != kInvalidPropertyNodeId {
            offset += scroll
                .MaxScrollOffset(self.viewport_property_ids_.inner_scroll, transforms, state)
                .OffsetFromOrigin();
        }
        if self.viewport_property_ids_.outer_scroll != kInvalidPropertyNodeId {
            offset += scroll
                .MaxScrollOffset(self.viewport_property_ids_.outer_scroll, transforms, state)
                .OffsetFromOrigin();
        }
        PointF::new(0.0, 0.0) + offset
    }
    // Source: cc/trees/layer_tree_impl.cc:614-641.
    pub fn TotalMaxScrollOffsetForElement(&self, id: ElementId) -> PointF {
        let mut offset = Vector2dF::default();
        let (scroll, transforms, state) = self.property_trees_.scroll_tree_read_context();
        if let Some(node) = scroll.FindNodeFromElementId(id) {
            offset = scroll
                .MaxScrollOffset(node.id, transforms, state)
                .OffsetFromOrigin();
        }
        PointF::new(0.0, 0.0) + offset
    }
    // Source: cc/trees/layer_tree_impl.cc:643-656.
    pub fn DetachLayers(&mut self) -> crate::cc::layers::layer_collections::OwnedLayerImplList {
        self.ClearLayersThatShouldPushProperties();
        self.render_surface_list_.clear();
        self.set_needs_update_draw_properties();
        self.hud_layer_ = None;
        let result = std::mem::take(&mut self.layer_list_);
        assert_eq!(self.layer_list_.len(), 0);
        result
    }
    /// Destroy owners that TreeSynchronizer did not reuse. In Chromium the
    /// local vector of `unique_ptr<LayerImpl>` performs these most-derived
    /// destructors when it leaves scope; Rust must run the same callbacks
    /// explicitly before dropping the boxes.
    pub fn DestroyDetachedLayers(
        &mut self,
        mut layers: crate::cc::layers::layer_collections::OwnedLayerImplList,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        // TreeSynchronizer leaves holes for owners transferred into the new
        // list. Walk only the unique_ptr-equivalent owners that remain.
        for id in layers.RemainingLayerIds() {
            let layer = layers
                .LayerByIdMut(id)
                .expect("remaining detached layer owner");
            if let Some(picture) = layer.AsPictureLayerMut() {
                let identity = picture.identity();
                if let Some(twin) = picture.TwinForDestruction() {
                    let reverse = context.host.DisconnectPictureTwin(twin);
                    assert_eq!(reverse, identity, "native symmetric PictureLayerImpl twin");
                    assert_eq!(picture.ClearTwinForDestruction(), twin);
                }
            }
            crate::runtime::layer_context::WithDetachedLayerContext(self, context, layer, |layer, layer_context| {
                layer.Destroy(layer_context)
            });
        }
        drop(layers);
    }
    // Source: cc/trees/layer_tree_impl.cc:658-663.
    pub fn DetachLayersKeepingRootLayerForTesting(
        &mut self,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) -> crate::cc::layers::layer_collections::OwnedLayerImplList {
        let mut layers = self.DetachLayers();
        let id = layers.LayerAt(0).id();
        self.SetRootLayerForTesting(Some(layers.ReleaseLayerForTesting(id).expect("root layer is resident")), context);
        layers
    }
    // Source: cc/trees/layer_tree_impl.cc:665-670.
    pub fn SwapLayers(&mut self, new_layers: crate::cc::layers::layer_collections::OwnedLayerImplList) -> crate::cc::layers::layer_collections::OwnedLayerImplList {
        let result = self.DetachLayers();
        self.layer_list_ = new_layers;
        self.set_needs_update_draw_properties();
        result
    }
    // Source: cc/trees/layer_tree_impl.cc:672-737. `trees` is the main
    // LayerTreeHost's (commit) or the pending tree's (activation); only this
    // tree's render surfaces are kept.
    pub fn SetPropertyTrees<R2: layerize_commit::property_tree_services::PropertyTreeRenderSurface>(
        &mut self,
        trees: &mut PropertyTrees<layerize_commit::transform::Transform, paint_artifact::cc::paint::filter_operations::FilterOperations, layerize_commit::skia_region::SkPath, R2, viz_common::copy_output_request::CopyOutputRequest>,
        viewport: &ViewportPropertyIds,
        preserve: bool,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if preserve {
            self.property_trees_.CollectChangeState();
            trees.ApplyChangeStateFrom(&mut self.property_trees_);
        }
        let active = self.IsActiveTree(context);
        let scrolling_element = if active {
            self.CurrentlyScrollingNode()
                .map_or(ElementId::default(), |node| node.element_id)
        } else {
            ElementId::default()
        };
        let mut old_surfaces = Vec::new();
        self.property_trees_
            .effect_tree_mutable()
            .TakeRenderSurfaces(&mut old_surfaces);
        self.property_trees_.AssignFrom(trees);
        self.property_trees_.ApplyChangedNodes(
            trees.changed_effect_nodes(),
            trees.changed_transform_nodes(),
        );
        self.property_trees_.set_changed(trees.changed());
        self.property_trees_
            .set_needs_rebuild(trees.needs_rebuild());
        self.property_trees_
            .set_full_tree_damaged(trees.full_tree_damaged());
        let changed = self
            .property_trees_
            .effect_tree_mutable()
            .CreateOrReuseRenderSurfaces(
                &mut old_surfaces,
                &mut LayerTreeSurfaceFactory {
                    id: self.id,
                    host: context.host,
                },
            );
        self.property_trees_
            .effect_tree_mutable()
            .ApplyRenderSurfaceChangedFlags(trees.surface_property_changed_flags());
        if changed {
            self.set_needs_update_draw_properties();
        }
        let mut requests = trees.TakeCopyRequests();
        self.property_trees_
            .effect_tree_mutable()
            .PullCopyRequestsFrom(&mut requests);
        self.property_trees_.set_is_main_thread(false);
        self.property_trees_.set_is_active(active);
        if active {
            self.property_trees_
                .effect_tree_mutable()
                .set_needs_update(true);
        }
        let scrolling_node = if scrolling_element != ElementId::default() {
            self.property_trees_
                .scroll_tree()
                .FindNodeFromElementId(scrolling_element)
                .map(|node| node.id)
        } else {
            None
        };
        self.SetCurrentlyScrollingNodeById(scrolling_node, context);
        self.SetViewportPropertyIds(viewport);
    }
}
struct LayerTreeSurfaceFactory<'a, 'f, 'c> {
    id: LayerTreeId,
    host: &'a mut crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'f, 'c>,
}
impl PropertyTreeRenderSurfaceFactory<crate::cc::layers::render_surface_impl::RenderSurfaceImpl>
    for LayerTreeSurfaceFactory<'_, '_, '_>
{
    fn CreateRenderSurface(&mut self, id: ElementId) -> Box<crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        self.host.CreateRenderSurface(self.id, id)
    }
}

/// Borrowed only inside ProxyImpl's protected main-thread commit. The host
/// has already selected the pending or active destination.
pub struct CommitContext<'a, 'context, 'f, 'c, 'main, 'main_context> where 'main_context: 'main {
    tree: &'a mut LayerTreeImpl,
    commit: &'a mut crate::cc::trees::commit_state::CommitState,
    unsafe_state: &'a crate::cc::trees::commit_state::ThreadUnsafeCommitState,
    context: &'a mut LayerTreeContext<'context, 'f, 'c>,
    main_context:
        &'a mut crate::runtime::sync::MainSynchronizationContext<'main, 'main_context>,
}

impl CommitContext<'_, '_, '_, '_, '_, '_> {
    pub fn IsActiveTree(&self) -> bool {
        self.tree.IsActiveTree(self.context)
    }

    pub fn SourceFrameNumber(&self) -> i32 {
        self.commit.source_frame_number
    }
}

impl<'main, 'main_context> crate::tree_sync::commit_sync::CommitSteps
    for CommitContext<'_, '_, '_, '_, 'main, 'main_context> where 'main_context: 'main {
    fn begin_sync(&mut self) {
        self.tree
            .lifecycle_
            .AdvanceTo(LifecycleState::kBeginningSync);
    }

    fn commit_forces_redraw(&self) -> bool {
        self.commit.next_commit_forces_redraw
    }

    fn force_redraw_next_activation(&mut self) {
        self.tree.ForceRedrawNextActivation();
    }

    fn commit_forces_raster_scale_recalculation(&self) -> bool {
        self.commit.next_commit_forces_recalculate_raster_scales
    }

    fn force_raster_scale_recalculation(&mut self) {
        self.tree.ForceRecalculateRasterScales();
    }

    fn transfer_presentation_callbacks(&mut self) {
        self.tree
            .AddPresentationCallbacks(std::mem::take(&mut self.commit.pending_presentation_callbacks));
    }

    fn transfer_successful_presentation_callbacks(&mut self) {
        self.tree
            .AddSuccessfulPresentationCallbacks(std::mem::take(&mut self.commit.pending_successful_presentation_callbacks));
    }

    fn needs_full_tree_sync(&self) -> bool {
        self.commit.needs_full_tree_sync
    }

    fn synchronize_full_tree(&mut self) {
        crate::cc::trees::tree_synchronizer::TreeSynchronizer::SynchronizeTrees(
            self.commit,
            self.unsafe_state,
            self.tree,
            self.context,
            self.main_context,
        );
    }

    fn should_clear_caches(&self) -> bool {
        self.commit.clear_caches_on_next_commit
    }

    fn clear_history_and_caches(&mut self) {
        self.context.host.ClearHistory();
        self.context.host.ClearCaches();
    }

    fn pull_property_trees(&mut self) {
        self.tree
            .PullPropertyTreesFrom(self.commit, self.unsafe_state, self.context);
    }

    fn mark_property_trees_synced(&mut self) {
        self.tree
            .lifecycle_
            .AdvanceTo(LifecycleState::kSyncedPropertyTrees);
    }

    fn needs_surface_ranges_sync(&self) -> bool {
        self.commit.needs_surface_ranges_sync
    }

    fn synchronize_surface_ranges(&mut self) {
        self.tree.ClearSurfaceRanges();
        self.tree.SetSurfaceRanges(self.commit.SurfaceRanges());
    }

    fn push_layer_properties_and_scroll_updates(&mut self) {
        let mut updater = DiscardableImageMapUpdater::new(self.tree, self.context);
        let (tree, updates, context) = updater.split();
        crate::cc::trees::tree_synchronizer::TreeSynchronizer::PushLayerProperties(
            self.commit,
            self.unsafe_state,
            tree,
            context,
            self.main_context,
            updates,
        );
        tree.lifecycle_
            .AdvanceTo(LifecycleState::kSyncedLayerProperties);
        for id in &self.commit.scrollers_clobbering_active_value {
            let (scroll, _, state) = tree.property_trees_.scroll_tree_read_context();
            scroll.SetScrollOffsetClobberActiveValue(*id, state);
        }
        crate::runtime::layer_context::WithPictureLayersContext(tree, context.host, |layers, layer_context| {
            for id in &self.commit.picture_layer_ids_with_new_raster_source {
                layers
                    .LayerByIdMut(*id)
                    .unwrap()
                    .AsPictureLayerMut()
                    .unwrap()
                    .CommitPendingRasterSource(updates, &mut layer_context.Picture());
            }
        });
        let fractional = context.host.settings().commit_fractional_scroll_deltas();
        let (scroll, mut mutation) = tree.property_trees_.scroll_tree_mutation_context();
        let mut facade = LayerTreeScrollFacade {
            id: tree.id,
            host: context.host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut tree.layer_list_),
            scrollbar_ids: &tree.element_id_to_scrollbar_layer_ids_,
            viewport: &tree.viewport_property_ids_,
            page_scale: &tree.page_scale_factor_,
            needs_update_draw_properties: &mut tree.needs_update_draw_properties_,
            show_requests: &mut tree.show_scrollbar_requests_,
        };
        scroll.PushScrollUpdatesFromMainThread(
            self.commit.property_trees.scroll_tree(),
            &mut facade,
            fractional,
            &mut mutation,
        );
    }

    fn pull_layer_tree_properties(&mut self) {
        self.tree
            .PullLayerTreePropertiesFrom(self.commit, self.context);
    }

    fn transfer_swap_promises(&mut self) {
        self.tree
            .PassSwapPromises(std::mem::take(&mut self.commit.swap_promises), self.context);
    }

    fn transfer_event_metrics(&mut self) {
        self.tree
            .AppendEventsMetricsFromMainThread(std::mem::take(&mut self.commit.event_metrics));
    }

    fn transfer_ui_resource_requests(&mut self) {
        self.tree
            .set_ui_resource_request_queue(std::mem::take(&mut self.commit.ui_resource_request_queue), self.context);
    }

    fn update_property_tree_animation(&mut self) {
        self.tree
            .UpdatePropertyTreeAnimationFromMainThread(self.context);
    }

    fn push_mutator_properties(&mut self) {
        self.context
            .host
            .PushMutatorPropertiesFrom(self.unsafe_state, &self.commit.property_trees);
    }

    fn move_change_tracking_to_layers(&mut self) {
        self.tree.MoveChangeTrackingToLayers(self.context);
    }

    fn update_scrollbar_geometries(&mut self) {
        self.tree.UpdateAllScrollbarGeometries(self.context);
    }

    fn finish_sync(&mut self) {
        self.tree.lifecycle_.AdvanceTo(LifecycleState::kNotSyncing);
    }
}

struct TreeCommitPropertyWork<'a, 'context, 'f, 'c> {
    tree: &'a mut LayerTreeImpl,
    commit: &'a mut crate::cc::trees::commit_state::CommitState,
    context: &'a mut LayerTreeContext<'context, 'f, 'c>,
}

impl crate::tree_sync::commit_properties::CommitPropertyContext
    for TreeCommitPropertyWork<'_, '_, '_, '_>
{
    fn trees_in_viz_client_process(&self) -> bool {
        self.context.host.TreesInVizInClientProcess()
    }

    fn current_needs_full_tree_sync(&self) -> bool {
        self.tree.needs_full_tree_sync_
    }

    fn commit_needs_full_tree_sync(&self) -> bool {
        self.commit.needs_full_tree_sync
    }

    fn set_needs_full_tree_sync(&mut self, value: bool) {
        self.tree.set_needs_full_tree_sync(value);
    }

    fn update_hud_layer(&mut self) {
        self.tree.hud_layer_ = if self.commit.hud_layer_id != -1 {
            self.tree
                .LayerById(self.commit.hud_layer_id)
                .map(|layer| layer.id())
        } else {
            None
        };
    }

    fn pull_background_color(&mut self) {
        self.tree
            .set_background_color(self.commit.background_color);
        self.tree.top_overscroll_color_ = self.commit.top_overscroll_color;
    }

    fn pull_scroll_event_handler_state(&mut self) {
        self.tree
            .set_have_scroll_event_handlers(self.commit.have_scroll_event_handlers);
    }

    fn event_listener_class_count(&self) -> usize {
        3
    }

    fn pull_event_listener_properties(&mut self, index: usize) {
        let class = [
            EventListenerClass::kTouchStartOrMove,
            EventListenerClass::kMouseWheel,
            EventListenerClass::kTouchEndOrCancel,
        ][index];
        self.tree
            .set_event_listener_properties(class, self.commit.GetEventListenerProperties(class));
    }

    fn pull_property_change_commit_criteria(&mut self) {
        self.tree.property_change_forces_commit_criteria_ =
            self.commit.property_change_forces_commit_criteria;
    }

    fn pull_viewport_property_ids(&mut self) {
        self.tree
            .SetViewportPropertyIds(&self.commit.viewport_property_ids);
    }

    fn pull_selection(&mut self) {
        self.tree.RegisterSelection(&self.commit.selection);
    }

    fn pull_page_scale(&mut self) {
        self.tree.PushPageScaleFromMainThread(
            self.commit.page_scale_factor,
            self.commit.min_page_scale_factor,
            self.commit.max_page_scale_factor,
            self.commit.page_scale_factor_limits_set,
            self.context,
        );
    }

    fn pull_browser_controls_params(&mut self) {
        self.tree
            .SetBrowserControlsParams(&self.commit.browser_controls_params, self.context);
    }

    fn pull_overscroll_behavior(&mut self) {
        self.tree
            .set_overscroll_behavior(&self.commit.overscroll_behavior);
    }

    fn pull_browser_controls_ratios(&mut self) {
        self.tree.PushBrowserControlsFromMainThread(
            self.commit.top_controls_shown_ratio,
            self.commit.bottom_controls_shown_ratio,
            self.context,
        );
    }

    fn pull_display_color_spaces(&mut self) {
        self.tree
            .SetDisplayColorSpaces(&self.commit.display_color_spaces);
    }

    fn pull_external_page_scale(&mut self) {
        self.tree
            .SetExternalPageScaleFactor(self.commit.external_page_scale_factor, self.context);
    }

    fn pull_painted_device_scale(&mut self) {
        self.tree
            .set_painted_device_scale_factor(self.commit.painted_device_scale_factor);
    }

    fn pull_device_scale(&mut self) {
        self.tree
            .SetDeviceScaleFactor(self.commit.device_scale_factor, self.context);
    }

    fn pull_device_viewport(&mut self) {
        self.tree
            .SetDeviceViewportRect(&self.commit.device_viewport_rect, self.context);
    }

    fn pull_max_safe_area_inset(&mut self) {
        self.tree
            .SetMaxSafeAreaInsetBottom(self.commit.max_safe_area_insets.bottom);
    }

    fn commit_requests_new_local_surface_id(&self) -> bool {
        self.commit.new_local_surface_id_request
    }

    fn request_new_local_surface_id(&mut self) {
        self.tree.RequestNewLocalSurfaceId();
    }

    fn commit_has_screenshot_destination(&self) -> bool {
        !self.commit.screenshot_destination_token.is_empty()
    }

    fn pull_screenshot_destination(&mut self) {
        self.tree
            .SetScreenshotDestinationToken(self.commit.screenshot_destination_token);
    }

    fn pull_primary_main_frame_sequence(&mut self) {
        self.tree.set_primary_main_frame_item_sequence_number(
            self.commit.primary_main_frame_item_sequence_number,
        );
    }

    fn pull_parent_local_surface_id(&mut self) {
        self.tree
            .SetLocalSurfaceIdFromParent(&self.commit.local_surface_id_from_parent);
    }

    fn pull_pending_page_scale_animation(&mut self) -> bool {
        let Some(animation) = self.commit.pending_page_scale_animation.take() else {
            return false;
        };
        self.tree.SetPendingPageScaleAnimation(Some(animation));
        true
    }

    fn commit_requests_force_send_metadata(&self) -> bool {
        self.commit.force_send_metadata_request
    }

    fn request_force_send_metadata(&mut self) {
        self.tree.RequestForceSendMetadata();
    }

    fn pull_display_transform_hint(&mut self) {
        self.tree
            .set_display_transform_hint(self.commit.display_transform_hint);
    }

    fn pull_delegated_ink_metadata(&mut self) {
        self.tree.delegated_ink_metadata_ = self.commit.delegated_ink_metadata.take();
    }

    fn view_transition_request_count(&mut self) -> usize {
        self.commit.view_transition_requests.len()
    }

    fn pull_view_transition_request(&mut self, index: usize) {
        let request = self.commit.view_transition_requests[index].take().unwrap();
        self.tree.AddViewTransitionRequest(request, self.context);
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:739-828.
    pub fn PullPropertiesFrom(
        &mut self,
        engine: &dyn crate::tree_sync::ITreeSyncEngine,
        commit: &mut crate::cc::trees::commit_state::CommitState,
        unsafe_state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
        context: &mut LayerTreeContext<'_, '_, '_>,
        main_context: &mut crate::runtime::sync::MainSynchronizationContext<'_, '_>,
    ) {
        engine.Commit(CommitContext {
            tree: self,
            commit,
            unsafe_state,
            context,
            main_context,
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:830-849.
    pub fn PullPropertyTreesFrom(
        &mut self,
        commit: &mut crate::cc::trees::commit_state::CommitState,
        unsafe_state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        let mut preserve = false;
        if unsafe_state.root_layer.is_some()
            && self.IsActiveTree(context)
            && self.property_trees_.changed()
        {
            if commit.property_trees.sequence_number() == self.property_trees_.sequence_number() {
                preserve = true;
            } else {
                self.MoveChangeTrackingToLayers(context);
            }
        }
        let ids = commit.viewport_property_ids;
        self.SetPropertyTrees(&mut commit.property_trees, &ids, preserve, context);
    }
    // Source: cc/trees/layer_tree_impl.cc:851-937.
    pub fn PullLayerTreePropertiesFrom(
        &mut self,
        commit: &mut crate::cc::trees::commit_state::CommitState,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        crate::tree_sync::commit_properties::PullCommitProperties(&mut TreeCommitPropertyWork {
            tree: self,
            commit,
            context,
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:939-978.
    pub fn PushPropertyTreesTo(
        &mut self,
        target: &mut Self,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        let mut preserve = false;
        if target.property_trees_.changed() {
            if self.property_trees_.sequence_number() == target.property_trees_.sequence_number() {
                preserve = true;
            } else {
                target.MoveChangeTrackingToLayers(context);
            }
        }
        target.SetPropertyTrees(
            &mut self.property_trees_,
            &self.viewport_property_ids_,
            preserve,
            context,
        );
        target.AppendEventsMetricsFromMainThread(std::mem::take(
            &mut self.events_metrics_from_main_thread_,
        ));
        target.AppendEventMetricsFromRasterThread(std::mem::take(
            &mut self.event_metrics_from_raster_thread_,
        ));
    }
    // Source: cc/trees/layer_tree_impl.cc:980-987.
    pub fn PushSurfaceRangesTo(&mut self, target: &mut Self) {
        if self.needs_surface_ranges_sync() {
            target.ClearSurfaceRanges();
            target.SetSurfaceRanges(self.SurfaceRanges().clone());
            self.set_needs_surface_ranges_sync(false);
        }
    }
}

// Source: cc/trees/layer_tree_impl.h:844-864;
//         cc/trees/layer_tree_impl.cc:3384-3398.
// A unique scoped marker replaces the source non-owning updater pointer. The
// guard holds the tree's live borrow, with queued layer identities held exactly
// as the source scoped helper does; Drop performs the source regeneration loop.
pub struct DiscardableImageMapUpdaterMarker;
pub struct DiscardableImageMapUpdater<'a, 'c, 'hf, 'hc> {
    tree: &'a mut LayerTreeImpl,
    context: &'a mut LayerTreeContext<'c, 'hf, 'hc>,
    layers_needing_update_: Vec<i32>,
}
impl<'a, 'c, 'hf, 'hc> DiscardableImageMapUpdater<'a, 'c, 'hf, 'hc> {
    fn new(tree: &'a mut LayerTreeImpl, context: &'a mut LayerTreeContext<'c, 'hf, 'hc>) -> Self {
        assert!(tree.IsSyncTree(context));
        assert!(tree.discardable_image_map_updater_.is_none());
        tree.discardable_image_map_updater_ = Some(DiscardableImageMapUpdaterMarker);
        Self {
            tree,
            context,
            layers_needing_update_: Vec::new(),
        }
    }
    fn split(
        &mut self,
    ) -> (
        &mut LayerTreeImpl,
        &mut Vec<i32>,
        &mut LayerTreeContext<'c, 'hf, 'hc>,
    ) {
        (self.tree, &mut self.layers_needing_update_, self.context)
    }
    pub fn AddLayerNeedingUpdate(&mut self, id: i32) {
        self.layers_needing_update_.push(id);
    }
}
impl Drop for DiscardableImageMapUpdater<'_, '_, '_, '_> {
    fn drop(&mut self) {
        debug_assert!(self.tree.discardable_image_map_updater_.is_some());
        crate::runtime::layer_context::WithPictureLayersContext(self.tree, self.context.host, |layers, layer_context| {
            for id in &self.layers_needing_update_ {
                layers
                    .LayerByIdMut(*id)
                    .unwrap()
                    .AsPictureLayerMut()
                    .unwrap()
                    .RegenerateDiscardableImageMap(&mut layer_context.Picture());
            }
        });
        self.tree.discardable_image_map_updater_ = None;
    }
}

/// Resident-object adapter for the Tree-owned pending-to-active property push
/// pipeline. Each method performs one named transfer and contains no
/// cross-stage ordering.
struct TreePropertyPushWork<'a, 'services, 'f, 'c> {
    source: &'a mut LayerTreeImpl,
    target: &'a mut LayerTreeImpl,
    context: &'a mut LayerTreeContext<'services, 'f, 'c>,
}

impl crate::tree_sync::property_push::PropertyPushContext
    for TreePropertyPushWork<'_, '_, '_, '_>
{
    type ViewTransitionRequest = Box<layerize_commit::view_transition_request::ViewTransitionRequest>;

    fn assert_source_ui_resource_queue_empty(&self) {
        debug_assert!(self.source.ui_resource_request_queue_.is_empty());
    }

    fn push_surface_ranges(&mut self) {
        self.source.PushSurfaceRangesTo(self.target);
    }

    fn push_pending_scroll_updates(&mut self) {
        let (scroll, mut mutation) = self.target.property_trees_.scroll_tree_mutation_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.target.id,
            host: self.context.host,
            layer_list: &mut LayerTreeWholeScrollStore(&mut self.target.layer_list_),
            scrollbar_ids: &self.target.element_id_to_scrollbar_layer_ids_,
            viewport: &self.target.viewport_property_ids_,
            page_scale: &self.target.page_scale_factor_,
            needs_update_draw_properties: &mut self.target.needs_update_draw_properties_,
            show_requests: &mut self.target.show_scrollbar_requests_,
        };
        scroll.PushScrollUpdatesFromPendingTree(
            self.source.property_trees_.scroll_tree(),
            self.source.property_trees_.state(),
            &mut facade,
            &mut mutation,
        );
    }

    fn take_force_redraw(&mut self) -> bool {
        let value = self.source.next_activation_forces_redraw_;
        self.source.next_activation_forces_redraw_ = false;
        value
    }

    fn force_target_redraw(&mut self) {
        self.target.ForceRedrawNextActivation();
    }

    fn transfer_swap_promises(&mut self) {
        self.target.PassSwapPromises(
            std::mem::take(&mut self.source.swap_promise_list_)
                .into_iter()
                .map(|promise| promise.expect("non-null swap promise"))
                .collect(),
            self.context,
        );
        self.source.swap_promise_list_.clear();
    }

    fn transfer_viewport_property_ids(&mut self) {
        self.target
            .SetViewportPropertyIds(&self.source.viewport_property_ids_);
    }

    fn transfer_page_scale_and_limits(&mut self) {
        let min_scale = self.source.min_page_scale_factor();
        let max_scale = self.source.max_page_scale_factor();
        let limits_set = self.source.page_scale_factor_limits_set_;
        self.context
            .host
            .WithBorrowedTree(self.source, &mut |host| {
                self.target.PushPageScaleFactorAndLimits(
                    None,
                    min_scale,
                    max_scale,
                    limits_set,
                    &mut LayerTreeContext { host },
                );
            });
    }

    fn transfer_external_page_scale(&mut self) {
        self.target
            .SetExternalPageScaleFactor(self.source.external_page_scale_factor_, self.context);
    }

    fn transfer_browser_controls_params(&mut self) {
        let controls_params = self.source.browser_controls_params_;
        self.context
            .host
            .WithBorrowedTree(self.source, &mut |host| {
                self.target
                    .SetBrowserControlsParams(&controls_params, &mut LayerTreeContext { host });
            });
    }

    fn transfer_browser_controls_values(&mut self) {
        self.context
            .host
            .WithBorrowedTree(self.source, &mut |host| {
                self.target
                    .PushBrowserControls(None, None, &mut LayerTreeContext { host });
            });
    }

    fn transfer_overscroll_behavior(&mut self) {
        self.target
            .set_overscroll_behavior(&self.source.overscroll_behavior_);
    }

    fn transfer_display_color_spaces(&mut self) {
        self.target
            .SetDisplayColorSpaces(&self.source.display_color_spaces_);
    }

    fn transfer_painted_device_scale(&mut self) {
        self.target
            .set_painted_device_scale_factor(self.source.painted_device_scale_factor());
    }

    fn transfer_device_scale(&mut self) {
        self.target
            .SetDeviceScaleFactor(self.source.device_scale_factor(), self.context);
    }

    fn transfer_device_viewport(&mut self) {
        self.target
            .SetDeviceViewportRect(&self.source.device_viewport_rect_, self.context);
    }

    fn transfer_max_safe_area_inset(&mut self) {
        self.target
            .SetMaxSafeAreaInsetBottom(self.source.max_safe_area_inset_bottom_);
    }

    fn take_new_local_surface_id_request(&mut self) -> bool {
        self.source.TakeNewLocalSurfaceIdRequest()
    }

    fn request_target_local_surface_id(&mut self) {
        self.target.RequestNewLocalSurfaceId();
    }

    fn transfer_parent_local_surface_id(&mut self) {
        self.target
            .SetLocalSurfaceIdFromParent(self.source.local_surface_id_from_parent());
    }

    fn transfer_screenshot_destination(&mut self) -> bool {
        let token = self.source.TakeScreenshotDestinationToken();
        if token.is_empty() {
            return false;
        }
        self.target.SetScreenshotDestinationToken(token);
        true
    }

    fn transfer_primary_item_sequence(&mut self) {
        self.target.set_primary_main_frame_item_sequence_number(
            self.source.primary_main_frame_item_sequence_number(),
        );
    }

    fn transfer_pending_page_scale_animation(&mut self) -> bool {
        let animation = self.source.pending_page_scale_animation_.take();
        let transferred = animation.is_some();
        self.target.pending_page_scale_animation_ = animation;
        transferred
    }

    fn take_force_send_metadata_request(&mut self) -> bool {
        self.source.TakeForceSendMetadataRequest()
    }

    fn request_target_force_send_metadata(&mut self) {
        self.target.RequestForceSendMetadata();
    }

    fn transfer_selection(&mut self) {
        self.target.RegisterSelection(&self.source.selection_);
    }

    fn transfer_frame_identity(&mut self) {
        self.target
            .set_source_frame_number(self.source.source_frame_number());
        self.target.set_trace_id(self.source.trace_id());
    }

    fn transfer_background_and_event_state(&mut self) {
        self.target
            .set_background_color(self.source.background_color());
        self.target.top_overscroll_color_ = self.source.top_overscroll_color_;
        self.target
            .set_have_scroll_event_handlers(self.source.have_scroll_event_handlers());
        self.target.did_raster_inducing_scroll_ = self.source.did_raster_inducing_scroll_;
    }

    fn transfer_event_listener_properties(&mut self) {
        for class in [
            EventListenerClass::kTouchStartOrMove,
            EventListenerClass::kMouseWheel,
            EventListenerClass::kTouchEndOrCancel,
        ] {
            self.target
                .set_event_listener_properties(class, self.source.event_listener_properties(class));
        }
    }

    fn transfer_hud_layer(&mut self) {
        self.target.hud_layer_ = self
            .source
            .hud_layer_
            .and_then(|id| self.target.LayerById(id).map(|layer| layer.id()));
    }

    fn update_tickmark_visibility(&mut self) {
        self.target.HandleTickmarksVisibilityChange(self.context);
    }

    fn update_scrollbar_geometries(&mut self) {
        self.target.UpdateAllScrollbarGeometries(self.context);
    }

    fn handle_scrollbar_show_requests(&mut self) {
        self.target.HandleScrollbarShowRequests(self.context);
    }

    fn transfer_presentation_callbacks(&mut self) {
        self.target
            .AddPresentationCallbacks(std::mem::take(&mut self.source.presentation_callbacks_));
        self.source.presentation_callbacks_.clear();
    }

    fn transfer_successful_presentation_callbacks(&mut self) {
        self.target
            .AddSuccessfulPresentationCallbacks(std::mem::take(
                &mut self.source.successful_presentation_callbacks_,
            ));
        self.source.successful_presentation_callbacks_.clear();
    }

    fn transfer_delegated_ink_metadata(&mut self) -> bool {
        if let Some(metadata) = self.source.delegated_ink_metadata_.take() {
            self.context.host.TraceDelegatedInkMetadataPush(&metadata);
            self.target.set_delegated_ink_metadata(Some(metadata));
            true
        } else {
            if self.target.delegated_ink_metadata().is_some() {
                self.target.clear_delegated_ink_metadata();
            }
            false
        }
    }

    fn take_view_transition_requests(&mut self) -> Vec<Self::ViewTransitionRequest> {
        self.source.TakeViewTransitionRequests(true)
    }

    fn push_view_transition_request(&mut self, request: Self::ViewTransitionRequest) {
        let mut request = Some(request);
        self.context
            .host
            .WithBorrowedTree(self.source, &mut |host| {
                self.target.AddViewTransitionRequest(
                    request.take().unwrap(),
                    &mut LayerTreeContext { host },
                );
            });
    }

    fn trees_in_viz_in_client_process(&self) -> bool {
        self.context.host.TreesInVizInClientProcess()
    }

    fn move_change_tracking_to_layers(&mut self) {
        self.target.MoveChangeTrackingToLayers(self.context);
    }

    fn update_property_tree_change_tracking(&mut self) {
        self.target.property_trees_.UpdateChangeTracking();
    }

    fn transfer_created_begin_frame_args(&mut self) {
        self.target
            .SetCreatedBeginFrameArgs(std::mem::take(&mut self.source.created_begin_frame_args_));
    }
}

// Source: cc/trees/layer_tree_impl.cc:1882-1932 (LayerTreeImpl::UpdateDrawProperties
// occlusion loop): one EffectTreeLayerListIterator walk feeding the
// OcclusionTracker, assigning each drawn layer's and contributing surface's
// occlusion_in_content_space, then the unoccluded screen-space region.
fn ComputeOcclusion(tree: &mut LayerTreeImpl, minimum_tracking_size: Size) {
    use crate::cc::layers::effect_tree_layer_list_iterator::{EffectTreeLayerListIterator, State};
    let mut trace = browser_tracing::span("compositor.draw", "Compositor.Draw.OcclusionWalk");
    let mut positions = 0usize;
    let mut layers = 0usize;
    let mut target_surfaces = 0usize;
    let mut contributing_surfaces = 0usize;
    let content_rect = tree.RootRenderSurface().unwrap().content_rect();
    let mut occlusion_tracker = super::occlusion_tracker::OcclusionTracker::new(content_rect);
    occlusion_tracker.set_minimum_tracking_size(minimum_tracking_size);
    let mut it = EffectTreeLayerListIterator::new(&*tree);
    while it.state() != State::kEnd {
        let position = it.position(&*tree);
        positions += 1;
        {
            let occlusion = crate::runtime::layer_factory::MakeOcclusionContext(
                &tree.layer_list_,
                &tree.property_trees_,
                &tree.render_surface_list_,
            );
            occlusion_tracker.EnterLayer(&position, &occlusion);
        }
        match position.state {
            State::kLayer => {
                layers += 1;
                let layer_id = position.current_layer.expect("layer walk position");
                let transform = tree
                    .layer_list_
                    .LayerById(layer_id)
                    .unwrap()
                    .DrawTransform(&tree.property_trees_);
                let occlusion = occlusion_tracker.GetCurrentOcclusionForLayer(&transform);
                tree.layer_list_
                    .LayerByIdMut(layer_id)
                    .unwrap()
                    .SetOcclusionInContentSpace(occlusion);
            }
            State::kTargetSurface => {
                target_surfaces += 1;
            }
            State::kContributingSurface => {
                contributing_surfaces += 1;
                let surface_id = position
                    .current_render_surface
                    .expect("contributing surface walk position");
                let surface = tree
                    .property_trees_
                    .effect_tree()
                    .GetRenderSurface(surface_id)
                    .unwrap();
                let mut transform = layerize_commit::transform::Transform::default();
                if let Some(occlusion_id) =
                    occlusion_tracker.OcclusionSurfaceForContributingSurface()
                {
                    let target = tree
                        .property_trees_
                        .effect_tree()
                        .GetRenderSurface(occlusion_id)
                        .unwrap();
                    tree.property_trees_.GetToTarget(
                        surface.TransformTreeIndexForPropertyTrees(&tree.property_trees_),
                        target.EffectTreeIndex(),
                        &mut transform,
                    );
                    let node = tree
                        .property_trees_
                        .effect_tree()
                        .Node(surface.EffectTreeIndex());
                    crate::cc::trees::draw_property_utils::ConcatInverseSurfaceContentsScale(
                        node,
                        &mut transform,
                    );
                    layerize_commit::property_tree_services::PropertyTreeTransform::PostTranslate(
                        &mut transform,
                        *target.pixel_alignment_offset(),
                    );
                }
                let occlusion =
                    occlusion_tracker.GetCurrentOcclusionForContributingSurface(&transform);
                tree.property_trees_
                    .effect_tree_mutable()
                    .GetRenderSurfaceMutable(surface_id)
                    .unwrap()
                    .set_occlusion_in_content_space(&occlusion);
            }
            State::kEnd => unreachable!(),
        }
        {
            let occlusion = crate::runtime::layer_factory::MakeOcclusionContext(
                &tree.layer_list_,
                &tree.property_trees_,
                &tree.render_surface_list_,
            );
            occlusion_tracker.LeaveLayer(&position, &occlusion);
        }
        it.Increment(&*tree);
    }
    let unoccluded = {
        let occlusion = crate::runtime::layer_factory::MakeOcclusionContext(
            &tree.layer_list_,
            &tree.property_trees_,
            &tree.render_surface_list_,
        );
        occlusion_tracker.ComputeVisibleRegionInScreen(&occlusion)
    };
    tree.unoccluded_screen_space_region_ = unoccluded;
    trace.set("positions", positions as f64);
    trace.set("layers", layers as f64);
    trace.set("target_surfaces", target_surfaces as f64);
    trace.set("contributing_surfaces", contributing_surfaces as f64);
}

struct ResidentPictureLayerUpdateWork<'a, 'context> {
    layer: &'a mut crate::cc::layers::picture_layer_impl::PictureLayerImpl,
    context: &'a mut crate::runtime::layer_context::PictureContext<'context>,
}

impl compositor_tile::picture_layer_update::PictureLayerUpdate
    for ResidentPictureLayerUpdateWork<'_, '_>
{
    fn has_valid_tile_priorities(&self) -> bool {
        self.layer.HasValidTilePrioritiesWithReadContext(&*self.context)
    }

    fn release_resources(&mut self) {
        self.layer.ReleaseResources(&mut self.context.Picture());
    }

    fn update_tiles(&mut self) -> bool {
        self.layer.UpdateTiles(&mut self.context.Picture())
    }
}

struct TilePictureLayerUpdateWork<'a> {
    tree: &'a mut LayerTreeImpl,
    host: &'a mut dyn draw_host::LayerTreeDrawHost,
}

impl compositor_tile::picture_layer_update::PictureLayerUpdateContext
    for TilePictureLayerUpdateWork<'_>
{
    fn needs_tile_update(&self) -> bool {
        self.tree.needs_update_tiles_
    }

    fn begin_tile_update(&mut self) {
        self.tree.needs_update_tiles_ = false;
    }

    fn release_resources_for_hidden_layers(&self) -> bool {
        self.host
            .settings()
            .release_tile_resources_for_hidden_layers()
    }

    fn visit_picture_layers(
        &mut self,
        visitor: &mut dyn FnMut(&mut dyn compositor_tile::picture_layer_update::PictureLayerUpdate),
    ) {
        crate::runtime::layer_context::WithPictureLayersContext(self.tree, self.host, |layers, layer_context| {
            let _ = layers.ForEachPictureLayer(&mut |layer| {
                visitor(&mut ResidentPictureLayerUpdateWork {
                    layer,
                    context: layer_context,
                });
                std::ops::ControlFlow::Continue(())
            });
        });
    }

    fn report_layers_updated(&mut self, count: usize) {
        self.host.TraceLayersUpdatedCount(count);
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:989-1121.
    pub fn PushPropertiesTo(&mut self, target: &mut Self, context: &mut LayerTreeContext<'_, '_, '_>) {
        crate::tree_sync::property_push::PushPropertiesToActive(&mut TreePropertyPushWork {
            source: self,
            target,
            context,
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:1123-1146.
    pub fn HandleTickmarksVisibilityChange(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        let Some(id) = context
            .host
            .OuterViewportScrollNode(self)
            .map(|node| node.element_id)
        else {
            return;
        };
        context
            .host
            .WithScrollbarAnimationController(self, id, &mut |controller, client| {
                let Some(controller) = controller else {
                    return;
                };
                for scrollbar in controller.Scrollbars(client) {
                    if client.Scrollbar_orientation(&scrollbar) != ScrollbarOrientation::kVertical {
                        continue;
                    }
                    if !client.Scrollbar_UsesAuraOverlayAnimator(&scrollbar) {
                        debug_assert!(!client.Scrollbar_has_find_in_page_tickmarks(&scrollbar));
                    }
                    let has_tickmarks = client.Scrollbar_has_find_in_page_tickmarks(&scrollbar);
                    controller.UpdateTickmarksVisibility(client, has_tickmarks);
                }
            });
    }
    // Source: cc/trees/layer_tree_impl.cc:1148-1152.
    pub fn RequestShowScrollbars(&mut self, id: ElementId, context: &LayerTreeContext<'_, '_, '_>) {
        RequestShowScrollbarsCore(
            self.id,
            id,
            context.host,
            &mut self.show_scrollbar_requests_,
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:1154-1163.
    pub fn HandleScrollbarShowRequests(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        // The source set stays resident during synchronous callbacks. Copy only
        // the current native ElementId, then reborrow the next live set entry.
        let mut previous = None;
        loop {
            let id = match previous {
                None => self.show_scrollbar_requests_.iter().next().copied(),
                Some(previous) => self
                    .show_scrollbar_requests_
                    .range((
                        std::ops::Bound::Excluded(previous),
                        std::ops::Bound::Unbounded,
                    ))
                    .next()
                    .copied(),
            };
            let Some(id) = id else {
                break;
            };
            previous = Some(id);
            context
                .host
                .WithScrollbarAnimationController(self, id, &mut |controller, client| {
                    if let Some(controller) = controller {
                        controller.DidRequestShow(client);
                    }
                });
        }
        self.show_scrollbar_requests_.clear();
    }
    // Source: cc/trees/layer_tree_impl.cc:1165-1183.
    pub fn MoveChangeTrackingToLayers(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.property_trees_.UpdateChangeTracking();
        self.ForEachLayerWithContext(false, context, |layer, layer_context| {
            if layer.LayerPropertyChanged(layer_context.PropertyTrees()) {
                if layer.LayerPropertyChangedFromPropertyTrees(layer_context.PropertyTrees()) {
                    layer.NoteLayerPropertyChangedFromPropertyTrees(layer_context);
                }
            }
        });
        for id in kContentsRootPropertyNodeId..self.property_trees_.effect_tree().size() as i32 {
            // Source cc1176–1181: finish the same surface's tree query before
            // uniquely borrowing its mutable flag; no tree/layer copy is made.
            if self
                .property_trees_
                .effect_tree()
                .GetRenderSurface(id)
                .is_some_and(|surface| surface.AncestorPropertyChangedForPropertyTrees(&self.property_trees_))
            {
                self.property_trees_
                    .effect_tree_mutable()
                    .GetRenderSurfaceMutable(id)
                    .expect("source existing surface")
                    .NoteAncestorPropertyChanged();
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1185-1189.
    pub fn ForceRecalculateRasterScales(&mut self) {
        let _ = self.layer_list_.ForEachPictureLayer(&mut |layer| {
            layer.ResetRasterScale();
            std::ops::ControlFlow::Continue(())
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:1191-1197.
    pub fn IsElementInPropertyTree(&self, id: ElementId) -> bool {
        self.property_trees_.HasElement(id)
    }
    fn GetElementTypeForAnimation(&self, context: &LayerTreeContext<'_, '_, '_>) -> ElementListType {
        if self.IsActiveTree(context) {
            ElementListType::ACTIVE
        } else {
            ElementListType::PENDING
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1199-1208.
    pub fn ValidateEffectTreeMapping(
        &self,
        id: ElementId,
        mutation: PropertyMutation,
        context: &LayerTreeContext<'_, '_, '_>,
    ) {
        let count = usize::from(
            self.property_trees_
                .effect_tree()
                .element_id_to_node_index()
                .contains_key(&id),
        );
        if count != 1 {
            context.host.MissingPropertyNodeForElementId(mutation);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1210-1235.
    pub fn RequestCommitForPropertyMutationIfNeeded(
        &self,
        mutation: PropertyMutation,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if !self.IsPendingTree(context) && !self.IsRecycleTree(context) {
            return;
        }
        let needs_commit = match mutation {
            PropertyMutation::kTransform => {
                self.property_change_forces_commit_criteria_
                    != PropertyChangeForcesCommitCriteria::kNone
            }
            PropertyMutation::kOpacity
            | PropertyMutation::kFilter
            | PropertyMutation::kBackdropFilter => {
                self.property_change_forces_commit_criteria_
                    == PropertyChangeForcesCommitCriteria::kAny
            }
        };
        if needs_commit {
            context.host.SetNeedsCommit();
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1237-1245.
    pub fn SetTransformMutated(
        &mut self,
        id: ElementId,
        transform: &layerize_commit::transform::Transform,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        let mut trace = browser_tracing::span(
            "compositor.animation",
            "Compositor.Animation.ApplyTransform",
        );
        if browser_tracing::enabled() {
            trace.set("element_id", id.GetInternalValue() as f64);
            if let Some(node) = self
                .property_trees_
                .transform_tree()
                .FindNodeFromElementId(id)
            {
                let node_id = node.id;
                let tree = self.property_trees_.transform_tree();
                trace.set("property_node", node_id as f64);
                if let Some(layer) = self.layer_list_.iter().find(|layer| {
                    let mut current = layer.transform_tree_index();
                    while current != kInvalidPropertyNodeId {
                        if current == node_id {
                            return true;
                        }
                        current = tree.Node(current).parent_id;
                    }
                    false
                }) {
                    let visible = layer.visible_layer_rect();
                    trace.set("first_layer_id", layer.id() as f64);
                    trace.set(
                        "first_layer_draws_content",
                        layer.draws_content() as u8 as f64,
                    );
                    trace.set(
                        "first_layer_effect_drawn",
                        self.property_trees_
                            .effect_tree()
                            .Node(layer.effect_tree_index())
                            .is_drawn as u8 as f64,
                    );
                    trace.set(
                        "first_layer_checks_backface",
                        layer.should_check_backface_visibility() as u8 as f64,
                    );
                    trace.set(
                        "first_layer_visible_pixels",
                        visible.width().max(0) as f64 * visible.height().max(0) as f64,
                    );
                    trace.set(
                        "first_layer_contributes",
                        layer.contributes_to_drawn_render_surface() as u8 as f64,
                    );
                }
            }
        }
        self.ValidateEffectTreeMapping(id, PropertyMutation::kTransform, context);
        let (tree, mut mutation) = self.property_trees_.transform_tree_with_context();
        let changed = tree.OnTransformAnimated(id, transform, &mut mutation);
        trace.set("changed", changed as u8 as f64);
        if changed {
            self.set_needs_update_draw_properties();
            self.RequestCommitForPropertyMutationIfNeeded(PropertyMutation::kTransform, context);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1247-1275.
    pub fn SetOpacityMutated(
        &mut self,
        id: ElementId,
        opacity: f32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        let mut trace =
            browser_tracing::span("compositor.animation", "Compositor.Animation.ApplyOpacity");
        if browser_tracing::enabled() {
            let effect_elements = self
                .property_trees_
                .effect_tree()
                .element_id_to_node_index();
            trace.set("element_id", id.GetInternalValue() as f64);
            trace.set(
                "effect_mapped",
                self.property_trees_
                    .effect_tree()
                    .FindNodeFromElementId(id)
                    .is_some() as u8 as f64,
            );
            trace.set("effect_element_count", effect_elements.len() as f64);
            if let Some(node) = self.property_trees_.effect_tree().FindNodeFromElementId(id) {
                let node_id = node.id;
                let tree = self.property_trees_.effect_tree();
                let affected_layers = self
                    .layer_list_
                    .iter()
                    .filter(|layer| {
                        let mut current = layer.effect_tree_index();
                        while current != kInvalidPropertyNodeId {
                            if current == node_id {
                                return true;
                            }
                            current = tree.Node(current).parent_id;
                        }
                        false
                    })
                    .count();
                trace.set("property_node", node_id as f64);
                trace.set("affected_layers", affected_layers as f64);
                if let Some(layer) = self.layer_list_.iter().find(|layer| {
                    let mut current = layer.effect_tree_index();
                    while current != kInvalidPropertyNodeId {
                        if current == node_id {
                            return true;
                        }
                        current = tree.Node(current).parent_id;
                    }
                    false
                }) {
                    let bounds = layer.bounds(&self.property_trees_);
                    let visible = layer.visible_layer_rect();
                    trace.set("first_layer_id", layer.id() as f64);
                    trace.set(
                        "first_layer_bounds_pixels",
                        bounds.width().max(0) as f64 * bounds.height().max(0) as f64,
                    );
                    trace.set(
                        "first_layer_visible_pixels",
                        visible.width().max(0) as f64 * visible.height().max(0) as f64,
                    );
                }
            }
        }
        self.ValidateEffectTreeMapping(id, PropertyMutation::kOpacity, context);
        let (tree, state) = self.property_trees_.effect_tree_with_state();
        let changed = tree.OnOpacityAnimated(id, opacity, state);
        trace.set("changed", changed as u8 as f64);
        if changed {
            self.set_needs_update_draw_properties();
            self.RequestCommitForPropertyMutationIfNeeded(PropertyMutation::kOpacity, context);
        }
    }
    pub fn SetFilterMutated(
        &mut self,
        id: ElementId,
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.ValidateEffectTreeMapping(id, PropertyMutation::kFilter, context);
        let (tree, state) = self.property_trees_.effect_tree_with_state();
        if tree.OnFilterAnimated(id, filters, state) {
            self.set_needs_update_draw_properties();
            self.RequestCommitForPropertyMutationIfNeeded(PropertyMutation::kFilter, context);
        }
    }
    pub fn SetBackdropFilterMutated(
        &mut self,
        id: ElementId,
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.ValidateEffectTreeMapping(id, PropertyMutation::kBackdropFilter, context);
        let (tree, state) = self.property_trees_.effect_tree_with_state();
        if tree.OnBackdropFilterAnimated(id, filters, state) {
            self.set_needs_update_draw_properties();
            self.RequestCommitForPropertyMutationIfNeeded(
                PropertyMutation::kBackdropFilter,
                context,
            );
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1277-1302.
    pub fn AddPresentationCallbacks(&mut self, mut callbacks: Vec<layerize_commit::presentation_time_callback::PresentationCallback>) {
        self.presentation_callbacks_.append(&mut callbacks);
    }
    pub fn TakePresentationCallbacks(&mut self) -> Vec<layerize_commit::presentation_time_callback::PresentationCallback> {
        std::mem::take(&mut self.presentation_callbacks_)
    }
    pub fn AddSuccessfulPresentationCallbacks(
        &mut self,
        mut callbacks: Vec<layerize_commit::presentation_time_callback::SuccessfulPresentationCallback>,
    ) {
        self.successful_presentation_callbacks_
            .append(&mut callbacks);
    }
    pub fn TakeSuccessfulPresentationCallbacks(
        &mut self,
    ) -> Vec<layerize_commit::presentation_time_callback::SuccessfulPresentationCallback> {
        std::mem::take(&mut self.successful_presentation_callbacks_)
    }
    // Source: cc/trees/layer_tree_impl.cc:1304-1314.
    pub fn InnerViewportScrollLayerForTesting(&self) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.InnerViewportScrollNode()
            .and_then(|node| self.LayerByElementId(node.element_id))
    }
    pub fn OuterViewportScrollLayerForTesting(&self) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.OuterViewportScrollNode()
            .and_then(|node| self.LayerByElementId(node.element_id))
    }
    // Source: cc/trees/layer_tree_impl.cc:1316-1340.
    pub fn CurrentlyScrollingNode(&self) -> Option<&ScrollNode> {
        self.property_trees_.scroll_tree().CurrentlyScrollingNode()
    }
    pub fn CurrentlyScrollingNodeMutable(
        &mut self,
        context: &LayerTreeContext<'_, '_, '_>,
    ) -> Option<&mut ScrollNode> {
        debug_assert!(self.IsActiveTree(context));
        self.property_trees_
            .scroll_tree_mutable()
            .CurrentlyScrollingNodeMutable()
    }
    pub fn SetCurrentlyScrollingNodeById(
        &mut self,
        node: Option<i32>,
        _context: &LayerTreeContext<'_, '_, '_>,
    ) {
        let tree = self.property_trees_.scroll_tree_mutable();
        let old = tree
            .CurrentlyScrollingNode()
            .map_or(ElementId::default(), |node| node.element_id);
        let new = node.map_or(ElementId::default(), |id| tree.Node(id).element_id);
        if old == new {
            return;
        }
        tree.set_currently_scrolling_node(node.unwrap_or(kInvalidPropertyNodeId));
    }
    pub fn ClearCurrentlyScrollingNode(&mut self, context: &LayerTreeContext<'_, '_, '_>) {
        self.SetCurrentlyScrollingNodeById(None, context);
    }
    // Source: cc/trees/layer_tree_impl.cc:1342-1354.
    fn ClampPageScaleFactorToLimits(&self, scale: f32) -> f32 {
        if !self.page_scale_factor_limits_set_ {
            return scale;
        }
        if scale < self.min_page_scale_factor_ {
            return self.min_page_scale_factor_;
        }
        if scale > self.max_page_scale_factor_ {
            return self.max_page_scale_factor_;
        }
        scale
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:1356-1376.
    pub fn UpdatePropertyTreeAnimationFromMainThread(
        &mut self,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if self.layer_list_.is_empty() {
            return;
        }
        debug_assert!(self.IsSyncTree(context));
        // Copy only the source loop's current {ElementId,index} pair. The map remains
        // resident, and each subsequent entry is looked up after the preceding call.
        let mut previous = None;
        loop {
            let entry = match previous {
                None => self
                    .property_trees_
                    .transform_tree()
                    .element_id_to_node_index()
                    .iter()
                    .next()
                    .map(|(id, index)| (*id, *index)),
                Some(previous) => self
                    .property_trees_
                    .transform_tree()
                    .element_id_to_node_index()
                    .range((
                        std::ops::Bound::Excluded(previous),
                        std::ops::Bound::Unbounded,
                    ))
                    .next()
                    .map(|(id, index)| (*id, *index)),
            };
            let Some((id, index)) = entry else {
                break;
            };
            self.UpdateTransformAnimation(id, index, context);
            previous = Some(id);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1378-1422.
    fn UpdateTransformAnimation(
        &mut self,
        id: ElementId,
        index: i32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        use super::target_property::Type::{ROTATE, SCALE, TRANSFORM, TRANSLATE};
        #[cfg(debug_assertions)]
        let mut property_count = 0u32;
        for property in [TRANSFORM, SCALE, ROTATE, TRANSLATE] {
            if context
                .host
                .mutator_host()
                .HasAnyAnimationTargetingProperty(id, property)
            {
                #[cfg(debug_assertions)]
                {
                    property_count += 1;
                }
                if index != kInvalidPropertyNodeId {
                    let list = self.GetElementTypeForAnimation(context);
                    let potential = context
                        .host
                        .mutator_host()
                        .HasPotentiallyRunningAnimationForProperty(id, list, property);
                    let node = self
                        .property_trees_
                        .transform_tree_mutable()
                        .MutableNode(index);
                    if node.has_potential_animation != potential {
                        node.has_potential_animation = potential;
                        node.maximum_animation_scale =
                            context.host.mutator_host().MaximumScale(id, list);
                        let (tree, mut mutation) =
                            self.property_trees_.transform_tree_with_context();
                        tree.set_needs_update(true, &mut mutation);
                        self.set_needs_update_draw_properties();
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        debug_assert!(property_count <= 1);
    }
    // Source: cc/trees/layer_tree_impl.cc:1424-1431. Its source caller
    // (cc:1637) calls this host-borrowing entry.
    pub fn UpdatePageScaleNodeWithHost<H: mutation::LayerTreeScaleHost + ?Sized>(
        &mut self,
        host: &H,
    ) {
        if self.PageScaleTransformNode().is_none() {
            debug_assert!(
                self.layer_list_.is_empty()
                    || self.current_page_scale_factor_for_tree(host.IsActiveTree(self.id)) == 1.0
            );
            return;
        }
        let factor = self.current_page_scale_factor_for_tree(host.IsActiveTree(self.id));
        crate::cc::trees::draw_property_utils::UpdatePageScaleFactor(
            &mut self.property_trees_,
            Some(self.viewport_property_ids_.page_scale_transform),
            factor,
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:1433-1450.
    pub fn SetPageScaleOnActiveTree(&mut self, scale: f32, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.SetPageScaleOnActiveTreeWithHost(scale, context.host)
    }
    // Borrow-only capability entry; the source body is shared with the context entry.
    // Source: cc/trees/layer_tree_impl.cc:1433-1450.
    pub fn SetPageScaleOnActiveTreeWithHost<H: mutation::LayerTreeScaleHost + ?Sized>(
        &mut self,
        scale: f32,
        host: &mut H,
    ) {
        debug_assert!(host.IsActiveTree(self.id));
        debug_assert!(self.lifecycle_.AllowsPropertyTreeAccess());
        let clamped = self.ClampPageScaleFactorToLimits(scale);
        if !host.settings().is_for_scalable_page() && clamped != 1.0 {
            host.ReportUnexpectedOopifPageScaleOnce(clamped);
        }
        let changed = self.page_scale_factor_.borrow_mut().SetCurrent(clamped);
        if changed {
            self.DidUpdatePageScaleWithHost(host);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1452-1458.
    pub fn PushPageScaleFromMainThread(
        &mut self,
        scale: f32,
        min: f32,
        max: f32,
        limits_set: bool,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.PushPageScaleFactorAndLimits(Some(scale), min, max, limits_set, context);
    }
    // Source: cc/trees/layer_tree_impl.cc:1460-1472.
    pub fn SetPageScaleFactorAndLimitsForDisplayTree(
        &mut self,
        scale: f32,
        min: f32,
        max: f32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(context.host.settings().trees_in_viz_in_viz_process());
        let mut changed = self.page_scale_factor_.borrow_mut().SetCurrent(scale);
        changed |= self.SetPageScaleFactorLimits(min, max, true);
        if changed {
            self.DidUpdatePageScale(context);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1474-1496.
    fn PushPageScaleFactorAndLimits(
        &mut self,
        scale: Option<f32>,
        min: f32,
        max: f32,
        limits_set: bool,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(scale.is_some() || self.IsActiveTree(context));
        let mut changed = false;
        changed |= self.SetPageScaleFactorLimits(min, max, limits_set);
        if let Some(scale) = scale {
            debug_assert!(!self.IsActiveTree(context) || !context.host.HasPendingTree());
            changed |= self
                .page_scale_factor_
                .borrow_mut()
                .PushMainToPending(scale);
        }
        if self.IsActiveTree(context) {
            changed |= self.page_scale_factor_.borrow_mut().PushPendingToActive();
        }
        if changed {
            self.DidUpdatePageScale(context);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1498-1519.
    pub fn SetBrowserControlsParams(
        &mut self,
        params: &BrowserControlsParams,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if self.browser_controls_params_ == *params {
            return;
        }
        self.browser_controls_params_ = *params;
        self.UpdateViewportContainerSizes(context);
        if self.IsActiveTree(context) {
            let can_animate = !context.host.settings().trees_in_viz_in_viz_process()
                || context.host.TreeAnimationsInVizInVizProcess();
            context.host.OnBrowserControlsParamsChanged(
                self,
                params.animate_browser_controls_height_changes && can_animate,
            );
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1521-1524.
    pub fn set_overscroll_behavior(&mut self, behavior: &OverscrollBehavior) {
        self.overscroll_behavior_ = *behavior;
    }
    // Source: cc/trees/layer_tree_impl.cc:1526-1537.
    fn ClampTopControlsShownRatio(&mut self, context: &LayerTreeContext<'_, '_, '_>) -> bool {
        let id = self.id;
        self.ClampTopControlsShownRatioWithRange(|| {
            if context.host.IsActiveTree(id) {
                context.host.TopControlsShownRatioRange()
            } else {
                (0., 1.)
            }
        })
    }
    // Source: cc/trees/layer_tree_impl.cc:1526-1537.
    fn ClampTopControlsShownRatioWithRange(
        &mut self,
        get_range: impl FnOnce() -> (f32, f32),
    ) -> bool {
        let ratio = self.top_controls_shown_ratio_.borrow().Current(true);
        let range = get_range();
        self.top_controls_shown_ratio_
            .borrow_mut()
            .SetCurrent(ratio.clamp(range.0, range.1))
    }
    // Source: cc/trees/layer_tree_impl.cc:1539-1550.
    fn ClampBottomControlsShownRatio(&mut self, context: &LayerTreeContext<'_, '_, '_>) -> bool {
        let id = self.id;
        self.ClampBottomControlsShownRatioWithRange(|| {
            if context.host.IsActiveTree(id) {
                context.host.BottomControlsShownRatioRange()
            } else {
                (0., 1.)
            }
        })
    }
    // Source: cc/trees/layer_tree_impl.cc:1539-1550.
    fn ClampBottomControlsShownRatioWithRange(
        &mut self,
        get_range: impl FnOnce() -> (f32, f32),
    ) -> bool {
        let ratio = self.bottom_controls_shown_ratio_.borrow().Current(true);
        let range = get_range();
        self.bottom_controls_shown_ratio_
            .borrow_mut()
            .SetCurrent(ratio.clamp(range.0, range.1))
    }
    // Source: cc/trees/layer_tree_impl.cc:1552-1561.
    pub fn SetCurrentBrowserControlsShownRatio(
        &mut self,
        top: f32,
        bottom: f32,
        context: &LayerTreeContext<'_, '_, '_>,
    ) -> bool {
        let active = self.IsActiveTree(context);
        self.SetCurrentBrowserControlsShownRatioWithRanges(
            top,
            bottom,
            || {
                if active {
                    context.host.TopControlsShownRatioRange()
                } else {
                    (0., 1.)
                }
            },
            || {
                if active {
                    context.host.BottomControlsShownRatioRange()
                } else {
                    (0., 1.)
                }
            },
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:1526-1561.
    // Rust borrow split: manager ranges are queried at their source sequence
    // points after each SetCurrent, without retaining/copying manager state.
    pub fn SetCurrentBrowserControlsShownRatioWithRanges(
        &mut self,
        top: f32,
        bottom: f32,
        top_range: impl FnOnce() -> (f32, f32),
        bottom_range: impl FnOnce() -> (f32, f32),
    ) -> bool {
        let mut changed = self.top_controls_shown_ratio_.borrow_mut().SetCurrent(top);
        changed |= self.ClampTopControlsShownRatioWithRange(top_range);
        changed |= self
            .bottom_controls_shown_ratio_
            .borrow_mut()
            .SetCurrent(bottom);
        changed |= self.ClampBottomControlsShownRatioWithRange(bottom_range);
        changed
    }
    // Source: cc/trees/layer_tree_impl.cc:1563-1567.
    pub fn PushBrowserControlsFromMainThread(
        &mut self,
        top: f32,
        bottom: f32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.PushBrowserControls(Some(top), Some(bottom), context);
    }
    // Source: cc/trees/layer_tree_impl.cc:1569-1593.
    fn PushBrowserControls(
        &mut self,
        top: Option<f32>,
        bottom: Option<f32>,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(top.is_some() || bottom.is_some() || self.IsActiveTree(context));
        debug_assert!(top.is_none() || bottom.is_some());
        debug_assert!(top.is_some() || self.IsActiveTree(context));
        if let Some(top) = top {
            debug_assert!(!self.IsActiveTree(context) || !context.host.HasPendingTree());
            self.top_controls_shown_ratio_
                .borrow_mut()
                .PushMainToPending(top);
            self.bottom_controls_shown_ratio_
                .borrow_mut()
                .PushMainToPending(bottom.unwrap());
            if !self.IsActiveTree(context) {
                self.UpdateViewportContainerSizes(context);
            }
        }
        if self.IsActiveTree(context) {
            let mut changed = self
                .top_controls_shown_ratio_
                .borrow_mut()
                .PushPendingToActive();
            changed |= self.ClampTopControlsShownRatio(context);
            changed |= self
                .bottom_controls_shown_ratio_
                .borrow_mut()
                .PushPendingToActive();
            changed |= self.ClampBottomControlsShownRatio(context);
            if changed {
                context.host.DidChangeBrowserControlsPosition(self);
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1595-1612.
    fn SetPageScaleFactorLimits(&mut self, min: f32, max: f32, limits_set: bool) -> bool {
        debug_assert!(min > 0.0);
        debug_assert!(max >= min);
        if self.page_scale_factor_limits_set_ == limits_set
            && min == self.min_page_scale_factor_
            && max == self.max_page_scale_factor_
        {
            return false;
        }
        self.page_scale_factor_limits_set_ = limits_set;
        self.min_page_scale_factor_ = min;
        self.max_page_scale_factor_ = max;
        true
    }
    // Source: cc/trees/layer_tree_impl.cc:1614-1643.
    fn DidUpdatePageScale(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.DidUpdatePageScaleWithHost(context.host)
    }
    // Borrow-only capability entry; the source body is shared with the context entry.
    // Source: cc/trees/layer_tree_impl.cc:1614-1643.
    pub fn DidUpdatePageScaleWithHost<H: mutation::LayerTreeScaleHost + ?Sized>(
        &mut self,
        host: &mut H,
    ) {
        if host.IsActiveTree(self.id) {
            let clamped = self.ClampPageScaleFactorToLimits(
                self.current_page_scale_factor_for_tree(host.IsActiveTree(self.id)),
            );
            self.page_scale_factor_.borrow_mut().SetCurrent(clamped);
            if host.HasPendingTree() {
                host.PendingTreeDidUpdatePageScale();
            }
            if host.HasRecycleTree() {
                host.RecycleTreeDidUpdatePageScale();
            }
            if host.settings().scrollbar_flash_once_after_scroll_update()
                || host.settings().scrollbar_flash_after_any_scroll_update()
            {
                host.OnPageScaleUpdated(self);
            } else if let Some(id) = host
                .OuterViewportScrollNode(self)
                .map(|node| node.element_id)
            {
                host.WithScrollbarAnimationController(self, id, &mut |controller, client| {
                    if let Some(controller) = controller {
                        controller.DidScrollUpdate(client);
                    }
                });
            }
        }
        debug_assert!(self.lifecycle_.AllowsPropertyTreeAccess());
        self.UpdatePageScaleNodeWithHost(host);
        self.set_needs_update_draw_properties();
        self.UpdateViewportScrollbarGeometriesWithHost(host);
    }
    // Source: cc/trees/layer_tree_impl.cc:1645-1653.
    pub fn SetDeviceScaleFactor(&mut self, factor: f32, context: &mut LayerTreeContext<'_, '_, '_>) {
        if factor == self.device_scale_factor_ {
            return;
        }
        self.device_scale_factor_ = factor;
        self.set_needs_update_draw_properties();
        if self.IsActiveTree(context) {
            context
                .host
                .SetViewportDamage(self.GetDeviceViewport(context));
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1655-1679.
    pub fn SetLocalSurfaceIdFromParent(&mut self, id: &compositor_values::surface_id::LocalSurfaceId) {
        self.local_surface_id_from_parent_ = id.clone();
    }
    pub fn RequestNewLocalSurfaceId(&mut self) {
        self.new_local_surface_id_request_ = true;
    }
    pub fn TakeNewLocalSurfaceIdRequest(&mut self) -> bool {
        let request = self.new_local_surface_id_request_;
        self.new_local_surface_id_request_ = false;
        request
    }
    pub fn SetScreenshotDestinationToken(&mut self, token: UnguessableToken) {
        self.screenshot_destination_ = token;
    }
    pub fn TakeScreenshotDestinationToken(&mut self) -> UnguessableToken {
        std::mem::take(&mut self.screenshot_destination_)
    }
    // Source: cc/trees/layer_tree_impl.cc:1681-1695.
    pub fn SetDeviceViewportRect(&mut self, rect: &Rect, context: &mut LayerTreeContext<'_, '_, '_>) {
        if *rect == self.device_viewport_rect_ {
            return;
        }
        self.device_viewport_rect_ = *rect;
        self.device_viewport_rect_changed_ = true;
        self.set_needs_update_draw_properties();
        if !self.IsActiveTree(context) {
            return;
        }
        self.UpdateViewportContainerSizes(context);
        context.host.OnCanDrawStateChangedForTree(self);
        context
            .host
            .SetViewportDamage(self.GetDeviceViewport(context));
    }
    // Source: cc/trees/layer_tree_impl.cc:1697-1725.
    pub fn GetDeviceViewport(&self, context: &LayerTreeContext<'_, '_, '_>) -> Rect {
        self.GetDeviceViewportWithExternal(context.host.external_viewport())
    }
    // Source: cc/trees/layer_tree_impl.cc:1697-1702.
    // Rust borrow split: only the current external rect is required here.
    pub fn GetDeviceViewportWithExternal(&self, external: Rect) -> Rect {
        Self::GetDeviceViewportForRects(self.device_viewport_rect_, external)
    }
    pub fn SetMaxSafeAreaInsetBottom(&mut self, value: f32) {
        self.max_safe_area_inset_bottom_ = value;
    }
    pub fn SetDisplayColorSpaces(&mut self, value: &compositor_values::display_color_spaces::RasterDisplayColorSpaces) {
        if self.display_color_spaces_ == *value {
            return;
        }
        self.display_color_spaces_ = value.clone();
    }
    pub fn SetExternalPageScaleFactor(
        &mut self,
        factor: f32,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if self.external_page_scale_factor_ == factor {
            return;
        }
        self.external_page_scale_factor_ = factor;
        self.DidUpdatePageScale(context);
    }
    // Source: cc/trees/layer_tree_impl.cc:1727-1733.
    pub fn page_scale_factor(&self) -> Ref<'_, SyncedScale> {
        self.page_scale_factor_.borrow()
    }
    pub fn page_scale_factor_mut(&mut self) -> RefMut<'_, SyncedScale> {
        self.page_scale_factor_.borrow_mut()
    }
    // Source: cc/trees/layer_tree_impl.cc:1735-1743.
    pub fn ScrollableViewportSize(&self, context: &LayerTreeContext<'_, '_, '_>) -> SizeF {
        if self.InnerViewportScrollNode().is_none() {
            return SizeF::default();
        }
        let (scroll, _, state) = self.property_trees_.scroll_tree_read_context();
        let bounds = scroll.container_bounds(self.viewport_property_ids_.inner_scroll, state);
        let scale = self.page_scale_factor_for_scroll(context);
        SizeF::new(
            bounds.width() as f32 / scale,
            bounds.height() as f32 / scale,
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:1745-1755.
    pub fn RootScrollLayerDeviceViewportBounds(&self) -> Rect {
        let Some(node) = self.OuterViewportScrollNode() else {
            debug_assert!(self.InnerViewportScrollNode().is_none());
            return Rect::default();
        };
        crate::cc::base::math_util::MathUtil::MapEnclosingClippedRect(
            self.property_trees_
                .transform_tree()
                .ToScreen(node.transform_id),
            Rect::FromXYWH(0, 0, node.bounds.width(), node.bounds.height()),
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:1757-1774.
    pub fn ApplySentScrollAndScaleDeltasFromAbortedCommit(
        &mut self,
        next_bmf: bool,
        applied: bool,
        context: &LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(self.IsActiveTree(context));
        self.page_scale_factor_
            .borrow_mut()
            .AbortCommit(next_bmf, applied);
        self.top_controls_shown_ratio_
            .borrow_mut()
            .AbortCommit(next_bmf, applied);
        self.bottom_controls_shown_ratio_
            .borrow_mut()
            .AbortCommit(next_bmf, applied);
        if self.layer_list_.is_empty() {
            return;
        }
        let (scroll, _, state) = self.property_trees_.scroll_tree_read_context();
        scroll.ApplySentScrollDeltasFromAbortedCommit(next_bmf, applied, state);
    }
    // Source: cc/trees/layer_tree_impl.cc:1776-1787.
    pub fn SetViewportPropertyIds(&mut self, ids: &ViewportPropertyIds) {
        self.viewport_property_ids_ = *ids;
        debug_assert!(
            ids.inner_scroll != kInvalidPropertyNodeId
                || (ids.outer_scroll == kInvalidPropertyNodeId
                    && ids.outer_clip == kInvalidPropertyNodeId)
        );
        if let Some(element) = self.InnerViewportScrollNode().map(|node| node.element_id) {
            if let Some(layer) = self
                .layer_list_
                .iter_mut()
                .rev()
                .find(|layer| layer.element_id() == element)
            {
                layer.set_is_inner_viewport_scroll_layer();
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:1789-1832; cc/trees/layer_tree_impl.h:343-378.
    pub fn OverscrollElasticityTransformNode(&self) -> Option<&TransformNode<layerize_commit::transform::Transform>> {
        let id = self.viewport_property_ids_.overscroll_elasticity_transform;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.transform_tree().Node(id))
        }
    }
    pub fn PageScaleTransformNode(&self) -> Option<&TransformNode<layerize_commit::transform::Transform>> {
        let id = self.viewport_property_ids_.page_scale_transform;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.transform_tree().Node(id))
        }
    }
    pub fn InnerViewportScrollNode(&self) -> Option<&ScrollNode> {
        let id = self.viewport_property_ids_.inner_scroll;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.scroll_tree().Node(id))
        }
    }
    pub fn OuterViewportClipNode(&self) -> Option<&ClipNode> {
        let id = self.viewport_property_ids_.outer_clip;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.clip_tree().Node(id))
        }
    }
    pub fn OuterViewportScrollNode(&self) -> Option<&ScrollNode> {
        let id = self.viewport_property_ids_.outer_scroll;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.scroll_tree().Node(id))
        }
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:1835-1840.
    pub fn SetElementIdsForTesting(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        self.ForEachLayerWithContext(false, context, |layer, layer_context| {
            if layer.element_id() == ElementId::default() {
                layer.SetElementId(
                    ElementId::new((i32::MAX - layer.id()) as u64),
                    layer_context,
                );
            }
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:1842-1958.
    pub fn UpdateDrawProperties(
        &mut self,
        update_tiles: bool,
        update_images: bool,
        output_updates: Option<&mut Vec<i32>>,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) -> bool {
        self.UpdateDrawPropertiesWithHost(
            update_tiles,
            update_images,
            output_updates,
            &mut draw_host::LayerTreeDrawHostRef(context.host),
        )
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn UpdateDrawPropertiesWithHost(
        &mut self,
        update_tiles: bool,
        update_images: bool,
        output_updates: Option<&mut Vec<i32>>,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> bool {
        // Source: cc/trees/layer_tree_impl.cc:1842-1960.
        let mut trace = browser_tracing::span(
            "compositor.draw",
            "Compositor.Draw.UpdateTreeDrawProperties",
        );
        if !self.needs_update_draw_properties_ {
            trace.set("skipped_clean_tree", 1.0);
            return true;
        }
        self.needs_update_draw_properties_ = false;
        self.needs_update_tiles_ = false;
        if !host.HasLayerTreeFrameSink() {
            trace.set("missing_frame_sink", 1.0);
            return false;
        }
        self.render_surface_list_.clear();
        if self.layer_list_.is_empty() {
            trace.set("empty_layer_tree", 1.0);
            return true;
        }
        {
            let tokens = self.GetCaptureViewTransitionTokensWithHost(host);
            let mut draw = crate::runtime::layer_factory::MakeDrawContext(
                LayerTreeDrawState {
                    layers: &mut self.layer_list_,
                    viewport: &self.viewport_property_ids_,
                    page_scale: &self.page_scale_factor_,
                    device_scale: &self.device_scale_factor_,
                    external_scale: &self.external_page_scale_factor_,
                    device_viewport: &self.device_viewport_rect_,
                    capture_tokens: &tokens,
                    tree_id: self.id,
                    view_transition_requests: &self.view_transition_requests_,
                },
                host,
            );
            crate::cc::trees::draw_property_utils::CalculateDrawProperties(
                &mut draw,
                &mut self.property_trees_,
                &mut self.render_surface_list_,
                output_updates,
            );
        }
        ComputeOcclusion(self, host.settings().minimum_occlusion_tracking_size());
        // Resourceless draw do not need tiles and should not affect existing
        // tile priorities.
        let tile_update_requested = !host.IsResourcelessSoftwareDraw();
        let mut tile_priorities_modified = false;
        if tile_update_requested {
            self.needs_update_tiles_ = true;
            let mut tile_priorities_may_be_updated = true;
            if update_tiles {
                tile_priorities_may_be_updated = self.UpdateTilesWithHost(host);
            }
            if tile_priorities_may_be_updated {
                host.DidModifyTilePriorities(!update_tiles);
                tile_priorities_modified = true;
            }
        }
        let image_state_updated = update_images && host.HasImageAnimationController();
        if image_state_updated {
            assert!(!host.settings().trees_in_viz_in_viz_process());
            host.UpdateImageAnimationStateFromDrivers(self);
        }
        self.device_viewport_rect_changed_ = false;
        debug_assert!(
            !self.needs_update_draw_properties_,
            "CalcDrawProperties should not set_needs_update_draw_properties()"
        );
        trace.set("tile_update_requested", tile_update_requested as u8 as f64);
        trace.set(
            "tile_priorities_modified",
            tile_priorities_modified as u8 as f64,
        );
        trace.set("image_state_updated", image_state_updated as u8 as f64);
        true
    }
    // Source: cc/trees/layer_tree_impl.cc:1960-1985.
    pub fn UpdateTiles(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) -> bool {
        self.UpdateTilesWithHost(&mut draw_host::LayerTreeDrawHostRef(context.host))
    }
    // Same source body; the host factory only splits resident fields/services.
    pub fn UpdateTilesWithHost(&mut self, host: &mut dyn draw_host::LayerTreeDrawHost) -> bool {
        compositor_tile::picture_layer_update::UpdatePictureLayerTiles(
            &mut TilePictureLayerUpdateWork { tree: self, host },
        )
        .changed
    }
    // Source: cc/trees/layer_tree_impl.cc:1987-2006.
    pub fn GetRenderSurfaceList(&self) -> &Vec<i32> {
        debug_assert!(!self.needs_update_draw_properties_);
        &self.render_surface_list_
    }
    pub fn GetRenderSurface(&self, id: i32) -> Option<&crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        self.property_trees_.effect_tree().GetRenderSurface(id)
    }
    pub fn GetRenderSurfaceMutable(&mut self, id: i32) -> Option<&mut crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        self.property_trees_
            .effect_tree_mutable()
            .GetRenderSurfaceMutable(id)
    }
    pub fn UnoccludedScreenSpaceRegion(&self) -> &Region {
        debug_assert!(!self.needs_update_draw_properties_);
        &self.unoccluded_screen_space_region_
    }
    // Source: cc/trees/layer_tree_impl.cc:2008-2018.
    pub fn ScrollableSize(&self) -> SizeF {
        let Some(node) = self.OuterViewportScrollNode() else {
            debug_assert!(self.InnerViewportScrollNode().is_none());
            return SizeF::default();
        };
        let (scroll, _, state) = self.property_trees_.scroll_tree_read_context();
        let size = scroll.scroll_bounds(node.id, state);
        let bounds = scroll.container_bounds(node.id, state);
        SizeF::new(
            size.width().max(bounds.width() as f32),
            size.height().max(bounds.height() as f32),
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:2020-2033.
    pub fn LayerById(&self, id: i32) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.layer_list_.LayerById(id)
    }
    pub fn LayerByElementId(&self, id: ElementId) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.layer_list_
            .iter()
            .rev()
            .find(|layer| layer.element_id() == id)
    }
    // Source: cc/trees/layer_tree_impl.cc:2035-2071.
    pub fn SetSurfaceRanges(&mut self, ranges: BTreeSet<compositor_values::surface_id::SurfaceRange>) {
        debug_assert!(self.surface_layer_ranges_.is_empty());
        self.surface_layer_ranges_ = ranges;
        self.needs_surface_ranges_sync_ = true;
    }
    pub fn SurfaceRanges(&self) -> &BTreeSet<compositor_values::surface_id::SurfaceRange> {
        &self.surface_layer_ranges_
    }
    pub fn ClearSurfaceRanges(&mut self) {
        self.surface_layer_ranges_.clear();
        self.needs_surface_ranges_sync_ = true;
    }
    pub fn AddLayerShouldPushProperties(&mut self, layer: &crate::runtime::layer::CompositorLayer) {
        self.layer_list_.AddLayerShouldPushProperties(layer.id());
    }
    pub fn ClearLayersThatShouldPushProperties(&mut self) {
        self.layer_list_.ClearLayersThatShouldPushProperties();
    }
    pub fn ReserveLayers(&mut self, count: usize) {
        self.layer_list_.Reserve(count);
    }
    pub fn AddLayer(&mut self, layer: Box<crate::runtime::layer::CompositorLayer>) {
        self.layer_list_.AddLayer(layer);
        self.set_needs_update_draw_properties();
    }
    pub fn NumLayers(&self) -> usize {
        self.layer_list_.len()
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:2073-2092.
    pub fn DidBecomeActive(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) {
        if self.next_activation_forces_redraw_ {
            context
                .host
                .SetViewportDamage(self.GetDeviceViewport(context));
            self.next_activation_forces_redraw_ = false;
        }
        context.host.ResetRequiresHighResToDraw();
        self.ForEachLayerWithContext(false, context, |layer, layer_context| {
            layer.DidBecomeActive(layer_context)
        });
        for promise in &mut self.swap_promise_list_ {
            promise
                .as_mut()
                .expect("non-null swap promise")
                .DidActivate();
        }
        if !context.host.settings().is_layer_tree_for_ui() {
            context
                .host
                .TraceDidActivateLayerTree(self.source_frame_number_);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:2094-2190; cc/trees/layer_tree_impl.h:137-147.
    pub fn RequiresHighResToDraw(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.RequiresHighResToDraw()
    }
    pub fn task_runner_provider<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> &'a crate::runtime::host_owners::TaskRunnerProvider {
        c.host.task_runner_provider()
    }
    pub fn WithLayerTreeFrameSink(
        &self,
        c: &LayerTreeContext<'_, '_, '_>,
        callback: &mut dyn FnMut(Option<&crate::runtime::frame_sink::FrameSink>),
    ) {
        c.host.WithLayerTreeFrameSink(callback)
    }
    pub fn max_texture_size(&self, c: &LayerTreeContext<'_, '_, '_>) -> i32 {
        c.host.max_texture_size()
    }
    pub fn settings<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::cc::trees::layer_tree_settings::LayerTreeSettings {
        c.host.settings()
    }
    pub fn debug_state<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState {
        c.host.debug_state()
    }
    pub fn context_provider<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::runtime::host_owners::RasterContextProvider> {
        c.host.context_provider()
    }
    pub fn resource_provider<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::runtime::host_owners::ClientResourceProvider> {
        c.host.resource_provider()
    }
    pub fn tile_manager<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::cc::tiles::tile_manager::TileManager {
        c.host.tile_manager()
    }
    pub fn image_decode_cache<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::runtime::host_owners::ImageDecodeCache> {
        c.host.GetImageDecodeCache()
    }
    pub fn image_animation_controller<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::cc::trees::image_animation_controller::ImageAnimationController> {
        c.host.image_animation_controller()
    }
    pub fn frame_sorter<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::runtime::host_owners::FrameSorter {
        c.host.frame_sorter()
    }
    pub fn memory_history<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::cc::resources::memory_history::MemoryHistory {
        c.host.memory_history()
    }
    pub fn debug_rect_history<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> &'a crate::cc::trees::debug_rect_history::DebugRectHistory {
        c.host.debug_rect_history()
    }
    pub fn IsActiveTree(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        debug_assert_eq!(self.host_impl_, c.host.identity());
        c.host.IsActiveTree(self.id)
    }
    pub fn IsPendingTree(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsPendingTree(self.id)
    }
    pub fn IsRecycleTree(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsRecycleTree(self.id)
    }
    pub fn IsSyncTree(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsSyncTree(self.id)
    }
    pub fn HasPendingTree(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.HasPendingTree()
    }
    pub fn FindActiveTreeLayerById<'a>(
        &'a self,
        id: i32,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::runtime::layer::CompositorLayer> {
        c.host.ActiveTreeLayerById(self, id)
    }
    pub fn FindPendingTreeLayerById<'a>(
        &'a self,
        id: i32,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> Option<&'a crate::runtime::layer::CompositorLayer> {
        c.host.PendingTreeLayerById(self, id)
    }
    pub fn PinchGestureActive(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsPinchGestureActive()
    }
    pub fn CurrentBeginFrameArgs<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a BeginFrameArgs {
        c.host.CurrentBeginFrameArgs()
    }
    // Source: cc/trees/layer_tree_impl.cc:2192-2210.
    pub fn CreatedBeginFrameArgs(&self) -> &BeginFrameArgs {
        &self.created_begin_frame_args_
    }
    pub fn SetCreatedBeginFrameArgs(&mut self, args: BeginFrameArgs) {
        self.created_begin_frame_args_ = args;
    }
    pub fn CurrentBeginFrameInterval(
        &self,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> compositor_scheduler::TimeDelta {
        c.host.CurrentBeginFrameInterval()
    }
    pub fn ViewportRectForTilePriority(&self, c: &LayerTreeContext<'_, '_, '_>) -> Rect {
        let rect = c.host.viewport_rect_for_tile_priority();
        if rect.IsEmpty() {
            self.GetDeviceViewport(c)
        } else {
            rect
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:2213-2237.
    pub fn CreateScrollbarAnimationController(
        &mut self,
        id: ElementId,
        opacity: f32,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Option<Box<crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>>
    {
        c.host.CreateScrollbarAnimationController(self, id, opacity)
    }
    // Source: cc/trees/layer_tree_impl.cc:2212-2237.
    // Rust borrow split: source creation reads only immutable settings and
    // borrows the current host client; it does not access tree-owned fields.
    pub fn CreateScrollbarAnimationControllerWithClient(
        settings: &crate::cc::trees::layer_tree_settings::LayerTreeSettings,
        id: ElementId,
        opacity: f32,
        client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
    ) -> Option<Box<crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>>
    {
        use crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController as Controller;
        let delay = settings.scrollbar_fade_delay();
        let duration = settings.scrollbar_fade_duration();
        match settings.scrollbar_animator() {
            ScrollbarAnimator::ANDROID_OVERLAY => {
                Some(Controller::CreateScrollbarAnimationControllerAndroid(
                    id, client, delay, duration, opacity,
                ))
            }
            ScrollbarAnimator::AURA_OVERLAY => {
                let thinning = settings.scrollbar_thinning_duration();
                let idle = settings.idle_thickness_scale();
                Some(Controller::CreateScrollbarAnimationControllerAuraOverlay(
                    id, client, delay, duration, thinning, opacity, idle,
                ))
            }
            ScrollbarAnimator::NO_ANIMATOR => {
                unreachable!("NO_ANIMATOR cannot create a controller");
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:2239-2250.
    pub fn DidAnimateScrollOffset(&mut self, c: &mut LayerTreeContext<'_, '_, '_>) {
        c.host.DidAnimateScrollOffset();
    }
    pub fn raster_caps<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> &'a super::raster_capabilities::RasterCapabilities {
        c.host.raster_caps()
    }
    pub fn SetNeedsRedraw(&mut self, c: &mut LayerTreeContext<'_, '_, '_>) {
        c.host.SetNeedsRedraw(self, false, false);
    }
    // Source: cc/trees/layer_tree_impl.cc:2252-2259.
    pub fn GetAllPrioritizedTilesForTracing(
        &mut self,
        out: &mut Vec<crate::cc::tiles::prioritized_tile::PrioritizedTile>,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        self.ForEachLayerWithContext(true, context, |layer, layer_context| {
            if !layer.contributes_to_drawn_render_surface() {
                return;
            }
            layer.GetAllPrioritizedTilesForTracing(out, layer_context);
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:2261-2291.
    pub fn AsValueInto(
        &mut self,
        value: &mut crate::runtime::host::TraceValue,
        context: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        MakeDictIntoImplicitSnapshot(value, "cc::LayerTreeImpl", self.id.0 as usize);
        value.SetInteger("source_frame_number", self.source_frame_number_);
        value.BeginArray("render_surface_layer_list");
        for layer in self.layer_list_.iter().rev() {
            if layer.contributes_to_drawn_render_surface() {
                continue;
            }
            AppendIDRef(value, layer as *const crate::runtime::layer::CompositorLayer as usize);
        }
        value.EndArray();
        value.BeginArray("swap_promise_trace_ids");
        for promise in &self.swap_promise_list_ {
            value.AppendDouble(
                promise
                    .as_ref()
                    .expect("non-null swap promise")
                    .GetTraceId() as f64,
            );
        }
        value.EndArray();
        value.BeginArray("pinned_swap_promise_trace_ids");
        for promise in &self.pinned_swap_promise_list_ {
            value.AppendDouble(
                promise
                    .as_ref()
                    .expect("non-null swap promise")
                    .GetTraceId() as f64,
            );
        }
        value.EndArray();
        value.BeginArray("layers");
        self.ForEachLayerWithContext(false, context, |layer, layer_context| {
            value.BeginDictionaryUnnamed();
            layer.AsValueInto(value, layer_context);
            value.EndDictionary();
        });
        value.EndArray();
    }
    // Source: cc/trees/layer_tree_impl.cc:2293-2326.
    pub fn QueueSwapPromise(&mut self, promise: Box<layerize_commit::swap_promise::SwapPromise>) {
        self.swap_promise_list_.push(Some(promise));
    }
    pub fn QueuePinnedSwapPromise(
        &mut self,
        promise: Box<layerize_commit::swap_promise::SwapPromise>,
        c: &LayerTreeContext<'_, '_, '_>,
    ) {
        debug_assert!(self.IsActiveTree(c));
        self.QueuePinnedSwapPromiseFromActiveHost(promise);
    }
    /// Host-side half of the same source method. Callers possess the resident
    /// active-tree slot, so no synthetic LayerTreeContext or owner lookup is
    /// needed merely to append the move-only promise.
    pub fn QueuePinnedSwapPromiseFromActiveHost(&mut self, promise: Box<layerize_commit::swap_promise::SwapPromise>) {
        self.pinned_swap_promise_list_.push(Some(promise));
    }
    pub fn PassSwapPromises(&mut self, new: Vec<Box<layerize_commit::swap_promise::SwapPromise>>, c: &LayerTreeContext<'_, '_, '_>) {
        let timestamp = c.host.MonotonicTimeNow();
        PassSwapPromisesPolicy::<layerize_commit::swap_promise::SwapPromise, viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>>(
            &mut self.swap_promise_list_,
            new,
            timestamp,
        );
    }
    pub fn AppendSwapPromises(&mut self, new: Vec<Box<layerize_commit::swap_promise::SwapPromise>>) {
        self.swap_promise_list_.extend(new.into_iter().map(Some));
    }
    // Source: cc/trees/layer_tree_impl.cc:2328-2370.
    pub fn FinishSwapPromises(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
        FinishSwapPromisesPolicy(
            &mut self.swap_promise_list_,
            &mut self.pinned_swap_promise_list_,
            metadata,
        );
    }
    pub fn ClearSwapPromises(&mut self) {
        ClearSwapPromisesPolicy::<layerize_commit::swap_promise::SwapPromise, viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>>(
            &mut self.swap_promise_list_,
            &mut self.pinned_swap_promise_list_,
        );
    }
    pub fn BreakSwapPromises(&mut self, reason: DidNotSwapReason, c: &LayerTreeContext<'_, '_, '_>) {
        self.BreakSwapPromisesAt(reason, c.host.MonotonicTimeNow());
    }
    // Source: cc/trees/layer_tree_impl.cc:2344-2370.
    // Single canonical body shared by ordinary live-context calls and owner
    // destruction, whose field split supplies the timestamp directly.
    fn BreakSwapPromisesAt(
        &mut self,
        reason: DidNotSwapReason,
        timestamp: compositor_scheduler::TimeTicks,
    ) {
        BreakSwapPromisesPolicy::<layerize_commit::swap_promise::SwapPromise, viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>>(
            &mut self.swap_promise_list_,
            &mut self.pinned_swap_promise_list_,
            reason,
            timestamp,
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:2372-2412.
    pub fn DidModifyTilePriorities(&mut self, pending: bool, c: &mut LayerTreeContext<'_, '_, '_>) {
        c.host.DidModifyTilePriorities(pending);
    }
    pub fn set_ui_resource_request_queue(
        &mut self,
        queue: Vec<layerize_commit::ui_resource::UIResourceRequest>,
        _c: &LayerTreeContext<'_, '_, '_>,
    ) {
        self.ui_resource_request_queue_ = queue;
    }
    pub fn ResourceIdForUIResource(
        &self,
        id: UIResourceId,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> ResourceId {
        c.host.ResourceIdForUIResource(id)
    }
    pub fn GetUIResourceSize(&self, id: UIResourceId, c: &LayerTreeContext<'_, '_, '_>) -> Size {
        c.host.GetUIResourceSize(id)
    }
    pub fn IsUIResourceOpaque(&self, id: UIResourceId, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsUIResourceOpaque(id)
    }
    pub fn ProcessUIResourceRequestQueue(&mut self, c: &mut LayerTreeContext<'_, '_, '_>) {
        for request in &self.ui_resource_request_queue_ {
            match request.kind {
                UIResourceRequestType::kCreate => {
                    c.host
                        .CreateUIResource(self, request.id, &request.bitmap)
                }
                UIResourceRequestType::kDelete => c.host.DeleteUIResource(self, request.id),
            }
        }
        self.ui_resource_request_queue_.clear();
        if c.host.EvictedUIResourcesExist() {
            c.host.SetNeedsCommit();
        }
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:2414-2443.
    pub fn NotifyLayerHasAnimatedImagesChanged(&mut self, id: i32, has: bool) {
        if has {
            self.layer_list_.SetPictureLayerWithAnimatedImages(id);
        } else {
            self.layer_list_.RemovePictureLayerWithAnimatedImages(id);
        }
        debug_assert_eq!(has, self.layer_list_.HasPictureLayerWithAnimatedImages(id));
    }
    pub fn AnnotateAnimatedImages(
        &self,
        map: &mut compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap,
        context: &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext,
    ) {
        for layer in self.layer_list_.PictureLayersWithAnimatedImages() {
            layer.AnnotateAnimatedImagesWithReadContext(map, context);
        }
    }
    pub fn NotifyLayerHasPaintWorkletsChanged(&mut self, id: i32, has: bool) {
        if has {
            self.layer_list_.SetPictureLayerWithWorklet(id);
        } else {
            self.layer_list_.RemovePictureLayerWithWorklet(id);
        }
        debug_assert_eq!(has, self.layer_list_.HasPictureLayerWithWorklet(id));
    }
    // Source: cc/trees/layer_tree_impl.cc:2445-2492. The native current
    // pointer is lent with its remaining resident storage, not looked up twice.
    pub fn RegisterScrollbar(&mut self, id: i32, c: &mut LayerTreeContext<'_, '_, '_>) {
        crate::runtime::layer_context::WithLayerContext(self, c, id, |layer, context| {
            context.RegisterScrollbar(
                layer
                    .AsScrollbarLayerMut()
                    .expect("native scrollbar subtype"),
            );
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:2494-2516.
    pub fn UnregisterScrollbar(&mut self, id: i32, c: &mut LayerTreeContext<'_, '_, '_>) {
        crate::runtime::layer_context::WithLayerContext(self, c, id, |layer, context| {
            context.UnregisterScrollbar(
                layer
                    .AsScrollbarLayerMut()
                    .expect("native scrollbar subtype"),
            );
        });
    }
    // Source: cc/trees/layer_tree_impl.cc:2518-2535.
    pub fn ScrollbarsFor(&self, element: ElementId) -> ScrollbarSet {
        let mut result = ScrollbarSet::new();
        if let Some(ids) = self.element_id_to_scrollbar_layer_ids_.get(&element) {
            for id in [ids.horizontal, ids.vertical] {
                if id != -1 {
                    if let Some(layer) = self.LayerById(id) {
                        result.insert(ScrollbarLayerHandle {
                            object_identity: layer as *const crate::runtime::layer::CompositorLayer as usize,
                            layer_id: id,
                        });
                    }
                }
            }
        }
        result
    }
    // Source: cc/trees/layer_tree_impl.cc:2576-2610.
    fn PointIsClippedByAncestorClipNode(&self, point: &PointF, layer: &crate::runtime::layer::CompositorLayer) -> bool {
        use layerize_commit::geometry::ToEnclosingRect;
        let clips = self.property_trees_.clip_tree();
        let transforms = self.property_trees_.transform_tree();
        let mut clip = ToEnclosingRect(clips.Node(1).clip);
        if !PointHitsRect(point, &layerize_commit::transform::Transform::default(), &clip, None) {
            return true;
        }
        let mut id = layer.clip_tree_index();
        while id > super::property_ids::kViewportPropertyNodeId {
            let node = clips.Node(id);
            if node.AppliesLocalClip() {
                clip = ToEnclosingRect(node.clip);
                if !PointHitsRect(point, transforms.ToScreen(node.transform_id), &clip, None) {
                    return true;
                }
            }
            id = node.parent_id;
        }
        false
    }
    // Source: cc/trees/layer_tree_impl.cc:2612-2618.
    fn PointIsClippedBySurfaceOrClipRect(&self, point: &PointF, layer: &crate::runtime::layer::CompositorLayer) -> bool {
        self.PointIsClippedByAncestorClipNode(point, layer)
    }
    // Source: cc/trees/layer_tree_impl.cc:2620-2661.
    fn PointHitsRegion(
        &self,
        touch: &RectF,
        transform: &layerize_commit::transform::Transform,
        region: &Region,
        layer: Option<&crate::runtime::layer::CompositorLayer>,
    ) -> bool {
        use layerize_commit::geometry::QuadF;
        use layerize_commit::property_tree_services::PropertyTreeTransform;
        use crate::cc::base::math_util::MathUtil;
        if region.IsEmpty() {
            return false;
        }
        let mut inverse = layerize_commit::transform::Transform::default();
        if !PropertyTreeTransform::GetInverse(transform, &mut inverse) {
            return false;
        }
        let mut clipped = false;
        let rect = MathUtil::MapQuad(&inverse, QuadF::FromRect(*touch), &mut clipped).BoundingBox();
        if clipped {
            return false;
        }
        if layer.is_some_and(|layer| {
            self.PointIsClippedBySurfaceOrClipRect(&touch.CenterPoint(), layer)
        }) {
            return false;
        }
        let hit_rect = Rect::FromXYWH(
            rect.x().round() as i32,
            rect.y().round() as i32,
            (rect.width().round() as i32).max(1),
            (rect.height().round() as i32).max(1),
        );
        region.Intersects(&hit_rect)
    }
    // Source: cc/trees/layer_tree_impl.cc:2663-2683.
    fn PointHitsLayer(&self, layer: &crate::runtime::layer::CompositorLayer, point: &PointF, distance: Option<&mut f32>) -> bool {
        let bounds = layer.bounds(&self.property_trees_);
        let rect = Rect::FromXYWH(0, 0, bounds.width(), bounds.height());
        if !PointHitsRect(
            point,
            &layer.ScreenSpaceTransform(&self.property_trees_),
            &rect,
            distance,
        ) {
            return false;
        }
        if self.PointIsClippedBySurfaceOrClipRect(point, layer) {
            return false;
        }
        if self.hud_layer_ == Some(layer.id()) {
            return false;
        }
        true
    }
    // Source: cc/trees/layer_tree_impl.cc:2699-2740.
    fn FindClosestMatchingLayer<'a>(
        &'a self,
        touch: &RectF,
        func: impl Fn(&crate::runtime::layer::CompositorLayer) -> bool,
        state: &mut FindClosestMatchingLayerState<'a, crate::runtime::layer::CompositorLayer>,
    ) {
        assert!(!self.layer_list_.is_empty());
        for layer in self.layer_list_.iter().rev() {
            if !func(layer) {
                continue;
            }
            let mut distance = 0.0;
            let hit = if layer.Is3dSorted(&self.property_trees_) {
                self.PointHitsLayer(layer, &touch.CenterPoint(), Some(&mut distance))
            } else {
                self.PointHitsLayer(layer, &touch.CenterPoint(), None)
            };
            if !hit {
                continue;
            }
            let in_front = state.closest_match.is_some_and(|previous| {
                layer.GetSortingContextId(&self.property_trees_)
                    == previous.GetSortingContextId(&self.property_trees_)
                    && distance > state.closest_distance + f32::EPSILON
            });
            if state.closest_match.is_none() || in_front {
                state.closest_distance = distance;
                state.closest_match = Some(layer);
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:2746-2760.
    pub fn FindLayerThatIsHitByPoint(
        &mut self,
        point: &PointF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointWithHost(point, &mut draw_host::LayerTreeDrawHostRef(c.host))
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn FindLayerThatIsHitByPointWithHost(
        &mut self,
        point: &PointF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        if self.layer_list_.is_empty() {
            return None;
        }
        let update_tiles = !host.IsCCSlimmingEnabled();
        if !self.UpdateDrawPropertiesWithHost(update_tiles, true, None, host) {
            return None;
        }
        let mut state = FindClosestMatchingLayerState::default();
        self.FindClosestMatchingLayer(
            &RectF::new(*point, SizeF::default()),
            |layer| layer.HitTestable(&self.property_trees_),
            &mut state,
        );
        state.closest_match
    }
    // Source: cc/trees/layer_tree_impl.cc:2783-2818. Its source callers
    // (cc:2802, cc:2816) call this host-borrowing entry.
    pub fn FindLayerThatIsHitByPointInEventHandlerRegionWithHost(
        &mut self,
        touch: &RectF,
        kind: EventHandlerRegion,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        if self.layer_list_.is_empty() {
            return None;
        }
        let update_tiles = !host.IsCCSlimmingEnabled();
        if !self.UpdateDrawPropertiesWithHost(update_tiles, true, None, host) {
            return None;
        }
        let mut state = FindClosestMatchingLayerState::default();
        self.FindClosestMatchingLayer(
            touch,
            |layer| match kind {
                EventHandlerRegion::Touch => {
                    layer.has_touch_action_regions()
                        && self.PointHitsRegion(
                            touch,
                            &layer.ScreenSpaceTransform(&self.property_trees_),
                            layer.GetAllTouchActionRegions(),
                            Some(layer),
                        )
                }
                EventHandlerRegion::Wheel => self.PointHitsRegion(
                    touch,
                    &layer.ScreenSpaceTransform(&self.property_trees_),
                    &layer.wheel_event_handler_region(),
                    Some(layer),
                ),
            },
            &mut state,
        );
        state.closest_match
    }
    pub fn FindLayerThatIsHitByPointInTouchHandlerRegion(
        &mut self,
        touch: &RectF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointInTouchHandlerRegionWithHost(
            touch,
            &mut draw_host::LayerTreeDrawHostRef(c.host),
        )
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn FindLayerThatIsHitByPointInTouchHandlerRegionWithHost(
        &mut self,
        touch: &RectF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointInEventHandlerRegionWithHost(
            touch,
            EventHandlerRegion::Touch,
            host,
        )
    }
    pub fn FindLayerThatIsHitByPointInTouchHandlerRegionAtPoint(
        &mut self,
        point: &PointF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointInTouchHandlerRegion(
            &RectF::new(*point, SizeF::default()),
            c,
        )
    }
    pub fn FindLayerThatIsHitByPointInWheelEventHandlerRegion(
        &mut self,
        point: &PointF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointInWheelEventHandlerRegionWithHost(
            point,
            &mut draw_host::LayerTreeDrawHostRef(c.host),
        )
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn FindLayerThatIsHitByPointInWheelEventHandlerRegionWithHost(
        &mut self,
        point: &PointF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.FindLayerThatIsHitByPointInEventHandlerRegionWithHost(
            &RectF::new(*point, SizeF::default()),
            EventHandlerRegion::Wheel,
            host,
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:2821-2925.
    pub fn FindLayersUpToFirstScrollableOrOpaqueToHitTest(
        &mut self,
        point: &PointF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> Vec<&crate::runtime::layer::CompositorLayer> {
        self.FindLayersUpToFirstScrollableOrOpaqueToHitTestWithHost(
            point,
            &mut draw_host::LayerTreeDrawHostRef(c.host),
        )
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn FindLayersUpToFirstScrollableOrOpaqueToHitTestWithHost(
        &mut self,
        point: &PointF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> Vec<&crate::runtime::layer::CompositorLayer> {
        let mut layers = Vec::new();
        if self.layer_list_.is_empty() {
            return layers;
        }
        let update_tiles = !host.IsCCSlimmingEnabled();
        let updated = self.UpdateDrawPropertiesWithHost(update_tiles, true, None, host);
        if !updated {
            return layers;
        }
        let mut layers_3d = Vec::new();
        let mut first: Option<&crate::runtime::layer::CompositorLayer> = None;
        for layer in self.layer_list_.iter().rev() {
            let hit_testable = layer.HitTestable(&self.property_trees_);
            if !hit_testable {
                continue;
            }
            if first.is_some_and(|first| {
                layer.Is3dSorted(&self.property_trees_)
                    && layer.GetSortingContextId(&self.property_trees_)
                        != first.GetSortingContextId(&self.property_trees_)
            }) {
                continue;
            }
            let mut distance = 0.0;
            let hit = if layer.Is3dSorted(&self.property_trees_) {
                self.PointHitsLayer(layer, point, Some(&mut distance))
            } else {
                self.PointHitsLayer(layer, point, None)
            };
            if !hit {
                continue;
            }
            let first = *first.get_or_insert(layer);
            if first.Is3dSorted(&self.property_trees_) && layer.Is3dSorted(&self.property_trees_) {
                layers_3d.push((layer, distance));
            } else {
                layers.push(layer);
                if if host.settings().enable_hit_test_opaqueness() {
                    layer.OpaqueToHitTest(&self.property_trees_)
                } else {
                    layer.IsScrollerOrScrollbar(&self.property_trees_)
                } {
                    break;
                }
            }
        }
        let Some(first) = first else {
            debug_assert!(layers.is_empty());
            debug_assert!(layers_3d.is_empty());
            return layers;
        };
        if first.Is3dSorted(&self.property_trees_) {
            let mut result = Vec::new();
            debug_assert!(!layers_3d.is_empty());
            layers_3d.sort_unstable_by(|a, b| {
                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
            });
            for (layer, _) in layers_3d {
                result.push(layer);
                if if host.settings().enable_hit_test_opaqueness() {
                    layer.OpaqueToHitTest(&self.property_trees_)
                } else {
                    layer.IsScrollerOrScrollbar(&self.property_trees_)
                } {
                    return result;
                }
            }
            result.extend(layers);
            return result;
        } else {
            debug_assert!(!layers.is_empty());
            debug_assert!(layers_3d.is_empty());
        }
        layers
    }
    // Source: cc/trees/layer_tree_impl.cc:2927-2957.
    pub fn PointHitsMainThreadScrollHitTestRegion(&self, point: &PointF, layer: &crate::runtime::layer::CompositorLayer) -> bool {
        debug_assert!(self.PointHitsLayer(layer, point, None));
        if layer.main_thread_scroll_hit_test_region().IsEmpty() {
            return false;
        }
        self.PointHitsRegion(
            &RectF::new(*point, SizeF::default()),
            &layer.ScreenSpaceTransform(&self.property_trees_),
            &layer.main_thread_scroll_hit_test_region(),
            Some(layer),
        )
    }
    pub fn PointHitsNonCompositedScroll(&self, point: &PointF, layer: &crate::runtime::layer::CompositorLayer) -> ElementId {
        let Some(rects) = layer.non_composited_scroll_hit_test_rects() else {
            return ElementId::default();
        };
        for rect in rects.iter().rev() {
            if PointHitsRect(
                point,
                &layer.ScreenSpaceTransform(&self.property_trees_),
                &rect.hit_test_rect,
                None,
            ) {
                return rect.scroll_element_id;
            }
        }
        ElementId::default()
    }
    // Source: cc/trees/layer_tree_impl.cc:2959-2971.
    fn GetFrameElementIdForLayer(&self, layer: &crate::runtime::layer::CompositorLayer) -> ElementId {
        let transforms = self.property_trees_.transform_tree();
        let mut id = layer.transform_tree_index();
        while id != kInvalidPropertyNodeId {
            let node = transforms.Node(id);
            if node.visible_frame_element_id != ElementId::default() {
                return node.visible_frame_element_id;
            }
            id = node.parent_frame_id;
        }
        ElementId::default()
    }
    // Source: cc/trees/layer_tree_impl.cc:2973-3037.
    fn FindClosestMatchingLayerForAttribution<'a>(
        &'a self,
        point: &PointF,
        state: &mut FindClosestMatchingLayerState<'a, crate::runtime::layer::CompositorLayer>,
    ) {
        let mut frames = std::collections::HashSet::new();
        for layer in self.layer_list_.iter().rev() {
            if !layer.HitTestable(&self.property_trees_) {
                continue;
            }
            let mut distance = 0.0;
            let hit = if layer.Is3dSorted(&self.property_trees_) {
                self.PointHitsLayer(layer, point, Some(&mut distance))
            } else {
                self.PointHitsLayer(layer, point, None)
            };
            if !hit {
                continue;
            }
            let in_front = state.closest_match.is_some_and(|previous| {
                layer.GetSortingContextId(&self.property_trees_)
                    == previous.GetSortingContextId(&self.property_trees_)
                    && distance > state.closest_distance + f32::EPSILON
            });
            if state.closest_match.is_none() || in_front {
                state.closest_distance = distance;
                state.closest_match = Some(layer);
            }
            frames.insert(self.GetFrameElementIdForLayer(layer));
        }
        if let Some(layer) = state.closest_match {
            let transforms = self.property_trees_.transform_tree();
            let mut id = layer.transform_tree_index();
            while id != kInvalidPropertyNodeId {
                let node = transforms.Node(id);
                frames.remove(&node.visible_frame_element_id);
                if frames.is_empty() {
                    break;
                }
                id = node.parent_frame_id;
            }
            if !frames.is_empty() {
                state.closest_distance = 0.0;
                state.closest_match = None;
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:3039-3065.
    pub fn FindFrameElementIdAtPoint(
        &mut self,
        point: &PointF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) -> ElementId {
        self.FindFrameElementIdAtPointWithHost(point, &mut draw_host::LayerTreeDrawHostRef(c.host))
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn FindFrameElementIdAtPointWithHost(
        &mut self,
        point: &PointF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) -> ElementId {
        if self.layer_list_.is_empty() {
            return ElementId::default();
        }
        let update_tiles = !host.IsCCSlimmingEnabled();
        if !self.UpdateDrawPropertiesWithHost(update_tiles, true, None, host) {
            return ElementId::default();
        }
        let mut state = FindClosestMatchingLayerState::default();
        self.FindClosestMatchingLayerForAttribution(point, &mut state);
        if let Some(layer) = state.closest_match {
            let masked = self
                .property_trees_
                .effect_tree()
                .HitTestMayBeAffectedByMask(layer.effect_tree_index());
            if !masked {
                return self.GetFrameElementIdForLayer(layer);
            }
        }
        ElementId::default()
    }
}
// Source: cc/trees/layer_tree_impl.cc:2537-2574.
fn PointHitsRect(
    point: &PointF,
    transform: &layerize_commit::transform::Transform,
    rect: &Rect,
    distance: Option<&mut f32>,
) -> bool {
    use layerize_commit::geometry::Point3F;
    use layerize_commit::geometry::RectF;
    use layerize_commit::property_tree_services::PropertyTreeTransform;
    use crate::cc::base::math_util::MathUtil;
    let mut inverse = layerize_commit::transform::Transform::default();
    if !PropertyTreeTransform::GetInverse(transform, &mut inverse) {
        return false;
    }
    let mut clipped = false;
    let local = MathUtil::ProjectPoint(&inverse, *point, &mut clipped);
    if clipped {
        return false;
    }
    if !compositor_input::scrollbar_controller_boundary::RectContainsPoint(RectF::from(*rect), local) {
        return false;
    }
    if let Some(distance) = distance {
        *distance = transform
            .MapPoint3D(Point3F::new(local.x(), local.y(), 0.0))
            .z();
    }
    true
}
// Source: cc/trees/layer_tree_impl.cc:2685-2696.
struct FindClosestMatchingLayerState<'a, L> {
    closest_match: Option<&'a L>,
    closest_distance: f32,
}
impl<L> Default for FindClosestMatchingLayerState<'_, L> {
    fn default() -> Self {
        Self {
            closest_match: None,
            closest_distance: f32::NEG_INFINITY,
        }
    }
}
#[derive(Clone, Copy)]
enum EventHandlerRegion {
    Touch,
    Wheel,
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.cc:3067-3077.
    pub fn RegisterSelection(&mut self, selection: &LayerSelection) {
        if self.selection_ == *selection {
            return;
        }
        self.handle_visibility_changed_ = true;
        self.selection_ = selection.clone();
    }
    pub fn ResetHandleVisibilityChanged(&mut self) {
        self.handle_visibility_changed_ = false;
    }
    // Source: cc/trees/layer_tree_impl.cc:3079-3179.
    fn ComputeViewportSelectionBound(
        &self,
        bound: &crate::cc::input::layer_selection_bound::LayerSelectionBound,
        layer: Option<&crate::runtime::layer::CompositorLayer>,
        device_scale: f32,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> crate::runtime::metadata::SelectionBound {
        use layerize_commit::geometry::BoundingRect;
        use crate::cc::base::math_util::MathUtil;
        let mut viewport = crate::runtime::metadata::SelectionBound::default();
        viewport.set_type(bound.r#type);
        let Some(layer) = layer else {
            return viewport;
        };
        if bound.r#type == SelectionBoundType::EMPTY {
            return viewport;
        }
        let start = PointF::new(bound.edge_start.x() as f32, bound.edge_start.y() as f32);
        let end = PointF::new(bound.edge_end.x() as f32, bound.edge_end.y() as f32);
        let transform = layer.ScreenSpaceTransform(&self.property_trees_);
        let mut clipped = false;
        let screen_start = MathUtil::MapPoint(&transform, start, &mut clipped);
        let screen_end = MathUtil::MapPoint(&transform, end, &mut clipped);
        let inv = 1.0 / device_scale;
        viewport.SetEdgeStart(PointF::new(screen_start.x() * inv, screen_start.y() * inv));
        viewport.SetEdgeEnd(PointF::new(screen_end.x() * inv, screen_end.y() * inv));
        if bound.hidden {
            viewport.set_visible(false);
        } else {
            let full = c.host.SelectionEdgeVisibilityUsesFullEdge();
            let is_visible = |point: PointF| {
                let mut clipped = false;
                let point = MathUtil::MapPoint(&transform, point, &mut clipped);
                self.PointHitsLayer(layer, &point, None)
            };
            let mut visible = false;
            if full {
                visible = is_visible(end) || is_visible(start);
                if !visible {
                    let mut rect = BoundingRect(start, end);
                    let bounds = layer.bounds(&self.property_trees_);
                    if InclusiveIntersectRectF(
                        &mut rect,
                        RectF::FromXYWH(0.0, 0.0, bounds.width() as f32, bounds.height() as f32),
                    ) {
                        visible = is_visible(rect.CenterPoint());
                    }
                }
            } else {
                let mut offset = start - end;
                offset.ScaleUniform(device_scale / offset.Length());
                let mut point = end + offset;
                if point.x() < 0.0 {
                    point.set_x(point.x() + device_scale);
                }
                visible = is_visible(point);
            }
            viewport.set_visible(visible);
        }
        if viewport.visible() {
            viewport.SetVisibleEdge(viewport.edge_start(), viewport.edge_end());
        } else {
            let visible_rect = RectF::from(layer.visible_layer_rect());
            let (mut visible_start, mut visible_end) = (start, end);
            if !compositor_input::scrollbar_controller_boundary::RectContainsPoint(visible_rect, visible_start)
                && !compositor_input::scrollbar_controller_boundary::RectContainsPoint(visible_rect, visible_end)
            {
                (visible_start, visible_end) =
                    GetVisibleSelectionEndPoints(&visible_rect, &start, &end);
            }
            let visible_start = MathUtil::MapPoint(&transform, visible_start, &mut clipped);
            let visible_end = MathUtil::MapPoint(&transform, visible_end, &mut clipped);
            viewport.SetVisibleEdgeStart(PointF::new(
                visible_start.x() * inv,
                visible_start.y() * inv,
            ));
            viewport.SetVisibleEdgeEnd(PointF::new(visible_end.x() * inv, visible_end.y() * inv));
        }
        viewport
    }
    // Source: cc/trees/layer_tree_impl.cc:3181-3200.
    pub fn GetViewportSelection(
        &self,
        selection: &mut Selection<crate::runtime::metadata::SelectionBound>,
        c: &LayerTreeContext<'_, '_, '_>,
    ) {
        let start = if self.selection_.start.layer_id != 0 {
            self.LayerById(self.selection_.start.layer_id)
        } else {
            None
        };
        let scale = self.device_scale_factor() * self.painted_device_scale_factor();
        selection.start =
            self.ComputeViewportSelectionBound(&self.selection_.start, start, scale, c);
        if matches!(
            selection.start.r#type(),
            SelectionBoundType::CENTER | SelectionBoundType::HIDDEN | SelectionBoundType::EMPTY
        ) {
            selection.end = selection.start.clone();
        } else {
            let end = if self.selection_.end.layer_id != 0 {
                self.LayerById(self.selection_.end.layer_id)
            } else {
                None
            };
            selection.end = self.ComputeViewportSelectionBound(&self.selection_.end, end, scale, c);
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:3202-3225.
    pub fn SmoothnessTakesPriority(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.GetTreePriority()
            == compositor_scheduler::services::TreePriority::SMOOTHNESS_TAKES_PRIORITY
    }
    pub fn GetVideoFrameControllerClient<'a>(
        &self,
        c: &'a LayerTreeContext<'_, '_, '_>,
    ) -> &'a crate::runtime::host_owners::VideoFrameControllerClient {
        c.host.GetVideoFrameControllerClient()
    }
    pub fn UpdateImageDecodingHints(
        &mut self,
        map: BTreeMap<compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId, compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingMode>,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        c.host.UpdateImageDecodingHints(map);
    }
    pub fn GetMSAASampleCountForRaster(
        &self,
        list: &crate::runtime::paint::ContentDisplayItemList,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> i32 {
        c.host.GetMSAASampleCountForRaster(self, list)
    }
    pub fn GetTargetColorParams(
        &self,
        usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostTargetColorParams::<crate::runtime::resources::RasterColorSpace> {
        c.host.GetTargetColorParams(self, usage)
    }
    // Source: cc/trees/layer_tree_impl.cc:3227-3273.
    pub fn SetPendingPageScaleAnimation(
        &mut self,
        value: Option<Box<crate::cc::input::page_scale_animation::PendingPageScaleAnimation>>,
    ) {
        self.pending_page_scale_animation_ = value;
    }
    pub fn TakePendingPageScaleAnimation(
        &mut self,
    ) -> Option<Box<crate::cc::input::page_scale_animation::PendingPageScaleAnimation>> {
        self.pending_page_scale_animation_.take()
    }
    pub fn AppendEventsMetricsFromMainThread(&mut self, mut events: Vec<compositor_values::event_metrics::EventMetrics>) {
        self.events_metrics_from_main_thread_.reserve(events.len());
        self.events_metrics_from_main_thread_.append(&mut events);
    }
    pub fn AppendEventMetricsFromRasterThread(&mut self, mut events: Vec<compositor_values::event_metrics::EventMetrics>) {
        self.event_metrics_from_raster_thread_.reserve(events.len());
        self.event_metrics_from_raster_thread_.append(&mut events);
    }
    pub fn TakeEventsMetrics(&mut self) -> Vec<compositor_values::event_metrics::EventMetrics> {
        std::mem::take(&mut self.events_metrics_from_main_thread_)
    }
    pub fn TakeRasterEventsMetrics(&mut self) -> Vec<compositor_values::event_metrics::EventMetrics> {
        std::mem::take(&mut self.event_metrics_from_raster_thread_)
    }
    pub fn TakeForceSendMetadataRequest(&mut self) -> bool {
        let request = self.force_send_metadata_request_;
        self.force_send_metadata_request_ = false;
        request
    }
    // Source: cc/trees/layer_tree_impl.cc:3275-3292.
    pub fn ResetAllChangeTracking(&mut self) {
        for layer in self.layer_list_.iter_mut() {
            layer.ResetChangeTracking();
        }
        self.property_trees_.ResetAllChangeTracking();
    }
    pub fn LayerListAsJson(&mut self, context: &mut LayerTreeContext<'_, '_, '_>) -> String {
        use layerize_commit::geometry::TracedValue;
        use layerize_commit::property_types::PropertyTrace;
        use layerize_commit::property_types::TracedValueJSON;
        let mut value = context.host.NewLayerTraceValue();
        value.BeginArray("LayerTreeImpl");
        self.ForEachLayerWithContext(false, context, |layer, layer_context| {
            value.BeginDictionaryUnnamed();
            layer.AsValueInto(&mut value, layer_context);
            value.EndDictionary();
        });
        value.EndArray();
        compositor_layers::cc::layers::layer_impl::context::LayerImplTraceValue::ToFormattedJSON(&value)
    }
    // Source: cc/trees/layer_tree_impl.cc:3294-3307.
    pub fn AddViewTransitionRequest(
        &mut self,
        request: Box<layerize_commit::view_transition_request::ViewTransitionRequest>,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        if self.IsActiveTree(c) && request.IsSave() {
            c.host.ResetBrowserControlsAnimations(self);
        }
        self.view_transition_requests_.push(request);
        self.SetNeedsRedraw(c);
    }
    // Source: cc/trees/layer_tree_impl.cc:3310-3336.
    pub fn TakeViewTransitionRequests(
        &mut self,
        update: bool,
    ) -> Vec<Box<layerize_commit::view_transition_request::ViewTransitionRequest>> {
        if self.HasViewTransitionRequests() && update {
            self.set_needs_update_draw_properties();
        }
        std::mem::take(&mut self.view_transition_requests_)
    }
    pub fn HasViewTransitionRequests(&self) -> bool {
        !self.view_transition_requests_.is_empty()
    }
    pub fn HasViewTransitionSaveRequest(&self) -> bool {
        for request in &self.view_transition_requests_ {
            if request.IsSave() {
                return true;
            }
        }
        false
    }
    pub fn IsAnimatingHUDContents(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        if c.host.settings().trees_in_viz_in_viz_process() {
            return self.is_animating_hud_contents_;
        }
        self.hud_layer_
            .and_then(|id| self.LayerById(id))
            .is_some_and(|layer| {
                layer
                    .AsHeadsUpDisplayLayer()
                    .expect("source hud_layer subtype")
                    .IsAnimatingHUDContents()
            })
    }
    // Source: cc/trees/layer_tree_impl.cc:3339-3354.
    pub fn GetCaptureViewTransitionTokens(
        &self,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> BTreeSet<compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken> {
        self.GetCaptureViewTransitionTokensWithFeature(|| c.host.ViewTransitionCaptureAndDisplay())
    }
    // Borrow-only entry; the canonical source body is shared with the full host.
    pub fn GetCaptureViewTransitionTokensWithHost(
        &self,
        host: &dyn draw_host::LayerTreeDrawHost,
    ) -> BTreeSet<compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken> {
        self.GetCaptureViewTransitionTokensWithFeature(|| host.ViewTransitionCaptureAndDisplay())
    }
    // Source: cc/trees/layer_tree_impl.cc:3339-3354. A lazy external feature
    // query is the sole owner capability required by this native loop.
    fn GetCaptureViewTransitionTokensWithFeature(
        &self,
        enabled: impl FnOnce() -> bool,
    ) -> BTreeSet<compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken> {
        let mut result = BTreeSet::new();
        if !enabled() {
            return result;
        }
        for request in &self.view_transition_requests_ {
            if request.IsSave() {
                result.insert(request.token());
            }
        }
        result
    }
    // Source: cc/trees/layer_tree_impl.cc:3356-3368.
    pub fn SetViewTransitionContentRect(
        &self,
        id: &layerize_commit::property_types::ViewTransitionElementResourceId,
        rect: &RectF,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        Self::SetViewTransitionContentRectForRequests(
            &self.view_transition_requests_,
            id,
            rect,
            &mut draw_host::LayerTreeDrawHostRef(c.host),
        );
    }
    // Source: cc/trees/layer_tree_impl.cc:3355-3368. The request slice and host
    // map are unique live borrows; all native filtering stays in this body.
    pub fn SetViewTransitionContentRectForRequests(
        requests: &[Box<layerize_commit::view_transition_request::ViewTransitionRequest>],
        id: &layerize_commit::property_types::ViewTransitionElementResourceId,
        rect: &RectF,
        host: &mut dyn draw_host::LayerTreeDrawHost,
    ) {
        for request in requests {
            if request.IsSave() && Some(request.token()) == id.transition_token {
                host.SetViewTransitionContentRect(request.sequence_id(), id, rect);
            }
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:3370-3382.
    pub fn IsReadyToActivate(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsReadyToActivate()
    }
    pub fn RequestImplSideInvalidationForRerasterTiling(
        &mut self,
        c: &mut LayerTreeContext<'_, '_, '_>,
    ) {
        c.host.RequestImplSideInvalidationForRerasterTiling();
    }
    pub fn AddLayerNeedingUpdateDiscardableImageMap(&self, id: i32, updates: &mut Vec<i32>) {
        assert!(self.discardable_image_map_updater_.is_some());
        updates.push(id);
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.h:297-337,402-411,429-487,516-550,724-741,778-784.
    pub fn source_frame_number(&self) -> i32 {
        self.source_frame_number_
    }
    pub fn trace_id(&self) -> compositor_tree::commit_types::BeginMainFrameTraceId {
        self.trace_id_
    }
    // Extend the top edge only over the exposed background. The inner
    // viewport carries the drawn translation, including pixel snapping.
    // Map the resting and displaced origins in the root pass's pixel space.
    pub(super) fn TopOverscrollFill(&self, bounds: Rect) -> Option<(Rect, Color4f)> {
        let color = self.top_overscroll_color_?;
        let inner = self.InnerViewportScrollNode()?;
        let transforms = self.property_trees().transform_tree();
        if transforms.GetDrawnElasticOverscroll(inner.element_id).y() >= 0.0 {
            return None;
        }
        let viewport = self.OverscrollElasticityTransformNode()?.parent_id;
        let origin_y = |id| transforms.ToScreen(id).MapPoint(PointF::default()).y();
        let top = origin_y(viewport);
        let bottom = origin_y(inner.transform_id);
        if bottom <= top {
            return None;
        }
        let y = top.floor() as i32;
        let strip = Rect::FromXYWH(bounds.x(), y, bounds.width(), bottom.ceil() as i32 - y);
        Some((strip, color))
    }

    pub fn background_color(&self) -> Color4f {
        self.background_color_
    }
    pub fn display_transform_hint(&self) -> OverlayTransform {
        self.display_transform_hint_
    }
    pub fn primary_main_frame_item_sequence_number(&self) -> i64 {
        self.primary_main_frame_item_sequence_number_
    }
    pub fn device_scale_factor(&self) -> f32 {
        self.device_scale_factor_
    }
    pub fn painted_device_scale_factor(&self) -> f32 {
        self.painted_device_scale_factor_
    }
    pub fn external_page_scale_factor(&self) -> f32 {
        self.external_page_scale_factor_
    }
    pub fn min_page_scale_factor(&self) -> f32 {
        self.min_page_scale_factor_
    }
    pub fn max_page_scale_factor(&self) -> f32 {
        self.max_page_scale_factor_
    }
    pub fn max_safe_area_inset_bottom(&self) -> f32 {
        self.max_safe_area_inset_bottom_
    }
    pub fn needs_full_tree_sync(&self) -> bool {
        self.needs_full_tree_sync_
    }
    pub fn needs_surface_ranges_sync(&self) -> bool {
        self.needs_surface_ranges_sync_
    }
    pub fn needs_update_draw_properties(&self) -> bool {
        self.needs_update_draw_properties_
    }
    pub fn have_scroll_event_handlers(&self) -> bool {
        self.have_scroll_event_handlers_
    }
    pub fn did_raster_inducing_scroll(&self) -> bool {
        self.did_raster_inducing_scroll_
    }
    pub fn device_viewport_rect_changed(&self) -> bool {
        self.device_viewport_rect_changed_
    }
    pub fn property_change_forces_commit_criteria(&self) -> PropertyChangeForcesCommitCriteria {
        self.property_change_forces_commit_criteria_
    }
    pub fn overscroll_behavior(&self) -> OverscrollBehavior {
        self.overscroll_behavior_
    }
    pub fn set_source_frame_number(&mut self, value: i32) {
        self.source_frame_number_ = value;
    }
    pub fn set_trace_id(&mut self, value: compositor_tree::commit_types::BeginMainFrameTraceId) {
        self.trace_id_ = value;
    }
    pub fn set_background_color(&mut self, value: Color4f) {
        self.background_color_ = value;
    }
    pub fn set_display_transform_hint(&mut self, value: OverlayTransform) {
        self.display_transform_hint_ = value;
    }
    pub fn set_primary_main_frame_item_sequence_number(&mut self, value: i64) {
        self.primary_main_frame_item_sequence_number_ = value;
    }
    pub fn set_painted_device_scale_factor(&mut self, value: f32) {
        self.painted_device_scale_factor_ = value;
    }
    pub fn set_needs_full_tree_sync(&mut self, value: bool) {
        self.needs_full_tree_sync_ = value;
    }
    pub fn set_needs_surface_ranges_sync(&mut self, value: bool) {
        self.needs_surface_ranges_sync_ = value;
    }
    pub fn set_have_scroll_event_handlers(&mut self, value: bool) {
        self.have_scroll_event_handlers_ = value;
    }

    // Source: cc/trees/layer_tree_impl.h:143-146,182-183,307-313,333-337,389-396,414-416,440-443,475-500,610-615,665-702,745,749-760,788-793,815-820,830-835.
    pub fn global_tile_state<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        c.host.global_tile_state()
    }
    pub fn mutator_host<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a crate::runtime::input::MutatorHost {
        c.host.mutator_host()
    }
    pub fn hud_layer(&self) -> Option<&crate::runtime::layer::CompositorLayer> {
        self.hud_layer_.and_then(|id| self.LayerById(id))
    }
    pub fn set_hud_layer(&mut self, id: Option<i32>) {
        self.hud_layer_ = id;
    }
    pub fn ViewportPropertyIdsForTesting(&self) -> ViewportPropertyIds {
        self.viewport_property_ids_
    }
    pub fn SetCurrentlyScrollingNode(
        &mut self,
        node: Option<&ScrollNode>,
        c: &LayerTreeContext<'_, '_, '_>,
    ) {
        self.SetCurrentlyScrollingNodeById(node.map(|node| node.id), c);
    }
    pub fn current_page_scale_factor(&self, c: &LayerTreeContext<'_, '_, '_>) -> f32 {
        self.current_page_scale_factor_for_tree(self.IsActiveTree(c))
    }
    // Source: cc/trees/layer_tree_impl.h:390-392.
    // Rust borrow split: source active_tree pointer identity is supplied live.
    pub fn current_page_scale_factor_for_tree(&self, active: bool) -> f32 {
        self.page_scale_factor_.borrow().Current(active)
    }
    pub fn page_scale_delta(&self) -> f32 {
        self.page_scale_factor_.borrow().Delta()
    }
    pub fn selection(&self) -> &LayerSelection {
        &self.selection_
    }
    pub fn local_surface_id_from_parent(&self) -> &compositor_values::surface_id::LocalSurfaceId {
        &self.local_surface_id_from_parent_
    }
    pub fn new_local_surface_id_request_for_testing(&self) -> bool {
        self.new_local_surface_id_request_
    }
    pub fn internal_device_viewport(&self) -> Rect {
        self.device_viewport_rect_
    }
    pub fn display_color_spaces(&self) -> &compositor_values::display_color_spaces::RasterDisplayColorSpaces {
        &self.display_color_spaces_
    }
    pub fn page_scale_factor_for_scroll(&self, c: &LayerTreeContext<'_, '_, '_>) -> f32 {
        self.page_scale_factor_for_scroll_for_tree(
            self.IsActiveTree(c),
            c.host.settings().is_for_scalable_page(),
        )
    }
    // Source: cc/trees/layer_tree_impl.h:463-468.
    // Rust borrow split of live identity and immutable source settings.
    pub fn page_scale_factor_for_scroll_for_tree(
        &self,
        active: bool,
        scalable_page: bool,
    ) -> f32 {
        debug_assert!(
            self.external_page_scale_factor_ == 1.0
                || self.current_page_scale_factor_for_tree(active) == 1.0
                || scalable_page
        );
        self.external_page_scale_factor_ * self.current_page_scale_factor_for_tree(active)
    }

    pub fn viewport_property_ids(&self) -> &ViewportPropertyIds {
        &self.viewport_property_ids_
    }
    pub fn top_controls_shown_ratio(&self) -> Ref<'_, SyncedBrowserControls> {
        self.top_controls_shown_ratio_.borrow()
    }
    pub fn top_controls_shown_ratio_mut(&mut self) -> RefMut<'_, SyncedBrowserControls> {
        self.top_controls_shown_ratio_.borrow_mut()
    }
    pub fn bottom_controls_shown_ratio(&self) -> Ref<'_, SyncedBrowserControls> {
        self.bottom_controls_shown_ratio_.borrow()
    }
    pub fn bottom_controls_shown_ratio_mut(&mut self) -> RefMut<'_, SyncedBrowserControls> {
        self.bottom_controls_shown_ratio_.borrow_mut()
    }
    pub fn set_needs_update_draw_properties(&mut self) {
        self.needs_update_draw_properties_ = true;
    }
    pub fn clear_needs_update_draw_properties_for_testing(&mut self) {
        self.needs_update_draw_properties_ = false;
    }
    pub fn is_in_resourceless_software_draw_mode(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsResourcelessSoftwareDraw()
    }
    pub fn ForceRedrawNextActivation(&mut self) {
        self.next_activation_forces_redraw_ = true;
    }
    pub fn LayersThatShouldPushProperties(
        &self,
    ) -> crate::cc::layers::layer_collections::LayerSetIterator<'_> {
        self.layer_list_.LayersThatShouldPushProperties().into_iter()
    }
    pub fn picture_layers(&self) -> crate::cc::layers::layer_collections::PictureMapIterator<'_> {
        self.layer_list_.PictureLayers().into_iter()
    }
    pub fn picture_layers_with_paint_worklets(
        &self,
    ) -> crate::cc::layers::layer_collections::PictureSetIterator<'_> {
        self.layer_list_.PictureLayersWithWorklets().into_iter()
    }
    pub fn HandleVisibilityChanged(&self) -> bool {
        self.handle_visibility_changed_
    }
    pub fn browser_controls_params(&self) -> &BrowserControlsParams {
        &self.browser_controls_params_
    }
    pub fn browser_controls_shrink_blink_size(&self) -> bool {
        self.browser_controls_params_
            .browser_controls_shrink_blink_size
    }
    pub fn CurrentTopControlsShownRatio(&self, c: &LayerTreeContext<'_, '_, '_>) -> f32 {
        self.top_controls_shown_ratio_
            .borrow()
            .Current(self.IsActiveTree(c))
    }
    pub fn CurrentBottomControlsShownRatio(&self, c: &LayerTreeContext<'_, '_, '_>) -> f32 {
        self.bottom_controls_shown_ratio_
            .borrow()
            .Current(self.IsActiveTree(c))
    }
    pub fn top_controls_height(&self) -> f32 {
        self.browser_controls_params_.top_controls_height
    }
    pub fn top_controls_min_height(&self) -> f32 {
        self.browser_controls_params_.top_controls_min_height
    }
    pub fn bottom_controls_height(&self) -> f32 {
        self.browser_controls_params_.bottom_controls_height
    }
    pub fn bottom_controls_min_height(&self) -> f32 {
        self.browser_controls_params_.bottom_controls_min_height
    }
    pub fn only_expand_top_controls_at_page_top(&self) -> bool {
        self.browser_controls_params_
            .only_expand_top_controls_at_page_top
    }
    pub fn RequestForceSendMetadata(&mut self) {
        self.force_send_metadata_request_ = true;
    }
    pub fn event_listener_properties(&self, class: EventListenerClass) -> EventListenerProperties {
        self.event_listener_properties_[class as usize]
    }
    pub fn set_event_listener_properties(
        &mut self,
        class: EventListenerClass,
        value: EventListenerProperties,
    ) {
        self.event_listener_properties_[class as usize] = value;
    }
    pub fn lifecycle(&mut self) -> &mut LayerTreeLifecycle {
        &mut self.lifecycle_
    }
    pub fn paint_worklet_tracker<'a>(
        &self,
        c: &'a mut LayerTreeContext<'_, '_, '_>,
    ) -> &'a mut crate::cc::trees::animated_paint_worklet_tracker::AnimatedPaintWorkletTracker {
        c.host.paint_worklet_tracker()
    }
    pub fn DrawTransform<'a>(&self, c: &'a LayerTreeContext<'_, '_, '_>) -> &'a layerize_commit::transform::Transform {
        c.host.DrawTransform()
    }
    pub fn IsInSynchronousComposite(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.IsInSynchronousComposite()
    }
    pub fn GetActivelyScrollingType(
        &self,
        c: &LayerTreeContext<'_, '_, '_>,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType {
        c.host.GetActivelyScrollingType(self)
    }
    pub fn set_delegated_ink_metadata(&mut self, metadata: Option<Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>>) {
        self.delegated_ink_metadata_ = metadata;
    }
    pub fn delegated_ink_metadata(&self) -> Option<&viz_common::compositor_frame_metadata::DelegatedInkMetadata> {
        self.delegated_ink_metadata_.as_deref()
    }
    pub fn clear_delegated_ink_metadata(&mut self) {
        self.delegated_ink_metadata_ = None;
    }
    pub fn events_metrics_from_main_thread_count_for_testing(&self) -> usize {
        self.events_metrics_from_main_thread_.len()
    }
    pub fn events_metrics_from_raster_thread_count_for_testing(&self) -> usize {
        self.event_metrics_from_raster_thread_.len()
    }
    pub fn viewport_mobile_optimized(&self, c: &LayerTreeContext<'_, '_, '_>) -> bool {
        c.host.viewport_mobile_optimized()
    }
    pub fn set_is_animating_hud_contents(&mut self, value: bool, c: &LayerTreeContext<'_, '_, '_>) {
        debug_assert!(c.host.settings().trees_in_viz_in_viz_process());
        self.is_animating_hud_contents_ = value;
    }
    pub fn view_transition_requests(&self) -> &Vec<Box<layerize_commit::view_transition_request::ViewTransitionRequest>> {
        &self.view_transition_requests_
    }
    pub fn UpdateAllScrollbarGeometriesForTesting(&mut self, c: &mut LayerTreeContext<'_, '_, '_>) {
        self.UpdateAllScrollbarGeometries(c);
    }
    pub fn host_impl<'a, 'f, 'c>(
        &self,
        c: &'a mut LayerTreeContext<'_, 'f, 'c>,
    ) -> &'a mut crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'f, 'c> {
        c.host
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.h:307-313,344-378.
    // Rust names distinguish the C++ const/non-const overloads; all return the
    // resident object and retain exactly the source invalid-id/null convention.
    pub fn hud_layer_mut(&mut self) -> Option<&mut crate::runtime::layer::CompositorLayer> {
        let id = self.hud_layer_?;
        self.layer_list_.LayerByIdMut(id)
    }
    pub fn OverscrollElasticityTransformNodeMutable(
        &mut self,
    ) -> Option<&mut TransformNode<layerize_commit::transform::Transform>> {
        let id = self.viewport_property_ids_.overscroll_elasticity_transform;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(
                self.property_trees_
                    .transform_tree_mutable()
                    .MutableNode(id),
            )
        }
    }
    pub fn PageScaleTransformNodeMutable(&mut self) -> Option<&mut TransformNode<layerize_commit::transform::Transform>> {
        let id = self.viewport_property_ids_.page_scale_transform;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(
                self.property_trees_
                    .transform_tree_mutable()
                    .MutableNode(id),
            )
        }
    }
    pub fn InnerViewportScrollNodeMutable(&mut self) -> Option<&mut ScrollNode> {
        let id = self.viewport_property_ids_.inner_scroll;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.scroll_tree_mutable().MutableNode(id))
        }
    }
    pub fn OuterViewportClipNodeMutable(&mut self) -> Option<&mut ClipNode> {
        let id = self.viewport_property_ids_.outer_clip;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.clip_tree_mutable().MutableNode(id))
        }
    }
    pub fn OuterViewportScrollNodeMutable(&mut self) -> Option<&mut ScrollNode> {
        let id = self.viewport_property_ids_.outer_scroll;
        if id == kInvalidPropertyNodeId {
            None
        } else {
            Some(self.property_trees_.scroll_tree_mutable().MutableNode(id))
        }
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.h:542; cc/trees/layer_tree_impl.cc:2020-2022.
    // Pure live borrow for the translated TreeSynchronizer's source mutations.
    pub fn LayerByIdMutable(&mut self, id: i32) -> Option<&mut crate::runtime::layer::CompositorLayer> {
        self.layer_list_.LayerByIdMut(id)
    }
}

impl LayerTreeImpl {
    // Source: cc/trees/layer_tree_impl.h:1034-1039; cc/input/scroll_elasticity_helper.cc:174-290.
    // Borrow-only sibling split. The effects live only inside this invocation.
    pub fn WithElasticityMutationParts<R>(
        &mut self,
        visit: impl FnOnce(
            &mut ScrollTree,
            super::property_tree::ScrollTreeMutationContext<'_, layerize_commit::transform::Transform>,
            &mut bool,
            &Rect,
        ) -> R,
    ) -> R {
        let (scroll, context) = self.property_trees_.scroll_tree_mutation_context();
        visit(
            scroll,
            context,
            &mut self.needs_update_draw_properties_,
            &self.device_viewport_rect_,
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:1697-1702.
    pub fn GetDeviceViewportForRects(internal: Rect, external: Rect) -> Rect {
        if external.IsEmpty() {
            internal
        } else {
            external
        }
    }
}

impl LayerTreeImpl {
    /// The source vector range visits the same resident slots in the same
    /// direction. Only one identity scalar crosses a borrow boundary; no list
    /// of ids/state is materialized and no reference survives a callback.
    fn ForEachLayerWithContext(
        &mut self,
        reverse: bool,
        context: &mut LayerTreeContext<'_, '_, '_>,
        mut callback: impl FnMut(&mut crate::runtime::layer::CompositorLayer, &mut crate::runtime::layer_context::FullLayerContext<'_, '_>),
    ) {
        let count = self.layer_list_.len();
        for position in 0..count {
            let index = if reverse {
                count - 1 - position
            } else {
                position
            };
            let id = self.layer_list_.LayerAt(index).id();
            crate::runtime::layer_context::WithLayerContext(self, context, id, |layer, layer_context| {
                callback(layer, layer_context)
            });
        }
    }
}

struct LayerTreeWholeScrollStore<'a>(&'a mut crate::cc::layers::layer_collections::OwnedLayerImplList);
impl LayerTreeScrollStore for LayerTreeWholeScrollStore<'_> {
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(&mut dyn LayerTreeScrollbarGeometry, &mut BTreeSet<i32>),
    ) {
        self.0.WithScrollbarGeometry(id, callback)
    }
}
struct LayerTreeGeometryContext<'a, H: mutation::LayerTreeScrollHost + ?Sized>
{
    id: LayerTreeId,
    host: &'a mut H,
    push: &'a mut BTreeSet<i32>,
    needs_draw: &'a mut bool,
    show_requests: &'a mut BTreeSet<ElementId>,
}
impl<H: mutation::LayerTreeScrollHost + ?Sized>
    compositor_layers::cc::layers::layer_impl::context::LayerImplPushContext for LayerTreeGeometryContext<'_, H>
{
    fn id(&self) -> LayerTreeId {
        self.id
    }
    fn IsActiveTree(&self) -> bool {
        self.host.IsActiveTree(self.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.host.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.host.IsCCSlimmingEnabled()
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.push.insert(id);
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.needs_draw = true;
    }
}
impl<H: mutation::LayerTreeScrollHost + ?Sized>
    compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle
    for LayerTreeGeometryContext<'_, H>
{
    fn ScrollbarAnimator(&self) -> ScrollbarAnimator {
        self.host.settings().scrollbar_animator()
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.host.settings().enable_fluent_overlay_scrollbar()
    }
}
impl<H: mutation::LayerTreeScrollHost + ?Sized>
    compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext
    for LayerTreeGeometryContext<'_, H>
{
    fn RequestShowScrollbars(&mut self, id: ElementId) {
        RequestShowScrollbarsCore(self.id, id, self.host, self.show_requests);
    }
}

// Source: cc/trees/layer_tree_impl.cc:1148-1152. Same source body shared by
// the resident-tree entry and the disjoint scroll callback fields.
fn RequestShowScrollbarsCore<H: mutation::LayerTreeScrollHost + ?Sized>(
    tree: LayerTreeId,
    id: ElementId,
    host: &H,
    requests: &mut BTreeSet<ElementId>,
) {
    if host.IsActiveTree(tree) {
        requests.insert(id);
    }
}

/// Only the original resident fields needed while a layer owns its selected
/// vector slot. Every non-identity value remains a reference to its source field.
/// This view cannot change vector membership or cache a tree/Layer reference.
pub struct LayerTreeLayerFields<'a> {
    pub id: LayerTreeId,
    pub source_frame_number: &'a i32,
    pub discardable_image_map_updater: &'a mut Option<DiscardableImageMapUpdaterMarker>,
    pub property_trees: &'a mut PropertyTreesFor,
    pub needs_update_draw_properties: &'a mut bool,
    pub lifecycle: &'a LayerTreeLifecycle,
    pub device_scale_factor: &'a f32,
    pub display_color_spaces: &'a compositor_values::display_color_spaces::RasterDisplayColorSpaces,
    pub page_scale_factor: &'a Rc<RefCell<SyncedScale>>,
    pub external_page_scale_factor: &'a f32,
    pub device_viewport_rect: &'a Rect,
    pub device_viewport_rect_changed: &'a bool,
    pub viewport_property_ids: &'a ViewportPropertyIds,
    pub scrollbar_ids: &'a mut FlatMap<ElementId, ScrollbarLayerIds>,
    pub show_scrollbar_requests: &'a mut BTreeSet<ElementId>,
}
impl LayerTreeImpl {
    /// Pure split of the resident layer owner from its siblings. No owner moves,
    /// map rebuilds, aggregate copies or source callbacks occur in this projection.
    pub fn SplitLayerTreeFields(&mut self) -> (&mut crate::cc::layers::layer_collections::OwnedLayerImplList, LayerTreeLayerFields<'_>) {
        (
            &mut self.layer_list_,
            LayerTreeLayerFields {
                id: self.id,
                source_frame_number: &self.source_frame_number_,
                discardable_image_map_updater: &mut self.discardable_image_map_updater_,
                property_trees: &mut self.property_trees_,
                needs_update_draw_properties: &mut self.needs_update_draw_properties_,
                lifecycle: &self.lifecycle_,
                device_scale_factor: &self.device_scale_factor_,
                display_color_spaces: &self.display_color_spaces_,
                page_scale_factor: &self.page_scale_factor_,
                external_page_scale_factor: &self.external_page_scale_factor_,
                device_viewport_rect: &self.device_viewport_rect_,
                device_viewport_rect_changed: &self.device_viewport_rect_changed_,
                viewport_property_ids: &self.viewport_property_ids_,
                scrollbar_ids: &mut self.element_id_to_scrollbar_layer_ids_,
                show_scrollbar_requests: &mut self.show_scrollbar_requests_,
            },
        )
    }
}
impl LayerTreeLayerFields<'_> {
    // Source: cc/trees/property_tree.cc:2371-2395. One source ScrollBy body,
    // shared by the ordinary tree entry and an explicit selected-layer callback.
    pub fn ScrollNodeByWithStore<H: mutation::LayerTreeScrollHost + ?Sized>(
        &mut self,
        id: i32,
        scroll: &Vector2dF,
        host: &mut H,
        storage: &mut dyn LayerTreeScrollStore,
    ) -> Vector2dF {
        let (tree, mut mutation) = self.property_trees.scroll_tree_mutation_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host,
            layer_list: storage,
            scrollbar_ids: self.scrollbar_ids,
            viewport: self.viewport_property_ids,
            page_scale: self.page_scale_factor,
            needs_update_draw_properties: self.needs_update_draw_properties,
            show_requests: self.show_scrollbar_requests,
        };
        tree.ScrollByNodeId(id, scroll, &mut facade, &mut mutation)
    }
    // Source: cc/trees/layer_tree_impl.cc:217-293. Same synchronous source
    // callback body; the selected id resolves only through its current receiver.
    pub fn DidUpdateScrollOffsetWithStore<H: mutation::LayerTreeScrollHost + ?Sized>(
        &mut self,
        id: ElementId,
        pushed: bool,
        host: &mut H,
        storage: &mut dyn LayerTreeScrollStore,
    ) {
        debug_assert!(self.lifecycle.AllowsPropertyTreeAccess());
        let (scroll_tree, mut mutation) = self.property_trees.scroll_tree_mutation_context();
        let mut facade = LayerTreeScrollFacade {
            id: self.id,
            host,
            layer_list: storage,
            scrollbar_ids: self.scrollbar_ids,
            viewport: self.viewport_property_ids,
            page_scale: self.page_scale_factor,
            needs_update_draw_properties: self.needs_update_draw_properties,
            show_requests: self.show_scrollbar_requests,
        };
        facade.DidUpdateScrollOffsetCore(id, pushed, scroll_tree, &mut mutation);
    }
}

// Source: cc/trees/layer_tree_impl.cc:3384-3400 (scoped updater lifecycle).
// The test caller supplies its actual current Picture as an action/lookup; no
// layer registry, snapshot or retained callback is introduced by this mapping.
pub fn WithScopedPictureImageMapUpdater(
    tree: &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTree,
    action: &mut compositor_layers::cc::layers::picture_layer_impl::RasterSourceTestingUpdate<'_>,
) {
    tree.BeginDiscardableImageMapUpdate();
    struct Guard<'a, 'b> {
        tree: &'a mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTree,
        action: &'a mut compositor_layers::cc::layers::picture_layer_impl::RasterSourceTestingUpdate<'b>,
        updates: Vec<i32>,
    }
    impl Drop for Guard<'_, '_> {
        fn drop(&mut self) {
            for id in &self.updates {
                self.action.Regenerate(*id, self.tree);
            }
            self.tree.EndDiscardableImageMapUpdate();
        }
    }
    let mut guard = Guard {
        tree,
        action,
        updates: Vec::new(),
    };
    guard.action.Run(guard.tree, &mut guard.updates);
}

impl LayerTreeLayerFields<'_> {
    pub fn reborrow(&mut self) -> LayerTreeLayerFields<'_> {
        LayerTreeLayerFields {
            id: self.id,
            source_frame_number: self.source_frame_number,
            discardable_image_map_updater: &mut *self.discardable_image_map_updater,
            property_trees: &mut *self.property_trees,
            needs_update_draw_properties: &mut *self.needs_update_draw_properties,
            lifecycle: self.lifecycle,
            device_scale_factor: self.device_scale_factor,
            display_color_spaces: self.display_color_spaces,
            page_scale_factor: self.page_scale_factor,
            external_page_scale_factor: self.external_page_scale_factor,
            device_viewport_rect: self.device_viewport_rect,
            device_viewport_rect_changed: self.device_viewport_rect_changed,
            viewport_property_ids: self.viewport_property_ids,
            scrollbar_ids: &mut *self.scrollbar_ids,
            show_scrollbar_requests: &mut *self.show_scrollbar_requests,
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:3384-3390.
    pub fn BeginDiscardableImageMapUpdate(&mut self, is_sync_tree: bool) {
        assert!(is_sync_tree);
        assert!(self.discardable_image_map_updater.is_none());
        *self.discardable_image_map_updater = Some(DiscardableImageMapUpdaterMarker);
    }
    // Source: cc/trees/layer_tree_impl.cc:3392-3400. End follows synchronous
    // regeneration performed by the same canonical scoped updater guard.
    pub fn EndDiscardableImageMapUpdate(&mut self) {
        *self.discardable_image_map_updater = None;
    }
}

impl LayerTreeImpl {
    /// Same resident lifecycle query used by a readonly native twin-layer call.
    pub fn LifecycleAllowsPropertyTreeAccess(&self) -> bool {
        self.lifecycle_.AllowsPropertyTreeAccess()
    }
}

impl ScrollbarControllerTree for LayerTreeImpl {
    fn InnerViewportScrollNode(&self) -> Option<&ScrollNode> {
        self.InnerViewportScrollNode()
    }
    fn OuterViewportScrollNode(&self) -> Option<&ScrollNode> {
        self.OuterViewportScrollNode()
    }
}

// Source: cc/trees/layer_tree_impl.cc:2445-2492. The source current scrollbar
// is explicit; conflicting orientation unregisters this same current pointer.
pub fn RegisterScrollbarWithContext(
    scrollbar: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase,
    context: &mut dyn compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarRegistrationContext,
) {
    let element = scrollbar.scroll_element_id();
    if element == ElementId::default() {
        return;
    }
    let orientation = scrollbar.orientation();
    let ids = context.RegistryMut().get_or_insert_with(element, ScrollbarLayerIds::default);
    let old = if orientation == ScrollbarOrientation::kHorizontal {
        ids.horizontal
    } else {
        ids.vertical
    };
    if old != -1 {
        UnregisterScrollbarWithContext(scrollbar, context);
    }
    let ids = context.RegistryMut().get_or_insert_with(element, ScrollbarLayerIds::default);
    if orientation == ScrollbarOrientation::kHorizontal {
        ids.horizontal = scrollbar.base().id();
    } else {
        ids.vertical = scrollbar.base().id();
    }
    if context.IsActiveTree() {
        context.DidRegisterScrollbarLayer(element, orientation);
    }
    if context.IsActiveTree()
        && scrollbar.is_overlay_scrollbar()
        && scrollbar.GetScrollbarAnimatorWithStyle(context) != ScrollbarAnimator::NO_ANIMATOR
    {
        if scrollbar.IsFluentOverlayScrollbarEnabledWithStyle(context) {
            scrollbar.SetOverlayScrollbarLayerOpacityAnimatedWithContext(0.0, false, context);
        }
        let opacity = scrollbar
            .base()
            .OpacityForPropertyTrees(context.PropertyTrees());
        context.RegisterScrollbarAnimationController(scrollbar, opacity);
    }
}
// Source: cc/trees/layer_tree_impl.cc:2494-2516.
pub fn UnregisterScrollbarWithContext(
    scrollbar: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase,
    context: &mut dyn compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarRegistrationContext,
) {
    let element = scrollbar.scroll_element_id();
    if element == ElementId::default() {
        return;
    }
    let orientation = scrollbar.orientation();
    let ids = context.RegistryMut().get_or_insert_with(element, ScrollbarLayerIds::default);
    if orientation == ScrollbarOrientation::kHorizontal {
        ids.horizontal = -1;
    } else {
        ids.vertical = -1;
    }
    if ids.horizontal == -1 && ids.vertical == -1 {
        context.RegistryMut().remove(&element);
    }
    if context.IsActiveTree() {
        context.DidUnregisterScrollbarLayer(scrollbar);
    }
}

/// Rust expression of native ScrollbarSet and its scoped current pointer.
/// The two ids come from the original registry; ordering uses the original
/// allocation identity just as native std::set<ScrollbarLayerImplBase*> does.
pub struct CurrentScrollbarInitializationClient<'a, 's> {
    pub tree: LayerTreeId,
    pub current_identity: usize,
    pub current: &'a mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase,
    pub remaining: &'a mut crate::cc::layers::layer_collections::LayerStorageRemaining<'s>,
    pub registry: &'a FlatMap<ElementId, ScrollbarLayerIds>,
    pub geometry:
        &'a mut dyn compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext,
}
impl CurrentScrollbarInitializationClient<'_, '_> {
    fn WithScrollbar<Output>(
        &mut self,
        id: &compositor_input::input_types::InputLayerId,
        callback: impl FnOnce(&mut dyn LayerTreeScrollbarGeometry) -> Output,
    ) -> Output {
        assert_eq!(
            id.tree, self.tree,
            "source scrollbar belongs to current tree"
        );
        if id.id == self.current.base().id() {
            callback(self.current)
        } else {
            let mut callback = Some(callback);
            let mut output = None;
            self.remaining
                .WithScrollbarGeometry(id.id, &mut |scrollbar| {
                    output = Some(callback.take().expect("one source pointer resolution")(
                        scrollbar,
                    ));
                });
            output.expect("registered scrollbar exists")
        }
    }
}
impl
    compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient
    for CurrentScrollbarInitializationClient<'_, '_>
{
    // Source: cc/trees/layer_tree_impl.cc:2518-2535.
    fn ScrollbarsFor(
        &mut self,
        element: ElementId,
    ) -> Vec<compositor_input::input_types::InputLayerId> {
        let mut result = ScrollbarSet::new();
        if let Some(ids) = self.registry.get(&element) {
            for id in [ids.horizontal, ids.vertical] {
                if id != -1 {
                    let identity = if id == self.current.base().id() {
                        Some(self.current_identity)
                    } else {
                        self.remaining.LayerObjectIdentity(id)
                    };
                    if let Some(object_identity) = identity {
                        result.insert(ScrollbarLayerHandle {
                            object_identity,
                            layer_id: id,
                        });
                    }
                }
            }
        }
        result
            .into_iter()
            .map(|layer| compositor_input::input_types::InputLayerId {
                tree: self.tree,
                id: layer.layer_id,
            })
            .collect()
    }
    fn Scrollbar_orientation(
        &mut self,
        id: &compositor_input::input_types::InputLayerId,
    ) -> ScrollbarOrientation {
        self.WithScrollbar(id, |layer| layer.orientation())
    }
    fn Scrollbar_is_overlay_scrollbar(
        &mut self,
        id: &compositor_input::input_types::InputLayerId,
    ) -> bool {
        assert_eq!(id.tree, self.tree);
        if id.id == self.current.base().id() {
            self.current.is_overlay_scrollbar()
        } else {
            // The geometry projection includes the native overlay flag; no alternate
            // subtype owner or cached registration metadata is needed.
            self.WithScrollbar(id, |layer| layer.is_overlay_scrollbar())
        }
    }
    fn Scrollbar_thumb_thickness_scale_factor(
        &mut self,
        id: &compositor_input::input_types::InputLayerId,
    ) -> f32 {
        self.WithScrollbar(id, |layer| layer.thumb_thickness_scale_factor())
    }
    fn Scrollbar_SetThumbThicknessScaleFactor(
        &mut self,
        id: &compositor_input::input_types::InputLayerId,
        value: f32,
    ) {
        assert_eq!(id.tree, self.tree);
        if id.id == self.current.base().id() {
            let (base, mut fields) = self.current.SplitGeometryFields();
            fields.SetThumbThicknessScaleFactor(base, value, self.geometry);
        } else {
            let geometry = &mut *self.geometry;
            self.remaining.WithScrollbarGeometry(id.id, &mut |layer| {
                layer.SetThumbThicknessScaleFactor(value, geometry)
            });
        }
    }
}
