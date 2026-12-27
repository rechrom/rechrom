// LayerTreeHostImpl: the ScrollElasticityHelper runtime
// (cc/input/scroll_elasticity_helper.cc:97-108,119-330).
    use super::*;
    use compositor_input::elasticity_context::*;
    use crate::cc::input::scroll_elasticity_helper;
    struct ElasticityPolicy<'a>(&'a LayerTreeSettings);
    impl layerize_commit::scroll_elasticity::LayerTreeHostImpl for ElasticityPolicy<'_> {
        fn CommitsToActiveTree(&self) -> bool {
            self.0.commit_to_active_tree
        }
    }
    struct TreeEffects<'a>(&'a mut bool);
    impl ElasticityTreeEffects for TreeEffects<'_> {
        fn set_needs_update_draw_properties(&mut self) {
            *self.0 = true;
        }
    }
    struct HostEffects<'a, 'c> {
        core: HostImplRuntimeCore<'a>,
        internal_viewport: &'a Rect,
        latency_promises: &'a mut Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
        context: &'a mut HostImplContext<'c>,
    }
    impl layerize_commit::scroll_elasticity::LayerTreeHostImpl
        for HostEffects<'_, '_>
    {
        fn CommitsToActiveTree(&self) -> bool {
            self.core.settings_.commit_to_active_tree
        }
    }
    impl ElasticityHostEffects for HostEffects<'_, '_> {
        fn SetNeedsRedraw(&mut self, animation_only: bool, skip_if_inside_draw: bool) {
            self.latency_promises.extend(RequestRedrawForHost(
                self.core.settings_,
                *self.core.delegate_,
                self.core.latency_info_swap_promise_monitor_,
                self.core.events_metrics_manager_,
                animation_only,
                skip_if_inside_draw,
                self.context,
            ));
        }
        fn SetFullViewportDamage(&mut self) {
            SetFullViewportDamageForViewport(
                *self.internal_viewport,
                *self.core.external_viewport_,
                self.core.viewport_damage_rect_,
            );
        }
        fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId) {
            self.core
                .pending_invalidation_raster_inducing_scrolls_
                .insert(id);
            self.context
                .services
                .SetNeedsImplSideInvalidation(*self.core.delegate_, true);
        }
    }
    struct ReadContext<'a, 'h> {
        host: &'a HostImplInputFacade<'h>,
    }
    struct Context<'a, 'h> {
        host: &'a mut HostImplInputFacade<'h>,
    }
    macro_rules! queries {
        ($type:ident) => {
            impl layerize_commit::scroll_elasticity::LayerTreeHostImpl
                for $type<'_, '_>
            {
                fn CommitsToActiveTree(&self) -> bool {
                    self.host.core.settings_.commit_to_active_tree
                }
            }
            impl ElasticityQueries for $type<'_, '_> {
                fn identity(&self) -> LayerTreeHostId {
                    *self.host.core.owner_id_
                }
                fn GetScrollTree(&self) -> &crate::cc::trees::property_tree::ScrollTree {
                    self.host
                        .active_tree_
                        .as_ref()
                        .unwrap()
                        .property_trees()
                        .scroll_tree()
                }
                fn InnerViewportScrollNodeId(&self) -> Option<i32> {
                    self.host
                        .active_tree_
                        .as_ref()
                        .unwrap()
                        .InnerViewportScrollNode()
                        .map(|n| n.id)
                }
                fn OuterViewportScrollNodeId(&self) -> Option<i32> {
                    self.host
                        .active_tree_
                        .as_ref()
                        .unwrap()
                        .OuterViewportScrollNode()
                        .map(|n| n.id)
                }
                fn enable_elastic_overscroll_on_root(&self) -> bool {
                    self.host.core.settings_.enable_elastic_overscroll_on_root
                }
                fn enable_elastic_overscroll_for_subscroll(&self) -> bool {
                    self.host
                        .core
                        .settings_
                        .enable_elastic_overscroll_for_subscroll
                }
                fn active_scroll_tree(&self) -> &crate::cc::trees::property_tree::ScrollTree {
                    self.GetScrollTree()
                }
                fn TotalScrollOffset(&self, id: Option<ElementId>) -> PointF {
                    let tree = self.host.active_tree_.as_ref().unwrap();
                    if let Some(id) = id {
                        tree.TotalScrollOffsetForElement(id)
                    } else {
                        tree.TotalScrollOffset()
                    }
                }
                fn TotalMaxScrollOffset(&self, id: Option<ElementId>) -> PointF {
                    let tree = self.host.active_tree_.as_ref().unwrap();
                    if let Some(id) = id {
                        tree.TotalMaxScrollOffsetForElement(id)
                    } else {
                        tree.TotalMaxScrollOffset()
                    }
                }
            }
        };
    }
    queries!(ReadContext);
    queries!(Context);
    impl ElasticityContext for Context<'_, '_> {
        type Transform = layerize_commit::transform::Transform;
        fn WithActiveTreeMutation<SkRegion>(
            &mut self,
            visit: impl FnOnce(ElasticityTreeMutation<'_, Self::Transform>) -> SkRegion,
        ) -> SkRegion {
            let policy = ElasticityPolicy(self.host.core.settings_);
            let active = self.host.active_tree_.as_mut().unwrap();
            let mut latency_promises = Vec::new();
            let result =
                active.WithElasticityMutationParts(|scroll_tree, mutation, dirty, internal| {
                    let mut tree_effects = TreeEffects(dirty);
                    let mut host_effects = HostEffects {
                        core: self.host.core.reborrow(),
                        internal_viewport: internal,
                        latency_promises: &mut latency_promises,
                        context: &mut self.host.context,
                    };
                    visit(ElasticityTreeMutation {
                        scroll_tree,
                        context: mutation,
                        tree_effects: &mut tree_effects,
                        host_policy: &policy,
                        host_effects: Some(&mut host_effects),
                        is_active_tree: true,
                    })
                });
            QueuePinnedLatencyPromisesOnActiveTree(active, latency_promises);
            result
        }
        fn WithActiveAndPendingMutation<SkRegion>(
            &mut self,
            visit: impl FnOnce(
                &crate::cc::trees::property_tree::ScrollTree,
                ElasticityTreeMutation<'_, Self::Transform>,
            ) -> SkRegion,
        ) -> SkRegion {
            let policy = ElasticityPolicy(self.host.core.settings_);
            let active = self
                .host
                .active_tree_
                .as_ref()
                .unwrap()
                .property_trees()
                .scroll_tree();
            let pending = self
                .host
                .pending_tree_
                .as_mut()
                .expect("source pending tree");
            let mut latency_promises = Vec::new();
            let result =
                pending.WithElasticityMutationParts(|scroll_tree, mutation, dirty, internal| {
                    let mut tree_effects = TreeEffects(dirty);
                    let mut host_effects = HostEffects {
                        core: self.host.core.reborrow(),
                        internal_viewport: internal,
                        latency_promises: &mut latency_promises,
                        context: &mut self.host.context,
                    };
                    visit(
                        active,
                        ElasticityTreeMutation {
                            scroll_tree,
                            context: mutation,
                            tree_effects: &mut tree_effects,
                            host_policy: &policy,
                            host_effects: Some(&mut host_effects),
                            is_active_tree: false,
                        },
                    )
                });
            QueuePinnedLatencyPromisesOnActiveTree(
                self.host.active_tree_.as_mut().expect("source active tree"),
                latency_promises,
            );
            result
        }
        fn ScrollByNodeId(&mut self, id: i32, delta: &Vector2dF) {
            self.host.ScrollNodeByForViewport(id, delta);
        }
        fn SetNeedsOneBeginImplFrame(&mut self) {
            let promises = RequestBeginImplFrameForHost(
                *self.host.core.delegate_,
                self.host.core.latency_info_swap_promise_monitor_,
                self.host.core.events_metrics_manager_,
                &mut self.host.context,
            );
            QueuePinnedLatencyPromisesOnActiveTree(
                self.host.active_tree_.as_mut().expect("source active tree"),
                promises,
            );
        }
    }
    impl HostImplInputFacade<'_> {
        pub fn CreateScrollElasticityHelperForInput(&mut self) -> Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl> {
            scroll_elasticity_helper::CreateForLayerTreeHostImpl(&ReadContext { host: self })
        }
        pub fn ResetStretchAmountsForInput(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            helper.ResetStretchAmounts(&mut Context { host: self });
        }
        pub fn ApplyStretchAmountsToPendingForInput(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            helper.ApplyStretchAmountsToPending(&mut Context { host: self });
        }
        pub fn ApplyStretchAmountsToActiveForInput(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            helper.ApplyStretchAmountsToActive(&mut Context { host: self });
        }
        pub fn StretchAmountForInput(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
        ) -> Vector2dF {
            helper.StretchAmount(&ReadContext { host: self }, id)
        }
        pub fn ConstrainOverscrollDeltaForInput(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            delta: &Vector2dF,
        ) -> Vector2dF {
            helper.ConstrainOverscrollDelta(&ReadContext { host: self }, id, delta)
        }
        pub fn IsUserOverscrollableForInput(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
        ) -> bool {
            helper.IsUserOverscrollable(&ReadContext { host: self }, id)
        }
        pub fn SetStretchAmountForInput(
            &mut self,
            helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            amount: &Vector2dF,
        ) {
            helper.SetStretchAmount(&mut Context { host: self }, id, amount)
        }
        pub fn ElasticScrollBoundsInWidgetForInput(
            &self,
            helper: &scroll_elasticity_helper::ScrollElasticityHelperImpl,
            id: ElementId,
        ) -> Vector2dF {
            let context = ReadContext { host: self };
            // The viewport already uses widget pixels. Overflow scroll nodes
            // live below the page scale transform.
            let (bounds, scale) = if helper.IsRoot(&context, id) {
                (self.VisualDeviceViewportSize(), 1.)
            } else {
                (helper.ScrollBounds(&context, id), self.PageScaleFactor())
            };
            Vector2dF::new(bounds.width() as f32 * scale, bounds.height() as f32 * scale)
        }
        pub fn ElasticScrollOffsetForInput(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
        ) -> PointF {
            helper.ScrollOffset(&ReadContext { host: self }, id)
        }
        pub fn ElasticMaxScrollOffsetForInput(
            &self,
            helper: &Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
        ) -> PointF {
            helper.MaxScrollOffset(&ReadContext { host: self }, id)
        }
        pub fn ElasticScrollByForInput(
            &mut self,
            helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>,
            id: ElementId,
            delta: &Vector2dF,
        ) {
            helper.ScrollBy(&mut Context { host: self }, id, delta)
        }
        pub fn ElasticRequestOneBeginFrameForInput(&mut self, helper: &mut Box<crate::cc::input::scroll_elasticity_helper::ScrollElasticityHelperImpl>) {
            helper.RequestOneBeginFrame(&mut Context { host: self })
        }
    }
