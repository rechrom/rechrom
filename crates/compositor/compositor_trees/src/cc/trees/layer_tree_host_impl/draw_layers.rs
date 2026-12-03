// LayerTreeHostImpl: DrawLayers, resource return and frame-sink state
// (cc/trees/layer_tree_host_impl.cc:1808-2395).
    use super::*;
    // Source: cc/trees/layer_tree_host_impl.cc:1808-2395.
    // Existing canonical definitions excluded: cc:1809-1863,1865-1877.
    use layerize_commit::geometry::RectF;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::kDefaultFrameIndex;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::WhichTree;
    use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList;
    use layerize_commit::property_types::ViewTransitionElementResourceId;
    impl LayerTreeHostImpl {
        // Source: cc/trees/layer_tree_host_impl.cc:1879-1885.
        pub fn SetTargetLocalSurfaceId(
            &mut self,
            id: &compositor_values::surface_id::LocalSurfaceId,
            context: &mut HostImplContext<'_>,
        ) {
            use compositor_values::local_surface_id::LocalSurfaceId;
            self.target_local_surface_id_ = id.clone();
            if let Some(layer_context) = self.layer_context_.as_mut() {
                if id.is_valid() {
                    context
                        .services
                        .LayerContextSetTargetLocalSurfaceId(layer_context, id);
                }
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1887-1899.
        pub fn BuildRasterQueue(
            &self,
            priority: compositor_scheduler::services::TreePriority,
            queue_type: HostRasterQueueType,
            context: &mut HostImplContext<'_>,
        ) -> Box<dyn crate::cc::tiles::raster_tile_priority_queue::RasterTilePriorityQueue>
        where
            <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
            context.services.TraceHostImplCEvent(
                "disabled-by-default-cc.debug",
                "LayerTreeHostImpl::BuildRasterQueue",
            );
            self.WithRasterQueueContext(context,|queries| {
                let active=HostPictureQueueLayers::new(queries.active.as_ref());
                let pending=HostPictureQueueLayers::new(queries.pending.as_ref().filter(|_|self.pending_tree_fully_painted_));
                <dyn crate::cc::tiles::raster_tile_priority_queue::RasterTilePriorityQueue>::Create(active,pending,priority,queue_type,queries)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1901-1912.
        pub fn BuildEvictionQueue(
            &self,
            context: &mut HostImplContext<'_>,
        ) -> Box<crate::cc::tiles::eviction_tile_priority_queue::EvictionTilePriorityQueue>
        where
            <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
            context.services.TraceHostImplCEvent(
                "disabled-by-default-cc.debug",
                "LayerTreeHostImpl::BuildEvictionQueue",
            );
            let mut queue = Box::new(
                crate::cc::tiles::eviction_tile_priority_queue::EvictionTilePriorityQueue::new(),
            );
            self.WithRasterQueueContext(context, |queries| {
                queue.Build(
                    HostPictureQueueLayers::new(queries.active.as_ref()),
                    HostPictureQueueLayers::new(queries.pending.as_ref()),
                    queries,
                );
            });
            queue
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1914-1920.
        pub fn CreateTilesWithResourceIterator(
            &mut self,
        ) -> crate::cc::tiles::tiles_with_resource_iterator::LayerResourceTileTraversal<'_> {
            // The source range contains pointers to these actual resident
            // pointees. The lending visitor keeps each mutable borrow scoped
            // to its source FindNext* traversal instead of retaining a pointer.
            crate::cc::tiles::tiles_with_resource_iterator::LayerResourceTileTraversal::FromResidentLayers(
                self.active_tree_.as_mut().unwrap().LayersForMutable(),
                self.pending_tree_.as_mut().map(|tree|tree.LayersForMutable()),
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1922-1932.
        pub fn GetDisplayColorSpaces(&self) -> compositor_values::display_color_spaces::RasterDisplayColorSpaces {
            if let Some(pending) = self.pending_tree_.as_ref() {
                return pending.display_color_spaces().clone();
            }
            if let Some(active) = self.active_tree_.as_ref() {
                return active.display_color_spaces().clone();
            }
            Default::default()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1934-1941.
        pub fn SetIsLikelyToRequireADraw(&mut self, value: bool) {
            self.is_likely_to_require_a_draw_ = value;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1943-1945.
        pub fn GetTileFormat(&self) -> compositor_resource::resource_types::SharedImageFormat {
            self.raster_caps_.tile_format
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1947-1968.
        pub fn GetTargetColorParams(
            &self,
            usage: ContentColorUsage,
            context: &mut HostImplContext<'_>,
        ) -> HostTargetColorParams<crate::runtime::resources::RasterColorSpace> {
            TargetColorParamsForHost(
                self.layer_tree_frame_sink_,
                usage,
                context.services,
                || self.GetDisplayColorSpaces(),
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1970-1988.
        // The source const method owns a mutable LRU. Rust takes the live mutable
        // owner explicitly; no interior-mutable wrapper or copied cache is needed.
        pub fn CheckColorSpaceContainsSrgb(&mut self, color_space: &crate::runtime::resources::RasterColorSpace) -> bool {
            // Source always passes CreateSRGB(); the external value capability
            // binds that fixed argument rather than a generalized color query.
            if color_space.GetPrimaryID() != HostColorSpacePrimaryID::CUSTOM {
                return color_space.ContainsSRGB();
            }
            if let Some(result) = self.contains_srgb_cache_.Get(color_space) {
                return *result;
            }
            let result = color_space.ContainsSRGB();
            self.contains_srgb_cache_.Put(color_space.clone(), result);
            result
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1990-1995.
        pub fn RequestImplSideInvalidationForCheckerImagedTiles(
            &mut self,
            context: &mut HostImplContext<'_>,
        ) {
            let needs_first_draw_on_activation = false;
            context
                .services
                .SetNeedsImplSideInvalidation(self.delegate_, needs_first_draw_on_activation);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1997-2007.
        pub fn GetFrameIndexForImage(&self, image: &crate::runtime::paint::CpuPaintImage, tree: WhichTree) -> usize {
            GetFrameIndexForImageForLiveParts(
                image,
                tree,
                &self.settings_,
                &self.image_animation_controller_,
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2009-2024.
        pub fn GetMSAASampleCountForRaster(
            &self,
            display_list: &crate::runtime::paint::ContentDisplayItemList<crate::runtime::skia::SkRegion>,
            context: &mut HostImplContext<'_>,
        ) -> i32 {
            RasterMSAASampleCountForHost(
                display_list,
                &self.raster_caps_,
                &self.settings_,
                || context.services.IsLowEndDevice(),
                || {
                    if let Some(tree) = self.pending_tree_.as_ref() {
                        tree.device_scale_factor()
                    } else {
                        self.active_tree_.as_ref().unwrap().device_scale_factor()
                    }
                },
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2026-2028.
        pub fn HasPendingTree(&self) -> bool {
            self.pending_tree_.is_some()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2030-2040.
        pub fn NotifyReadyToActivate(&mut self, context: &mut HostImplContext<'_>) {
            NotifyReadyToActivateForLiveParts(
                self.pending_tree_fully_painted_,
                self.delegate_,
                context.services,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2042-2049.
        pub fn NotifyReadyToDraw(&mut self, context: &mut HostImplContext<'_>) {
            NotifyReadyToDrawForLiveParts(
                &mut self.is_likely_to_require_a_draw_,
                self.delegate_,
                context.services,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2051-2066.
        pub fn NotifyAllTileTasksCompleted(&mut self, context: &mut HostImplContext<'_>) {
            NotifyAllTileTasksCompletedForLiveParts(
                &self.settings_,
                &self.global_tile_state_,
                &mut self.image_decode_cache_holder_,
                self.layer_tree_frame_sink_,
                &mut self.compositor_context_visibility_,
                &mut self.worker_context_visibility_,
                context.services,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2068-2108.
        pub fn NotifyTileStateChanged(
            &mut self,
            tile: &crate::cc::tiles::tile::Tile,
            update_damage: bool,
            set_needs_redraw: bool,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
            context
                .services
                .TraceHostImplCEvent("cc", "LayerTreeHostImpl::NotifyTileStateChanged");
            // Rust live-borrow mapping of source tile->tiling()->tree(): the
            // non-owning tiling pointer is an id, resolved only through these
            // actual resident PictureLayerImpl owners before a mutable borrow.
            let Some(tiling_id) = tile.tiling() else {
                return;
            };
            let find_tree = |tree: Option<&LayerTreeImpl>| {
                tree.and_then(|tree| tree.LayerById(tile.layer_id()))
                    .and_then(|layer| layer.AsPictureLayer())
                    .and_then(|picture| {
                        picture
                            .picture_layer_tiling_set()
                            .TilingByIdIfPresent(tiling_id)
                            .map(|tiling| tiling.tree())
                    })
            };
            let tile_tree = find_tree(self.pending_tree_.as_deref())
                .or_else(|| find_tree(self.active_tree_.as_deref()));
            let Some(tile_tree) = tile_tree else {
                return;
            };
            let is_pending_tree = tile_tree == WhichTree::PENDING_TREE;
            // The source virtual Picture callback needs the same actual tree,
            // tiling and services. Complete that call before borrowing the layer
            // again for the subsequent Viz transport query.
            let mut notify = |tree: &mut LayerTreeImpl, c: &mut LayerTreeContext<'_>| {
                crate::runtime::layer_context::WithPictureLayersContext(tree, c.host, |storage, picture_context| {
                    use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerStorage;
                    let Some(layer) = storage.LayerByIdMut(tile.layer_id()) else {
                        return false;
                    };
                    match layer {
                        crate::runtime::layer::CompositorLayer::Picture(layer) => {
                            use crate::cc::trees::layer_tree_impl::services::LayerTreePictureContext;
                            picture_context.WithPicture(|context| {
                                layer.NotifyTileStateChanged(
                                    tile,
                                    update_damage,
                                    &mut context.BaseContext(),
                                )
                            })
                        }
                        // Source cc/layers/layer_impl.h:169 base virtual is empty.
                        _ => {}
                    }
                    true
                })
            };
            let notified = if is_pending_tree {
                self.WithPendingTree(context, &mut notify)
            } else {
                self.WithActiveTree(context, &mut notify)
            };
            if !notified {
                return;
            }
            let tree = if is_pending_tree {
                self.pending_tree_.as_mut()
            } else {
                self.active_tree_.as_mut()
            };
            let layer_impl = tree.unwrap().LayerByIdMutable(tile.layer_id()).unwrap();
            if self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures())
                && !layer_impl
                    .AsPictureLayer()
                    .unwrap()
                    .should_batch_updated_tiles()
            {
                context.services.UpdateDisplayTile(
                    self.layer_context_.as_mut().unwrap(),
                    layer_impl.AsPictureLayer().unwrap(),
                    layer_impl
                        .AsPictureLayer()
                        .unwrap()
                        .picture_layer_tiling_set()
                        .TilingByIdIfPresent(tiling_id)
                        .map(|tiling| &**tiling)
                        .expect("native resident tile tiling"),
                    tile,
                    self.resource_provider_.as_mut().unwrap(),
                    self.layer_tree_frame_sink_.unwrap(),
                    update_damage,
                );
            }
            if set_needs_redraw
                && !context.services.DelegateIsInsideDraw(self.delegate_)
                && tile.required_for_draw()
            {
                self.SetNeedsRedraw(false, false, context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2110-2131.
        pub fn SetMemoryPolicy(
            &mut self,
            policy: &ManagedMemoryPolicy,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
            self.SetMemoryPolicyImpl(policy, context);
            if policy.bytes_limit_when_visible == 0
                && self.resource_pool_.is_some()
                && self.settings_.using_synchronous_renderer_compositor
            {
                self.ReleaseTileResources(context);
                self.CleanUpTileManagerResources(context);
                self.NotifyAllTileTasksCompleted(context);
                self.CreateTileManagerResources(context);
                self.RecreateTileResources(context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2133-2137.
        pub fn SetTreeActivationCallback(
            &mut self,
            callback: Option<compositor_values::task_runner::RepeatingClosure>,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
            self.tree_activation_callback_ = callback;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2139-2170.
        pub fn SetMemoryPolicyImpl(
            &mut self,
            policy: &ManagedMemoryPolicy,
            context: &mut HostImplContext<'_>,
        ) {
            if self.cached_managed_memory_policy_ == *policy {
                return;
            }
            let old_policy = self.ActualManagedMemoryPolicy(context);
            self.cached_managed_memory_policy_ = *policy;
            let actual_policy = self.ActualManagedMemoryPolicy(context);
            if old_policy == actual_policy {
                return;
            }
            self.UpdateTileManagerMemoryPolicy(actual_policy, context);
            let mut needs_commit = true;
            if self.visible_
                && actual_policy.bytes_limit_when_visible >= self.max_memory_needed_bytes_
                && old_policy.bytes_limit_when_visible >= self.max_memory_needed_bytes_
                && actual_policy.priority_cutoff_when_visible
                    == old_policy.priority_cutoff_when_visible
            {
                needs_commit = false;
            }
            if needs_commit {
                self.SetNeedsCommit(context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2172-2190.
        pub fn SetExternalTilePriorityConstraints(
            &mut self,
            viewport_rect: &Rect,
            _transform: &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            context: &mut HostImplContext<'_>,
        ) {
            let tile_priority_params_changed =
                self.viewport_rect_for_tile_priority_ != *viewport_rect;
            self.viewport_rect_for_tile_priority_ = *viewport_rect;
            if tile_priority_params_changed {
                self.active_tree_
                    .as_mut()
                    .unwrap()
                    .set_needs_update_draw_properties();
                if let Some(pending) = self.pending_tree_.as_mut() {
                    pending.set_needs_update_draw_properties();
                }
                self.SetFullViewportDamage(context);
                self.SetNeedsRedraw(false, false, context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2192-2194.
        pub fn DidReceiveCompositorFrameAck(&mut self, context: &mut HostImplContext<'_>) {
            context
                .services
                .DelegateDidReceiveCompositorFrameAckOnImplThread(self.delegate_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2196-2216.
        pub fn DidPresentCompositorFrame(
            &mut self,
            frame_token: u32,
            details: &crate::runtime::metadata::FrameTimingDetails,
            context: &mut HostImplContext<'_>,
        ) {
            let mut activated_callbacks = self.presentation_time_callbacks_.PopPendingCallbacks(
                frame_token,
                context.services.PresentationFeedbackFailed(details),
            );
            // Source: cc/trees/proxy_impl.cc:724-726. Rust lexical continuation:
            // run on the same Host before releasing this borrow, then post only
            // the original main callbacks and Scheduler feedback values.
            self.NotifyDidPresentCompositorFrameOnImplThread(
                frame_token,
                std::mem::take(&mut activated_callbacks.compositor_successful_callbacks),
                details,
                context,
            );
            context
                .services
                .DelegateDidPresentCompositorFrameOnImplThread(
                    self.delegate_,
                    frame_token,
                    activated_callbacks,
                    details,
                );
            let runner = self.GetTaskRunner(context);
            let task = HostImplPostedCompositorTask {
                target: self.AsWeakPtr(),
                kind: HostImplPostedCompositorTaskKind::LogAverageLagEvents {
                    frame_token,
                    details: details.clone(),
                },
            };
            context.services.PostCompositorTask(
                runner,
                compositor_values::task_runner::TaskLocation {
                    function: "LayerTreeHostImpl::DidPresentCompositorFrame",
                    file: "cc/trees/layer_tree_host_impl.cc",
                    line: 2212,
                },
                task,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2218-2222.
        pub fn LogAverageLagEvents(
            &mut self,
            frame_token: u32,
            details: &crate::runtime::metadata::FrameTimingDetails,
            context: &mut HostImplContext<'_>,
        ) {
            context.services.LagTrackingDidPresentCompositorFrame(
                &mut self.lag_tracking_manager_,
                frame_token,
                details,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2224-2227.
        pub fn NotifyCompositorMetricsTrackerResults(
            &mut self,
            results: &crate::runtime::host_metrics::CustomTrackerResults,
            context: &mut HostImplContext<'_>,
        ) {
            context
                .services
                .DelegateNotifyCompositorMetricsTrackerResults(self.delegate_, results);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2229-2231.
        pub fn DidNotNeedBeginFrame(&mut self, context: &mut HostImplContext<'_>) {
            context
                .services
                .FrameTrackersNotifyPauseFrameProduction(&mut self.frame_trackers_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2233-2263.
        pub fn ReclaimResources(
            &mut self,
            resources: Vec<crate::runtime::resources::RasterReturnedResource>,
            context: &mut HostImplContext<'_>,
        ) {
            ReclaimResourcesWithLiveParts(
                &mut self.ResourceReturnParts(),
                resources,
                context.services,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2265-2277.
        pub fn MaybeFlushPendingWork(&mut self, context: &mut HostImplContext<'_>) {
            MaybeFlushPendingWorkWithLiveParts(&self.ResourceReturnParts(), context.services);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2279-2333.
        pub fn OnDraw(
            &mut self,
            transform: &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            viewport: &Rect,
            resourceless_software_draw: bool,
            skip_draw: bool,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(!self.resourceless_software_draw_);
            let origin = self
                .active_tree_
                .as_ref()
                .unwrap()
                .internal_device_viewport()
                .origin();
            debug_assert!(origin.x() == 0 && origin.y() == 0);
            // Source: cc/trees/layer_tree_host_impl.cc:2289-2291.
            #[cfg(debug_assertions)]
            let mut sync_draw_reset =
                ScopedHostImplFlagReset::new(self, HostImplScopedFlag::DoingSyncDraw, true);
            #[cfg(debug_assertions)]
            let this = &mut *sync_draw_reset;
            #[cfg(not(debug_assertions))]
            let this = self;
            if skip_draw {
                context.services.DelegateOnDrawForLayerTreeFrameSink(
                    this.delegate_,
                    this.resourceless_software_draw_,
                    true,
                );
                return;
            }
            let transform_changed = this.external_transform_ != *transform;
            let viewport_changed = this.external_viewport_ != *viewport;
            this.external_transform_ = transform.clone();
            this.external_viewport_ = *viewport;
            {
                // Source: cc/trees/layer_tree_host_impl.cc:2305-2322.
                let mut resourceless_reset = ScopedHostImplFlagReset::new(
                    this,
                    HostImplScopedFlag::ResourcelessSoftwareDraw,
                    resourceless_software_draw,
                );
                let this = &mut *resourceless_reset;
                if transform_changed || viewport_changed || this.resourceless_software_draw_ {
                    this.SetFullViewportDamage(context);
                    this.SetNeedsRedraw(false, false, context);
                    this.active_tree_
                        .as_mut()
                        .unwrap()
                        .set_needs_update_draw_properties();
                }
                if resourceless_software_draw {
                    let can_draw = this.CanDraw(context);
                    context
                        .services
                        .OnCanDrawStateChanged(this.delegate_, can_draw);
                }
                context.services.DelegateOnDrawForLayerTreeFrameSink(
                    this.delegate_,
                    this.resourceless_software_draw_,
                    skip_draw,
                );
            }
            if resourceless_software_draw {
                this.active_tree_
                    .as_mut()
                    .unwrap()
                    .set_needs_update_draw_properties();
                let can_draw = this.CanDraw(context);
                context
                    .services
                    .OnCanDrawStateChanged(this.delegate_, can_draw);
                this.SetFullViewportDamage(context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2335-2352.
        pub fn OnCompositorFrameTransitionDirectiveProcessed(
            &mut self,
            sequence_id: u32,
            context: &mut HostImplContext<'_>,
        ) {
            let mut rects_for_this_sequence = HostViewTransitionElementResourceRects::new();
            if let Some(rects) = self.view_transition_content_rects_.get_mut(&sequence_id) {
                std::mem::swap(rects, &mut rects_for_this_sequence);
                self.view_transition_content_rects_.remove(&sequence_id);
            }
            context.services.DelegateNotifyTransitionRequestFinished(
                self.delegate_,
                sequence_id,
                rects_for_this_sequence,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2354-2359.
        pub fn SetViewTransitionContentRect(
            &mut self,
            sequence_id: u32,
            id: &ViewTransitionElementResourceId,
            rect: &RectF,
        ) {
            SetViewTransitionContentRectForHost(
                &mut self.view_transition_content_rects_,
                sequence_id,
                id,
                rect,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2361-2372.
        pub fn OnSurfaceEvicted(
            &mut self,
            id: &compositor_values::surface_id::LocalSurfaceId,
            context: &mut HostImplContext<'_>,
        ) {
            if context
                .services
                .LocalSurfaceIdIsNewerThanOrEmbeddingChanged(&self.target_local_surface_id_, id)
            {
                return;
            }
            self.evicted_local_surface_id_ = id.clone();
            context
                .services
                .ResourceProviderSetEvicted(self.resource_provider_.as_mut().unwrap(), true);
            let can_draw = self.CanDraw(context);
            context
                .services
                .OnCanDrawStateChanged(self.delegate_, can_draw);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2374-2380.
        pub fn ReportEventLatency(
            &mut self,
            args: &compositor_scheduler::begin_frame::BeginFrameArgs,
            latencies: Vec<crate::runtime::host_metrics::EventLatencyData>,
            context: &mut HostImplContext<'_>,
        ) {
            if context.services.HasCustomMetricRecorder() {
                context
                    .services
                    .CustomMetricRecorderReportEventLatency(args, latencies);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2382-2391.
        pub fn ReportScrollJankStats(
            &mut self,
            total_frames: u32,
            janky_frames: u32,
            _context: &mut HostImplContext<'_>,
        ) {
            assert!(janky_frames <= total_frames);
            #[cfg(target_os = "android")]
            if let Some(observer) = self.render_frame_metadata_observer_.as_mut() {
                _context
                    .services
                    .RenderFrameMetadataObserverReportScrollJankStats(
                        observer,
                        total_frames,
                        janky_frames,
                    );
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2393-2395.
        pub fn OnCanDrawStateChangedForTree(&mut self, context: &mut HostImplContext<'_>) {
            let can_draw = self.CanDraw(context);
            context
                .services
                .OnCanDrawStateChanged(self.delegate_, can_draw);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2233-2277.
        // Borrow-only language bridge shared by source owner entries and the scoped
        // frame-sink client. No field value or native owner state is cloned here.
        pub fn ResourceReturnParts(&mut self) -> HostImplResourceReturnParts<'_> {
            HostImplResourceReturnParts {
                owner: self.owner_id_,
                resource_provider: &mut self.resource_provider_,
                resource_pool: &mut self.resource_pool_,
                deleted_ui_resources: &mut self.deleted_ui_resources_,
                visible: &self.visible_,
                has_valid_sink: &self.has_valid_layer_tree_frame_sink_,
                sink: &self.layer_tree_frame_sink_,
                task_runner_provider: &self.task_runner_provider_,
                weak_factory: &self.weak_factory_,
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2212-2215,2259-2262.
        // Language bridge for source WeakPtr-bound once callbacks. The supplied
        // task is consumed once even if its target was destroyed before delivery.
        pub fn RunPostedCompositorTask(
            &mut self,
            task: HostImplPostedCompositorTask<crate::runtime::metadata::FrameTimingDetails>,
            context: &mut HostImplContext<'_>,
        ) {
            if !task.target.IsValid() {
                return;
            }
            assert_eq!(
                task.target.owner, self.owner_id_,
                "posted callback routed to another HostImpl"
            );
            assert!(
                task.target
                    .alive
                    .ptr_eq(&std::sync::Arc::downgrade(&self.weak_factory_)),
                "posted callback belongs to another HostImpl generation"
            );
            match task.kind {
                HostImplPostedCompositorTaskKind::LogAverageLagEvents {
                    frame_token,
                    details,
                } => self.LogAverageLagEvents(frame_token, &details, context),
                HostImplPostedCompositorTaskKind::MaybeFlushPendingWork => {
                    self.MaybeFlushPendingWork(context)
                }
            }
        }
    }
    // Source dependency: base/auto_reset.h:27-56, instantiated at
    // cc/trees/layer_tree_host_impl.cc:2289-2291,2305-2306. This local Rust guard owns
    // only its lexical mutable borrow, restoring source flags on return/unwind.
    // It stores no persistent owner reference and uses no interior mutability.
    enum HostImplScopedFlag {
        ResourcelessSoftwareDraw,
        #[cfg(debug_assertions)]
        DoingSyncDraw,
    }
    struct ScopedHostImplFlagReset<'a> {
        host: &'a mut LayerTreeHostImpl,
        flag: HostImplScopedFlag,
        old: bool,
    }
    impl<'a> ScopedHostImplFlagReset<'a> {
        fn new(host: &'a mut LayerTreeHostImpl, flag: HostImplScopedFlag, value: bool) -> Self {
            let target = match flag {
                HostImplScopedFlag::ResourcelessSoftwareDraw => {
                    &mut host.resourceless_software_draw_
                }
                #[cfg(debug_assertions)]
                HostImplScopedFlag::DoingSyncDraw => &mut host.doing_sync_draw_,
            };
            let old = std::mem::replace(target, value);
            Self { host, flag, old }
        }
    }
    impl std::ops::Deref for ScopedHostImplFlagReset<'_> {
        type Target = LayerTreeHostImpl;
        fn deref(&self) -> &Self::Target {
            self.host
        }
    }
    impl std::ops::DerefMut for ScopedHostImplFlagReset<'_> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.host
        }
    }
    impl Drop for ScopedHostImplFlagReset<'_> {
        fn drop(&mut self) {
            match self.flag {
                HostImplScopedFlag::ResourcelessSoftwareDraw => {
                    self.host.resourceless_software_draw_ = self.old
                }
                #[cfg(debug_assertions)]
                HostImplScopedFlag::DoingSyncDraw => self.host.doing_sync_draw_ = self.old,
            }
        }
    }

    // Source: cc/trees/layer_tree_host_impl.cc:2233-2277.
    // Live references to the exact resident siblings read/written by resource return.
    // The frame-sink client gets this narrow lexical borrow, never a HostImpl owner.
    pub struct HostImplResourceReturnParts<'a> {
        owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
        resource_provider: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
        resource_pool: &'a mut Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
        deleted_ui_resources:
            &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
        visible: &'a bool,
        has_valid_sink: &'a bool,
        sink: &'a Option<HostImplFrameSinkId>,
        task_runner_provider: &'a HostImplTaskRunnerProviderId,
        weak_factory: &'a std::sync::Arc<()>,
    }
    // Source: cc/trees/layer_tree_host_impl.h:797-802.
    // The existing owner GetTaskRunner entry delegates to this same source body.
    fn GetTaskRunnerForLiveProvider(
        provider: HostImplTaskRunnerProviderId,
        services: &dyn HostImplTaskRunnerServices,
    ) -> HostImplTaskRunnerId {
        debug_assert_ne!(provider.0, 0);
        if services.HasImplThread(provider) {
            services.ImplThreadTaskRunner(provider)
        } else {
            services.MainThreadTaskRunner(provider)
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2233-2263.
    pub fn ReclaimResourcesWithLiveParts(
        parts: &mut HostImplResourceReturnParts<'_>,
        resources: Vec<crate::runtime::resources::RasterReturnedResource>,
        services: &mut dyn HostImplResourceReturnServices,
    ) {
        let mut release_client = UIResourceReleaseClient {
            owner: parts.owner,
            deleted: parts.deleted_ui_resources,
        };
        services.ReceiveReturnsFromParent(
            parts.resource_provider.as_mut().unwrap(),
            resources,
            parts.resource_pool.as_deref_mut(),
            &mut release_client,
        );
        if let Some(pool) = parts.resource_pool.as_mut() {
            services.ResourcePoolReduceResourceUsage(pool);
        }
        MaybeFlushPendingWorkWithLiveParts(parts, services);
        let runner = GetTaskRunnerForLiveProvider(*parts.task_runner_provider, services);
        services.PostDelayedCompositorTask(
            runner,
            compositor_values::task_runner::TaskLocation {
                function: "LayerTreeHostImpl::ReclaimResources",
                file: "cc/trees/layer_tree_host_impl.cc",
                line: 2259,
            },
            HostImplPostedCompositorTask {
                target: HostImplWeak {
                    owner: parts.owner,
                    alive: std::sync::Arc::downgrade(parts.weak_factory),
                },
                kind: HostImplPostedCompositorTaskKind::MaybeFlushPendingWork,
            },
            TimeDelta::Seconds(1),
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2265-2277.
    fn MaybeFlushPendingWorkWithLiveParts(
        parts: &HostImplResourceReturnParts<'_>,
        services: &mut dyn HostImplResourceReturnServices,
    ) {
        if *parts.visible || !*parts.has_valid_sink {
            return;
        }
        let Some(compositor_context) = services.FrameSinkContextProvider(parts.sink.unwrap())
        else {
            return;
        };
        if !services.ContextHasSupport(compositor_context) {
            return;
        }
        services.ContextSupportFlushPendingWork(compositor_context);
    }
