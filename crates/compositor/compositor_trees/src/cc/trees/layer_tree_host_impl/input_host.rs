// LayerTreeHostImpl: the InputHandler host (viewport, scroll nodes).
    use crate::cc::input::input_handler::InputHandlerView;
    impl HostImplInputFacade<'_> {
        pub fn WithViewport<SkRegion>(
            &mut self,
            input_view: Option<&InputHandlerView<'_>>,
            callback: impl FnOnce(
                &mut Viewport,
                &mut compositor_input::viewport::ViewportContext<'_>,
            ) -> SkRegion,
        ) -> SkRegion {
            let viewport = self.viewport_.as_mut().expect("source viewport");
            let mut runtime = HostImplViewportRuntime {
                animation_reentry: self.animation_reentry.as_mut().map(|receiver| {
                    &mut **receiver
                        as &mut dyn layerize_commit::mutator_host::ScrollAnimationReentry
                }),
                core: self.core.reborrow(),
                active_tree_: self.active_tree_.reborrow(),
                pending_tree_: self.pending_tree_.reborrow(),
                recycle_tree_: self.recycle_tree_.reborrow(),
                browser_controls_offset_manager_: self.browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
                image_animation_controller_: &mut *self.image_animation_controller_,
                input_view: input_view.map(InputHandlerView::reborrow),
                context: &mut self.context,
            };
            let mut context = compositor_input::viewport::ViewportContext {
                runtime: &mut runtime,
            };
            callback(viewport, &mut context)
        }
        fn WithScrollbarFlashControllers<SkRegion>(
            &mut self,
            callback: impl FnOnce(
                &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
                &mut HashSet<ElementId>,
                &mut BTreeSet<ElementId>,
                &mut dyn ScrollbarAnimationControllerClient<
                    Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
                >,
            ) -> SkRegion,
        ) -> SkRegion {
            let mut client = HostImplScrollbarClient {
                active_tree: self.active_tree_.as_mut().unwrap(),
                settings: self.core.settings_,
                delegate: *self.core.delegate_,
                events: self.core.events_metrics_manager_,
                latency_monitors: self.core.latency_info_swap_promise_monitor_,
                context: &mut self.context,
            };
            callback(
                self.scrollbar_animation_controllers_,
                self.core.flashed_scrollbars_,
                self.core.previously_visible_scrollable_elements_,
                &mut client,
            )
        }
        fn MaybeFlashAllScrollbars(&mut self, tracking: ElementId, did_scroll: bool) -> bool {
            let settings = self.core.settings_;
            self.WithScrollbarFlashControllers(|controllers, flashed, _previous, client| {
                MaybeFlashAllScrollbarsForHost(
                    settings,
                    controllers,
                    flashed,
                    tracking,
                    did_scroll,
                    client,
                )
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:6365-6438.
        pub fn MaybeFlashEnteredViewportScrollbars(
            &mut self,
            element_id: ElementId,
            scroll_delta: &Vector2dF,
        ) {
            if !self.core.settings_.scrollbar_flash_once_visible_on_viewport {
                return;
            }
            let last_scroll_delta = *self
                .core
                .accumulated_scroll_deltas_by_element_id_
                .entry(element_id)
                .or_default();
            let new_scroll_delta = last_scroll_delta + *scroll_delta;
            if last_scroll_delta.Length() > new_scroll_delta.Length() {
                self.core
                    .accumulated_scroll_deltas_by_element_id_
                    .insert(element_id, *scroll_delta);
            } else {
                self.core
                    .accumulated_scroll_deltas_by_element_id_
                    .insert(element_id, new_scroll_delta);
            }
            let accumulated = self.core.accumulated_scroll_deltas_by_element_id_[&element_id];
            if accumulated.x().abs() < kScrollDeltaThreshold
                && accumulated.y().abs() < kScrollDeltaThreshold
            {
                return;
            }
            self.core
                .accumulated_scroll_deltas_by_element_id_
                .insert(element_id, Vector2dF::default());
            let visible_viewport_rect = self
                .active_tree_
                .as_ref()
                .unwrap()
                .GetDeviceViewportWithExternal(*self.core.external_viewport_);
            self.WithScrollbarFlashControllers(
                |controllers, _flashed, previous_visible, client| {
                    for (&scroll_element_id, controller) in controllers.iter_mut() {
                        if scroll_element_id == element_id {
                            continue;
                        }
                        let scrollbars = client.ScrollbarsFor(scroll_element_id);
                        if scrollbars.is_empty() {
                            continue;
                        }
                        let mut combined_bounds_in_screen = Rect::default();
                        for scrollbar_layer in scrollbars {
                            let transform = client.Scrollbar_ScreenSpaceTransform(&scrollbar_layer);
                            let bounds = client.Scrollbar_bounds(&scrollbar_layer);
                            let scrollbar_bounds_in_screen = MathUtil::MapEnclosingClippedRect(
                                &transform,
                                Rect::new(0, 0, bounds.width(), bounds.height()),
                            );
                            if combined_bounds_in_screen.IsEmpty() {
                                combined_bounds_in_screen = scrollbar_bounds_in_screen;
                            } else {
                                combined_bounds_in_screen.Union(scrollbar_bounds_in_screen);
                            }
                        }
                        let was_visible = previous_visible.contains(&scroll_element_id);
                        let mut intersection = visible_viewport_rect;
                        intersection.Intersect(combined_bounds_in_screen);
                        // Source multiplies integer dimensions before its float comparison.
                        let is_visible = (intersection.width * intersection.height) as f32
                            >= (combined_bounds_in_screen.width * combined_bounds_in_screen.height)
                                as f32
                                * kIntersectionThresholdAreaPercentage;
                        if is_visible && !was_visible {
                            controller
                                .as_mut()
                                .expect("source scrollbar controller dereference")
                                .DidScrollUpdate(client);
                            previous_visible.insert(scroll_element_id);
                        } else if !is_visible && was_visible {
                            previous_visible.remove(&scroll_element_id);
                        }
                    }
                },
            );
        }
    }

    use super::*;
    use layerize_commit::geometry::PointF;
    use layerize_commit::geometry::Rect;
    use layerize_commit::geometry::SizeF;
    use layerize_commit::geometry::Vector2dF;
    use compositor_input::compositor_input_interfaces::InputScrollbarHost;
    use compositor_input::input_handler::InputHandlerWeak;
    use compositor_input::input_handler::InputTraceField;
    use compositor_input::input_handler::InputTraceValue;
    use compositor_input::input_handler_types::InputFeature;
    use compositor_input::input_handler_types::ScrollInputType;
    use compositor_input::input_handler_types::ScrollTrackingType;
    use compositor_input::input_handler_types::ScrollingThread;
    use compositor_input::input_types::InputLayerId;
    use compositor_input::input_types::InputScrollNodeId;
    use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
    use crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbar;
    use crate::cc::input::{
        browser_controls_offset_tag_modifications::BrowserControlsOffsetTagModifications,
        browser_controls_state::BrowserControlsState,
        event_listener_properties::{EventListenerClass, EventListenerProperties},
        overscroll_behavior::OverscrollBehavior,
        scroll_state::ScrollState,
    };
    impl HostImplInputFacade<'_> {
        fn InputActiveTree(&self) -> &LayerTreeImpl {
            self.active_tree_
                .as_ref()
                .expect("source active_tree is nonnull")
        }
        fn InputActiveTreeMut(&mut self) -> &mut LayerTreeImpl {
            self.active_tree_
                .as_mut()
                .expect("source active_tree is nonnull")
        }
        fn InputLayer(&self, layer: &InputLayerId) -> &crate::runtime::layer::CompositorLayer {
            let tree = self.InputActiveTree();
            assert_eq!(
                layer.tree, tree.id,
                "input layer belongs to current active tree"
            );
            tree.LayerById(layer.id)
                .expect("source live LayerImpl pointer")
        }
        fn AsWeakPtr(&self) -> HostImplWeak {
            HostImplWeak {
                owner: *self.core.owner_id_,
                alive: Arc::downgrade(&*self.core.weak_factory_),
            }
        }
        pub fn SetNeedsOneBeginImplFrame(&mut self) {
            let promises = RequestBeginImplFrameForHost(
                *self.core.delegate_,
                self.core.latency_info_swap_promise_monitor_,
                self.core.events_metrics_manager_,
                &mut self.context,
            );
            QueuePinnedLatencyPromisesOnActiveTree(self.InputActiveTreeMut(), promises);
        }
        fn RenewTreePriority(&mut self) {
            self.context
                .services
                .DelegateRenewTreePriority(*self.core.delegate_)
        }
        fn SetNeedsRedraw(&mut self, animation_only: bool, skip: bool) {
            let promises = RequestRedrawForHost(
                self.core.settings_,
                *self.core.delegate_,
                self.core.latency_info_swap_promise_monitor_,
                self.core.events_metrics_manager_,
                animation_only,
                skip,
                &mut self.context,
            );
            QueuePinnedLatencyPromisesOnActiveTree(self.InputActiveTreeMut(), promises);
        }
        fn WithBrowserControls<SkRegion>(
            &mut self,
            callback: impl FnOnce(
                &mut BrowserControlsOffsetManager,
                &mut dyn BrowserControlsOffsetManagerClient<
                    BeginMainFrameReason = crate::runtime::input::BeginMainFrameReason,
                >,
            ) -> SkRegion,
        ) -> SkRegion {
            let manager = self
                .browser_controls_offset_manager_
                .as_mut()
                .expect("source browser controls manager");
            let mut client = HostImplBrowserControlsClient {
                core: self.core.reborrow(),
                active_tree_: self.active_tree_.reborrow(),
                pending_tree_: self.pending_tree_.reborrow(),
                recycle_tree_: self.recycle_tree_.reborrow(),
                scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
                image_animation_controller_: &mut *self.image_animation_controller_,
                context: &mut self.context,
            };
            callback(manager, &mut client)
        }
        fn WithScrollbarAnimationController<SkRegion>(
            &mut self,
            id: ElementId,
            callback: impl FnOnce(
                Option<&mut ScrollbarAnimationController>,
                &mut dyn ScrollbarAnimationControllerClient<
                    Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
                >,
            ) -> SkRegion,
        ) -> SkRegion {
            self.WithActiveMutation(|tree, host| host.WithScrollbarController(tree, id, callback))
        }
        fn WithScrollbarAnimationControllers<SkRegion>(
            &mut self,
            callback: impl FnOnce(
                &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
                &mut dyn ScrollbarAnimationControllerClient<
                    Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
                >,
            ) -> SkRegion,
        ) -> SkRegion {
            let mut client = HostImplScrollbarClient {
                active_tree: self.active_tree_.as_mut().unwrap(),
                settings: self.core.settings_,
                delegate: *self.core.delegate_,
                events: self.core.events_metrics_manager_,
                latency_monitors: self.core.latency_info_swap_promise_monitor_,
                context: &mut self.context,
            };
            callback(self.scrollbar_animation_controllers_, &mut client)
        }
    }
    // cc::CompositorDelegateForInput (cc/input/compositor_input_interfaces.h:
    // 125-208) is implemented only by LayerTreeHostImpl; InputHandler calls
    // these methods on this concrete borrow split directly.
    impl HostImplInputFacade<'_> {
        pub fn WithScrollbarHost<SkRegion>(
            &mut self,
            view: &InputHandlerView<'_>,
            last_scroll_update_state: Option<&ScrollState>,
            callback: impl FnOnce(&mut InputScrollbarHost<'_>) -> SkRegion,
        ) -> SkRegion {
            self.WithScrollbarHostForInput(view, last_scroll_update_state, callback)
        }
        pub fn StretchAmount(&self, helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>, id: ElementId) -> Vector2dF {
            self.StretchAmountForInput(helper, id)
        }
        pub fn ConstrainOverscrollDelta(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            delta: &Vector2dF,
        ) -> Vector2dF {
            self.ConstrainOverscrollDeltaForInput(helper, id, delta)
        }
        pub fn IsUserOverscrollable(&self, helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>, id: ElementId) -> bool {
            self.IsUserOverscrollableForInput(helper, id)
        }
        pub fn SetStretchAmount(
            &mut self,
            helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            amount: &Vector2dF,
        ) {
            self.SetStretchAmountForInput(helper, id, amount)
        }
        pub fn ElasticScrollOffset(&self, helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>, id: ElementId) -> PointF {
            self.ElasticScrollOffsetForInput(helper, id)
        }
        pub fn ElasticMaxScrollOffset(&self, helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>, id: ElementId) -> PointF {
            self.ElasticMaxScrollOffsetForInput(helper, id)
        }
        pub fn ElasticScrollBy(
            &mut self,
            helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            delta: &Vector2dF,
        ) {
            self.ElasticScrollByForInput(helper, id, delta)
        }
        pub fn ElasticRequestOneBeginFrame(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            self.ElasticRequestOneBeginFrameForInput(helper)
        }
        pub fn CreateScrollElasticityHelper(&mut self) -> Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl> {
            self.CreateScrollElasticityHelperForInput()
        }
        pub fn ResetStretchAmounts(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            self.ResetStretchAmountsForInput(helper)
        }
        pub fn ApplyStretchAmountsToPending(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            self.ApplyStretchAmountsToPendingForInput(helper)
        }
        pub fn ApplyStretchAmountsToActive(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            self.ApplyStretchAmountsToActiveForInput(helper)
        }

        // Source: cc/input/input_handler.cc:2501-2502; cc/trees/layer_tree_impl.cc:3040-3063.
        pub fn ActiveTree_FindFrameElementIdAtPoint(
            &mut self,
            view: &InputHandlerView<'_>,
            point: PointF,
        ) -> ElementId {
            self.WithActiveMutation(|tree, host| {
                let mut draw_host = HostImplDrawFacade { host, view };
                tree.FindFrameElementIdAtPointWithHost(&point, &mut draw_host)
            })
        }
        // Source: cc/trees/layer_tree_impl.cc:2783-2818. Only the native nonowning
        // layer identity leaves this synchronous resident-tree borrow.
        pub fn ActiveTree_FindLayerThatIsHitByPointInWheelEventHandlerRegion(
            &mut self,
            view: &InputHandlerView<'_>,
            point: PointF,
        ) -> Option<InputLayerId> {
            self.WithActiveMutation(|tree, host| {
                let mut draw_host = HostImplDrawFacade { host, view };
                let id = tree.id;
                tree.FindLayerThatIsHitByPointInWheelEventHandlerRegionWithHost(
                    &point,
                    &mut draw_host,
                )
                .map(|layer| InputLayerId {
                    tree: id,
                    id: crate::runtime::layer::CompositorLayer::id(layer),
                })
            })
        }
        pub fn ActiveTree_FindLayerThatIsHitByPointInTouchHandlerRegion(
            &mut self,
            view: &InputHandlerView<'_>,
            rect: RectF,
        ) -> Option<InputLayerId> {
            self.WithActiveMutation(|tree, host| {
                let mut draw_host = HostImplDrawFacade { host, view };
                let id = tree.id;
                tree.FindLayerThatIsHitByPointInTouchHandlerRegionWithHost(&rect, &mut draw_host)
                    .map(|layer| InputLayerId {
                        tree: id,
                        id: crate::runtime::layer::CompositorLayer::id(
                            layer,
                        ),
                    })
            })
        }
        // Source: cc/trees/layer_tree_impl.cc:2747-2781.
        pub fn ActiveTree_FindLayerThatIsHitByPoint(
            &mut self,
            view: &InputHandlerView<'_>,
            point: PointF,
        ) -> Option<InputLayerId> {
            self.WithActiveMutation(|tree, host| {
                let mut draw_host = HostImplDrawFacade { host, view };
                let id = tree.id;
                tree.FindLayerThatIsHitByPointWithHost(&point, &mut draw_host)
                    .map(|layer| InputLayerId {
                        tree: id,
                        id: crate::runtime::layer::CompositorLayer::id(
                            layer,
                        ),
                    })
            })
        }
        // Source: cc/trees/layer_tree_impl.cc:2820-2899. This Vec is the source's
        // ordered hit-test output, containing only stable nonowning layer IDs.
        pub fn ActiveTree_FindLayersUpToFirstScrollableOrOpaqueToHitTest(
            &mut self,
            view: &InputHandlerView<'_>,
            point: PointF,
        ) -> Vec<InputLayerId> {
            self.WithActiveMutation(|tree, host| {
                let mut draw_host = HostImplDrawFacade { host, view };
                let id = tree.id;
                tree.FindLayersUpToFirstScrollableOrOpaqueToHitTestWithHost(&point, &mut draw_host)
                    .into_iter()
                    .map(|layer| InputLayerId {
                        tree: id,
                        id: crate::runtime::layer::CompositorLayer::id(
                            layer,
                        ),
                    })
                    .collect()
            })
        }

        // Source: cc/trees/layer_tree_host_impl.cc:4791-4823.
        pub fn ScrollAnimationCreate(
            &mut self,
            scroll_node: &InputScrollNodeId,
            delta: &Vector2dF,
            delayed_by: TimeDelta,
        ) -> bool {
            let tree = self.active_tree_.as_ref().unwrap();
            assert_eq!(tree.id, scroll_node.tree);
            let kEpsilon = 0.1_f32;
            let scroll_animated = delta.x().abs() > kEpsilon || delta.y().abs() > kEpsilon;
            if !scroll_animated {
                self.WithActiveMutation(|tree, host| {
                    tree.ScrollNodeByWithHost(scroll_node.index, delta, host)
                });
                self.context
                    .services
                    .TraceHostImplGEvent("cc", "no scroll animation due to small delta");
                return false;
            }
            let tree = self.active_tree_.as_ref().unwrap();
            let trees = tree.property_trees();
            let scroll_tree = trees.scroll_tree();
            let node = scroll_tree.Node(scroll_node.index);
            let current_offset = scroll_tree.current_scroll_offset(node.element_id, trees.state());
            let target_offset = scroll_tree.ClampScrollOffsetToLimits(
                current_offset + *delta,
                node,
                trees.transform_tree(),
                trees.state(),
            );
            let animation_start_offset = self
                .core
                .current_begin_frame_tracker_
                .DangerousMethodCurrentOrLast()
                .interval;
            if let Some(receiver) = self
                .animation_reentry
                .as_mut()
                .filter(|r| r.MatchesElement(node.element_id))
            {
                receiver.CreateMouseWheelScrollAnimation(
                    node.element_id,
                    target_offset,
                    current_offset,
                    delayed_by,
                    animation_start_offset,
                );
            } else {
                self.context.services.MutatorImplOnlyScrollAnimationCreate(
                    self.core.mutator_host_,
                    node.element_id,
                    target_offset,
                    current_offset,
                    delayed_by,
                    animation_start_offset,
                );
            }
            self.SetNeedsOneBeginImplFrame();
            true
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4844-4862.
        pub fn WillScrollContent(&mut self, element_id: ElementId) {
            if !self.MaybeFlashAllScrollbars(element_id, false) {
                self.WithScrollbarAnimationController(element_id, |controller, client| {
                    if let Some(controller) = controller {
                        controller.WillUpdateScroll(client);
                    }
                });
            }
            self.context
                .services
                .SaveActiveEventMetrics(self.core.events_metrics_manager_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4864-4970.
        pub fn DidScrollContent(
            &mut self,
            view: &crate::cc::input::input_handler::InputHandlerView<'_>,
            element_id: ElementId,
            animated: bool,
            scroll_delta: &Vector2dF,
        ) {
            if self.core.settings_.enable_scroll_performance_timing
                && !animated
                && element_id != ElementId::default()
                && !scroll_delta.IsZero()
            {
                self.context
                    .services
                    .RecordAppliedScrollObservation(self.core.events_metrics_manager_, element_id);
            }
            *self.core.scroll_accumulated_this_frame_ += *scroll_delta;
            *self.core.frame_max_scroll_delta_ =
                layerize_commit::geometry::cpp_max(scroll_delta.x().abs(), scroll_delta.y().abs());
            if !self.MaybeFlashAllScrollbars(element_id, true) {
                self.WithScrollbarAnimationController(element_id, |controller, client| {
                    if let Some(controller) = controller {
                        controller.DidScrollUpdate(client);
                    }
                });
            }
            self.MaybeFlashEnteredViewportScrollbars(element_id, scroll_delta);
            let is_currently_scrolling = view
                .IsCurrentlyScrollingForTree(self.InputActiveTree().property_trees().scroll_tree());
            if is_currently_scrolling {
                if !self.core.settings_.single_thread_proxy_scheduler {
                    self.context
                        .services
                        .DelegateSetWaitingForScrollEvent(*self.core.delegate_, false);
                }
                if self
                    .context
                    .services
                    .NewContentForCheckerboardedScrollsEnabled()
                    && self
                        .context
                        .services
                        .NewContentForCheckerboardedScrollsPerFrame()
                {
                    *self.core.prioritize_new_content_due_to_checkerboarding_ = false;
                    let tree = self.active_tree_.as_ref().unwrap();
                    let trees = tree.property_trees();
                    let scroll_tree = trees.scroll_tree();
                    if let Some(cull_rect) = scroll_tree.ScrollingContentsCullRect(element_id) {
                        if let Some(scroll_node) = scroll_tree.FindNodeFromElementId(element_id) {
                            if scroll_node.transform_id != kInvalidPropertyNodeId {
                                let bounds =
                                    scroll_tree.container_bounds(scroll_node.id, trees.state());
                                let mut visible_rect =
                                    layerize_commit::geometry::RectF::from(Rect::new(
                                        scroll_node.container_origin.x(),
                                        scroll_node.container_origin.y(),
                                        bounds.width(),
                                        bounds.height(),
                                    ));
                                let offset = scroll_tree
                                    .current_scroll_offset(element_id, trees.state())
                                    .OffsetFromOrigin();
                                visible_rect.Offset(offset.x(), offset.y());
                                let transform_to_screen =
                                    trees.transform_tree().ToScreen(scroll_node.transform_id);
                                visible_rect =
                                    MathUtil::MapClippedRect(transform_to_screen, visible_rect);
                                visible_rect.Intersect(
                                    crate::cc::layers::render_surface_impl::RenderSurfaceImpl::DrawableContentRectForPropertyTrees(
                                        tree.RootRenderSurface().unwrap(),
                                        tree.property_trees(),
                                    ),
                                );
                                let to_screen_cull_rect = MathUtil::MapClippedRect(
                                    transform_to_screen,
                                    layerize_commit::geometry::RectF::from(*cull_rect),
                                );
                                if !to_screen_cull_rect.Contains(visible_rect) {
                                    *self.core.prioritize_new_content_due_to_checkerboarding_ =
                                        true;
                                }
                            }
                        }
                    }
                }
                self.RenewTreePriority();
            }
            if !animated {
                self.SetNeedsRedraw(false, false);
            }
        }
        pub fn LayerGetAllowedTouchAction(
            &mut self,
            layer: &InputLayerId,
            rect: Rect,
        ) -> crate::cc::input::touch_action::TouchAction {
            self.InputLayer(layer).GetAllowedTouchAction(rect)
        }
        pub fn LayerScrollTreeIndex(&mut self, layer: &InputLayerId) -> i32 {
            compositor_layers::cc::layers::layer_impl::context::LayerImplOwner::impl_base(self.InputLayer(layer)).scroll_tree_index()
        }
        // Source: cc/trees/property_tree.cc:2073-2100.
        pub fn CollectScrollDeltas(
            &mut self,
            data: &mut CompositorCommitData,
            inner: ElementId,
            fractional: bool,
            snapped: BTreeMap<
                ElementId,
                crate::cc::input::scroll_snap_data::TargetSnapAreaElementIds,
            >,
            mutator: Option<&crate::runtime::input::MutatorHost>,
            next_bmf: bool,
        ) {
            let trees = self.InputActiveTree().property_trees();
            trees.scroll_tree().CollectScrollDeltas(
                data,
                inner,
                fractional,
                &snapped,
                mutator.map(|m| m as &dyn layerize_commit::property_tree_services::PropertyTreeMutatorHost),
                next_bmf,
                trees.state(),
            );
        }
        // Source: cc/layers/viewport.cc:41-80.
        pub fn ViewportScrollBy(
            &mut self,
            view: &InputHandlerView<'_>,
            delta: Vector2dF,
            point: Point,
            direct: bool,
            controls: bool,
            outer: bool,
            inertial: bool,
        ) -> crate::cc::input::input_handler::ViewportScrollResult {
            self.WithViewport(Some(view), |viewport, c| {
                viewport.ScrollBy(delta, point, direct, controls, outer, inertial, c)
            })
        }
        // Source: cc/layers/viewport.cc:199-225.
        pub fn ViewportScrollAnimated(
            &mut self,
            view: &InputHandlerView<'_>,
            delta: Vector2dF,
            delayed_by: TimeDelta,
        ) -> crate::cc::input::input_handler::ViewportScrollResult {
            self.WithViewport(Some(view), |viewport, c| {
                viewport.ScrollAnimated(delta, delayed_by, c)
            })
        }
        pub fn ViewportPinchUpdate(
            &mut self,
            view: &InputHandlerView<'_>,
            magnify: f32,
            anchor: Point,
        ) {
            self.WithViewport(Some(view), |viewport, c| {
                viewport.PinchUpdate(magnify, anchor, c)
            });
        }
        pub fn ViewportPinchEnd(
            &mut self,
            view: &InputHandlerView<'_>,
            anchor: Point,
            snap_to_min: bool,
        ) {
            self.WithViewport(Some(view), |viewport, c| {
                viewport.PinchEnd(anchor, snap_to_min, c)
            });
        }
        pub fn Viewport_ShouldScroll(&mut self, node: &InputScrollNodeId) -> bool {
            self.WithViewport(None, |viewport, c| viewport.ShouldScroll(node, c))
        }
        pub fn Viewport_CanScroll(
            &mut self,
            view: &InputHandlerView<'_>,
            node: &InputScrollNodeId,
            state: &ScrollState,
        ) -> bool {
            self.WithViewport(Some(view), |viewport, c| viewport.CanScroll(node, state, c))
        }
        pub fn Viewport_TotalScrollOffset(&mut self) -> PointF {
            ViewportTotalScrollOffsetForTree(self.InputActiveTree())
        }

        // Source: cc/trees/layer_tree_impl.h:138; cc/trees/property_tree.h:70-73.
        pub fn ActiveTreeId(&mut self) -> LayerTreeId {
            self.InputActiveTree().id
        }
        // Source: cc/trees/property_tree.h:87; cc/trees/property_tree.h:103; cc/trees/property_tree.h:127.
        pub fn ReadScrollNode<SkRegion>(
            &mut self,
            node: &InputScrollNodeId,
            read: impl FnOnce(&ScrollNode) -> SkRegion,
        ) -> SkRegion {
            let tree = self.InputActiveTree();
            assert_eq!(
                node.tree, tree.id,
                "input node belongs to current active tree"
            );
            read(tree.property_trees().scroll_tree().Node(node.index))
        }
        // Source: cc/trees/property_tree.h:87; cc/trees/property_tree.h:103; cc/trees/property_tree.h:127.
        pub fn WriteScrollNode<SkRegion>(
            &mut self,
            node: &InputScrollNodeId,
            write: impl FnOnce(&mut ScrollNode) -> SkRegion,
        ) -> SkRegion {
            let tree = self.InputActiveTreeMut();
            assert_eq!(
                node.tree, tree.id,
                "input node belongs to current active tree"
            );
            write(
                tree.property_trees_mut()
                    .scroll_tree_mutable()
                    .MutableNode(node.index),
            )
        }
        // Source: cc/layers/layer_impl.h:182.
        pub fn LayerOpaqueToHitTest(&mut self, layer: &InputLayerId) -> bool {
            self.InputLayer(layer)
                .OpaqueToHitTest(self.InputActiveTree().property_trees())
        }
        // Source: cc/layers/layer_impl.h:173.
        pub fn LayerIsScrollerOrScrollbar(&mut self, layer: &InputLayerId) -> bool {
            self.InputLayer(layer)
                .IsScrollerOrScrollbar(self.InputActiveTree().property_trees())
        }

        pub fn LayerBelongsToActiveTree(&mut self, layer: &InputLayerId) -> bool {
            layer.tree == self.InputActiveTree().id
        }
        // Source: cc/layers/layer_impl.h:171.
        pub fn LayerIsScrollbarLayer(&mut self, layer: &InputLayerId) -> bool {
            self.InputLayer(layer).AsScrollbarLayer().is_some()
        }

        pub fn LayerScrollbarScrollElementId(&mut self, layer: &InputLayerId) -> ElementId {
            self.InputLayer(layer)
                .AsScrollbarLayer()
                .expect("source ToScrollbarLayer")
                .scroll_element_id()
        }
        // Source: cc/trees/layer_tree_impl.h:341; cc/trees/layer_tree_impl.h:342; cc/trees/layer_tree_impl.h:344.
        pub fn ActiveTree_InnerViewportScrollNode(&mut self) -> Option<InputScrollNodeId> {
            let tree = self.InputActiveTree();
            tree.InnerViewportScrollNode()
                .map(|node| InputScrollNodeId {
                    tree: tree.id,
                    index: node.id,
                })
        }
        // Source: cc/trees/layer_tree_impl.h:351; cc/trees/layer_tree_impl.h:352; cc/trees/layer_tree_impl.h:354.
        pub fn ActiveTree_OuterViewportScrollNode(&mut self) -> Option<InputScrollNodeId> {
            let tree = self.InputActiveTree();
            tree.OuterViewportScrollNode()
                .map(|node| InputScrollNodeId {
                    tree: tree.id,
                    index: node.id,
                })
        }
        // Source: cc/trees/layer_tree_impl.h:402; cc/trees/property_tree.h:250.
        pub fn ActiveTree_device_scale_factor(&mut self) -> f32 {
            self.InputActiveTree().device_scale_factor()
        }
        // Source: cc/trees/layer_tree_impl.h:407.
        pub fn ActiveTree_painted_device_scale_factor(&mut self) -> f32 {
            self.InputActiveTree().painted_device_scale_factor()
        }
        // Source: cc/trees/layer_tree_impl.h:454; cc/trees/property_tree.h:257; cc/trees/property_tree.h:401.
        pub fn ActiveTree_external_page_scale_factor(&mut self) -> f32 {
            self.InputActiveTree().external_page_scale_factor()
        }
        // Source: cc/trees/layer_tree_impl.h:393.
        pub fn ActiveTree_min_page_scale_factor(&mut self) -> f32 {
            self.InputActiveTree().min_page_scale_factor()
        }
        // Source: cc/trees/layer_tree_impl.h:394.
        pub fn ActiveTree_max_page_scale_factor(&mut self) -> f32 {
            self.InputActiveTree().max_page_scale_factor()
        }
        // Source: cc/trees/layer_tree_impl.h:709.
        pub fn ActiveTree_overscroll_behavior(&mut self) -> OverscrollBehavior {
            self.InputActiveTree().overscroll_behavior()
        }
        // Source: cc/trees/layer_tree_impl.h:309; cc/trees/layer_tree_impl.h:310.
        pub fn ActiveTree_TotalScrollOffset(&mut self) -> PointF {
            self.InputActiveTree().TotalScrollOffset()
        }
        // Source: cc/trees/layer_tree_impl.h:311; cc/trees/layer_tree_impl.h:312.
        pub fn ActiveTree_TotalMaxScrollOffset(&mut self) -> PointF {
            self.InputActiveTree().TotalMaxScrollOffset()
        }
        // Source: cc/trees/layer_tree_impl.h:537.
        pub fn ActiveTree_ScrollableSize(&mut self) -> SizeF {
            self.InputActiveTree().ScrollableSize()
        }
        // Source: cc/trees/layer_tree_impl.h:193.
        pub fn ActiveTree_LayerListIsEmpty(&mut self) -> bool {
            self.InputActiveTree().LayerListIsEmpty()
        }
        // Source: cc/trees/layer_tree_impl.h:390; cc/trees/layer_tree_impl.h:465; cc/trees/layer_tree_impl.h:467.
        pub fn ActiveTree_current_page_scale_factor(&mut self) -> f32 {
            self.InputActiveTree()
                .current_page_scale_factor_for_tree(true)
        }
        // Source: cc/trees/layer_tree_impl.h:463.
        pub fn ActiveTree_page_scale_factor_for_scroll(&mut self) -> f32 {
            self.InputActiveTree()
                .page_scale_factor_for_scroll_for_tree(
                    true,
                    self.core.settings_.is_for_scalable_page,
                )
        }
        // Source: cc/trees/layer_tree_impl.h:741.
        pub fn ActiveTree_event_listener_properties(
            &mut self,
            class: EventListenerClass,
        ) -> EventListenerProperties {
            self.InputActiveTree().event_listener_properties(class)
        }
        // Source: cc/trees/layer_tree_impl.h:649.
        pub fn ActiveTree_PointHitsMainThreadScrollHitTestRegion(
            &mut self,
            point: PointF,
            layer: &InputLayerId,
        ) -> bool {
            self.InputActiveTree()
                .PointHitsMainThreadScrollHitTestRegion(&point, self.InputLayer(layer))
        }
        // Source: cc/trees/layer_tree_impl.h:652.
        pub fn ActiveTree_PointHitsNonCompositedScroll(
            &mut self,
            point: PointF,
            layer: &InputLayerId,
        ) -> ElementId {
            self.InputActiveTree()
                .PointHitsNonCompositedScroll(&point, self.InputLayer(layer))
        }
        // Source: cc/trees/layer_tree_impl.h:363; cc/trees/layer_tree_impl.h:364; cc/trees/property_tree.h:620; cc/trees/property_tree.h:621.
        pub fn ScrollTree_CurrentlyScrollingNode(&mut self) -> Option<InputScrollNodeId> {
            let tree = self.InputActiveTree();
            tree.property_trees()
                .scroll_tree()
                .CurrentlyScrollingNode()
                .map(|node| InputScrollNodeId {
                    tree: tree.id,
                    index: node.id,
                })
        }
        // Source: cc/trees/property_tree.h:113.
        pub fn ScrollTree_MutableFindNodeFromElementId(
            &mut self,
            id: ElementId,
        ) -> Option<InputScrollNodeId> {
            let tree = self.InputActiveTreeMut();
            let tree_id = tree.id;
            tree.property_trees_mut()
                .scroll_tree_mutable()
                .MutableFindNodeFromElementId(id)
                .map(|node| InputScrollNodeId {
                    tree: tree_id,
                    index: node.id,
                })
        }
        // Source: cc/trees/property_tree.h:93; cc/trees/property_tree.h:105; cc/trees/property_tree.h:119.
        pub fn ScrollTree_MutableNode(&mut self, id: i32) -> InputScrollNodeId {
            let tree = self.InputActiveTreeMut();
            let tree_id = tree.id;
            let node = tree
                .property_trees_mut()
                .scroll_tree_mutable()
                .MutableNode(id);
            InputScrollNodeId {
                tree: tree_id,
                index: node.id,
            }
        }
        // Source: cc/trees/property_tree.h:99.
        pub fn ScrollTree_HasParent(&mut self, node: &InputScrollNodeId) -> bool {
            let tree = self.InputActiveTree();
            assert_eq!(node.tree, tree.id);
            let scroll = tree.property_trees().scroll_tree();
            scroll.HasParent(scroll.Node(node.index))
        }
        // Source: cc/trees/property_tree.h:105.
        pub fn ScrollTree_MutableParent(&mut self, node: &InputScrollNodeId) -> InputScrollNodeId {
            let tree = self.InputActiveTreeMut();
            assert_eq!(node.tree, tree.id);
            let tree_id = tree.id;
            let scroll = tree.property_trees_mut().scroll_tree_mutable();
            // Both source accessors validate the resident parent, without cloning it.
            let parent_id = scroll.Node(node.index).parent_id;
            let parent = scroll.MutableNode(parent_id);
            InputScrollNodeId {
                tree: tree_id,
                index: parent.id,
            }
        }
        // Source: cc/trees/property_tree.h:741.
        pub fn ScrollTree_CanRealizeScrollsOnPendingTree(&mut self, node: &InputScrollNodeId) -> bool {
            let tree = self.InputActiveTree();
            assert_eq!(node.tree, tree.id);
            let scroll = tree.property_trees().scroll_tree();
            scroll.CanRealizeScrollsOnPendingTree(scroll.Node(node.index))
        }
        // Source: cc/trees/property_tree.h:742.
        pub fn ScrollTree_ShouldRealizeScrollsOnMain(&mut self, node: &InputScrollNodeId) -> bool {
            let tree = self.InputActiveTree();
            assert_eq!(node.tree, tree.id);
            let scroll = tree.property_trees().scroll_tree();
            scroll.ShouldRealizeScrollsOnMain(scroll.Node(node.index))
        }
        // Source: cc/trees/property_tree.h:635.
        pub fn ScrollTree_current_scroll_offset(&mut self, id: ElementId) -> PointF {
            let (scroll, _, state) = self
                .InputActiveTree()
                .property_trees()
                .scroll_tree_read_context();
            scroll.current_scroll_offset(id, state)
        }
        // Source: cc/trees/property_tree.h:714.
        pub fn ScrollTree_ClampScrollOffsetToLimits(
            &mut self,
            offset: PointF,
            node: &InputScrollNodeId,
        ) -> PointF {
            let tree = self.InputActiveTree();
            assert_eq!(node.tree, tree.id);
            let (scroll, transform, state) = tree.property_trees().scroll_tree_read_context();
            scroll.ClampScrollOffsetToLimits(offset, scroll.Node(node.index), transform, state)
        }
        // Source: cc/trees/property_tree.h:961; cc/trees/property_tree.h:963.
        pub fn ScrollTree_outer_viewport_container_bounds_delta(&mut self) -> Vector2dF {
            self.InputActiveTree()
                .property_trees()
                .outer_viewport_container_bounds_delta()
        }
        // Source: cc/trees/layer_tree_impl.h:365.
        pub fn SetCurrentlyScrollingNode(&mut self, node: InputScrollNodeId) {
            let tree = self.InputActiveTreeMut();
            assert_eq!(node.tree, tree.id);
            tree.property_trees().scroll_tree().Node(node.index);
            tree.property_trees_mut()
                .scroll_tree_mutable()
                .set_currently_scrolling_node(node.index)
        }
        // Source: cc/trees/layer_tree_impl.h:366.
        pub fn ClearCurrentlyScrollingNode(&mut self) {
            self.InputActiveTreeMut()
                .property_trees_mut()
                .scroll_tree_mutable()
                .set_currently_scrolling_node(
                    crate::cc::trees::property_ids::kInvalidPropertyNodeId,
                )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5029-5031.
        pub fn GetBrowserControlsTopOffset(&self) -> f32 {
            let client = HostImplBrowserControlsReadClient {
                active_tree: self.InputActiveTree(),
                frame_tracker: self.core.current_begin_frame_tracker_,
                services: self.context.services,
            };
            self.browser_controls_offset_manager_
                .as_ref()
                .expect("source browser_controls manager")
                .ControlsTopOffset(&client)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5105-5110.
        pub fn PredictViewportBoundsDelta(&self, current: f64, distance: Vector2dF) -> f64 {
            let client = HostImplBrowserControlsReadClient {
                active_tree: self.InputActiveTree(),
                frame_tracker: self.core.current_begin_frame_tracker_,
                services: self.context.services,
            };
            self.browser_controls_offset_manager_
                .as_ref()
                .expect("source browser_controls manager")
                .PredictViewportBoundsDelta(&client, current, distance)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5112-5115.
        pub fn ElementHasImplOnlyScrollAnimation(&self, id: ElementId) -> bool {
            if let Some(receiver) = self
                .animation_reentry
                .as_ref()
                .filter(|r| r.MatchesElement(id))
            {
                return receiver.ElementHasImplOnlyScrollAnimation(id);
            }
            self.context
                .services
                .MutatorElementHasImplOnlyScrollAnimation(self.core.mutator_host_, id)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5128-5130.
        pub fn HasAnimatedScrollbars(&self) -> bool {
            !self.scrollbar_animation_controllers_.is_empty()
        }
        // Source: cc/trees/layer_tree_host_impl.h:580.
        pub fn GetSettings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
            self.core.settings_
        }
        // Source: cc/trees/layer_tree_host_impl.cc:562-564.
        pub fn IsInHighLatencyMode(&self) -> bool {
            *self.core.impl_thread_phase_ == ImplThreadPhase::IDLE
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5025-5027.
        pub fn ScrollAnimationAbort(&mut self, element_id: ElementId) {
            if let Some(receiver) = self
                .animation_reentry
                .as_mut()
                .filter(|r| r.MatchesElement(element_id))
            {
                receiver.AbortScrollAnimation(element_id, false);
                return;
            }
            self.context
                .services
                .MutatorScrollAnimationAbort(self.core.mutator_host_, element_id);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5033-5035.
        pub fn ScrollBegin(&mut self) {
            self.WithBrowserControls(|manager, client| manager.ScrollBegin(client));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5037-5040.
        pub fn ScrollEnd(&mut self, delta: &Vector2dF) {
            self.WithBrowserControls(|manager, client| manager.ScrollEnd(client, delta));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5042-5046.
        pub fn StartScrollSequence(
            &mut self,
            sequence: crate::runtime::input::FrameSequenceTrackerType,
            thread: crate::runtime::input::SmoothEffectDrivingThread,
        ) {
            self.context.services.FrameTrackersStartScrollSequence(
                self.core.frame_trackers_,
                sequence,
                thread,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5048-5050.
        pub fn StopSequence(&mut self, sequence: crate::runtime::input::FrameSequenceTrackerType) {
            self.context
                .services
                .FrameTrackersStopSequence(self.core.frame_trackers_, sequence);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5060-5067.
        pub fn ScrollbarAnimationMouseLeave(&mut self, id: ElementId) {
            self.WithScrollbarAnimationController(id, |controller, client| {
                if let Some(controller) = controller {
                    controller.DidMouseLeave(client);
                }
            });
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5069-5077.
        pub fn ScrollbarAnimationMouseMove(&mut self, id: ElementId, point: PointF) {
            self.WithScrollbarAnimationController(id, |controller, client| {
                if let Some(controller) = controller {
                    controller.DidMouseMove(client, point);
                }
            });
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5079-5088.
        pub fn ScrollbarAnimationMouseDown(&mut self, id: ElementId) -> bool {
            self.WithScrollbarAnimationController(id, |controller, client| {
                if let Some(controller) = controller {
                    controller.DidMouseDown(client);
                    return true;
                }
                false
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5090-5098.
        pub fn ScrollbarAnimationMouseUp(&mut self, id: ElementId) -> bool {
            self.WithScrollbarAnimationController(id, |controller, client| {
                if let Some(controller) = controller {
                    controller.DidMouseUp(client);
                    return true;
                }
                false
            })
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5052-5054.
        pub fn PinchBegin(&mut self) {
            self.WithBrowserControls(|manager, client| manager.PinchBegin(client));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5056-5058.
        pub fn PinchEnd(&mut self) {
            self.WithBrowserControls(|manager, client| manager.PinchEnd(client));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:943-945.
        pub fn SetNeedsAnimateInput(&mut self) {
            self.SetNeedsOneBeginImplFrame();
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5100-5103.
        pub fn TickScrollAnimations(&mut self) {
            let time = self
                .core
                .current_begin_frame_tracker_
                .DangerousMethodCurrentOrLast()
                .frame_time;
            self.context.services.MutatorTickScrollAnimations(
                self.core.mutator_host_,
                time,
                self.active_tree_.as_ref().unwrap().property_trees(),
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:947-951.
        pub fn CreateLatencyInfoSwapPromiseMonitor(
            &mut self,
            latency: Option<&mut crate::runtime::input::LatencyInfo>,
        ) -> Option<Box<dyn crate::runtime::input::LatencyInfoSwapPromiseMonitor>> {
            let monitor = self
                .context
                .services
                .CreateLatencyInfoSwapPromiseMonitor(latency, self.AsWeakPtr());
            self.core
                .latency_info_swap_promise_monitor_
                .insert(monitor.identity());
            Some(monitor as Box<dyn crate::runtime::input::LatencyInfoSwapPromiseMonitor>)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:953-957.
        pub fn GetScopedEventMetricsMonitor(
            &mut self,
            done_callback: crate::runtime::input::EventMetricsDoneCallback,
        ) -> Option<Box<dyn crate::runtime::input::EventMetricsScopedMonitor>> {
            Some(
                self.context
                    .services
                    .GetScopedEventMetricsMonitor(self.core.events_metrics_manager_, done_callback),
            )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:959-961.
        pub fn DidScrollForMetrics(&mut self) {
            self.context
                .services
                .SetDidScrollForMetrics(self.core.events_metrics_manager_, true);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:963-967.
        pub fn NotifyInputEvent(&mut self, is_fling: bool) {
            NotifyInputEventForHost(
                self.core.has_input_for_frame_interval_,
                self.core.has_input_resetter_,
                self.core.has_non_fling_input_since_last_frame_,
                is_fling,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5117-5126.
        pub fn UpdateImplAnimationScrollTargetWithDelta(
            &mut self,
            delta: Vector2dF,
            node_id: i32,
            delayed_by: TimeDelta,
            id: ElementId,
        ) -> Option<PointF> {
            let trees = self.active_tree_.as_ref().unwrap().property_trees();
            let max_offset =
                trees
                    .scroll_tree()
                    .MaxScrollOffset(node_id, trees.transform_tree(), trees.state());
            let time = self
                .core
                .current_begin_frame_tracker_
                .DangerousMethodCurrentOrLast()
                .frame_time;
            if let Some(receiver) = self
                .animation_reentry
                .as_mut()
                .filter(|r| r.MatchesElement(id))
            {
                return receiver
                    .UpdateScrollAnimationTarget(delta, max_offset, time, delayed_by, id);
            }
            self.context
                .services
                .MutatorImplOnlyScrollAnimationUpdateTarget(
                    self.core.mutator_host_,
                    delta,
                    max_offset,
                    time,
                    delayed_by,
                    id,
                )
        }
        // Source: cc/trees/layer_tree_host_impl.cc:543-546.
        pub fn SetDeferBeginMainFrame(&mut self, defer: bool) {
            self.context
                .services
                .DelegateSetDeferBeginMainFrameFromImpl(*self.core.delegate_, defer);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:472-482.
        pub fn DidUpdateScrollAnimationCurve(&mut self) {
            NotifyLatencyMonitorsForHost(
                self.core.latency_info_swap_promise_monitor_,
                &mut self.context,
            );
            self.context
                .services
                .SaveActiveEventMetrics(self.core.events_metrics_manager_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:484-487.
        pub fn DidStartPinchZoom(&mut self) {
            self.RenewTreePriority();
            self.context
                .services
                .TrackersStartPinchZoom(self.core.frame_trackers_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:498-501.
        pub fn DidUpdatePinchZoom(&mut self) {
            self.SetNeedsRedraw(false, false);
            self.RenewTreePriority();
        }
        // Source: cc/trees/layer_tree_host_impl.cc:489-496.
        pub fn DidEndPinchZoom(&mut self) {
            self.active_tree_
                .as_mut()
                .unwrap()
                .set_needs_update_draw_properties();
            self.SetNeedsRedraw(false, false);
            self.context
                .services
                .TrackersStopPinchZoom(self.core.frame_trackers_);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:503-508.
        pub fn DidStartScroll(&mut self) {
            if !self.core.settings_.single_thread_proxy_scheduler {
                self.context
                    .services
                    .DelegateSetHasActiveThreadedScroll(*self.core.delegate_, true);
            }
            self.RenewTreePriority();
        }
        // Source: cc/trees/layer_tree_host_impl.cc:510-528.
        pub fn DidEndScroll(&mut self) {
            if self
                .context
                .services
                .NewContentForCheckerboardedScrollsEnabled()
                && self
                    .context
                    .services
                    .NewContentForCheckerboardedScrollsPerScroll()
            {
                *self.core.prioritize_new_content_due_to_checkerboarding_ = false;
            }
            if !self.core.settings_.single_thread_proxy_scheduler {
                self.context
                    .services
                    .DelegateSetHasActiveThreadedScroll(*self.core.delegate_, false);
                self.context
                    .services
                    .DelegateSetWaitingForScrollEvent(*self.core.delegate_, false);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            if let Some(observer) = self.core.render_frame_metadata_observer_.as_mut() {
                self.context
                    .services
                    .RenderFrameMetadataObserverDidEndScroll(observer);
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:530-535.
        pub fn DidMouseEnterNonViewportScroller(&mut self, element_id: ElementId) {
            self.WithScrollbarAnimationController(element_id, |controller, client| {
                if let Some(controller) = controller {
                    controller.DidScrollUpdate(client);
                }
            });
        }
        // Source: cc/trees/layer_tree_host_impl.cc:537-541.
        pub fn DidMouseLeave(&mut self) {
            self.WithScrollbarAnimationControllers(|controllers, client| {
                for controller in controllers.values_mut() {
                    controller.as_mut().unwrap().DidMouseLeave(client);
                }
            });
        }
        // Source: cc/trees/layer_tree_host_impl.cc:558-560.
        pub fn HasScrollLinkedAnimation(&self, for_scroller: ElementId) -> bool {
            self.context
                .services
                .MutatorHasScrollLinkedAnimation(&*self.core.mutator_host_, for_scroller)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:548-556.
        pub fn UpdateBrowserControlsState(
            &mut self,
            constraints: crate::cc::input::browser_controls_state::BrowserControlsState,
            current: crate::cc::input::browser_controls_state::BrowserControlsState,
            animate: bool,
            offset_tag_modifications:Option<&crate::cc::input::browser_controls_offset_tag_modifications::BrowserControlsOffsetTagModifications>,
        ) {
            self.WithBrowserControls(|manager, client| {
                manager.UpdateBrowserControlsState(
                    client,
                    constraints,
                    current,
                    animate,
                    offset_tag_modifications,
                )
            });
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn PageScaleFactor(&self) -> f32 {
            self.InputActiveTree()
                .page_scale_factor_for_scroll_for_tree(
                    true,
                    self.core.settings_.is_for_scalable_page,
                )
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn VisualDeviceViewportSize(&self) -> Size {
            *self.core.visual_device_viewport_size_
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn SetNeedsCommit(&mut self, reason: crate::runtime::input::BeginMainFrameReason) {
            RequestCommitForHost(
                self.core.settings_,
                *self.core.delegate_,
                reason,
                &mut self.context,
            )
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn input_handler_id(&self) -> u64 {
            self.core.owner_id_.0
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn Now(&self) -> TimeTicks {
            self.context.services.MonotonicTimeNow()
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn feature(&self, feature: InputFeature) -> bool {
            self.context.services.InputFeatureEnabled(feature)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn scroll_event_dispatch_mode(&self) -> String {
            self.context.services.InputScrollEventDispatchMode()
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn late_scroll_deadline_ratio(&self) -> f64 {
            self.context.services.InputLateScrollDeadlineRatio()
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn TrackerType(
            &self,
            kind: ScrollTrackingType,
        ) -> crate::runtime::input::FrameSequenceTrackerType {
            self.context.services.InputTrackerType(kind)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn DrivingThread(
            &self,
            thread: ScrollingThread,
        ) -> crate::runtime::input::SmoothEffectDrivingThread {
            self.context.services.InputDrivingThread(thread)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn ScrollBeginMainFrameReason(&self) -> crate::runtime::input::BeginMainFrameReason {
            self.context.services.BeginMainFrameReasonScroll()
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool {
            self.context
                .services
                .ShouldRecordSubsampledMetric(probability)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn HistogramCounts(&self, name: &str, value: f32) {
            self.context.services.InputHistogramCounts(name, value)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn HistogramTimes(&self, name: &str, value: TimeDelta) {
            self.context.services.InputHistogramTimes(name, value)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn BeginTrace(
            &self,
            event: &str,
            fields: &[InputTraceField],
        ) -> Box<dyn crate::runtime::input::InputTraceSpan> {
            self.context.services.InputBeginTrace(event, fields)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn InstantTrace(&self, event: &str, fields: &[InputTraceField]) {
            self.context.services.InputInstantTrace(event, fields)
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn LayerScreenSpaceTransform(
            &mut self,
            layer: &InputLayerId,
        ) -> layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
            crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(
                self.InputLayer(layer),
                self.InputActiveTree().property_trees(),
            )
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn ScrollTree_ScreenSpaceTransform(
            &mut self,
            id: i32,
        ) -> layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
            let tree = self.InputActiveTree().property_trees();
            tree.scroll_tree()
                .ScreenSpaceTransform(id, tree.transform_tree())
        }
        // Source callback: cc/input/compositor_input_interfaces.h:135-202.
        pub fn ScrollBy(&mut self, node: &InputScrollNodeId, delta: Vector2dF) {
            assert_eq!(node.tree, self.InputActiveTree().id);
            self.ScrollNodeByForViewport(node.index, &delta);
        }
    }
