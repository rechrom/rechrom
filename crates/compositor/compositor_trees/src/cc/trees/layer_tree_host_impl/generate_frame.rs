// LayerTreeHostImpl: GenerateCompositorFrame and frame submission
// (cc/trees/layer_tree_host_impl.cc:2396-3491).
    use super::*;
    // The phase bodies of GenerateCompositorFrame / DrawLayers, each over the
    // borrow split of LayerTreeHostImpl defined below.
    mod draw_submission;
    mod frame_generation;
    mod metadata_build;
    mod view_transition_metadata;
    mod view_transition_requests;
    // Translation status: complete
    // Source: cc/trees/layer_tree_host_impl.cc:2396-3491.
    // Canonical source control flow; external Viz values stay move-owned and typed.
    use crate::cc::trees::layer_tree_impl::services::LayerTreeViewTransitionRequest;
    use compositor_layers::cc::trees::damage_tracker::damage_context::DamageContext;
    use layerize_commit::geometry::SizeF;
    use crate::cc::layers::draw_mode::DrawMode;

    struct FrameResourcePassesWork<'a> {
        passes: &'a [Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>],
    }

    impl compositor_resource::frame_resource_export::FrameResourcePasses
        for FrameResourcePassesWork<'_>
    {
        type ResourceId = crate::cc::trees::layer_tree_impl::services::ResourceId;

        fn pass_count(&self) -> usize {
            self.passes.len()
        }

        fn quad_count(&self, pass_index: usize) -> usize {
            self.passes[pass_index].quad_count()
        }

        fn quad_resource_id(&self, pass_index: usize, quad_index: usize) -> Self::ResourceId {
            compositor_layers::cc::layers::layer_impl::context::LayerImplDrawQuad::resource_id(
                &self.passes[pass_index].quad_list[quad_index],
            )
        }
    }

    struct ViewTransitionSurfaceListWork<'a> {
        tree: &'a LayerTreeImpl,
        surface_ids: &'a [i32],
        tokens: &'a BTreeSet<compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken>,
    }

    impl ViewTransitionSurfaceListWork<'_> {

        fn surface_count(&self) -> usize {
            self.surface_ids.len()
        }

        fn surface_resource(&self, index: usize) -> Option<layerize_commit::property_types::ViewTransitionElementResourceId> {
            let id = self
                .tree
                .property_trees()
                .effect_tree()
                .Node(self.surface_ids[index])
                .view_transition_element_resource_id;
            id.IsValid().then_some(id)
        }

        fn resource_matches_capture_token(&self, resource: layerize_commit::property_types::ViewTransitionElementResourceId) -> bool {
            resource.MatchesToken(self.tokens)
        }

        fn render_pass_id(&self, index: usize) -> crate::runtime::frame::RenderPassId {
            self.tree
                .GetRenderSurface(self.surface_ids[index])
                .unwrap()
                .render_pass_id()
        }

        fn capture_render_pass_id(&self, index: usize) -> crate::runtime::frame::RenderPassId {
            self.tree
                .GetRenderSurface(self.surface_ids[index])
                .unwrap()
                .view_transition_capture_render_pass_id()
        }
    }

    struct FrameViewTransitionRequestWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a FrameData,
        context: &'a mut HostImplContext<'services>,
        metadata: &'a mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        requests: Vec<Box<layerize_commit::view_transition_request::ViewTransitionRequest>>,
        elements: Option<
            BTreeMap<
                layerize_commit::property_types::ViewTransitionElementResourceId,
                crate::runtime::frame::RenderPassId,
            >,
        >,
        display_colors: Option<compositor_values::display_color_spaces::RasterDisplayColorSpaces>,
    }

    impl<'a, 'services> FrameViewTransitionRequestWork<'a, 'services> {
        fn new(
            host: &'a mut LayerTreeHostImpl,
            frame: &'a FrameData,
            context: &'a mut HostImplContext<'services>,
            metadata: &'a mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        ) -> Self {
            Self {
                host,
                frame,
                context,
                metadata,
                requests: Vec::new(),
                elements: None,
                display_colors: None,
            }
        }
    }

    impl FrameViewTransitionRequestWork<'_, '_> {
        fn embeds_transition_directives(&mut self) -> bool {
            !self
                .host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
        }

        fn prepare_embedded_requests(&mut self) {
            let tokens = self.host.WithActiveTree(self.context, |tree, c| {
                tree.GetCaptureViewTransitionTokens(c)
            });
            let tree = self.host.active_tree_.as_deref().unwrap();
            self.elements = Some(
                view_transition_metadata::BuildViewTransitionElementMap(
                    &ViewTransitionSurfaceListWork {
                        tree,
                        surface_ids: self.frame.RenderSurfaceList(tree).unwrap(),
                        tokens: &tokens,
                    },
                )
                .0,
            );
            self.display_colors = Some(self.host.GetDisplayColorSpaces());
            self.requests = self
                .host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .TakeViewTransitionRequests(true);
        }

        fn embedded_request_count(&self) -> usize {
            self.requests.len()
        }

        fn resourceless_draw(&self) -> bool {
            self.host.resourceless_software_draw_
        }

        fn embedded_request_delays_deletion(&self, index: usize) -> bool {
            crate::runtime::host_owners::ViewTransitionRequest::delay_layer_tree_view_deletion(
                self.requests[index].as_ref(),
            )
        }

        fn embedded_request_animates_renderer(&self, index: usize) -> bool {
            crate::runtime::host_owners::ViewTransitionRequest::IsAnimateRenderer(self.requests[index].as_ref())
        }

        fn append_embedded_directive(&mut self, index: usize) {
            let request = &self.requests[index];
            self.metadata.transition_directives.push(
                self.context.services.ConstructTransitionDirective(
                    request,
                    self.elements.as_ref().unwrap(),
                    self.display_colors.as_ref().unwrap(),
                    crate::runtime::host_owners::ViewTransitionRequest::delay_layer_tree_view_deletion(request.as_ref()),
                ),
            );
        }

        fn notify_embedded_request_processed(&mut self, index: usize) {
            let sequence = self.requests[index].sequence_id();
            self.host
                .OnCompositorFrameTransitionDirectiveProcessed(sequence, self.context);
        }

        fn resident_request_count(&self) -> usize {
            self.host
                .active_tree_
                .as_deref()
                .unwrap()
                .view_transition_requests()
                .len()
        }

        fn mark_draw_properties_dirty(&mut self) {
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .set_needs_update_draw_properties();
        }

        fn resident_request_delays_deletion(&self, index: usize) -> bool {
            crate::runtime::host_owners::ViewTransitionRequest::delay_layer_tree_view_deletion(
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .view_transition_requests()[index]
                    .as_ref(),
            )
        }

        fn resident_request_animates_renderer(&self, index: usize) -> bool {
            crate::runtime::host_owners::ViewTransitionRequest::IsAnimateRenderer(
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .view_transition_requests()[index]
                    .as_ref(),
            )
        }

        fn notify_resident_request_processed(&mut self, index: usize) {
            let sequence = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .view_transition_requests()[index]
                .sequence_id();
            self.host
                .OnCompositorFrameTransitionDirectiveProcessed(sequence, self.context);
        }
    }

    struct CompositorMetadataWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a FrameData,
        context: &'a mut HostImplContext<'services>,
    }

    impl CompositorMetadataWork<'_, '_> {

        fn new_metadata(&mut self) -> viz_common::compositor_frame_metadata::CompositorFrameMetadata::<viz_common::SoftwareMetadataValues> {
            viz_common::compositor_frame_metadata::CompositorFrameMetadata::<viz_common::SoftwareMetadataValues>::default()
        }

        fn trees_in_viz_process(&self) -> bool {
            self.host.settings_.trees_in_viz_in_viz_process
        }

        fn set_client_frame_token(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.frame_token = self.host.next_frame_token_from_client_;
        }

        fn increment_and_set_frame_token(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.frame_token = self.context
                    .services
                    .IncrementFrameToken(&mut self.host.next_frame_token_);
        }

        fn populate_viewport_fields(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            let tree = self.host.active_tree_.as_deref().unwrap();
            metadata.device_scale_factor = tree.painted_device_scale_factor() * tree.device_scale_factor();
            metadata.page_scale_factor = tree.current_page_scale_factor_for_tree(true);
            metadata.scrollable_viewport_size = self.host
                    .WithActiveTree(self.context, |tree, c| tree.ScrollableViewportSize(c));
            if let Some(inner) = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .InnerViewportScrollNode()
            {
                metadata.visible_viewport_size = inner.container_bounds;
            }
            metadata.root_background_color = self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .background_color();
            metadata.may_throttle_if_undrawn_frames = self.host.may_throttle_if_undrawn_frames_;
        }

        fn register_presentation_callbacks(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            self.host
                .presentation_time_callbacks_
                .RegisterMainThreadCallbacks(
                    metadata.frame_token,
                    self.host
                        .active_tree_
                        .as_deref_mut()
                        .unwrap()
                        .TakePresentationCallbacks(),
                );
            self.host
                .presentation_time_callbacks_
                .RegisterMainThreadSuccessfulCallbacks(
                    metadata.frame_token,
                    self.host
                        .active_tree_
                        .as_deref_mut()
                        .unwrap()
                        .TakeSuccessfulPresentationCallbacks(),
                );
        }

        fn populate_activity_fields(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.is_handling_interaction = self.host.IsHandlingInteraction(self.context);
            let active_types = self
                .context
                .services
                .FrameSequenceTrackerActiveTypes(&mut self.host.frame_trackers_);
            metadata.is_handling_animation = self.context.services.HasMainThreadAnimation(&active_types)
                    || self
                        .context
                        .services
                        .HasCompositorThreadAnimation(&active_types);
        }

        fn copy_referenced_surfaces(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            let referenced = self.host.active_tree_.as_deref().unwrap().SurfaceRanges();
            for range in referenced {
                metadata.referenced_surfaces.push(range.clone());
            }
            if &self.host.last_draw_referenced_surfaces_ != referenced {
                self.host.last_draw_referenced_surfaces_ = referenced.clone();
            }
        }

        fn populate_page_scale_and_browser_controls(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.min_page_scale_factor = self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .min_page_scale_factor();
            if self
                .host
                .WithBrowserControls(self.context, |manager, client| {
                    manager.TopControlsHeight(client)
                })
                > 0.0
            {
                let visible = self
                    .host
                    .WithBrowserControls(self.context, |manager, client| {
                        manager.TopControlsHeight(client)
                    })
                    * self
                        .host
                        .WithBrowserControls(self.context, |manager, client| {
                            manager.TopControlsShownRatio(client)
                        });
                metadata.top_controls_visible_height = Some(visible);
                #[cfg(target_os = "android")]
                {
                    let top_tag = self
                        .host
                        .browser_controls_offset_manager_
                        .as_deref()
                        .unwrap()
                        .TopControlsOffsetTag();
                    let content_tag = self
                        .host
                        .browser_controls_offset_manager_
                        .as_deref()
                        .unwrap()
                        .ContentOffsetTag();
                    if !top_tag.IsEmpty() {
                        assert!(!content_tag.IsEmpty());
                        let mut offset = self
                            .host
                            .WithBrowserControls(self.context, |manager, client| {
                                manager.TopControlsHeight(client)
                            })
                            - visible;
                        if visible == 0.0 {
                            offset += self
                                .host
                                .browser_controls_offset_manager_
                                .as_deref()
                                .unwrap()
                                .TopControlsAdditionalHeight()
                                as f32;
                        }
                        metadata.offset_tag_values.push(crate::runtime::metadata::OffsetTagValue {
                            tag: top_tag,
                            offset: Vector2dF::new(0.0, -offset.round()),
                        });
                    }
                    if !content_tag.IsEmpty() {
                        let offset = self
                            .host
                            .WithBrowserControls(self.context, |manager, client| {
                                manager.TopControlsHeight(client)
                            })
                            - visible;
                        metadata.offset_tag_values.push(crate::runtime::metadata::OffsetTagValue {
                            tag: content_tag,
                            offset: Vector2dF::new(0.0, -offset.round()),
                        });
                    }
                }
            }
            #[cfg(target_os = "android")]
            if self
                .host
                .WithBrowserControls(self.context, |manager, client| {
                    manager.BottomControlsHeight(client)
                })
                > 0.0
            {
                let tag = self
                    .host
                    .browser_controls_offset_manager_
                    .as_deref()
                    .unwrap()
                    .BottomControlsOffsetTag();
                if !tag.IsEmpty() {
                    let visible = self
                        .host
                        .WithBrowserControls(self.context, |manager, client| {
                            manager.BottomControlsHeight(client)
                        })
                        * self
                            .host
                            .WithBrowserControls(self.context, |manager, client| {
                                manager.BottomControlsShownRatio(client)
                            });
                    let mut offset = self
                        .host
                        .WithBrowserControls(self.context, |manager, client| {
                            manager.BottomControlsHeight(client)
                        })
                        - visible;
                    if visible == 0.0 {
                        offset += self
                            .host
                            .browser_controls_offset_manager_
                            .as_deref()
                            .unwrap()
                            .BottomControlsAdditionalHeight()
                            as f32;
                    }
                    metadata.offset_tag_values.push(crate::runtime::metadata::OffsetTagValue {
                            tag: tag,
                            offset: Vector2dF::new(0.0, offset.round()),
                        });
                }
            }
        }

        fn populate_root_scroll_display_and_mobile(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            if self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .InnerViewportScrollNode()
                .is_some()
            {
                metadata.root_scroll_offset = self.host
                        .active_tree_
                        .as_deref()
                        .unwrap()
                        .TotalScrollOffset();
            }
            metadata.display_transform_hint = self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .display_transform_hint();
            metadata.is_mobile_optimized = self.host.WithActiveTree(self.context, |tree, c| {
                IsMobileOptimized(&HostTreeView { tree, context: c })
            });
        }

        fn populate_delegated_ink(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            if let Some(ink) = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .delegated_ink_metadata()
            {
                let mut copy = self.context.services.CloneDelegatedInkMetadata(ink);
                self.context.services.SetDelegatedInkFrameTime(
                    &mut copy,
                    self.host.CurrentBeginFrameArgs().frame_time,
                );
                self.context
                    .services
                    .TraceDelegatedInkOnCompositorFrame(&copy);
                metadata.delegated_ink_metadata = Some(copy);
            }
        }

        fn populate_capture_bounds(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.capture_bounds = self.host.CollectRegionCaptureBounds();
        }

        fn copy_client_tracked_element_rects(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.tracked_element_rects = self.host.tracked_element_rects_from_client_.clone();
        }

        fn collect_tracked_element_rects(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.tracked_element_rects = self.host.CollectTrackedElementRects(
                true,
                self.frame.tracked_element_status
                    == crate::cc::trees::frame_data::TrackedElementStatus::kHasTrackedElementsNeedingOcclusion,
            );
        }

        fn has_screenshot_destination(&self) -> bool {
            !self.host.screenshot_destination_.is_empty()
        }

        fn set_screenshot_destination(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.screenshot_destination = Some(self.host.screenshot_destination_);
        }

        fn trees_in_viz_client_process(&mut self) -> bool {
            self.host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
        }

        fn clear_screenshot_destination(&mut self) {
            self.host.screenshot_destination_ = UnguessableToken::default();
        }

        fn populate_draw_mode(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.is_software = self.host.GetDrawMode(self.context) != DrawMode::DRAW_MODE_HARDWARE;
        }
    }

    struct RenderMetadataWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a FrameData,
        context: &'a mut HostImplContext<'services>,
    }

    impl RenderMetadataWork<'_, '_> {

        fn new_metadata(&mut self) -> crate::cc::trees::render_frame_metadata::RenderFrameMetadata {
            crate::cc::trees::render_frame_metadata::RenderFrameMetadata::default()
        }

        fn populate_base_fields(&mut self, metadata: &mut crate::cc::trees::render_frame_metadata::RenderFrameMetadata) {
            metadata.root_scroll_offset = Some(
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .TotalScrollOffset(),
            );
            metadata.root_background_color = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .background_color();
            metadata.is_scroll_offset_at_top = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .TotalScrollOffset()
                .y()
                == 0.0;
            metadata.device_scale_factor = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .painted_device_scale_factor()
                * self
                    .host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .device_scale_factor();
            self.host.WithActiveTree(self.context, |tree, c| {
                tree.GetViewportSelection(&mut metadata.selection, c)
            });
            metadata.is_mobile_optimized = self.host.WithActiveTree(self.context, |tree, c| {
                IsMobileOptimized(&HostTreeView { tree, context: c })
            });
            let viewport = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .GetDeviceViewportWithExternal(self.host.external_viewport_);
            metadata.viewport_size_in_pixels = Size::new(viewport.width, viewport.height);
            metadata.page_scale_factor = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .current_page_scale_factor_for_tree(true);
            metadata.external_page_scale_factor = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .external_page_scale_factor();
            metadata.top_controls_height = self
                .host
                .WithBrowserControls(self.context, |manager, client| {
                    manager.TopControlsHeight(client)
                });
            metadata.top_controls_shown_ratio = self
                .host
                .WithBrowserControls(self.context, |manager, client| {
                    manager.TopControlsShownRatio(client)
                });
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                metadata.bottom_controls_height = self
                    .host
                    .WithBrowserControls(self.context, |manager, client| {
                        manager.BottomControlsHeight(client)
                    });
                metadata.bottom_controls_shown_ratio = self
                    .host
                    .WithBrowserControls(self.context, |manager, client| {
                        manager.BottomControlsShownRatio(client)
                    });
                metadata.top_controls_min_height_offset = self
                    .host
                    .browser_controls_offset_manager_
                    .as_deref()
                    .unwrap()
                    .TopControlsMinHeightOffset();
                metadata.bottom_controls_min_height_offset = self
                    .host
                    .browser_controls_offset_manager_
                    .as_deref()
                    .unwrap()
                    .BottomControlsMinHeightOffset();
                metadata.scrollable_viewport_size = self
                    .host
                    .WithActiveTree(self.context, |tree, c| tree.ScrollableViewportSize(c));
                metadata.min_page_scale_factor = self
                    .host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .min_page_scale_factor();
                metadata.max_page_scale_factor = self
                    .host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .max_page_scale_factor();
                metadata.root_layer_size =
                    self.host.active_tree_.as_deref().unwrap().ScrollableSize();
                if let Some(inner) = self
                    .host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .InnerViewportScrollNode()
                {
                    debug_assert!(self
                        .host
                        .active_tree_
                        .as_deref()
                        .unwrap()
                        .OuterViewportScrollNode()
                        .is_some());
                    metadata.root_overflow_y_hidden = !self
                        .host
                        .active_tree_
                        .as_deref()
                        .unwrap()
                        .OuterViewportScrollNode()
                        .unwrap()
                        .user_scrollable_vertical
                        || !inner.user_scrollable_vertical;
                }
                metadata.has_transparent_background = self
                    .frame
                    .render_passes
                    .last()
                    .unwrap()
                    .has_transparent_background;
                metadata.has_offset_tag = self
                    .host
                    .browser_controls_offset_manager_
                    .as_deref()
                    .unwrap()
                    .HasOffsetTag();
            }
        }

        fn tracked_element_status(&self) -> metadata_build::TrackedElementStatus {
            use metadata_build::TrackedElementStatus;
            match self.frame.tracked_element_status {
                crate::cc::trees::frame_data::TrackedElementStatus::kNone => {
                    TrackedElementStatus::None
                }
                crate::cc::trees::frame_data::TrackedElementStatus::kHasTrackedElements => {
                    TrackedElementStatus::Present
                }
                crate::cc::trees::frame_data::TrackedElementStatus::kHasTrackedElementsNeedingOcclusion => {
                    TrackedElementStatus::NeedsOcclusion
                }
            }
        }

        fn collect_tracked_element_rects(
            &mut self,
            metadata: &mut crate::cc::trees::render_frame_metadata::RenderFrameMetadata,
            needs_occlusion: bool,
        ) {
            metadata.tracked_element_rects =
                self.host.CollectTrackedElementRects(false, needs_occlusion);
        }

        fn has_previous_metadata(&self) -> bool {
            self.host.last_draw_render_frame_metadata_.is_some()
        }

        fn update_vertical_scroll_direction(&mut self, metadata: &mut crate::cc::trees::render_frame_metadata::RenderFrameMetadata) -> bool {
            let last = self
                .host
                .last_draw_render_frame_metadata_
                .as_ref()
                .expect("previous metadata");
            let old_y = last.root_scroll_offset.unwrap_or_default().y();
            let new_y = metadata.root_scroll_offset.unwrap().y();
            if MathUtil::IsWithinEpsilon(old_y, new_y) {
                return false;
            }
            let direction = if old_y < new_y {
                VerticalScrollDirection::kDown
            } else {
                VerticalScrollDirection::kUp
            };
            if self.host.last_vertical_scroll_direction_ == direction {
                return false;
            }
            metadata.new_vertical_scroll_direction = direction;
            true
        }

        fn previous_metadata_requires_new_local_surface_id(
            &mut self,
            metadata: &crate::cc::trees::render_frame_metadata::RenderFrameMetadata,
        ) -> bool {
            let last = self
                .host
                .last_draw_render_frame_metadata_
                .as_ref()
                .expect("previous metadata");
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                last.top_controls_height != metadata.top_controls_height
                    || last.top_controls_shown_ratio != metadata.top_controls_shown_ratio
                    || last.tracked_element_rects != metadata.tracked_element_rects
            }
            #[cfg(target_os = "android")]
            {
                let mut allocate = last.top_controls_height != metadata.top_controls_height
                    || last.bottom_controls_height != metadata.bottom_controls_height
                    || last.selection != metadata.selection
                    || last.has_transparent_background != metadata.has_transparent_background;
                allocate |= last.has_offset_tag && !metadata.has_offset_tag;
                if !self
                    .host
                    .browser_controls_offset_manager_
                    .as_deref()
                    .unwrap()
                    .HasOffsetTag()
                {
                    allocate |= last.top_controls_shown_ratio != metadata.top_controls_shown_ratio
                        || last.bottom_controls_shown_ratio != metadata.bottom_controls_shown_ratio;
                }
                allocate
            }
            #[cfg(target_os = "ios")]
            {
                last.top_controls_height != metadata.top_controls_height
                    || last.top_controls_shown_ratio != metadata.top_controls_shown_ratio
                    || last.bottom_controls_height != metadata.bottom_controls_height
                    || last.bottom_controls_shown_ratio != metadata.bottom_controls_shown_ratio
                    || last.selection != metadata.selection
                    || last.has_transparent_background != metadata.has_transparent_background
            }
        }

        fn current_local_surface_id_is_valid(&mut self) -> bool {
            self.host.GetCurrentLocalSurfaceId(self.context).is_valid()
        }

        fn trees_in_viz_process(&self) -> bool {
            self.host.settings_.trees_in_viz_in_viz_process
        }

        fn allocate_local_surface_id(&mut self) {
            self.host.AllocateLocalSurfaceId();
        }

        fn set_current_local_surface_id(&mut self, metadata: &mut crate::cc::trees::render_frame_metadata::RenderFrameMetadata) {
            metadata.local_surface_id =
                Some(self.host.GetCurrentLocalSurfaceId(self.context).clone());
        }

        fn set_primary_main_frame_item_sequence_number(&mut self, metadata: &mut crate::cc::trees::render_frame_metadata::RenderFrameMetadata) {
            metadata.primary_main_frame_item_sequence_number = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .primary_main_frame_item_sequence_number();
        }
    }

    struct FrameGenerationWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        context: &'a mut HostImplContext<'services>,
    }

    impl<'a, 'services> FrameGenerationWork<'a, 'services> {
        fn new(
            host: &'a mut LayerTreeHostImpl,
            frame: &'a mut FrameData,
            context: &'a mut HostImplContext<'services>,
        ) -> Self {
            Self {
                host,
                frame,
                context,
            }
        }
    }

    impl FrameGenerationWork<'_, '_> {

        fn trees_in_viz_process(&self) -> bool {
            self.host.settings_.trees_in_viz_in_viz_process
        }

        fn record_memory_history(&mut self) {
            self.host.memory_history_.as_deref_mut().unwrap().SaveEntry(
                self.context
                    .services
                    .TileManagerMemoryStats(&self.host.tile_manager_),
            );
        }

        fn debug_rects_enabled(&self) -> bool {
            self.host.debug_state_.ShowDebugRects()
        }

        fn save_debug_rects(&mut self) {
            let tree = self.host.active_tree_.as_deref_mut().unwrap();
            let hud = tree
                .hud_layer()
                .map(|layer| crate::runtime::layer::CompositorLayer::id(layer));
            let have_scroll_event_handlers = tree.have_scroll_event_handlers();
            let state = tree.RenderPassState();
            let mut debug_context = crate::runtime::debug::DebugContext::new(HostDebugDrawState {
                layers: state.layer_list,
                have_scroll_event_handlers,
            });
            self.host
                .debug_rect_history_
                .as_deref_mut()
                .unwrap()
                .SaveDebugRectsForCurrentFrame(
                    &mut debug_context,
                    state.property_trees,
                    hud,
                    state.render_surface_list,
                    &self.host.debug_state_,
                );
        }

        fn trace_scroll_delta_and_reset(&mut self) {
            self.context
                .services
                .TraceScrollDeltaThisFrame(self.host.scroll_accumulated_this_frame_);
            self.host.scroll_accumulated_this_frame_ = Vector2dF::default();
        }

        fn is_new_trace(&mut self) -> bool {
            self.context.services.IsNewTrace()
        }

        fn begin_layer_tracing(&mut self) {
            if let Some(tree) = self.host.pending_tree_.as_deref_mut() {
                for layer in tree.begin_mut() {
                    crate::runtime::layer::DidBeginTracing(layer);
                }
            }
            for layer in self.host.active_tree_.as_deref_mut().unwrap().begin_mut() {
                crate::runtime::layer::DidBeginTracing(layer);
            }
        }

        fn frame_viewer_trace_enabled(&mut self) -> bool {
            self.context.services.HostTraceCategoryEnabled(
                "disabled-by-default-cc.debug,disabled-by-default-viz.quads,disabled-by-default-devtools.timeline.layers",
            )
        }

        fn trace_frame_viewer_snapshot(&mut self) {
            let value = self.host.AsValueWithFrame(Some(self.frame), self.context);
            self.context
                .services
                .TraceFrameViewerSnapshot(self.host.id_, &value);
        }

        fn update_hud(&mut self) {
            // GetDrawMode is intentionally evaluated even when no HUD layer exists.
            let draw_mode = self.host.GetDrawMode(self.context);
            if let Some(hud) = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .hud_layer()
                .map(|layer| crate::runtime::layer::CompositorLayer::id(layer))
            {
                let layer = self
                    .host
                    .active_tree_
                    .as_deref_mut()
                    .unwrap()
                    .LayerByIdMutable(hud)
                    .unwrap();
                self.context.services.UpdateHudTexture(
                    layer,
                    draw_mode,
                    self.host.layer_tree_frame_sink_.unwrap(),
                    self.host.resource_provider_.as_deref_mut(),
                    &self.host.raster_caps_,
                    &mut self.frame.render_passes,
                );
            }
        }

        fn make_metadata(&mut self) -> viz_common::compositor_frame_metadata::CompositorFrameMetadata::<viz_common::SoftwareMetadataValues> {
            self.host
                .MakeCompositorFrameMetadata(self.frame, self.context)
        }

        fn process_view_transition_requests(
            &mut self,
            metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
        ) -> view_transition_requests::ViewTransitionRequestResult {
            view_transition_requests::ProcessViewTransitionRequests(
                &mut FrameViewTransitionRequestWork::new(
                    self.host,
                    self.frame,
                    self.context,
                    metadata,
                ),
            )
        }

        fn populate_content_color_usage(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            self.host.WithActiveTree(self.context, |tree, c| {
                PopulateMetadataContentColorUsage(
                    &HostTreeView { tree, context: c },
                    self.frame,
                    metadata,
                )
            });
        }

        fn set_shared_element_resources(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.has_shared_element_resources = self.frame.has_shared_element_resources;
        }

        fn set_frame_deadline(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>, force_240_frames: bool) {
            let frame_deadline = if force_240_frames {
                240
            } else {
                self.frame.deadline_in_frames.unwrap_or(0)
            };
            metadata.deadline = self.context.services.MakeFrameDeadline(
                self.host.CurrentBeginFrameArgs().frame_time,
                frame_deadline,
                self.host.CurrentBeginFrameArgs().interval,
                self.frame.use_default_lower_bound_deadline,
            );
        }

        fn populate_interval_metadata(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            metadata.frame_interval_inputs.frame_time = self.host.CurrentBeginFrameArgs().frame_time;
            metadata.frame_interval_inputs.has_input = self.host.has_input_for_frame_interval_;
            metadata.frame_interval_inputs.has_user_input = self.host.has_non_fling_input_since_last_frame_;
            self.host.has_non_fling_input_since_last_frame_ = false;
            use compositor_draw::metadata_interval_policy::{
                AnimatedImageDuration, ContentIntervalKind, PlanMetadataContentIntervals,
            };
            let interval_plan = PlanMetadataContentIntervals(
                &mut self.frame.damage_reasons,
                &self.frame.video_layer_preferred_intervals,
                self.host.frame_max_scroll_delta_,
                self.host.begin_frame_time_delta_,
                self.host.settings_.trees_in_viz_in_viz_process,
                || {
                    self.host
                        .image_animation_controller_
                        .as_mut()
                        .expect("image animation controller")
                        .GetConsistentContentFrameDuration()
                        .map(|duration| AnimatedImageDuration {
                            frame_duration: duration.frame_duration,
                            num_images: duration.num_images,
                        })
                },
            );
            if let Some(speed) = interval_plan.major_scroll_speed {
                metadata.frame_interval_inputs.major_scroll_speed_in_pixels_per_second = speed;
            }
            for interval in interval_plan.intervals {
                let kind = match interval.kind {
                    ContentIntervalKind::CompositorScroll => {
                        HostContentFrameIntervalType::kCompositorScroll
                    }
                    ContentIntervalKind::Video => HostContentFrameIntervalType::kVideo,
                    ContentIntervalKind::AnimatingImage => {
                        HostContentFrameIntervalType::kAnimatingImage
                    }
                    ContentIntervalKind::ScrollbarFadeOutAnimation => {
                        HostContentFrameIntervalType::kScrollBarFadeOutAnimation
                    }
                };
                metadata
                    .frame_interval_inputs
                    .content_interval_info
                    .push(crate::runtime::metadata::ContentFrameIntervalInfo {
                        kind,
                        frame_interval: interval.duration,
                        duplicate_count: interval.duplicate_count,
                    });
            }
        }

        fn finalize_pre_observer_metadata(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            if self.frame.trees_in_viz_timing_details.is_some()
                && self.host.settings_.trees_in_viz_in_viz_process
            {
                metadata.trees_in_viz_timing_details = self.frame
                        .trees_in_viz_timing_details
                        .as_ref()
                        .unwrap()
                        .clone();
            }
            metadata.frame_interval_inputs.has_only_content_frame_interval_updates = self.frame.damage_reasons.empty();
            metadata.activation_dependencies = std::mem::take(
                &mut self.frame.activation_dependencies,
            );
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .FinishSwapPromises(metadata);
            debug_assert_eq!(
                metadata.frame_token,
                self.host.next_frame_token(self.context)
            );
        }

        fn has_render_frame_metadata_observer(&self) -> bool {
            self.host.render_frame_metadata_observer_.is_some()
        }

        fn process_render_frame_metadata(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            self.host.last_draw_render_frame_metadata_ =
                Some(self.host.MakeRenderFrameMetadata(self.frame, self.context));
            if let Some(ink) = metadata.delegated_ink_metadata.as_deref() {
                self.host
                    .last_draw_render_frame_metadata_
                    .as_mut()
                    .unwrap()
                    .delegated_ink_metadata = Some(
                    crate::cc::trees::render_frame_metadata::DelegatedInkBrowserMetadata::new(
                        self.context.services.DelegatedInkIsHovering(ink),
                    ),
                );
            }
            if self
                .host
                .last_draw_render_frame_metadata_
                .as_ref()
                .unwrap()
                .new_vertical_scroll_direction
                != crate::cc::trees::render_frame_metadata::VerticalScrollDirection::kNull
            {
                self.host.last_vertical_scroll_direction_ = self
                    .host
                    .last_draw_render_frame_metadata_
                    .as_ref()
                    .unwrap()
                    .new_vertical_scroll_direction;
            }
            if let Some(observer) = self.host.render_frame_metadata_observer_.as_deref_mut() {
                debug_assert!(!self.host.settings_.trees_in_viz_in_viz_process);
                self.context.services.ObserveRenderFrameSubmission(
                    observer,
                    self.host.last_draw_render_frame_metadata_.as_ref().unwrap(),
                    metadata,
                    self.host
                        .active_tree_
                        .as_deref_mut()
                        .unwrap()
                        .TakeForceSendMetadataRequest(),
                );
            }
            if self.host.settings_.trees_in_viz_in_viz_process {
                metadata.send_frame_token_to_embedder = self.host.send_frame_token_to_embedder_;
            }
        }

        fn commits_to_active_tree(&self) -> bool {
            self.host.CommitsToActiveTree()
        }

        fn metadata_has_latency(&self, metadata: &viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) -> bool {
            !metadata.latency_info.is_empty()
        }

        fn annotate_latency(&mut self, metadata: &mut viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) {
            let time = self.context.services.MonotonicTimeNow();
            self.host.ApplyFirstScrollTracking(
                &metadata.latency_info[0],
                metadata.frame_token,
                self.context,
            );
            for latency in &mut metadata.latency_info {
                self.context
                    .services
                    .AddRendererSwapLatencyTimestamp(latency, time);
            }
        }

        fn has_unbounded_render_passes(&self) -> bool {
            !self.frame.unbounded_render_passes.is_empty()
        }

        fn has_unbounded_frame_sink_handler(&self) -> bool {
            self.host.unbounded_frame_sink_handler_.is_some()
        }

        fn submit_unbounded_frame(&mut self) {
            assert!(!self
                .host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures()));
            assert!(self.host.settings_.enable_unbounded_element);
            let mut unbounded = crate::runtime::host_types::CpuFrame::default();
            let mut unbounded_metadata = self
                .host
                .MakeCompositorFrameMetadata(self.frame, self.context);
            unbounded_metadata.begin_frame_ack = self.frame.begin_frame_ack.clone();
            unbounded.metadata = unbounded_metadata;
            unbounded.render_pass_list = std::mem::take(&mut self.frame.unbounded_render_passes);
            LayerTreeHostImpl::PopulateFrameResources(
                &mut unbounded,
                None,
                self.host.resource_provider_.as_deref_mut().unwrap(),
                self.host.layer_tree_frame_sink_.unwrap(),
                self.context,
            );
            let mut returns = HostUnboundedResourceReturn {
                provider: self.host.resource_provider_.as_deref_mut().unwrap(),
                pool: self.host.resource_pool_.as_deref_mut(),
                release: UIResourceReleaseClient {
                    owner: self.host.owner_id_,
                    deleted: &mut self.host.deleted_ui_resources_,
                },
                services: self.context.services,
            };
            self.host
                .unbounded_frame_sink_handler_
                .as_mut()
                .unwrap()
                .SubmitFrame(unbounded, &mut returns);
        }

        fn finalize_frame(&mut self, mut metadata: viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>) -> crate::runtime::host_types::CpuFrame {
            // BeginFrameAck::IsSequenceValid (components/viz/common/frame_sinks/begin_frame_args.h).
            debug_assert!(
                self.frame.begin_frame_ack.frame_id.sequence_number
                    >= compositor_scheduler::begin_frame::BeginFrameArgs::kStartingFrameNumber
            );
            metadata.begin_frame_ack = self.frame.begin_frame_ack.clone();
            let mut compositor_frame = crate::runtime::host_types::CpuFrame::default();
            compositor_frame.metadata = metadata;
            LayerTreeHostImpl::PopulateFrameResources(
                &mut compositor_frame,
                Some(&self.frame.render_passes),
                self.host.resource_provider_.as_deref_mut().unwrap(),
                self.host.layer_tree_frame_sink_.unwrap(),
                self.context,
            );
            compositor_frame.render_pass_list = std::mem::take(&mut self.frame.render_passes);
            assert!(
                !self.host.settings_.single_thread_proxy_scheduler
                    || self
                        .host
                        .active_tree_
                        .as_deref()
                        .unwrap()
                        .local_surface_id_from_parent()
                        .is_valid()
            );
            if !self.host.settings_.trees_in_viz_in_viz_process {
                let id = self.host.GetCurrentLocalSurfaceId(self.context);
                self.context.services.FrameSinkSetCurrentLocalSurfaceId(
                    self.host.layer_tree_frame_sink_.unwrap(),
                    id,
                );
            }
            self.host.last_draw_local_surface_id_ =
                self.host.GetCurrentLocalSurfaceId(self.context).clone();
            if let Some(name) = self.context.services.GetClientNameForMetrics() {
                let total = compositor_frame
                    .render_pass_list
                    .iter()
                    .map(|pass| pass.quad_count())
                    .sum();
                self.context
                    .services
                    .RecordCompositorFrameQuadCount(name, total);
            }
            compositor_frame
        }
    }

    struct FrameDrawSubmissionWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        context: &'a mut HostImplContext<'services>,
        compositor_frame: Option<crate::runtime::host_types::CpuFrame>,
        frame_token: u32,
        debug_begin_frame_ack: Option<compositor_scheduler::begin_frame::BeginFrameId>,
        events_metrics: Option<crate::runtime::input::EventMetricsSet>,
        normalized_invalidated_area: Option<f32>,
        submit_time: TimeTicks,
        trees_in_viz_submit_time: TimeTicks,
    }

    impl<'a, 'services> FrameDrawSubmissionWork<'a, 'services> {
        fn new(
            host: &'a mut LayerTreeHostImpl,
            frame: &'a mut FrameData,
            context: &'a mut HostImplContext<'services>,
        ) -> Self {
            Self {
                host,
                frame,
                context,
                compositor_frame: None,
                frame_token: 0,
                debug_begin_frame_ack: None,
                events_metrics: None,
                normalized_invalidated_area: None,
                submit_time: TimeTicks::default(),
                trees_in_viz_submit_time: TimeTicks::default(),
            }
        }
    }

    impl FrameDrawSubmissionWork<'_, '_> {

        fn reset_requires_high_resolution_draw(&mut self) {
            self.host.ResetRequiresHighResToDraw();
        }

        fn frame_has_no_damage(&self) -> bool {
            self.frame.has_no_damage
        }

        fn trace_no_damage_early_out(&mut self) {
            self.context.services.TraceNoDamageEarlyOut();
        }

        fn break_swap_promises_for_no_damage(&mut self) {
            self.host.WithActiveTree(self.context, |tree, c| {
                tree.BreakSwapPromises(
                    crate::cc::trees::layer_tree_impl::services::DidNotSwapReason::SWAP_FAILS,
                    c,
                )
            });
        }

        fn uses_external_display_tree(&mut self) -> bool {
            self.host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
        }

        fn update_external_display_tree_without_damage(&mut self) {
            self.host.UpdateDisplayTree(
                self.frame,
                Vec::new(),
                layerize_commit::viz_metadata::TrackedElementRects::default(),
                false,
                self.context,
            );
        }

        fn reset_change_tracking(&mut self) {
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .ResetAllChangeTracking();
        }

        fn is_ui_tree(&self) -> bool {
            self.host.settings_.is_layer_tree_for_ui
        }

        fn discard_ui_event_metrics(&mut self) {
            drop(
                self.host
                    .active_tree_
                    .as_deref_mut()
                    .unwrap()
                    .TakeEventsMetrics(),
            );
            drop(
                self.host
                    .active_tree_
                    .as_deref_mut()
                    .unwrap()
                    .TakeRasterEventsMetrics(),
            );
            drop(
                self.context
                    .services
                    .TakeSavedEventsMetrics(&mut self.host.events_metrics_manager_),
            );
        }

        fn set_frame_sink_source_frame_number(&mut self) {
            self.context.services.FrameSinkSetSourceFrameNumber(
                self.host.layer_tree_frame_sink_.unwrap(),
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .source_frame_number(),
            );
        }

        fn update_drawn_with_new_layer_tree(&mut self) -> bool {
            let mut drawn_with_new_layer_tree = true;
            if self.host.last_draw_active_tree_begin_frame_args_.IsValid() {
                drawn_with_new_layer_tree = self
                    .host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .CreatedBeginFrameArgs()
                    .frame_id
                    != self.host.last_draw_active_tree_begin_frame_args_.frame_id;
            }
            self.host.last_draw_active_tree_begin_frame_args_ = self
                .host
                .active_tree_
                .as_deref()
                .unwrap()
                .CreatedBeginFrameArgs()
                .clone();
            drawn_with_new_layer_tree
        }

        fn generate_compositor_frame(&mut self) {
            let compositor_frame = self.host.GenerateCompositorFrame(self.frame, self.context);
            self.frame_token = compositor_frame.metadata.frame_token;
            self.frame.frame_token = self.frame_token;
            self.compositor_frame = Some(compositor_frame);
        }

        fn maybe_dump_compositor_frame(&mut self) {
            if self.host.dump_compositor_frame_
                && self.frame_token >= self.host.dump_compositor_frame_begin_
                && self.frame_token <= self.host.dump_compositor_frame_end_
            {
                self.context.services.PostCompositorFrameDump(
                    self.compositor_frame.as_ref().unwrap(),
                    self.host
                        .settings_
                        .TreesInVizInClientProcess(self.context.services.SettingsFeatures()),
                    self.host.settings_.trees_in_viz_in_viz_process,
                    self.frame_token,
                );
            }
        }

        fn update_top_controls_visible_height(&mut self) -> bool {
            let current = self
                .compositor_frame
                .as_ref()
                .unwrap()
                .metadata
                .top_controls_visible_height
                .unwrap_or(0.);
            if current == self.host.top_controls_visible_height_ {
                return false;
            }
            self.host.top_controls_visible_height_ = current;
            true
        }

        fn capture_debug_begin_frame_ack(&mut self) {
            #[cfg(debug_assertions)]
            {
                self.debug_begin_frame_ack = Some(
                    self.compositor_frame
                        .as_ref()
                        .unwrap()
                        .metadata
                        .begin_frame_ack
                        .frame_id,
                );
            }
        }

        fn collect_event_metrics(&mut self) {
            let main_events = self
                .host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .TakeEventsMetrics();
            let saved_events = self
                .context
                .services
                .TakeSavedEventsMetrics(&mut self.host.events_metrics_manager_);
            let raster_events = self
                .host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .TakeRasterEventsMetrics();
            let events_metrics =
                self.context
                    .services
                    .MakeEventMetricsSet(main_events, saved_events, raster_events);
            self.context.services.CollectScrollEventsFromFrame(
                &mut self.host.lag_tracking_manager_,
                self.frame_token,
                &events_metrics,
            );
            self.events_metrics = Some(events_metrics);
        }

        fn collect_normalized_invalidated_area(&mut self) {
            if !self.host.settings_.is_layer_tree_for_ui {
                return;
            }
            assert!(self.host.total_invalidated_area_.is_some());
            let output = crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .RootRenderSurface()
                    .unwrap(),
            );
            let area = self.host.total_invalidated_area_.unwrap();
            self.normalized_invalidated_area = Some(
                if area.IsValid() {
                    area.ValueOrDie()
                } else {
                    u32::MAX
                } as f32
                    / (output.width * output.height) as f32,
            );
            self.host.total_invalidated_area_ = Some(CheckedU32::FromValue(0));
        }

        fn verbose_log_compositor_frame(&mut self) {
            if VerboseLogEnabled(self.context.services) {
                self.context
                    .services
                    .VerboseLogCompositorFrame(self.compositor_frame.as_ref().unwrap());
            }
        }

        fn submit_external_display_tree(&mut self) {
            self.submit_time = self.context.services.MonotonicTimeNow();
            let compositor_frame = self.compositor_frame.as_mut().unwrap();
            self.host.send_frame_token_to_embedder_ =
                compositor_frame.metadata.send_frame_token_to_embedder;
            let latency = std::mem::take(&mut compositor_frame.metadata.latency_info);
            let tracked = std::mem::take(&mut compositor_frame.metadata.tracked_element_rects);
            self.trees_in_viz_submit_time =
                self.host
                    .UpdateDisplayTree(self.frame, latency, tracked, false, self.context);
            self.context
                .services
                .FrameSinkExportFrameTiming(self.host.layer_tree_frame_sink_.unwrap());
        }

        fn submit_to_frame_sink(&mut self) {
            self.submit_time = self.context.services.MonotonicTimeNow();
            let mut compositor_frame = self.compositor_frame.take().unwrap();
            self.context.services.TraceSubmitCompositorFrame(
                self.host.CurrentBeginFrameArgs().trace_id,
                &compositor_frame.metadata.latency_info,
            );
            if self.host.settings_.trees_in_viz_in_viz_process {
                compositor_frame
                    .metadata.trees_in_viz_timing_details.submit_compositor_frame = self.submit_time;
            }
            self.context.services.FrameSinkSubmitCompositorFrame(
                self.host.layer_tree_frame_sink_.unwrap(),
                compositor_frame,
                false,
            );
            if self.host.new_local_surface_id_expected_ {
                self.context
                    .services
                    .FrameSinkNotifyNewLocalSurfaceIdExpectedWhilePaused(
                        self.host.layer_tree_frame_sink_.unwrap(),
                    );
            }
        }

        fn validate_debug_begin_frame_ack(&mut self) {
            #[cfg(debug_assertions)]
            if !self.host.doing_sync_draw_ {
                debug_assert_eq!(
                    self.host.current_begin_frame_tracker_.Current().frame_id,
                    self.debug_begin_frame_ack.unwrap()
                );
            }
        }

        fn stop_completed_draw_sequences(&mut self) {
            if !self
                .context
                .services
                .MutatorNextFrameHasPendingRAF(&self.host.mutator_host_)
            {
                self.context
                    .services
                    .StopDrawSequence(&mut self.host.frame_trackers_, HostDrawSequence::kRAF);
            }
            if !self
                .context
                .services
                .MutatorHasCanvasInvalidation(&self.host.mutator_host_)
            {
                self.context.services.StopDrawSequence(
                    &mut self.host.frame_trackers_,
                    HostDrawSequence::kCanvasAnimation,
                );
            }
            if !self
                .context
                .services
                .MutatorNextFrameHasPendingRAF(&self.host.mutator_host_)
                && !self
                    .context
                    .services
                    .MutatorHasJSAnimation(&self.host.mutator_host_)
            {
                self.context.services.StopDrawSequence(
                    &mut self.host.frame_trackers_,
                    HostDrawSequence::kJSAnimation,
                );
            }
            if self
                .context
                .services
                .MutatorMainThreadAnimationsCount(&self.host.mutator_host_)
                == 0
                && !self
                    .context
                    .services
                    .MutatorHasSmilAnimation(&self.host.mutator_host_)
            {
                self.context.services.StopDrawSequence(
                    &mut self.host.frame_trackers_,
                    HostDrawSequence::kMainThreadAnimation,
                );
                self.context.services.StopDrawSequence(
                    &mut self.host.frame_trackers_,
                    HostDrawSequence::kSETMainThreadAnimation,
                );
            } else if !self
                .context
                .services
                .MutatorHasViewTransition(&self.host.mutator_host_)
            {
                self.context.services.StopDrawSequence(
                    &mut self.host.frame_trackers_,
                    HostDrawSequence::kSETMainThreadAnimation,
                );
            }
        }

        fn clear_swap_promises(&mut self) {
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .ClearSwapPromises();
        }

        fn frame_has_copy_requests(&self) -> bool {
            self.frame.has_copy_requests
        }

        fn clear_copy_requests(&mut self) {
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .property_trees_mut()
                .effect_tree_mutable()
                .ClearCopyRequests();
        }

        fn mark_draw_properties_dirty(&mut self) {
            self.host
                .active_tree_
                .as_deref_mut()
                .unwrap()
                .set_needs_update_draw_properties();
        }

        fn request_commit(&mut self) {
            self.host.SetNeedsCommit(self.context);
        }

        fn mark_surface_damage_drawn(&mut self) {
            assert_eq!(
                self.frame.render_surface_list,
                Some(self.host.active_tree_.as_deref().unwrap().id)
            );
            self.host.WithActiveTreeDamage(self.context, |damage| {
                for effect_id in damage.GetRenderSurfaceList() {
                    damage
                        .damage_tracker(damage.GetRenderSurface(effect_id).unwrap())
                        .DidDrawDamagedArea();
                }
            });
        }

        fn root_surface_exists(&self) -> bool {
            self.host
                .active_tree_
                .as_deref()
                .unwrap()
                .RootRenderSurface()
                .is_some()
        }

        fn reset_viewport_and_root_damage(&mut self) {
            self.host.viewport_damage_rect_ = Rect::default();
            self.host.root_layer_damage_rect_ = Rect::default();
        }

        fn notify_devtools_frame_drawn(&mut self) {
            self.context.services.DidDrawDevtoolsFrame(
                self.host.id_,
                self.frame.begin_frame_ack.frame_id.sequence_number,
            );
        }

        fn issue_rendering_stats(&mut self) {
            self.context
                .services
                .IssueImplThreadRenderingStatsEvent(self.host.rendering_stats_instrumentation_);
        }

        fn throttling_enabled(&self) -> bool {
            self.host.settings_.enable_compositing_based_throttling
        }

        fn throttling_changed(&self) -> bool {
            self.host.throttle_decider_.HasThrottlingChanged()
        }

        fn notify_throttling_changed(&mut self) {
            self.context.services.FrameSinksToThrottleUpdated(
                self.host.delegate_,
                self.host.throttle_decider_.ids(),
            );
        }

        fn update_checkerboard_priority(&mut self) {
            if !self
                .context
                .services
                .NewContentForCheckerboardedScrollsEnabled()
            {
                return;
            }
            let mode = self
                .context
                .services
                .NewContentForCheckerboardedScrollsMode();
            let actively_scrolling = self.host.GetActivelyScrollingType(self.context)
                != crate::cc::input::actively_scrolling_type::ActivelyScrollingType::kNone;
            if mode == HostCheckerboardMode::kPerScroll {
                if actively_scrolling && self.frame.checkerboarded_needs_record {
                    self.host.prioritize_new_content_due_to_checkerboarding_ = true;
                }
            } else if mode == HostCheckerboardMode::kPerFrame {
                self.host.prioritize_new_content_due_to_checkerboarding_ =
                    actively_scrolling && self.frame.checkerboarded_needs_record;
            }
        }

        fn make_submit_info(
            &mut self,
            drawn_with_new_layer_tree: bool,
            top_controls_moved: bool,
        ) -> crate::cc::metrics::submit_info::SubmitInfo<crate::runtime::input::EventMetricsSet> {
            crate::cc::metrics::submit_info::SubmitInfo::new(
                self.frame_token,
                self.submit_time,
                self.frame.checkerboarded_needs_raster,
                self.frame.checkerboarded_needs_record,
                top_controls_moved,
                self.events_metrics.take().unwrap(),
                drawn_with_new_layer_tree,
                self.host
                    .active_tree_
                    .as_deref()
                    .unwrap()
                    .did_raster_inducing_scroll(),
                self.normalized_invalidated_area,
                self.trees_in_viz_submit_time,
            )
        }
    }

    impl LayerTreeHostImpl {
        // Source: cc/trees/layer_tree_host_impl.cc:2397-2465.
        pub fn CollectTrackedElementRects(
            &self,
            is_for_compositor_frame_metadata: bool,
            need_occlusion: bool,
        ) -> layerize_commit::viz_metadata::TrackedElementRects
        {
            let tree = self.active_tree_.as_deref().unwrap();
            let inner_scroll_id = tree
                .InnerViewportScrollNode()
                .map_or(kInvalidPropertyNodeId, |node| node.transform_id);
            let outer_scroll_id = tree
                .OuterViewportScrollNode()
                .map_or(kInvalidPropertyNodeId, |node| node.transform_id);
            super::prepare_to_draw::metadata_geometry::CollectTrackedElementGeometry(
                &mut super::prepare_to_draw::TrackedElementGeometryWork {
                    tree,
                    layers: tree.begin().rev().collect(),
                    inner_scroll_id,
                    outer_scroll_id,
                    sticky_or_viewport_scroll_cache: BTreeMap::new(),
                },
                is_for_compositor_frame_metadata,
                need_occlusion,
            )
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2467-2492.
        pub fn CollectRegionCaptureBounds(
            &self,
        ) -> layerize_commit::viz_metadata::RegionCaptureBounds
        {
            let tree = self.active_tree_.as_deref().unwrap();
            super::prepare_to_draw::metadata_geometry::CollectRegionCaptureGeometry(
                &mut super::prepare_to_draw::RegionCaptureGeometryWork {
                    tree,
                    layers: tree.begin().rev().collect(),
                },
            )
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2494-2661.
        pub fn MakeCompositorFrameMetadata(
            &mut self,
            frame: &FrameData,
            context: &mut HostImplContext<'_>,
        ) -> viz_common::compositor_frame_metadata::CompositorFrameMetadata::<viz_common::SoftwareMetadataValues> {
            metadata_build::BuildCompositorMetadata(
                &mut CompositorMetadataWork {
                    host: self,
                    frame,
                    context,
                },
            )
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2663-2810.
        pub fn MakeRenderFrameMetadata(
            &mut self,
            frame: &FrameData,
            context: &mut HostImplContext<'_>,
        ) -> crate::cc::trees::render_frame_metadata::RenderFrameMetadata {
            metadata_build::BuildRenderMetadata(&mut RenderMetadataWork {
                host: self,
                frame,
                context,
            })
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:2812-3072.
        pub fn DrawLayers(
            &mut self,
            frame: &mut FrameData,
            context: &mut HostImplContext<'_>,
        ) -> Option<crate::cc::metrics::submit_info::SubmitInfo<crate::runtime::input::EventMetricsSet>> {
            debug_assert!(self.CanDraw(context));
            debug_assert_eq!(frame.has_no_damage, frame.render_passes.is_empty());
            if let Some(tree) = self.active_tree_.as_deref() {
                let offset = ViewportTotalScrollOffsetForTree(tree);
                let mut trace = crate::performance::Span(
                    crate::performance::CompositorPackage::Frame,
                    "Compositor.Frame.ActiveViewport",
                );
                trace.set("scroll_x", offset.x() as f64);
                trace.set("scroll_y", offset.y() as f64);
                if let Some(node) = tree.InnerViewportScrollNode() {
                    let property_trees = tree.property_trees();
                    let elastic = property_trees.scroll_tree().GetElasticOverscroll(node);
                    let drawn = property_trees
                        .transform_tree()
                        .GetDrawnElasticOverscroll(node.element_id);
                    trace.set("elastic_x", elastic.x() as f64);
                    trace.set("elastic_y", elastic.y() as f64);
                    trace.set("drawn_elastic_x", drawn.x() as f64);
                    trace.set("drawn_elastic_y", drawn.y() as f64);
                    if let Some(transform) = tree.OverscrollElasticityTransformNode() {
                        trace.set(
                            "elastic_transform_pending_update",
                            transform.needs_local_transform_update as u8 as f64,
                        );
                    }
                }
                if let Some(node) = tree.CurrentlyScrollingNode() {
                    let trees = tree.property_trees();
                    let offset = trees
                        .scroll_tree()
                        .current_scroll_offset(node.element_id, trees.state());
                    trace.set("active_element", node.element_id.GetInternalValue() as f64);
                    trace.set("active_scroll_x", offset.x() as f64);
                    trace.set("active_scroll_y", offset.y() as f64);
                }
            }
            draw_submission::SubmitDrawnFrame(
                &mut FrameDrawSubmissionWork::new(self, frame, context),
            )
            .0
        }
        pub fn GenerateCompositorFrame(
            &mut self,
            frame: &mut FrameData,
            context: &mut HostImplContext<'_>,
        ) -> crate::runtime::host_types::CpuFrame {
            frame_generation::GenerateCompositorFrame(
                &mut FrameGenerationWork::new(self, frame, context),
            )
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:3347-3361 (native local closure).
        fn PopulateFrameResources(
            frame: &mut crate::runtime::host_types::CpuFrame,
            passes: Option<&[Box<crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>>]>,
            provider: &mut crate::runtime::host_owners::ClientResourceProvider,
            sink: HostImplFrameSinkId,
            context: &mut HostImplContext<'_>,
        ) {
            let passes = passes.unwrap_or_else(|| &frame.render_pass_list);
            let (resources, _) =
                compositor_resource::frame_resource_export::CollectFrameResourceIds(
                    &FrameResourcePassesWork { passes },
                );
            let interface = context.services.FrameSinkSharedImageInterface(sink);
            context.services.PrepareSendResourcesToParent(
                provider,
                &resources,
                &mut frame.resource_list,
                interface,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:3421-3433.
        pub fn DidDrawAllLayers(
            &mut self,
            frame: &FrameData,
            context: &mut HostImplContext<'_>,
        ) {
            for &id in &frame.will_draw_layers {
                self.WithActiveTree(context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(
                        tree,
                        tree_context.host,
                        |storage, picture_context| {
                            let layer = crate::cc::trees::layer_tree_impl::services::LayerTreeLayerStorage::LayerByIdMut(
                                storage, id,
                            )
                            .expect("native will-draw layer must still reside in active tree");
                            crate::runtime::layer::DidDraw(layer, picture_context);
                        },
                    )
                });
            }
            for &controller in &self.video_frame_controllers_ {
                context
                    .services
                    .VideoFrameControllerDidDrawFrame(controller);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:3435-3450.
        pub fn UpdateDisplayTree(
            &mut self,
            frame: &mut FrameData,
            latency_info: Vec<crate::runtime::input::LatencyInfo>,
            tracked_element_rects: layerize_commit::viz_metadata::TrackedElementRects,
            is_flush: bool,
            context: &mut HostImplContext<'_>,
        ) -> TimeTicks {
            debug_assert!(self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures()));
            debug_assert!(self.layer_context_.is_some());
            let interface = context
                .services
                .FrameSinkSharedImageInterface(self.layer_tree_frame_sink_.unwrap());
            context.services.LayerContextUpdateDisplayTreeFrom(
                self.layer_context_.as_deref_mut().unwrap(),
                self.active_tree_.as_deref_mut().unwrap(),
                self.resource_provider_.as_deref_mut().unwrap(),
                interface,
                self.viewport_damage_rect_,
                !frame.has_no_damage,
                is_flush,
                latency_info,
                tracked_element_rects,
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:3452-3491.
        pub fn FlushDisplayTree(&mut self, context: &mut HostImplContext<'_>) {
            assert!(self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures()));
            assert!(self.layer_context_.is_some());
            let mut frame = FrameData::default();
            frame.origin_begin_main_frame_args =
                compositor_scheduler::begin_frame::BeginFrameArgs::default();
            context
                .services
                .IncrementFrameToken(&mut self.next_frame_token_);
            self.UpdateDisplayTree(
                &mut frame,
                Vec::new(),
                layerize_commit::viz_metadata::TrackedElementRects::default(),
                true,
                context,
            );
            if self
                .active_tree_
                .as_deref()
                .unwrap()
                .RootRenderSurface()
                .is_some()
            {
                self.viewport_damage_rect_ = Rect::default();
                self.root_layer_damage_rect_ = Rect::default();
            }
            self.active_tree_
                .as_deref_mut()
                .unwrap()
                .ResetAllChangeTracking();
        }
    }

    // Borrow-only view of the actual tree for source cc204–211/227–238.
    pub struct HostTreeView<'a, 'c> {
        tree: &'a LayerTreeImpl,
        context: &'a LayerTreeContext<'c>,
    }
    impl<'a> HostTreeView<'a, '_> {
        pub fn LayerById(&self, id: i32) -> Option<&crate::runtime::layer::CompositorLayer> {
            self.tree.LayerById(id)
        }
        pub fn min_page_scale_factor(&self) -> f32 {
            self.tree.min_page_scale_factor()
        }
        pub fn max_page_scale_factor(&self) -> f32 {
            self.tree.max_page_scale_factor()
        }
        pub fn current_page_scale_factor(&self) -> f32 {
            self.tree.current_page_scale_factor_for_tree(true)
        }
        pub fn ScrollableViewportSize(&self) -> SizeF {
            self.tree.ScrollableViewportSize(self.context)
        }
        pub fn ScrollableSize(&self) -> SizeF {
            self.tree.ScrollableSize()
        }
        pub fn viewport_mobile_optimized(&self) -> bool {
            self.tree.viewport_mobile_optimized(self.context)
        }
    }

    // Synchronous callback into the actual resource provider only. The native
    // SubmitFrame path cannot access or retain a tree/host/handler through this facet.
    pub struct HostUnboundedResourceReturn<'a> {
        provider: &'a mut crate::runtime::host_owners::ClientResourceProvider,
        pool: Option<&'a mut crate::cc::resources::resource_pool::ResourcePool>,
        release: UIResourceReleaseClient<'a>,
        services: &'a mut dyn HostImplResourceReturnServices,
    }
    impl HostUnboundedResourceReturn<'_> {
        pub fn ReceiveReturnsFromParent(&mut self, resources: Vec<crate::runtime::resources::RasterReturnedResource>) {
            self.services.ReceiveReturnsFromParent(
                self.provider,
                resources,
                self.pool.as_deref_mut(),
                &mut self.release,
            );
        }
    }
