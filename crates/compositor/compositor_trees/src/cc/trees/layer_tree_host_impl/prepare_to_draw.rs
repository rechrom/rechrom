// LayerTreeHostImpl: PrepareToDraw and render-pass calculation
// (cc/trees/layer_tree_host_impl.cc:987-1807).
    use super::*;
    // The phase bodies of PrepareToDraw / CalculateRenderPasses, each over the
    // borrow split of LayerTreeHostImpl defined below.
    mod draw_preparation;
    mod frame_damage;
    pub(super) mod metadata_geometry;
    mod render_pass_build;
    mod render_pass_pipeline;
    mod render_pass_pruning;
    mod render_pass_quad_walk;
    // Source: cc/trees/layer_tree_host_impl.cc:987-1807.
    use compositor_layers::cc::trees::damage_tracker::damage_context::DamageContext;
    use compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
    use layerize_commit::geometry::Rect;
    use layerize_commit::geometry::Transform;
    use crate::cc::trees::layer_tree_host_impl::services::*;
    use crate::cc::trees::layer_tree_impl::services::Color4f;
    use compositor_tree::property_types::BlendMode as SkBlendMode;
    use layerize_commit::property_types::MaskFilterInfo;
    use layerize_commit::property_types::ViewTransitionElementResourceId;
    use crate::cc::{
        base::region::Region,
        layers::{
            append_quads_context::AppendQuadsContext,
            append_quads_data::AppendQuadsData,
            draw_mode::DrawMode,
            effect_tree_layer_list_iterator::{
                EffectTreeLayerListIterator, IteratorContext, State,
            },
        },
        scheduler::draw_result::DrawResult,
        trees::{
            damage_tracker::DamageTracker,
            frame_data::{FrameData, TrackedElementStatus},
            layer_tree_host_impl::LayerTreeHostImpl,
            layer_tree_impl::LayerTreeImpl,
            managed_memory_policy::ManagedMemoryPolicy,
            property_ids::kContentsRootPropertyNodeId,
        },
    };
    use std::collections::{BTreeMap, BTreeSet};

    // Source: cc/trees/layer_tree_host_impl.cc:987-1022.
    fn AppendQuadsToFillScreen(
        target_render_pass: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
        root_render_surface: Option<&crate::cc::layers::render_surface_impl::RenderSurfaceImpl>,
        screen_background_color: Color4f,
        fill_region: &Region,
    ) {
        let Some(root) = root_render_surface else {
            return;
        };
        if screen_background_color.alpha == 0.0 {
            return;
        }
        if fill_region.IsEmpty() {
            return;
        }
        let root_target_rect = crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(root);
        let shared_quad_state = target_render_pass.CreateAndAppendSharedQuadState();
        target_render_pass.SetSharedQuadStateAll(
            shared_quad_state,
            Default::default(),
            root_target_rect,
            root_target_rect,
            MaskFilterInfo::default(),
            None,
            screen_background_color.alpha == 1.0,
            1.0,
            SkBlendMode::kSrcOver,
            0,
            0,
            false,
        );
        for screen_space_rect in fill_region {
            let visible_screen_space_rect = screen_space_rect;
            let quad = target_render_pass.CreateAndAppendSolidColorDrawQuad();
            target_render_pass.SolidColorDrawQuadSetNew(
                quad,
                shared_quad_state,
                screen_space_rect,
                visible_screen_space_rect,
                screen_background_color,
                false,
            );
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1024-1035.
    // Native non-owning pass pointer becomes its stable slot during this frame.
    fn FindRenderPassById(
        frame: &FrameData,
        id: crate::runtime::frame::RenderPassId,
    ) -> Option<HostRenderPassLocation> {
        if let Some(index) = frame.render_passes.iter().position(|pass| pass.id == id) {
            return Some(HostRenderPassLocation::Bounded(index));
        }
        frame
            .unbounded_render_passes
            .iter()
            .position(|pass| pass.id == id)
            .map(HostRenderPassLocation::Unbounded)
    }

    struct RenderSurfacePassBuildWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        context: &'a mut HostImplContext<'services>,
        capture_tokens: &'a BTreeSet<ViewTransitionToken>,
    }

    impl RenderSurfacePassBuildWork<'_, '_> {

        fn render_surface_count(&self) -> usize {
            self.frame
                .RenderSurfaceList(self.host.active_tree_.as_ref().unwrap().as_ref())
                .unwrap()
                .len()
        }

        fn surface_info(
            &mut self,
            index: usize,
        ) -> render_pass_build::RenderSurfacePassInfo<
            ViewTransitionElementResourceId,
        > {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let effect_id = self.frame.RenderSurfaceList(tree.as_ref()).unwrap()[index];
            let surface = tree.GetRenderSurface(effect_id).unwrap();
            let is_root = crate::cc::layers::render_surface_impl::RenderSurfaceImpl::EffectTreeIndex(surface)
                == kContentsRootPropertyNodeId;
            let should_draw = is_root
                || crate::cc::layers::render_surface_impl::RenderSurfaceImpl::contributes_to_drawn_surface(surface)
                || surface.CopyOfOutputRequiredForPropertyTrees(tree.property_trees());
            let unbounded = crate::cc::layers::render_surface_impl::RenderSurfaceImpl::IsUnboundedForPropertyTrees(
                surface,
                tree.property_trees(),
                self.host.settings_.enable_unbounded_element,
            );
            let resource_id = surface.ViewTransitionElementResourceIdForPropertyTrees(tree.property_trees());
            render_pass_build::RenderSurfacePassInfo {
                should_draw,
                unbounded,
                has_capture_contributions: surface.has_view_transition_capture_contributions(),
                resource_id: resource_id.IsValid().then(|| resource_id.clone()),
            }
        }

        fn create_capture_render_pass(&mut self, index: usize, unbounded: bool) {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let effect_id = self.frame.RenderSurfaceList(tree.as_ref()).unwrap()[index];
            let surface = tree.GetRenderSurface(effect_id).unwrap();
            let target = if unbounded {
                &mut self.frame.unbounded_render_passes
            } else {
                &mut self.frame.render_passes
            };
            let mut surface_context = crate::runtime::surface::RenderPassContext {
                tree_id: tree.id,
                trees: tree.property_trees(),
                layers: tree.LayersForRead(),
                settings: &self.host.settings_,
                debug: &self.host.debug_state_,
                scale: tree.device_scale_factor(),
                services: self.context.services,
            };
            target.push(
                surface.CreateViewTransitionCaptureRenderPass(
                    self.capture_tokens,
                    &mut surface_context,
                ),
            );
        }

        fn create_render_pass(&mut self, index: usize, unbounded: bool) {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let effect_id = self.frame.RenderSurfaceList(tree.as_ref()).unwrap()[index];
            let surface = tree.GetRenderSurface(effect_id).unwrap();
            let target = if unbounded {
                &mut self.frame.unbounded_render_passes
            } else {
                &mut self.frame.render_passes
            };
            let mut surface_context = crate::runtime::surface::RenderPassContext {
                tree_id: tree.id,
                trees: tree.property_trees(),
                layers: tree.LayersForRead(),
                settings: &self.host.settings_,
                debug: &self.host.debug_state_,
                scale: tree.device_scale_factor(),
                services: self.context.services,
            };
            target.push(surface.CreateRenderPass(self.capture_tokens, &mut surface_context));
        }
    }

    struct RenderPassQuadWalkWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        host_context: &'a mut HostImplContext<'services>,
        iterator: EffectTreeLayerListIterator,
        known_resource_ids: &'a BTreeSet<ViewTransitionElementResourceId>,
        append_context: AppendQuadsContext,
        capture_context: AppendQuadsContext,
    }

    impl<'a, 'services> RenderPassQuadWalkWork<'a, 'services> {
        fn new(
            host: &'a mut LayerTreeHostImpl,
            frame: &'a mut FrameData,
            host_context: &'a mut HostImplContext<'services>,
            known_resource_ids: &'a BTreeSet<ViewTransitionElementResourceId>,
            draw_mode: DrawMode,
            capture_tokens: BTreeSet<ViewTransitionToken>,
        ) -> Self {
            let iterator =
                EffectTreeLayerListIterator::new(host.active_tree_.as_ref().unwrap().as_ref());
            let append_context = AppendQuadsContext::new(draw_mode, capture_tokens.clone(), false);
            let capture_context = AppendQuadsContext::new(draw_mode, capture_tokens, true);
            Self {
                host,
                frame,
                host_context,
                iterator,
                known_resource_ids,
                append_context,
                capture_context,
            }
        }

        fn target_render_pass_id(&self, target: i32) -> crate::runtime::frame::RenderPassId {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .property_trees()
                .effect_tree()
                .GetRenderSurface(target)
                .unwrap()
                .render_pass_id()
        }

        fn capture_render_pass_id(&self, target: i32) -> Option<crate::runtime::frame::RenderPassId> {
            let surface = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .property_trees()
                .effect_tree()
                .GetRenderSurface(target)
                .unwrap();
            surface
                .has_view_transition_capture_contributions()
                .then(|| surface.view_transition_capture_render_pass_id())
        }
    }

    impl RenderPassQuadWalkWork<'_, '_> {

        fn current_entry(
            &mut self,
        ) -> Option<render_pass_quad_walk::RenderPassQuadWalkEntry<i32, i32>>
        {
            use render_pass_quad_walk::{
                RenderPassQuadWalkEntry, RenderPassQuadWalkState,
            };
            if self.iterator.state() == State::kEnd {
                return None;
            }
            let position = self
                .iterator
                .position(self.host.active_tree_.as_ref().unwrap().as_ref());
            Some(RenderPassQuadWalkEntry {
                state: match position.state {
                    State::kLayer => RenderPassQuadWalkState::Layer,
                    State::kTargetSurface => RenderPassQuadWalkState::TargetSurface,
                    State::kContributingSurface => RenderPassQuadWalkState::ContributingSurface,
                    State::kEnd => unreachable!(),
                },
                target_surface: position.target_render_surface.unwrap(),
                current_surface: position.current_render_surface,
                current_layer: position.current_layer,
            })
        }

        fn advance(&mut self) {
            self.iterator
                .Increment(self.host.active_tree_.as_ref().unwrap().as_ref());
        }

        fn target_has_copy_request(&mut self, target: i32) -> bool {
            let tree = self.host.active_tree_.as_ref().unwrap();
            tree.property_trees()
                .effect_tree()
                .GetRenderSurface(target)
                .unwrap()
                .HasCopyRequestForPropertyTrees(tree.property_trees())
        }

        fn take_target_copy_requests(&mut self, target: i32) {
            let pass_id = self.target_render_pass_id(target);
            let pass = FindRenderPassById(self.frame, pass_id)
                .unwrap()
                .get_mut(self.frame);
            self.host
                .active_tree_
                .as_mut()
                .unwrap()
                .property_trees_mut()
                .TakeCopyRequestsAndTransformToSurface(target, pass.copy_requests_mut());
        }

        fn process_target_for_throttling(&mut self, target: i32) {
            let pass_id = self.target_render_pass_id(target);
            if let Some(location) = FindRenderPassById(self.frame, pass_id) {
                self.host
                    .throttle_decider_
                    .ProcessRenderPass(self.frame, location);
            }
        }

        fn contributing_surface_should_append(&mut self, surface: i32) -> bool {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let surface = tree
                .property_trees()
                .effect_tree()
                .GetRenderSurface(surface)
                .unwrap();
            crate::cc::layers::render_surface_impl::RenderSurfaceImpl::contributes_to_drawn_surface(surface)
                && !crate::cc::layers::render_surface_impl::RenderSurfaceImpl::IsUnboundedForPropertyTrees(
                    surface,
                    tree.property_trees(),
                    self.host.settings_.enable_unbounded_element,
                )
        }

        fn append_contributing_surface(
            &mut self,
            surface: i32,
            target: i32,
        ) -> AppendQuadsData<crate::runtime::types::SurfaceId> {
            let target_pass_id = self.target_render_pass_id(target);
            let capture_pass_id = self.capture_render_pass_id(target);
            let tree = self.host.active_tree_.as_ref().unwrap();
            let surface = tree
                .property_trees()
                .effect_tree()
                .GetRenderSurface(surface)
                .unwrap();
            let surface_context = crate::runtime::surface::RenderPassContext {
                tree_id: tree.id,
                trees: tree.property_trees(),
                layers: tree.LayersForRead(),
                settings: &self.host.settings_,
                debug: &self.host.debug_state_,
                scale: tree.device_scale_factor(),
                services: self.host_context.services,
            };
            let mut data = AppendQuadsData::default();
            surface.AppendQuads(
                &self.append_context,
                FindRenderPassById(self.frame, target_pass_id)
                    .unwrap()
                    .get_mut(self.frame),
                &mut data,
                &surface_context,
            );
            if let Some(capture_id) = capture_pass_id {
                let mut capture_data = AppendQuadsData::default();
                surface.AppendQuads(
                    &self.capture_context,
                    FindRenderPassById(self.frame, capture_id)
                        .unwrap()
                        .get_mut(self.frame),
                    &mut capture_data,
                    &surface_context,
                );
            }
            data
        }

        fn classify_tracked_elements(
            &mut self,
            layer_id: i32,
        ) -> render_pass_quad_walk::TrackedElementClass {
            use render_pass_quad_walk::TrackedElementClass;
            let layer = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .LayerById(layer_id)
                .unwrap();
            if crate::runtime::layer::tracked_element_rects_empty(layer) != Some(false) {
                return TrackedElementClass::None;
            }
            for list in crate::runtime::layer::tracked_element_rects(layer) {
                if list.into_iter().any(|should_exclude| should_exclude) {
                    return TrackedElementClass::NeedsOcclusion;
                }
            }
            TrackedElementClass::Present
        }

        fn layer_will_draw(&mut self, layer_id: i32) -> bool {
            let draw_mode = self.append_context.draw_mode;
            self.host
                .WithActiveTree(self.host_context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(
                        tree,
                        tree_context.host,
                        |storage, picture_context| {
                            crate::runtime::layer::WillDraw(
                                storage.LayerByIdMut(layer_id).unwrap(),
                                draw_mode,
                                picture_context,
                            )
                        },
                    )
                })
        }

        fn record_will_draw_layer(&mut self, layer: i32) {
            self.frame.will_draw_layers.push(layer);
        }

        fn notify_layer_known_resources(&mut self, layer_id: i32) {
            let known_resource_ids = self.known_resource_ids;
            self.host
                .WithActiveTree(self.host_context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(tree, tree_context.host, |storage, _| {
                        crate::runtime::layer::NotifyKnownResourceIdsBeforeAppendQuads(
                            storage.LayerByIdMut(layer_id).unwrap(),
                            known_resource_ids,
                        );
                    })
                });
        }

        fn append_layer(&mut self, layer_id: i32, target: i32) -> AppendQuadsData<crate::runtime::types::SurfaceId> {
            let target_pass_id = self.target_render_pass_id(target);
            let capture_pass_id = self.capture_render_pass_id(target);
            let frame = &mut *self.frame;
            let append_context = &self.append_context;
            let capture_context = &self.capture_context;
            self.host
                .WithActiveTree(self.host_context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(
                        tree,
                        tree_context.host,
                        |storage, picture_context| {
                            let layer = storage.LayerByIdMut(layer_id).unwrap();
                            let mut data = AppendQuadsData::default();
                            crate::runtime::layer::AppendQuads(
                                layer,
                                append_context,
                                FindRenderPassById(frame, target_pass_id)
                                    .unwrap()
                                    .get_mut(frame),
                                &mut data,
                                picture_context,
                            );
                            if let Some(capture_id) = capture_pass_id {
                                let mut capture_data = AppendQuadsData::default();
                                crate::runtime::layer::AppendQuads(
                                    layer,
                                    capture_context,
                                    FindRenderPassById(frame, capture_id)
                                        .unwrap()
                                        .get_mut(frame),
                                    &mut capture_data,
                                    picture_context,
                                );
                            }
                            data
                        },
                    )
                })
        }

        fn layer_is_animating(&mut self, layer: i32) -> bool {
            compositor_layers::cc::layers::layer_impl::context::LayerImplOwner::impl_base(
                self.host
                    .active_tree_
                    .as_ref()
                    .unwrap()
                    .LayerById(layer)
                    .unwrap(),
            )
            .screen_space_transform_is_animating()
        }

        fn layer_has_missing_tiles(&mut self, layer_id: i32) -> bool {
            self.host
                .WithActiveTree(self.host_context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(
                        tree,
                        tree_context.host,
                        |storage, picture_context| {
                            crate::runtime::layer::HasMissingTiles(
                                storage.LayerByIdMut(layer_id).unwrap(),
                                picture_context,
                            )
                        },
                    )
                })
        }

        fn layer_checkerboarded_needs_record(&mut self, layer_id: i32) -> bool {
            if self.append_context.draw_mode == DrawMode::DRAW_MODE_RESOURCELESS_SOFTWARE {
                return false;
            }
            self.host
                .WithActiveTree(self.host_context, |tree, tree_context| {
                    crate::runtime::layer_context::WithPictureLayersContext(
                        tree,
                        tree_context.host,
                        |storage, picture_context| {
                            crate::runtime::layer::ComputeCheckerboardedNeedsRecord(
                                storage.LayerByIdMut(layer_id).unwrap(),
                                picture_context,
                            )
                        },
                    )
                })
        }

        fn process_layer_not_to_draw(&mut self, layer: i32) {
            let layer = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .LayerById(layer)
                .unwrap();
            self.host.throttle_decider_.ProcessLayerNotToDraw(layer);
        }

        fn record_visible_content(&mut self, visible_area: i64, approximated_visible_area: i64) {
            self.host_context
                .services
                .AddVisibleContentArea(self.host.rendering_stats_instrumentation_, visible_area);
            self.host_context
                .services
                .AddApproximatedVisibleContentArea(
                    self.host.rendering_stats_instrumentation_,
                    approximated_visible_area,
                );
        }

        fn accumulate_invalidated_area(&mut self, layer: i32) {
            let tree = self.host.active_tree_.as_ref().unwrap();
            AccumulateInvalidatedArea(
                tree.LayerById(layer).unwrap(),
                tree.property_trees(),
                self.host.total_invalidated_area_.as_mut().unwrap(),
            );
        }
    }

    struct RenderPassPruningWork<'a> {
        frame: &'a mut FrameData,
    }

    impl RenderPassPruningWork<'_> {

        fn pass_count(&self) -> usize {
            self.frame.render_passes.len()
        }
        fn pass_id(&self, pass: usize) -> crate::runtime::frame::RenderPassId {
            self.frame.render_passes[pass].id
        }
        fn quad_count(&self, pass: usize) -> usize {
            self.frame.render_passes[pass].quad_count()
        }
        fn quad_material(
            &self,
            pass: usize,
            quad: usize,
        ) -> render_pass_pruning::QuadMaterial {
            match self.frame.render_passes[pass].quad_material(quad) {
                HostQuadMaterial::kSharedElement => {
                    render_pass_pruning::QuadMaterial::SharedElement
                }
                HostQuadMaterial::kCompositorRenderPass => {
                    render_pass_pruning::QuadMaterial::RenderPass
                }
                _ => render_pass_pruning::QuadMaterial::Other,
            }
        }
        fn quad_shared_resource_id(
            &self,
            pass: usize,
            quad: usize,
        ) -> ViewTransitionElementResourceId {
            self.frame.render_passes[pass].quad_shared_element_resource_id(quad)
        }
        fn quad_render_pass_id(&self, pass: usize, quad: usize) -> Option<crate::runtime::frame::RenderPassId> {
            self.frame.render_passes[pass].quad_render_pass_id(quad)
        }
        fn erase_quad(&mut self, pass: usize, quad: usize) {
            self.frame.render_passes[pass].EraseQuadAndInvalidateAllPointers(quad);
        }
        fn pass_has_copy_requests(&self, pass: usize) -> bool {
            !self.frame.render_passes[pass].copy_requests().is_empty()
        }
        fn pass_has_subtree_capture(&self, pass: usize) -> bool {
            self.frame.render_passes[pass].subtree_capture_id_is_valid()
        }
        fn pass_has_filters(&self, pass: usize) -> bool {
            !self.frame.render_passes[pass].filters_is_empty()
        }
        fn pass_has_backdrop_filters(&self, pass: usize) -> bool {
            !self.frame.render_passes[pass].backdrop_filters_is_empty()
        }
        fn pass_view_transition_resource_id(&self, pass: usize) -> ViewTransitionElementResourceId {
            self.frame.render_passes[pass].view_transition_element_resource_id()
        }
        fn resource_id_is_valid(&self, id: ViewTransitionElementResourceId) -> bool {
            id.IsValid()
        }
        fn has_view_transition_save_directive(&self) -> bool {
            self.frame.has_view_transition_save_directive
        }
        fn remove_pass(&mut self, pass: usize) {
            self.frame.render_passes.remove(pass);
        }
    }

    struct PrepareToDrawWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        context: &'a mut HostImplContext<'services>,
    }

    impl PrepareToDrawWork<'_, '_> {

        fn trace_source_prepare(&mut self) {
            self.context.services.TracePrepareToDraw(
                self.host
                    .active_tree_
                    .as_ref()
                    .unwrap()
                    .source_frame_number(),
            );
        }

        fn input_will_draw(&mut self) {
            self.host.WithInputHandler(self.context, |input, runtime| {
                if let Some(input) = input {
                    input.WillDraw(runtime);
                }
            });
        }

        fn tick_worklet_animations(&mut self) {
            self.context
                .services
                .TickWorkletAnimations(&mut self.host.mutator_host_);
        }

        fn update_draw_properties(&mut self) -> bool {
            self.host.WithActiveTree(self.context, |tree, c| {
                tree.UpdateDrawProperties(true, true, None, c)
            })
        }

        fn uses_external_tree_raster(&self) -> bool {
            self.host.settings_.trees_in_viz_in_viz_process
        }

        fn prepare_resident_tiles_to_draw(&mut self) -> bool {
            crate::runtime::host_types::PrepareResidentTilesToDraw(self.host, self.context)
        }

        fn set_checkerboarded_needs_raster(&mut self, value: bool) {
            self.frame.checkerboarded_needs_raster = value;
        }

        fn reset_frame_for_draw(&mut self) {
            self.frame.render_surface_list = Some(self.host.active_tree_.as_ref().unwrap().id);
            self.frame.render_passes.clear();
            self.frame.unbounded_render_passes.clear();
            self.frame.will_draw_layers.clear();
            self.frame.has_no_damage = false;
        }

        fn root_render_surface_exists(&self) -> bool {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .RootRenderSurface()
                .is_some()
        }

        fn add_viewport_damage(&mut self) {
            let viewport_damage = self.host.viewport_damage_rect_;
            if browser_tracing::enabled() {
                browser_tracing::instant(
                    "compositor.draw",
                    "Compositor.Draw.ViewportDamage",
                    &[
                        ("x", viewport_damage.x() as f64),
                        ("y", viewport_damage.y() as f64),
                        ("width", viewport_damage.width() as f64),
                        ("height", viewport_damage.height() as f64),
                    ],
                );
            }
            self.host.WithActiveTreeDamage(self.context, |damage| {
                damage
                    .damage_tracker(
                        damage
                            .GetRenderSurface(kContentsRootPropertyNodeId)
                            .unwrap(),
                    )
                    .AddDamageNextUpdate(viewport_damage)
            });
        }

        fn calculate_render_passes(&mut self, expects_to_draw: bool) -> DrawResult {
            self.host
                .CalculateRenderPasses(self.frame, expects_to_draw, self.context)
        }

        fn verbose_log_frame(&mut self) {
            self.context.services.VerboseLogFrame(self.frame);
        }

        fn draw_succeeded(&self, result: DrawResult) -> bool {
            result == DrawResult::kSuccess
        }

        fn assert_not_resourceless_draw(&self) {
            debug_assert!(!self.host.resourceless_software_draw_);
        }

        fn report_expected_draw_failure(&mut self) {
            self.context.services.DumpWillBeCheck(
                false,
                "crbug.com/454680865: Draw result is not success while expects_to_draw is set",
            );
        }

        fn success_result(&self) -> DrawResult {
            DrawResult::kSuccess
        }
    }

    struct FrameDamageWork<'a, 'services> {
        host: &'a LayerTreeHostImpl,
        context: &'a mut HostImplContext<'services>,
    }

    impl FrameDamageWork<'_, '_> {
        fn visibility_changed(&mut self) -> bool {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .HandleVisibilityChanged()
        }

        fn viewport_has_damage(&mut self) -> bool {
            !self.host.viewport_damage_rect_.IsEmpty()
        }

        fn referenced_surfaces_changed(&mut self) -> bool {
            &self.host.last_draw_referenced_surfaces_
                != self.host.active_tree_.as_ref().unwrap().SurfaceRanges()
        }

        fn local_surface_changed(&mut self) -> bool {
            &self.host.last_draw_local_surface_id_
                != self.host.GetCurrentLocalSurfaceId(self.context)
        }

        fn has_unsubmitted_unbounded_surface(&mut self) -> bool {
            self.host
                .unbounded_frame_sink_handler_
                .as_ref()
                .is_some_and(|handler| handler.HasUnsubmittedLocalSurfaceId())
        }

        fn metadata_sequence_changed(&mut self) -> bool {
            let tree = self.host.active_tree_.as_ref().unwrap();
            self.host
                .last_draw_render_frame_metadata_
                .as_ref()
                .is_some_and(|metadata| {
                    metadata.primary_main_frame_item_sequence_number
                        != tree.primary_main_frame_item_sequence_number()
                })
        }

        fn unbounded_elements_enabled(&mut self) -> bool {
            self.host.settings_.enable_unbounded_element
        }

        fn render_surface_count(&mut self) -> usize {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .GetRenderSurfaceList()
                .len()
        }

        fn render_surface_has_visible_unbounded_damage(&mut self, index: usize) -> bool {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let effect_id = tree.GetRenderSurfaceList()[index];
            let surface = tree.GetRenderSurface(effect_id).unwrap();
            crate::cc::layers::render_surface_impl::RenderSurfaceImpl::IsUnboundedForPropertyTrees(
                surface,
                tree.property_trees(),
                self.host.settings_.enable_unbounded_element,
            ) && crate::cc::layers::render_surface_impl::RenderSurfaceImpl::GetDamageRect(surface).Intersects(crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(
                surface
            ))
        }

        fn root_surface_has_visible_damage(&mut self) -> bool {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let root = tree.RootRenderSurface().unwrap();
            crate::cc::layers::render_surface_impl::RenderSurfaceImpl::GetDamageRect(root)
                .Intersects(crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(root))
        }

        fn has_copy_requests(&mut self) -> bool {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .property_trees()
                .effect_tree()
                .HasCopyRequests()
        }

        fn hud_wants_to_draw(&mut self) -> bool {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .hud_layer()
                .is_some_and(|hud| {
                    hud.AsHeadsUpDisplayLayer()
                        .expect("source hud_layer subtype")
                        .IsAnimatingHUDContents()
                })
        }

        fn has_view_transition_requests(&mut self) -> bool {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .HasViewTransitionRequests()
        }
    }

    struct RenderPassPipelineWork<'a, 'services> {
        host: &'a mut LayerTreeHostImpl,
        frame: &'a mut FrameData,
        context: &'a mut HostImplContext<'services>,
        capture_tokens: Option<BTreeSet<ViewTransitionToken>>,
        known_resource_ids: BTreeSet<ViewTransitionElementResourceId>,
        output_frame_data: bool,
        draw_mode: Option<DrawMode>,
        commits_to_active_tree: bool,
        background_color: Color4f,
        #[cfg(debug_assertions)]
        debug_viewport_origin: Option<layerize_commit::geometry::Point>,
    }

    impl<'a, 'services> RenderPassPipelineWork<'a, 'services> {
        fn new(
            host: &'a mut LayerTreeHostImpl,
            frame: &'a mut FrameData,
            context: &'a mut HostImplContext<'services>,
        ) -> Self {
            Self {
                host,
                frame,
                context,
                capture_tokens: None,
                known_resource_ids: BTreeSet::new(),
                output_frame_data: false,
                draw_mode: None,
                commits_to_active_tree: false,
                background_color: Color4f::default(),
                #[cfg(debug_assertions)]
                debug_viewport_origin: None,
            }
        }
    }

    impl RenderPassPipelineWork<'_, '_> {
        fn layer_list_empty(&self) -> bool {
            self.host.active_tree_.as_ref().unwrap().LayerListIsEmpty()
        }

        fn create_empty_root_pass(&mut self) {
            let mut pass = <crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues> as HostDrawPass>::Create();
            let viewport = self
                .host
                .WithActiveTree(self.context, |tree, c| tree.GetDeviceViewport(c));
            pass.SetNew(1u64.into(), viewport, viewport, &Default::default());
            self.frame.render_passes.push(pass);
        }

        fn update_damage_tracking(&mut self) {
            self.host.WithActiveTreeDamage(self.context, |damage| {
                DamageTracker::UpdateDamageTracking(damage);
                let root = damage
                    .GetRenderSurface(kContentsRootPropertyNodeId)
                    .unwrap();
                let tracker = damage.damage_tracker(root);
                self.frame.damage_reasons = tracker.GetDamageReasons();
                if browser_tracing::enabled() {
                    let mut rect = Rect::default();
                    let valid = tracker.GetDamageRectIfValid(&mut rect);
                    browser_tracing::instant(
                        "compositor.draw",
                        "Compositor.Draw.DamageTracking",
                        &[
                            ("root_damage_x", rect.x() as f64),
                            ("root_damage_y", rect.y() as f64),
                            ("root_damage_width", rect.width() as f64),
                            ("root_damage_height", rect.height() as f64),
                            (
                                "damage_reasons",
                                self.frame.damage_reasons.ToEnumBitmask() as f64,
                            ),
                            ("valid", valid as u8 as f64),
                        ],
                    );
                }
            });
        }

        fn has_damage(&mut self) -> bool {
            self.host.HasDamage(self.context)
        }

        fn validate_expected_draw_damage(&mut self, has_damage: bool) {
            let _client_damage = self.context.services.CrashKey(
                "client_damage",
                HostCrashKeyValue::String64(self.host.root_layer_damage_rect_.ToString()),
            );
            if let Some(root) = self.host.active_tree_.as_ref().unwrap().RootRenderSurface() {
                let mut viz_damage_rect = crate::cc::layers::render_surface_impl::RenderSurfaceImpl::GetDamageRect(root);
                self.context.services.RectOutset(&mut viz_damage_rect, 2);
                if !self.host.root_layer_damage_rect_.IsEmpty() {
                    let _viz_damage = self.context.services.CrashKey(
                        "viz_damage",
                        HostCrashKeyValue::String64(viz_damage_rect.ToString()),
                    );
                    let _viz_content = self.context.services.CrashKey(
                        "viz_content",
                        HostCrashKeyValue::String64(
                            crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(root)
                                .ToString(),
                        ),
                    );
                    let _insets =
                        self.context.services.CrashKey(
                            "insets",
                            HostCrashKeyValue::String64(self.context.services.RectInsetsString(
                                viz_damage_rect,
                                self.host.root_layer_damage_rect_,
                            )),
                        );
                    let tree = self.host.active_tree_.as_ref().unwrap();
                    let _dsf = self.context.services.CrashKey(
                        "dsf",
                        HostCrashKeyValue::String32(tree.device_scale_factor().to_string()),
                    );
                    let _transform = self.context.services.CrashKey(
                        "transform",
                        HostCrashKeyValue::String256(
                            crate::cc::layers::render_surface_impl::RenderSurfaceImpl::draw_transform(root).ToString(),
                        ),
                    );
                    let _damage_reasons = self.context.services.CrashKey(
                        "damage_reasons",
                        HostCrashKeyValue::String64(
                            self.frame.damage_reasons.ToEnumBitmask().to_string(),
                        ),
                    );
                    let _viewport_damage = self.context.services.CrashKey(
                        "viewport_damage",
                        HostCrashKeyValue::String64(self.host.viewport_damage_rect_.ToString()),
                    );
                    let _has_view_transitions = self.context.services.CrashKey(
                        "has_view_transitions",
                        HostCrashKeyValue::Boolean(tree.HasViewTransitionRequests()),
                    );
                    let _root_layer_bounds = self.context.services.CrashKey(
                        "root_layer_bounds",
                        HostCrashKeyValue::String64(tree.root_layer().map_or_else(
                            || "null".to_string(),
                            |root| {
                                format!(
                                    "{}x{}",
                                    root.bounds(tree.property_trees()).width(),
                                    root.bounds(tree.property_trees()).height()
                                )
                            },
                        )),
                    );
                    let _surface_count = self.context.services.CrashKey(
                        "surface_count",
                        HostCrashKeyValue::Number(tree.GetRenderSurfaceList().len() as u64),
                    );
                    let (top, bottom, scale, viewport) =
                        self.host.WithActiveTree(self.context, |tree, c| {
                            (
                                tree.CurrentTopControlsShownRatio(c),
                                tree.CurrentBottomControlsShownRatio(c),
                                tree.page_scale_factor_for_scroll(c),
                                tree.GetDeviceViewport(c),
                            )
                        });
                    let _top_controls = self
                        .context
                        .services
                        .CrashKey("top_controls", HostCrashKeyValue::String32(top.to_string()));
                    let _bottom_controls = self.context.services.CrashKey(
                        "bottom_controls",
                        HostCrashKeyValue::String32(bottom.to_string()),
                    );
                    let _page_scale = self
                        .context
                        .services
                        .CrashKey("page_scale", HostCrashKeyValue::String32(scale.to_string()));
                    let _device_viewport = self.context.services.CrashKey(
                        "device_viewport",
                        HostCrashKeyValue::String64(viewport.ToString()),
                    );
                    if self.context.services.ShouldRecordSubsampledMetric(0.1) {
                        self.context.services.DumpWillBeCheck(
                            viz_damage_rect.Contains(self.host.root_layer_damage_rect_),
                            "crbug.com/454680865: Viz damage does not contain client damage!",
                        );
                    }
                }
            }
            self.context.services.DumpWillBeCheck(
                has_damage,
                "crbug.com/454680865: Has no damage while expects_to_draw is set.",
            );
        }

        fn increment_consecutive_damage_frames(&mut self) {
            self.host.consecutive_frame_with_damage_count_ += 1;
        }

        fn trace_empty_damage(&mut self) {
            self.context.services.TraceEmptyDamageRect();
        }

        fn mark_frame_has_no_damage(&mut self) {
            self.frame.has_no_damage = true;
            debug_assert!(!self.host.resourceless_software_draw_);
        }

        fn reset_consecutive_damage_frames(&mut self) {
            self.host.consecutive_frame_with_damage_count_ = 0;
        }

        fn begin_render_pass_trace(&mut self) {
            self.context.services.TraceCalculateRenderPassesBegin(
                self.frame
                    .RenderSurfaceList(self.host.active_tree_.as_ref().unwrap().as_ref())
                    .unwrap()
                    .len() as u64,
                self.host.RequiresHighResToDraw(),
            );
        }

        fn reset_handle_visibility_changed(&mut self) {
            self.host
                .active_tree_
                .as_mut()
                .unwrap()
                .ResetHandleVisibilityChanged();
        }

        fn update_view_transition_save_state(&mut self) {
            self.frame.has_view_transition_save_directive = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .HasViewTransitionSaveRequest();
            self.capture_tokens = Some(self.host.WithActiveTree(self.context, |tree, c| {
                tree.GetCaptureViewTransitionTokens(c)
            }));
        }

        fn build_render_surface_passes(&mut self) {
            self.known_resource_ids = render_pass_build::BuildRenderSurfacePasses(
                &mut RenderSurfacePassBuildWork {
                    host: self.host,
                    frame: self.frame,
                    context: self.context,
                    capture_tokens: self.capture_tokens.as_ref().unwrap(),
                },
            )
            .known_resource_ids;
        }

        fn damage_root_pass_for_hud(&mut self) {
            if self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .hud_layer()
                .is_some()
            {
                let root = self.frame.render_passes.last_mut().unwrap();
                root.damage_rect = root.output_rect;
            }
        }

        fn prepare_compositing_throttling(&mut self) {
            self.draw_mode = Some(self.host.GetDrawMode(self.context));
            self.commits_to_active_tree = self.host.CommitsToActiveTree();
            self.background_color = self.host.active_tree_.as_ref().unwrap().background_color();
            #[cfg(debug_assertions)]
            {
                self.debug_viewport_origin =
                    Some(self.host.WithActiveTree(self.context, |tree, c| {
                        tree.GetDeviceViewport(c).origin()
                    }));
            }
            assert!(!self.frame.checkerboarded_needs_record);
            self.frame.has_copy_requests = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .property_trees()
                .effect_tree()
                .HasCopyRequests();
            if self.host.settings_.enable_compositing_based_throttling {
                self.host.throttle_decider_.Prepare();
            }
            self.output_frame_data = !self
                .host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
                || self.host.dump_compositor_frame_;
        }

        fn append_render_pass_quads(
            &mut self,
        ) -> render_pass_pipeline::RenderPassContentResult {
            let throttling_enabled = self.host.settings_.enable_compositing_based_throttling;
            let ui_tree = self.host.settings_.is_layer_tree_for_ui;
            let quad_walk = render_pass_quad_walk::AppendRenderPassQuads(
                &mut RenderPassQuadWalkWork::new(
                    self.host,
                    self.frame,
                    self.context,
                    &self.known_resource_ids,
                    self.draw_mode.unwrap(),
                    self.capture_tokens.take().unwrap(),
                ),
                render_pass_quad_walk::RenderPassQuadWalkOptions {
                    output_frame_data: self.output_frame_data,
                    throttling_enabled,
                    ui_tree,
                },
            );
            self.frame
                .activation_dependencies
                .extend(quad_walk.frame_data.activation_dependencies);
            if let Some(deadline) = quad_walk.frame_data.deadline_in_frames {
                self.frame.deadline_in_frames = Some(
                    self.frame
                        .deadline_in_frames
                        .map_or(deadline, |current| current.max(deadline)),
                );
            }
            self.frame.use_default_lower_bound_deadline |=
                quad_walk.frame_data.use_default_lower_bound_deadline;
            self.frame.has_shared_element_resources |=
                quad_walk.frame_data.has_shared_element_resources;
            self.frame.checkerboarded_needs_record |= quad_walk.checkerboarded_needs_record;
            self.frame.tracked_element_status = match quad_walk.tracked_element_class {
                render_pass_quad_walk::TrackedElementClass::None => {
                    TrackedElementStatus::kNone
                }
                render_pass_quad_walk::TrackedElementClass::Present => {
                    TrackedElementStatus::kHasTrackedElements
                }
                render_pass_quad_walk::TrackedElementClass::NeedsOcclusion => {
                    TrackedElementStatus::kHasTrackedElementsNeedingOcclusion
                }
            };
            render_pass_pipeline::RenderPassContentResult {
                num_missing_tiles: quad_walk.frame_data.num_missing_tiles,
                have_missing_animated_tiles: quad_walk.have_missing_animated_tiles,
            }
        }

        fn commits_to_active_tree(&self) -> bool {
            self.commits_to_active_tree
        }

        fn report_expected_checkerboard_animation(&mut self) {
            debug_assert!(
                false,
                "crbug.com/454680865: Has checkerboarded animations while expects_to_draw is set"
            );
        }

        fn frame_checkerboarded_needs_raster(&self) -> bool {
            self.frame.checkerboarded_needs_raster
        }

        fn requires_high_resolution_to_draw(&self) -> bool {
            self.host.requires_high_res_to_draw_
        }

        fn report_expected_missing_high_resolution_content(&mut self) {
            debug_assert!(
                false,
                "crbug.com/454680865: Is missing high res content while expects_to_draw is set"
            );
        }

        fn resourceless_software_draw(&self) -> bool {
            self.host.resourceless_software_draw_
        }

        fn frame_has_view_transition_save_directive(&self) -> bool {
            self.frame.has_view_transition_save_directive
        }

        fn validate_render_passes(&mut self) {
            #[cfg(debug_assertions)]
            {
                for pass in &self.frame.render_passes {
                    for quad in 0..pass.quad_count() {
                        debug_assert!(pass.quad_has_shared_quad_state(quad));
                    }
                }
                debug_assert!(
                    self.host.settings_.enable_unbounded_element
                        || self.frame.unbounded_render_passes.is_empty()
                );
                for pass in &self.frame.unbounded_render_passes {
                    for quad in 0..pass.quad_count() {
                        debug_assert!(pass.quad_has_shared_quad_state(quad));
                    }
                }
                debug_assert_eq!(
                    self.frame
                        .render_passes
                        .last()
                        .unwrap()
                        .output_rect
                        .origin(),
                    self.debug_viewport_origin.unwrap()
                );
            }
        }

        fn fill_root_background(&mut self, num_missing_tiles: i32) {
            let tree = self.host.active_tree_.as_ref().unwrap();
            let root_surface = tree
                .property_trees()
                .effect_tree()
                .GetRenderSurface(kContentsRootPropertyNodeId);
            if self.background_color.alpha == 1.0 {
                if let Some(root) = root_surface {
                    self.frame
                        .render_passes
                        .last_mut()
                        .unwrap()
                        .set_has_transparent_background(false);
                    if self.output_frame_data {
                        let mut fill_region = tree.UnoccludedScreenSpaceRegion().clone();
                        if num_missing_tiles > 0 {
                            fill_region = Region::new(crate::cc::layers::render_surface_impl::RenderSurfaceImpl::content_rect(
                                root
                            ));
                        }
                        let pass = self.frame.render_passes.last_mut().unwrap();
                        if let Some((strip, color)) = tree.TopOverscrollFill(pass.output_rect) {
                            let mut exposed = fill_region.clone();
                            exposed.Intersect(&strip);
                            AppendQuadsToFillScreen(pass, Some(root), color, &exposed);
                            fill_region.Subtract(&strip);
                        }
                        AppendQuadsToFillScreen(
                            pass,
                            Some(root),
                            self.background_color,
                            &fill_region,
                        );
                    }
                }
            }
        }

        fn outputs_frame_data(&self) -> bool {
            self.output_frame_data
        }

        fn prune_render_passes(&mut self) {
            self.host.RemoveRenderPasses(self.frame);
        }

        fn finish_render_pass_trace(&mut self, result: DrawResult, num_missing_tiles: i32) {
            debug_assert!(!self.frame.render_passes.is_empty());
            if self
                .host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
            {
                self.context
                    .services
                    .TraceCalculateRenderPassesEnd(result, None);
            } else {
                self.context
                    .services
                    .TraceCalculateRenderPassesEnd(result, Some(num_missing_tiles));
            }
        }

        fn validate_final_result(&self, result: DrawResult) {
            debug_assert!(
                (!self.frame.has_copy_requests && !self.frame.has_view_transition_save_directive)
                    || result == DrawResult::kSuccess
            );
        }
    }

    pub struct TrackedElementGeometryWork<'a> {
        pub tree: &'a LayerTreeImpl,
        pub layers: Vec<&'a crate::runtime::layer::CompositorLayer>,
        pub inner_scroll_id: i32,
        pub outer_scroll_id: i32,
        pub sticky_or_viewport_scroll_cache: BTreeMap<i32, i32>,
    }

    impl TrackedElementGeometryWork<'_> {

        fn layer_count(&self) -> usize {
            self.layers.len()
        }

        fn tracked_rects<'a>(
            &'a self,
            layer_index: usize,
        ) -> Vec<(crate::runtime::metadata::TrackedElementFeature, &'a crate::runtime::metadata::TrackedElementRect)> {
            let Some(tracked) =
                compositor_layers::cc::layers::layer_impl::context::LayerImplOwner::impl_base(self.layers[layer_index])
                    .tracked_element_rects()
                    .filter(|tracked| !tracked.0.is_empty())
            else {
                return Vec::new();
            };
            tracked
                .0
                .iter()
                .flat_map(|(&feature, list)| list.iter().map(move |rect| (feature, rect)))
                .collect()
        }

        fn should_add_to_compositor_frame_metadata(&self, rect: &crate::runtime::metadata::TrackedElementRect) -> bool {
            rect.should_add_to_compositor_frame_metadata
        }

        fn should_exclude_fixed_and_sticky_occlusions(&self, rect: &crate::runtime::metadata::TrackedElementRect) -> bool {
            rect.should_exclude_fixed_and_sticky_occlusions
        }

        fn calculate_visible_bounds(
            &mut self,
            layer_index: usize,
            rect: &mut crate::runtime::metadata::TrackedElementRect,
            front_occluders: &[HeuristicFixedOrStickyOccluder],
        ) {
            let layer = self.layers[layer_index];
            rect.visible_bounds = CalculateVisibleBounds(
                layer,
                self.tree.property_trees(),
                rect,
                front_occluders,
                self.tree.property_trees().transform_tree(),
                self.inner_scroll_id,
                self.outer_scroll_id,
                &mut self.sticky_or_viewport_scroll_cache,
            );
        }

        fn append_tracked_rect(
            &mut self,
            output: &mut layerize_commit::viz_metadata::TrackedElementRects,
            feature: crate::runtime::metadata::TrackedElementFeature,
            rect: crate::runtime::metadata::TrackedElementRect,
        ) {
            output.0.entry(feature).or_default().push(rect);
        }

        fn layer_occluder(&mut self, layer_index: usize) -> Option<HeuristicFixedOrStickyOccluder> {
            let layer = self.layers[layer_index];
            if !layer.draws_content()
                || compositor_layers::cc::layers::layer_impl::context::LayerImplOwner::impl_base(layer).draw_opacity() <= 0.05
            {
                return None;
            }
            let transform_tree = self.tree.property_trees().transform_tree();
            let transform_id = layer.transform_tree_index();
            if !IsFixedOrStickyOccluderTransform(
                transform_id,
                transform_tree,
                self.inner_scroll_id,
                self.outer_scroll_id,
                &mut self.sticky_or_viewport_scroll_cache,
            ) {
                return None;
            }
            let layer_visible_rect =
                layer.VisibleLayerRect(self.tree.property_trees());
            if layer_visible_rect.IsEmpty() {
                return None;
            }
            let occluder_screen_rect = MathUtil::ProjectEnclosingClippedRect(
                &crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(layer, self.tree.property_trees()),
                layer_visible_rect,
            );
            if occluder_screen_rect.IsEmpty() {
                return None;
            }
            Some(HeuristicFixedOrStickyOccluder {
                rect: occluder_screen_rect,
                transform_tree_index: transform_id,
            })
        }
    }

    pub struct RegionCaptureGeometryWork<'a> {
        pub tree: &'a LayerTreeImpl,
        pub layers: Vec<&'a crate::runtime::layer::CompositorLayer>,
    }

    impl RegionCaptureGeometryWork<'_> {

        fn layer_count(&self) -> usize {
            self.layers.len()
        }

        fn capture_bounds(&self, layer_index: usize) -> Vec<(crate::runtime::metadata::RegionCaptureCropId, Rect)> {
            compositor_layers::cc::layers::layer_impl::context::LayerImplOwner::impl_base(self.layers[layer_index])
                .capture_bounds()
                .map(|capture| capture.0.iter().map(|(&id, rect)| (id, *rect)).collect())
                .unwrap_or_default()
        }

        fn project_and_clip(&mut self, layer_index: usize, rect: Rect) -> Rect {
            let mut screen = MathUtil::ProjectEnclosingClippedRect(
                &crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(
                    self.layers[layer_index],
                    self.tree.property_trees(),
                ),
                rect,
            );
            let root = self.tree.RootRenderSurface().unwrap();
            let content = layerize_commit::geometry::ToEnclosedRect(MathUtil::MapClippedRect(
                crate::cc::layers::render_surface_impl::RenderSurfaceImpl::screen_space_transform(root),
                crate::cc::layers::render_surface_impl::RenderSurfaceImpl::DrawableContentRectForPropertyTrees(
                    root,
                    self.tree.property_trees(),
                ),
            ));
            screen.Intersect(content);
            screen
        }

        fn set_capture_bound(
            &mut self,
            output: &mut layerize_commit::viz_metadata::RegionCaptureBounds,
            id: crate::runtime::metadata::RegionCaptureCropId,
            rect: Rect,
        ) {
            output.0.insert(id, rect);
        }
    }

    impl LayerTreeHostImpl {
        // Source: cc/trees/layer_tree_host_impl.cc:1037-1106.
        pub fn HasDamage(&self, context: &mut HostImplContext<'_>) -> bool {
            let tree = self.active_tree_.as_ref().unwrap();
            debug_assert!(!tree.needs_update_draw_properties());
            debug_assert!(self.CanDraw(context));
            frame_damage::HasFrameDamage(&mut FrameDamageWork {
                host: self,
                context,
            })
            .has_damage
        }

        // Source: cc/trees/layer_tree_host_impl.cc:1108-1585.
        pub fn CalculateRenderPasses(
            &mut self,
            frame: &mut FrameData,
            expects_to_draw: bool,
            host_context: &mut HostImplContext<'_>,
        ) -> DrawResult {
            debug_assert!(frame.render_passes.is_empty());
            debug_assert!(self.CanDraw(host_context));
            debug_assert!(!expects_to_draw || self.settings_.trees_in_viz_in_viz_process);
            render_pass_pipeline::CalculateRenderPasses(
                &mut RenderPassPipelineWork::new(self, frame, host_context),
                expects_to_draw,
            )
            .0
        }
        pub fn DidAnimateScrollOffset(&mut self, context: &mut HostImplContext<'_>) {
            DidAnimateScrollOffsetForHost(&self.settings_, self.delegate_, context);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1592-1594,1596-1598.
        // SetViewportDamage / SetRootLayerDamageRect already integrated by owner.
        // Source: cc/trees/layer_tree_host_impl.cc:1602-1661.
        pub fn PrepareToDraw(
            &mut self,
            frame: &mut FrameData,
            expects_to_draw: bool,
            context: &mut HostImplContext<'_>,
        ) -> DrawResult {
            debug_assert!(!expects_to_draw || self.settings_.trees_in_viz_in_viz_process);
            draw_preparation::PrepareToDraw(
                &mut PrepareToDrawWork {
                    host: self,
                    frame,
                    context,
                },
                expects_to_draw,
            )
            .0
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1663-1766.
        pub fn RemoveRenderPasses(&mut self, frame: &mut FrameData) {
            render_pass_pruning::RemoveUnreachableRenderPasses(
                &mut RenderPassPruningWork { frame },
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1768-1770.
        pub fn EvictTexturesForTesting(&mut self, context: &mut HostImplContext<'_>) {
            self.UpdateTileManagerMemoryPolicy(ManagedMemoryPolicy::new(0), context);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1772-1776.
        pub fn BlockNotifyReadyToActivateForTesting(
            &mut self,
            _block: bool,
            _notify_if_blocked: bool,
        ) {
            panic!("NOTREACHED");
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1778-1781.
        pub fn BlockImplSideInvalidationRequestsForTesting(&mut self, _block: bool) {
            panic!("NOTREACHED");
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1783-1801.
        pub fn ResetTreesForTesting(&mut self, context: &mut HostImplContext<'_>) {
            if let Some(tree) = self.active_tree_.as_mut() {
                drop(tree.DetachLayers());
            }
            let tree = self.active_tree_.as_ref().unwrap();
            let page_scale = tree.SharedPageScaleFactor();
            let top_controls = tree.SharedTopControlsShownRatio();
            let bottom_controls = tree.SharedBottomControlsShownRatio();
            let (id, property_owner) = context.services.AllocateLayerTreeIdentity();
            let replacement = Box::new(LayerTreeImpl::new(
                id,
                property_owner,
                self.owner_id_,
                self.CurrentBeginFrameArgs().clone(),
                page_scale,
                top_controls,
                bottom_controls,
            ));
            let old = self.active_tree_.replace(replacement);
            if let Some(mut tree) = old {
                tree.ShutdownWithHost(
                    self.owner_id_,
                    |other| other == id,
                    || context.services.MonotonicTimeNow(),
                    drop,
                );
            }
            self.active_tree_
                .as_mut()
                .unwrap()
                .property_trees_mut()
                .set_is_active(true);
            self.active_tree_
                .as_mut()
                .unwrap()
                .property_trees_mut()
                .clear();
            if let Some(tree) = self.pending_tree_.as_mut() {
                drop(tree.DetachLayers());
            }
            if let Some(mut tree) = self.pending_tree_.take() {
                tree.ShutdownWithHost(
                    self.owner_id_,
                    |other| other == id,
                    || context.services.MonotonicTimeNow(),
                    drop,
                );
            }
            if let Some(tree) = self.recycle_tree_.as_mut() {
                drop(tree.DetachLayers());
            }
            if let Some(mut tree) = self.recycle_tree_.take() {
                tree.ShutdownWithHost(
                    self.owner_id_,
                    |other| other == id,
                    || context.services.MonotonicTimeNow(),
                    drop,
                );
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1803.
        pub fn DidSendEarlyFinalBeginMainFrame(&mut self) {}
        // Source: cc/trees/layer_tree_host_impl.cc:1805-1807.
        pub fn SourceAnimationFrameNumberForTesting(
            &self,
            context: &mut HostImplContext<'_>,
        ) -> usize {
            self.next_frame_token(context) as usize
        }
    }
