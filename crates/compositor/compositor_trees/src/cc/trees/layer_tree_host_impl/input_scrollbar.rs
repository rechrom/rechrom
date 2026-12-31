// LayerTreeHostImpl: the InputHandler scrollbar host.
    use super::*;
    use layerize_commit::geometry::PointF;
    use layerize_commit::geometry::Rect;
    use layerize_commit::geometry::SizeF;
    use layerize_commit::geometry::Vector2dF;
    use compositor_input::input_types::InputScrollNodeId;
    use compositor_input::compositor_input_interfaces::InputScrollbarHost;
    use compositor_input::scrollbar_controller_boundary::AutoscrollTask;
    use compositor_input::scrollbar_controller_boundary::ScrollbarHost;
    use compositor_input::scrollbar_controller_boundary::ScrollbarLayerAccess;
    use crate::cc::input::{
        input_handler::{InputHandler, InputHandlerView},
        scroll_state::ScrollState,
    };
    struct HostImplInputScrollbarHost<'a, 'h> {
        host: &'a mut HostImplInputFacade<'h>,
        last_scroll_update_state: Option<&'a ScrollState>,
        view: &'a InputHandlerView<'a>,
    }
    impl HostImplInputScrollbarHost<'_, '_> {
        fn WithLayerClient<SkRegion>(
            &mut self,
            callback: impl FnOnce(&mut HostImplScrollbarClient<'_, '_>) -> SkRegion,
        ) -> SkRegion {
            let host = &mut *self.host;
            let mut client = HostImplScrollbarClient {
                active_tree: host.active_tree_.as_mut().unwrap(),
                settings: host.core.settings_,
                delegate: *host.core.delegate_,
                events: host.core.events_metrics_manager_,
                latency_monitors: host.core.latency_info_swap_promise_monitor_,
                context: &mut host.context,
            };
            callback(&mut client)
        }
    }
    impl ScrollbarLayerAccess for HostImplInputScrollbarHost<'_, '_> {
        fn Scrollbar_orientation(&mut self, layer: &InputLayerId) -> ScrollbarOrientation {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_orientation(client, layer)
            })
        }
        fn Scrollbar_scroll_element_id(&mut self, layer: &InputLayerId) -> ElementId {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_scroll_element_id(client, layer)
            })
        }
        fn Scrollbar_OverlayScrollbarOpacity(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_OverlayScrollbarOpacity(client, layer)
            })
        }
        fn Scrollbar_UsesAuraOverlayAnimator(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_UsesAuraOverlayAnimator(client, layer)
            })
        }
        fn Scrollbar_has_find_in_page_tickmarks(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_has_find_in_page_tickmarks(client, layer)
            })
        }
        fn Scrollbar_JumpOnTrackClick(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_JumpOnTrackClick(client, layer)
            })
        }
        fn Scrollbar_current_pos(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_current_pos(client, layer)
            })
        }
        fn Scrollbar_scroll_layer_length(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_scroll_layer_length(client, layer)
            })
        }
        fn Scrollbar_ComputeThumbQuadRect(&mut self, layer: &InputLayerId) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ComputeThumbQuadRect(client, layer)
            })
        }
        fn Scrollbar_SupportsDragSnapBack(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_SupportsDragSnapBack(client, layer)
            })
        }
        fn Scrollbar_ForwardTrackRect(&mut self, layer: &InputLayerId) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ForwardTrackRect(client, layer)
            })
        }
        fn Scrollbar_BackTrackRect(&mut self, layer: &InputLayerId) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_BackTrackRect(client, layer)
            })
        }
        fn Scrollbar_BackButtonRect(&mut self, layer: &InputLayerId) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_BackButtonRect(client, layer)
            })
        }
        fn Scrollbar_ForwardButtonRect(&mut self, layer: &InputLayerId) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ForwardButtonRect(client, layer)
            })
        }
        fn Scrollbar_ThumbThickness(&mut self, layer: &InputLayerId) -> i32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ThumbThickness(client, layer)
            })
        }
        fn Scrollbar_ThumbLength(&mut self, layer: &InputLayerId) -> i32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ThumbLength(client, layer)
            })
        }
        fn Scrollbar_TrackLength(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_TrackLength(client, layer)
            })
        }
        fn Scrollbar_ScreenSpaceTransform(&mut self, layer: &InputLayerId) -> layerize_commit::transform::Transform {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ScreenSpaceTransform(client, layer)
            })
        }
        fn Scrollbar_IdentifyScrollbarPart(
            &mut self,
            layer: &InputLayerId,
            position: PointF,
        ) -> ScrollbarPart {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_IdentifyScrollbarPart(client, layer, position)
            })
        }
        fn Scrollbar_is_overlay_scrollbar(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_is_overlay_scrollbar(client, layer)
            })
        }
        fn Scrollbar_bounds(&mut self, layer: &InputLayerId) -> geometry::Size {
            self.WithLayerClient(|client| ScrollbarLayerAccess::Scrollbar_bounds(client, layer))
        }
        fn Scrollbar_device_scale_factor(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_device_scale_factor(client, layer)
            })
        }
        fn Scrollbar_ComputeHitTestableExpandedThumbQuadRect(
            &mut self,
            layer: &InputLayerId,
        ) -> Rect {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_ComputeHitTestableExpandedThumbQuadRect(
                    client, layer,
                )
            })
        }
        fn Scrollbar_thumb_thickness_scale_factor(&mut self, layer: &InputLayerId) -> f32 {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_thumb_thickness_scale_factor(client, layer)
            })
        }
        fn Scrollbar_SetThumbThicknessScaleFactor(&mut self, layer: &InputLayerId, scale: f32) {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_SetThumbThicknessScaleFactor(client, layer, scale)
            })
        }
        fn Scrollbar_CanScrollOrientation(&mut self, layer: &InputLayerId) -> bool {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_CanScrollOrientation(client, layer)
            })
        }
        fn Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
            &mut self,
            layer: &InputLayerId,
            opacity: f32,
            fade_out_animation: bool,
        ) {
            self.WithLayerClient(|client| {
                ScrollbarLayerAccess::Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
                    client,
                    layer,
                    opacity,
                    fade_out_animation,
                )
            })
        }
    }
    impl ScrollbarHost for HostImplInputScrollbarHost<'_, '_> {
        fn PageOverlapLimit(&self) -> Option<u32> {
            self.host.GetSettings().page_overlap_limit
        }
        fn ScrollbarsFor(&mut self, element: ElementId) -> Vec<InputLayerId> {
            let tree = self.host.active_tree_.as_ref().unwrap();
            tree.ScrollbarsFor(element)
                .iter()
                .map(|layer| InputLayerId {
                    tree: tree.id,
                    id: layer.layer_id,
                })
                .collect()
        }
        fn IsScrollbarLayer(&mut self, layer: &InputLayerId) -> bool {
            self.host.LayerIsScrollbarLayer(layer)
        }
        fn FindLayerThatIsHitByPoint(&mut self, point: PointF) -> Option<InputLayerId> {
            self.host
                .ActiveTree_FindLayerThatIsHitByPoint(self.view, point)
        }
        fn device_scale_factor(&mut self) -> f32 {
            self.host.ActiveTree_device_scale_factor()
        }
        fn painted_device_scale_factor(&mut self) -> f32 {
            self.host.ActiveTree_painted_device_scale_factor()
        }
        fn page_scale_factor_for_scroll(&mut self) -> f32 {
            self.host.ActiveTree_page_scale_factor_for_scroll()
        }
        fn FindNodeFromElementId(&mut self, element: ElementId) -> Option<InputScrollNodeId> {
            self.host.ScrollTree_MutableFindNodeFromElementId(element)
        }
        fn current_scroll_offset(&mut self, element: ElementId) -> PointF {
            self.host.ScrollTree_current_scroll_offset(element)
        }
        fn scrolls_inner_viewport(&mut self, node: &InputScrollNodeId) -> bool {
            self.host
                .ReadScrollNode(node, |node| node.scrolls_inner_viewport)
        }
        fn scrolls_outer_viewport(&mut self, node: &InputScrollNodeId) -> bool {
            self.host
                .ReadScrollNode(node, |node| node.scrolls_outer_viewport)
        }
        fn element_id(&mut self, node: &InputScrollNodeId) -> ElementId {
            self.host.ReadScrollNode(node, |node| node.element_id)
        }
        fn container_bounds(&mut self, node: &InputScrollNodeId) -> Size {
            let tree = self.host.active_tree_.as_ref().unwrap();
            assert_eq!(tree.id, node.tree);
            let properties = tree.property_trees();
            properties
                .scroll_tree()
                .container_bounds(node.index, properties.state())
        }
        fn SnapContainerRect(
            &mut self,
            node: &InputScrollNodeId,
        ) -> Option<layerize_commit::geometry::RectF> {
            self.host.ReadScrollNode(node, |node| {
                node.snap_container_data.as_ref().map(|data| data.rect())
            })
        }
        fn ComputeClampedDelta(&mut self, delta: &Vector2dF) -> Vector2dF {
            Viewport::ComputeClampedDeltaWith(self, *delta)
        }
        fn GetInnerViewportSizeExcludingScrollbars(&mut self) -> SizeF {
            self.host.WithViewport(None, |viewport, c| {
                viewport.GetInnerViewportSizeExcludingScrollbars(c)
            })
        }
        fn ComputeScrollDelta(&mut self, node: &InputScrollNodeId, delta: &Vector2dF) -> Vector2dF {
            InputHandler::ComputeScrollDeltaForState(
                self.host,
                self.last_scroll_update_state,
                node,
                *delta,
                None,
            )
        }
        fn ScrollAnimationAbort(&mut self, element: ElementId) {
            HostImplInputFacade::ScrollAnimationAbort(self.host, element)
        }
        fn IsElementAnimating(&mut self, element: ElementId) -> bool {
            HostImplInputFacade::ElementHasImplOnlyScrollAnimation(self.host, element)
        }
        // Source: cc/trees/layer_tree_host_impl.cc:4771-4789.
        fn AutoScrollAnimationCreate(
            &mut self,
            node: &InputScrollNodeId,
            target: PointF,
            velocity: f32,
        ) {
            let host = &mut *self.host;
            if !host.core.mutator_host_.IsBound() {
                return;
            }
            let animation_start_offset = host
                .core
                .current_begin_frame_tracker_
                .DangerousMethodCurrentOrLast()
                .interval;
            let tree = host.active_tree_.as_ref().unwrap();
            assert_eq!(tree.id, node.tree);
            let properties = tree.property_trees();
            let scroll = properties.scroll_tree();
            let element = scroll.Node(node.index).element_id;
            let current = scroll.current_scroll_offset(element, properties.state());
            if let Some(receiver) = host
                .animation_reentry
                .as_mut()
                .filter(|r| r.MatchesElement(element))
            {
                receiver.CreateAutoScrollAnimation(
                    element,
                    target,
                    current,
                    velocity,
                    animation_start_offset,
                );
            } else {
                host.context
                    .services
                    .MutatorImplOnlyAutoScrollAnimationCreate(
                        host.core.mutator_host_,
                        element,
                        &target,
                        current,
                        velocity,
                        animation_start_offset,
                    );
            }
            host.SetNeedsOneBeginImplFrame();
        }
        fn controller_id(&self) -> u64 {
            self.host.core.owner_id_.0
        }
        fn PostDelayedAutoscrollTask(&mut self, task: AutoscrollTask, delay: TimeDelta) {
            let target = HostImplWeak {
                owner: *self.host.core.owner_id_,
                alive: Arc::downgrade(&*self.host.core.weak_factory_),
            };
            self.host
                .context
                .services
                .PostDelayedAutoscrollTask(target, task, delay);
        }
    }
    impl crate::cc::layers::viewport::ClampedDeltaContext
        for HostImplInputScrollbarHost<'_, '_>
    {
        fn InnerDelta(&mut self, delta: Vector2dF) -> Vector2dF {
            let node = self.host.ActiveTree_InnerViewportScrollNode().unwrap();
            InputHandler::ComputeScrollDeltaForState(
                self.host,
                self.last_scroll_update_state,
                &node,
                delta,
                None,
            )
        }
        fn PageScaleFactorForScroll(&self) -> f32 {
            self.host
                .active_tree_
                .as_ref()
                .unwrap()
                .page_scale_factor_for_scroll_for_tree(
                    true,
                    self.host.core.settings_.is_for_scalable_page,
                )
        }
        fn OuterDelta(&mut self, delta: Vector2dF) -> Vector2dF {
            let node = self.host.ActiveTree_OuterViewportScrollNode().unwrap();
            InputHandler::ComputeScrollDeltaForState(
                self.host,
                self.last_scroll_update_state,
                &node,
                delta,
                None,
            )
        }
    }
    impl HostImplInputFacade<'_> {
        pub fn WithScrollbarHostForInput<SkRegion>(
            &mut self,
            view: &InputHandlerView<'_>,
            last_scroll_update_state: Option<&ScrollState>,
            callback: impl FnOnce(&mut InputScrollbarHost<'_>) -> SkRegion,
        ) -> SkRegion {
            let mut host = HostImplInputScrollbarHost {
                host: self,
                last_scroll_update_state,
                view,
            };
            callback(&mut host)
        }
    }
