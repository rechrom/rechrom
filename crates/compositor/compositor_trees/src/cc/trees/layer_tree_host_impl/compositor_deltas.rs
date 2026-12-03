// LayerTreeHostImpl: compositor deltas, animations and commit data
// (cc/trees/layer_tree_host_impl.cc:4431-5180).
    use super::*;
    // Source: cc/trees/layer_tree_host_impl.cc:4431-5180.
    // Existing canonical owner definitions excluded:4832-4834,4836-4842,4988-4994.
    use layerize_commit::geometry::PointF;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::kDefaultFrameIndex;
    use compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId;
    use compositor_input::input_types::InputScrollNodeId;
    use compositor_scheduler::TimeTicks;
    use crate::cc::trees::{
        compositor_commit_data::{CompositorCommitData, ScrollbarsUpdateInfo},
        property_tree::ScrollTree,
    };
    impl LayerTreeHostImpl {
        // Source: cc/trees/layer_tree_host_impl.cc:4432-4435.
        pub fn SetLayerTreeMutator(
            &mut self,
            mutator: Option<Box<crate::runtime::host_owners::LayerTreeMutator>>,
            context: &mut HostImplContext<'_>,
        ) {
            context
                .services
                .MutatorSetLayerTreeMutator(&mut self.mutator_host_, mutator);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4437-4440.
        pub fn SetPaintWorkletLayerPainter(
            &mut self,
            painter: Option<Box<crate::runtime::host_owners::PaintWorkletLayerPainter>>,
        ) {
            self.paint_worklet_painter_ = painter;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4442-4463.
        pub fn QueueImageDecode(
            &mut self,
            request_id: i32,
            image: &layerize_commit::paint::DrawImage,
            speculative: bool,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
            let paint_image = image.paint_image();
            context
                .services
                .TraceQueueImageDecode(paint_image, kDefaultFrameIndex);
            let params = self.GetTargetColorParams(paint_image.GetContentColorUsage(), context);
            let image_copy =
                context
                    .services
                    .CreateDrawImageForDecode(image, 1.0, kDefaultFrameIndex, params);
            let callback = HostImageDecodeCallback {
                target: self.AsWeakPtr(),
                request_id,
                speculative,
            };
            crate::runtime::host_types::QueueResidentImageDecode(
                &mut self.tile_manager_,
                &image_copy,
                callback,
                speculative,
                context,
            );
            crate::runtime::host_types::DisallowResidentImageCheckering(&mut self.tile_manager_, paint_image, context);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4465-4477.
        pub fn ImageDecodeFinished(
            &mut self,
            request_id: i32,
            speculative: bool,
            decode_succeeded: bool,
            context: &mut HostImplContext<'_>,
        ) {
            debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
            context.services.TraceHostImplGEvent(
                "disabled-by-default-cc.debug",
                "LayerTreeHostImpl::ImageDecodeFinished",
            );
            if !context.services.SendExplicitDecodeRequestsImmediately() {
                self.completed_image_decode_requests_
                    .push((request_id, decode_succeeded));
            }
            context.services.DelegateNotifyImageDecodeRequestFinished(
                self.delegate_,
                request_id,
                speculative,
                decode_succeeded,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4479-4484.
        pub fn TakeCompletedImageDecodeRequests(&mut self) -> Vec<(i32, bool)> {
            let result = std::mem::take(&mut self.completed_image_decode_requests_);
            self.completed_image_decode_requests_.clear();
            result
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4486-4491.
        pub fn TakeMutatorEvents(
            &mut self,
            context: &mut HostImplContext<'_>,
        ) -> Option<Box<crate::runtime::host_owners::MutatorEvents>> {
            let mut events = Some(
                context
                    .services
                    .MutatorCreateEvents(&mut self.mutator_host_),
            );
            std::mem::swap(&mut events, &mut self.mutator_events_);
            context
                .services
                .MutatorTakeTimeUpdatedEvents(&mut self.mutator_host_, events.as_deref_mut());
            events
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4493-4510.
        pub fn TakeUIResourceChanges(
            &mut self,
            require_full_sync: bool,
            context: &mut HostImplContext<'_>,
        ) -> UIResourceChangeMap<crate::cc::trees::layer_tree_impl::services::UIResourceId> {
            if require_full_sync {
                self.ui_resource_changes_.clear();
                if self
                    .settings_
                    .TreesInVizInClientProcess(context.services.SettingsFeatures())
                {
                    for (&uid, _) in self.ui_resource_map_.iter() {
                        self.ui_resource_changes_
                            .entry(uid)
                            .or_default()
                            .resource_created = true;
                    }
                }
            }
            std::mem::take(&mut self.ui_resource_changes_)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4512-4514.
        pub fn ClearHistory(&mut self, context: &mut HostImplContext<'_>) {
            context.services.DelegateClearHistory(self.delegate_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4516-4518.
        pub fn CommitDurationSampleCountForTesting(
            &self,
            context: &HostImplContext<'_>,
        ) -> usize {
            context
                .services
                .DelegateCommitDurationSampleCountForTesting(self.delegate_)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4520-4532.
        pub fn ClearCaches(&mut self, context: &mut HostImplContext<'_>) {
            ClearCachesForHost(
                &self.settings_,
                &mut self.tile_manager_,
                &mut self.image_decode_cache_holder_,
                &mut self.image_animation_controller_,
                context,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4534-4539.
        pub fn DidChangeScrollbarVisibility(&mut self, context: &mut HostImplContext<'_>) {
            self.SetNeedsCommit(context);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4541-4569.
        pub fn CleanUpTileManagerResources(&mut self, context: &mut HostImplContext<'_>) {
            debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
            crate::runtime::host_types::FinishResidentTileTasks(self, context);
            self.single_thread_synchronous_task_graph_runner_ = None;
            self.image_decode_cache_holder_ = None;
            self.raster_buffer_provider_ = None;
            self.pending_raster_queries_ = None;
            context
                .services
                .ResourcePoolInvalidateResources(self.resource_pool_.as_mut().unwrap());
            if let Some(sink) = self.layer_tree_frame_sink_ {
                if let Some(worker) = context.services.FrameSinkWorkerContextProvider(sink) {
                    let mut hold = context.services.LockRasterContext(worker);
                    context.services.RasterContextOrderingBarrier(&mut hold);
                }
                if let Some(compositor) = context.services.FrameSinkContextProvider(sink) {
                    context.services.ContextSupportFlushPendingWork(compositor);
                }
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4571-4637.
        pub fn ReleaseLayerTreeFrameSink(&mut self, context: &mut HostImplContext<'_>) {
            context
                .services
                .TraceHostImplGEvent("cc", "LayerTreeHostImpl::ReleaseLayerTreeFrameSink");
            let Some(sink) = self.layer_tree_frame_sink_ else {
                debug_assert!(!self.has_valid_layer_tree_frame_sink_);
                return;
            };
            self.has_valid_layer_tree_frame_sink_ = false;
            self.ReleaseTreeResources(context);
            if !self.settings_.trees_in_viz_in_viz_process {
                self.CleanUpTileManagerResources(context);
                self.resource_pool_ = None;
                self.ClearUIResources(context);
            }
            self.SetContextVisibility(false, context);
            context
                .services
                .FrameTrackersClearAll(&mut self.frame_trackers_);
            {
                let access = context.services.FrameSinkAccess(sink);
                let delegate = self.delegate_;
                let mut client = HostImplLiveFrameSinkClient {
                    delegate,
                    returns: self.ResourceReturnParts(),
                    services: access.callbacks,
                };
                access.sink.DetachFromClient(&mut client);
            }
            self.layer_tree_frame_sink_ = None;
            self.layer_context_ = None;
            {
                let mut client = UIResourceReleaseClient {
                    owner: self.owner_id_,
                    deleted: &mut self.deleted_ui_resources_,
                };
                context
                    .services
                    .ResourceProviderReleaseAllExportedResources(
                        self.resource_provider_.as_mut().unwrap(),
                        self.resource_pool_.as_deref_mut(),
                        true,
                        &mut client,
                    );
            }
            self.raster_caps_.use_gpu_rasterization = false;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4639-4698.
        pub fn InitializeFrameSink(
            &mut self,
            sink: HostImplFrameSinkId,
            context: &mut HostImplContext<'_>,
        ) -> bool {
            context
                .services
                .TraceHostImplGEvent("cc", "LayerTreeHostImpl::InitializeFrameSink");
            self.ReleaseLayerTreeFrameSink(context);
            let did_bind = {
                let weak = self.AsWeakPtr();
                let delegate = self.delegate_;
                let access = context.services.FrameSinkAccess(sink);
                let mut client = HostImplLiveFrameSinkClient {
                    delegate,
                    returns: self.ResourceReturnParts(),
                    services: access.callbacks,
                };
                access.sink.BindToClient(weak, &mut client)
            };
            if !did_bind {
                return false;
            }
            self.layer_tree_frame_sink_ = Some(sink);
            self.has_valid_layer_tree_frame_sink_ = true;
            if self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures())
            {
                let draw_mode = self.GetDrawMode(context);
                self.layer_context_ = Some(context.services.FrameSinkCreateLayerContext(
                    sink,
                    self.AsWeakPtr(),
                    draw_mode,
                    &self.settings_,
                ));
                if context
                    .services
                    .FrameSinkIdIsValid(&self.unbounded_frame_sink_id_)
                {
                    self.layer_context_
                        .as_mut()
                        .unwrap()
                        .SetUnboundedFrameSinkId(
                            &self.unbounded_frame_sink_id_,
                            &self.unbounded_local_surface_id_,
                        );
                }
            }
            self.UpdateRasterCapabilities(context);
            self.active_tree_
                .as_mut()
                .unwrap()
                .set_needs_update_draw_properties();
            if let Some(pending) = self.pending_tree_.as_mut() {
                pending.set_needs_update_draw_properties();
            }
            if !self.settings_.trees_in_viz_in_viz_process {
                let provider = context.services.FrameSinkContextProvider(sink);
                let runner = self.GetTaskRunner(context);
                self.resource_pool_ = Some(context.services.CreateResourcePool(
                    self.resource_provider_.as_mut().unwrap(),
                    provider,
                    runner,
                    TimeDelta::Seconds(5),
                    self.settings_.disallow_non_exact_resource_reuse,
                ));
                self.CreateTileManagerResources(context);
                self.RecreateTileResources(context);
            }
            let can_draw = self.CanDraw(context);
            context
                .services
                .OnCanDrawStateChanged(self.delegate_, can_draw);
            self.SetFullViewportDamage(context);
            self.SetRequiresHighResToDraw();
            use compositor_values::local_surface_id::LocalSurfaceId;
            if self.GetCurrentLocalSurfaceId(context).is_valid()
                && !self.settings_.trees_in_viz_in_viz_process
            {
                self.AllocateLocalSurfaceId();
            }
            true
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4700-4702.
        pub fn SetBeginFrameSource(
            &mut self,
            source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
            context: &mut HostImplContext<'_>,
        ) {
            SetBeginFrameSourceForLiveDelegate(self.delegate_, source, context.services);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4704-4706.
        pub fn DrawTransform(&self) -> &layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
            &self.external_transform_
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4708-4716.
        pub fn DidChangeBrowserControlsPosition(&mut self, context: &mut HostImplContext<'_>) {
            self.WithBrowserControls(context, |manager, client| {
                client.DidChangeBrowserControlsPosition(manager)
            });
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4718-4728.
        pub fn DidObserveScrollDelay(
            &mut self,
            source_frame_number: i32,
            scroll_delay: TimeDelta,
            scroll_timestamp: TimeTicks,
            context: &mut HostImplContext<'_>,
        ) {
            if !self.has_observed_first_scroll_delay_ {
                context.services.DelegateDidObserveFirstScrollDelay(
                    self.delegate_,
                    source_frame_number,
                    scroll_delay,
                    scroll_timestamp,
                );
                self.has_observed_first_scroll_delay_ = true;
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4730-4732.
        pub fn TopControlsHeight(&self) -> f32 {
            self.active_tree_.as_ref().unwrap().top_controls_height()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4734-4736.
        pub fn TopControlsMinHeight(&self) -> f32 {
            self.active_tree_
                .as_ref()
                .unwrap()
                .top_controls_min_height()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4738-4740.
        pub fn BottomControlsHeight(&self) -> f32 {
            self.active_tree_.as_ref().unwrap().bottom_controls_height()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4742-4744.
        pub fn BottomControlsMinHeight(&self) -> f32 {
            self.active_tree_
                .as_ref()
                .unwrap()
                .bottom_controls_min_height()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4746-4753.
        pub fn SetCurrentBrowserControlsShownRatio(
            &mut self,
            top: f32,
            bottom: f32,
            context: &mut HostImplContext<'_>,
        ) {
            if self.WithActiveTree(context, |tree, c| {
                tree.SetCurrentBrowserControlsShownRatio(top, bottom, c)
            }) {
                self.DidChangeBrowserControlsPosition(context);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4755-4757.
        pub fn CurrentTopControlsShownRatio(
            &mut self,
            context: &mut HostImplContext<'_>,
        ) -> f32 {
            self.WithActiveTree(context, |tree, c| tree.CurrentTopControlsShownRatio(c))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4759-4761.
        pub fn CurrentBottomControlsShownRatio(
            &mut self,
            context: &mut HostImplContext<'_>,
        ) -> f32 {
            self.WithActiveTree(context, |tree, c| tree.CurrentBottomControlsShownRatio(c))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4763-4765.
        pub fn ViewportScrollOffset(&mut self, context: &mut HostImplContext<'_>) -> PointF {
            self.WithViewport(context, |viewport, c| viewport.TotalScrollOffset(c))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4767-4769.
        pub fn MaxViewportScrollOffsetY(&mut self, context: &mut HostImplContext<'_>) -> f32 {
            self.WithViewport(context, |viewport, c| {
                viewport.MaxUserReachableTotalScrollOffsetY(c)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4771-4789.
        pub fn AutoScrollAnimationCreate(
            &mut self,
            scroll_node: InputScrollNodeId,
            target: &PointF,
            velocity: f32,
            context: &mut HostImplContext<'_>,
        ) {
            let animation_start_offset = self.CurrentBeginFrameArgs().interval;
            let tree = self.active_tree_.as_ref().unwrap();
            assert_eq!(tree.id, scroll_node.tree);
            let property_trees = tree.property_trees();
            let scroll_tree = property_trees.scroll_tree();
            let element_id = scroll_tree.Node(scroll_node.index).element_id;
            let current_offset =
                scroll_tree.current_scroll_offset(element_id, property_trees.state());
            context.services.MutatorImplOnlyAutoScrollAnimationCreate(
                &mut self.mutator_host_,
                element_id,
                target,
                current_offset,
                velocity,
                animation_start_offset,
            );
            self.SetNeedsOneBeginImplFrame(context);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4791-4823.
        pub fn ScrollAnimationCreate(
            &mut self,
            scroll_node: InputScrollNodeId,
            delta: &Vector2dF,
            delayed_by: TimeDelta,
            context: &mut HostImplContext<'_>,
        ) -> bool {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollAnimationCreate(
                    host,
                    &scroll_node,
                    delta,
                    delayed_by,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4825-4830.
        pub fn UpdateImageDecodingHints(
            &mut self,
            map: std::collections::BTreeMap<PaintImageId, HostImageDecodingMode>,
            context: &mut HostImplContext<'_>,
        ) {
            context
                .services
                .UpdateCheckerImageDecodingHints(&mut self.tile_manager_, map);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4844-4862.
        pub fn WillScrollContent(
            &mut self,
            element_id: ElementId,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::WillScrollContent(host, element_id)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4864-4970.
        pub fn DidScrollContent(
            &mut self,
            element_id: ElementId,
            animated: bool,
            scroll_delta: &Vector2dF,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntimeView(context, |host, view| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidScrollContent(
                    host,
                    view,
                    element_id,
                    animated,
                    scroll_delta,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4972-4976.
        pub fn DeviceScaleFactor(&self) -> f32 {
            if self.settings_.use_painted_device_scale_factor {
                self.active_tree_
                    .as_ref()
                    .unwrap()
                    .painted_device_scale_factor()
            } else {
                self.active_tree_.as_ref().unwrap().device_scale_factor()
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4978-4980.
        pub fn PageScaleFactor(&mut self, context: &mut HostImplContext<'_>) -> f32 {
            self.WithActiveTree(context, |tree, c| tree.page_scale_factor_for_scroll(c))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4982-4986.
        pub fn BindToInputHandler(&mut self, delegate: Box<crate::cc::input::input_handler::InputHandler>) {
            self.input_delegate_ = Some(delegate);
            self.input_delegate_
                .as_mut()
                .unwrap()
                .SetPrefersReducedMotion(self.prefers_reduced_motion_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4996-4999.
        pub fn SetVisualDeviceViewportSize(&mut self, size: &Size) {
            self.visual_device_viewport_size_ = *size;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5001-5003.
        pub fn VisualDeviceViewportSize(&self) -> Size {
            self.visual_device_viewport_size_
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5005-5014.
        pub fn SetPrefersReducedMotion(&mut self, value: bool) {
            if self.prefers_reduced_motion_ == value {
                return;
            }
            self.prefers_reduced_motion_ = value;
            if let Some(delegate) = self.input_delegate_.as_mut() {
                delegate.SetPrefersReducedMotion(self.prefers_reduced_motion_);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5016-5019.
        pub fn SetMayThrottleIfUndrawnFrames(&mut self, value: bool) {
            self.may_throttle_if_undrawn_frames_ = value;
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5021-5023.
        pub fn GetScrollTree(&mut self) -> &mut ScrollTree {
            self.active_tree_
                .as_mut()
                .unwrap()
                .property_trees_mut()
                .scroll_tree_mutable()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5025-5027.
        pub fn ScrollAnimationAbort(
            &mut self,
            element_id: ElementId,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollAnimationAbort(
                    host, element_id,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5029-5031.
        pub fn GetBrowserControlsTopOffset(&mut self, context: &mut HostImplContext<'_>) -> f32 {
            self.WithBrowserControls(context, |manager, client| manager.ControlsTopOffset(client))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5033-5035.
        pub fn ScrollBegin(&mut self, context: &mut HostImplContext<'_>) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollBegin(host)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5037-5040.
        pub fn ScrollEnd(&mut self, delta: &Vector2dF, context: &mut HostImplContext<'_>) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollEnd(host, delta)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5042-5046.
        pub fn StartScrollSequence(
            &mut self,
            sequence: crate::runtime::input::FrameSequenceTrackerType,
            thread: crate::runtime::input::SmoothEffectDrivingThread,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::StartScrollSequence(
                    host, sequence, thread,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5048-5050.
        pub fn StopSequence(
            &mut self,
            sequence: crate::runtime::input::FrameSequenceTrackerType,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::StopSequence(host, sequence)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5052-5054.
        pub fn PinchBegin(&mut self, context: &mut HostImplContext<'_>) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::PinchBegin(host)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5056-5058.
        pub fn PinchEnd(&mut self, context: &mut HostImplContext<'_>) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::PinchEnd(host)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5060-5067.
        pub fn ScrollbarAnimationMouseLeave(
            &mut self,
            id: ElementId,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollbarAnimationMouseLeave(
                    host, id,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5069-5077.
        pub fn ScrollbarAnimationMouseMove(
            &mut self,
            id: ElementId,
            point: PointF,
            context: &mut HostImplContext<'_>,
        ) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollbarAnimationMouseMove(
                    host, id, point,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5079-5088.
        pub fn ScrollbarAnimationMouseDown(
            &mut self,
            id: ElementId,
            context: &mut HostImplContext<'_>,
        ) -> bool {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollbarAnimationMouseDown(host, id)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5090-5098.
        pub fn ScrollbarAnimationMouseUp(
            &mut self,
            id: ElementId,
            context: &mut HostImplContext<'_>,
        ) -> bool {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollbarAnimationMouseUp(host, id)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5100-5103.
        pub fn TickScrollAnimations(&mut self, context: &mut HostImplContext<'_>) {
            self.WithInputRuntime(context, |host| {
                crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::TickScrollAnimations(host)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5105-5110.
        pub fn PredictViewportBoundsDelta(
            &mut self,
            current: f64,
            distance: Vector2dF,
            context: &mut HostImplContext<'_>,
        ) -> f64 {
            self.WithBrowserControls(context, |manager, client| {
                manager.PredictViewportBoundsDelta(client, current, distance)
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5112-5115.
        pub fn ElementHasImplOnlyScrollAnimation(
            &self,
            id: ElementId,
            context: &HostImplContext<'_>,
        ) -> bool {
            context
                .services
                .MutatorElementHasImplOnlyScrollAnimation(&self.mutator_host_, id)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5117-5126.
        pub fn UpdateImplAnimationScrollTargetWithDelta(
            &mut self,
            delta: Vector2dF,
            node_id: i32,
            delayed_by: TimeDelta,
            id: ElementId,
            context: &mut HostImplContext<'_>,
        ) -> Option<PointF> {
            self.WithInputRuntime(context,|host|crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::UpdateImplAnimationScrollTargetWithDelta(host,delta,node_id,delayed_by,id))
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5128-5130.
        pub fn HasAnimatedScrollbars(&self) -> bool {
            !self.scrollbar_animation_controllers_.is_empty()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5132-5153.
        pub fn UpdateChildLocalSurfaceId(&mut self, context: &mut HostImplContext<'_>) {
            use compositor_values::local_surface_id::LocalSurfaceId;
            if !self
                .active_tree_
                .as_ref()
                .unwrap()
                .local_surface_id_from_parent()
                .is_valid()
            {
                return;
            }
            context
                .services
                .ChildLocalSurfaceIdAllocatorUpdateFromParent(
                    &mut self.child_local_surface_id_allocator_,
                    self.active_tree_
                        .as_ref()
                        .unwrap()
                        .local_surface_id_from_parent(),
                );
            if self
                .active_tree_
                .as_mut()
                .unwrap()
                .TakeNewLocalSurfaceIdRequest()
            {
                self.AllocateLocalSurfaceId();
            }
            if self.evicted_local_surface_id_.is_valid()
                && context
                    .services
                    .LocalSurfaceIdIsNewerThanOrEmbeddingChanged(
                        self.GetCurrentLocalSurfaceId(context),
                        &self.evicted_local_surface_id_,
                    )
            {
                self.evicted_local_surface_id_ = Default::default();
                if let Some(provider) = self.resource_provider_.as_mut() {
                    context.services.ResourceProviderSetEvicted(provider, false);
                }
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5155-5158.
        pub fn ReturnResource(
            &mut self,
            resource: crate::runtime::resources::RasterReturnedResource,
            context: &mut HostImplContext<'_>,
        ) {
            context
                .services
                .DelegateReturnResource(self.delegate_, resource);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5160-5168.
        pub fn NotifyNewLocalSurfaceIdExpectedWhilePaused(
            &mut self,
            context: &mut HostImplContext<'_>,
        ) {
            if self.new_local_surface_id_expected_ {
                return;
            }
            self.new_local_surface_id_expected_ = true;
            if let Some(sink) = self.layer_tree_frame_sink_ {
                context
                    .services
                    .FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(sink);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5170-5180.
        pub fn CollectScrollbarUpdatesForCommit(&mut self, commit_data: &mut CompositorCommitData) {
            commit_data
                .scrollbars
                .reserve(self.scrollbar_animation_controllers_.len());
            for (&id, controller) in self.scrollbar_animation_controllers_.iter_mut() {
                let controller = controller
                    .as_mut()
                    .expect("source scrollbar controller dereference");
                if controller.visibility_changed() {
                    commit_data.scrollbars.push(ScrollbarsUpdateInfo {
                        element_id: id,
                        hidden: controller.ScrollbarsHidden(),
                    });
                    controller.ClearVisibilityChanged();
                }
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4459-4461.
        // Native continuation of the typed weak once-callback. The tile owner must
        // consume the payload once and call this on the compositor sequence.
        pub fn RunImageDecodeCallback(
            &mut self,
            callback: HostImageDecodeCallback,
            decode_succeeded: bool,
            context: &mut HostImplContext<'_>,
        ) {
            if !callback.target.IsValid() {
                return;
            }
            assert_eq!(
                callback.target.owner, self.owner_id_,
                "image decode callback routed to another HostImpl"
            );
            assert!(
                callback
                    .target
                    .alive
                    .ptr_eq(&std::sync::Arc::downgrade(&self.weak_factory_)),
                "image decode callback belongs to another HostImpl generation"
            );
            self.ImageDecodeFinished(
                callback.request_id,
                callback.speculative,
                decode_succeeded,
                context,
            );
        }
    }

    // Source: cc/trees/layer_tree_host_impl.cc:4700-4702.
    // One source body shared by the owner entry and synchronous binding callback.
    fn SetBeginFrameSourceForLiveDelegate(
        delegate: HostImplDelegateId,
        source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
        services: &mut dyn HostFrameSinkCallbackServices,
    ) {
        services.DelegateSetBeginFrameSource(delegate, source);
    }
    // Source: cc/trees/layer_tree_frame_sink_client.h:33-45;
    // cc/trees/layer_tree_host_impl.cc:4645,4598-4605.
    // This lexical facade holds only live sibling borrows. The external sink may
    // invoke these two callbacks synchronously during bind/detach, but cannot retain
    // the facade or access a HostImpl. Future callbacks use the separate weak ID.
    struct HostImplLiveFrameSinkClient<'a> {
        delegate: HostImplDelegateId,
        returns: super::draw_layers::HostImplResourceReturnParts<'a>,
        services: &'a mut dyn HostFrameSinkCallbackServices,
    }
    impl HostFrameSinkClientFacade for HostImplLiveFrameSinkClient<'_> {
        fn SetBeginFrameSource(
            &mut self,
            source: Option<&std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>>,
        ) {
            SetBeginFrameSourceForLiveDelegate(self.delegate, source, self.services);
        }
        fn ReclaimResources(
            &mut self,
            resources: Vec<crate::runtime::resources::RasterReturnedResource>,
        ) {
            super::draw_layers::ReclaimResourcesWithLiveParts(
                &mut self.returns,
                resources,
                self.services,
            );
        }
    }
