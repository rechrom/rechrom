// LayerTreeHostImpl: the borrowed input mutation facade
// (cc/trees/layer_tree_host_impl.cc InputHandler client calls).
    // Source-aligned live mutation capabilities; selected receiver is borrowed out.
    use super::*;
    use crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScaleHost;
    use crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScrollHost;
    use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
    pub struct HostImplMutationFacade<'a, 'c> {
        pub core: HostImplRuntimeCore<'a>,
        pub active_tree_: HostImplTreeSlot<'a>,
        pub pending_tree_: HostImplTreeSlot<'a>,
        pub recycle_tree_: HostImplTreeSlot<'a>,
        pub browser_controls_offset_manager_: HostImplControlsSlot<'a>,
        pub scrollbar_animation_controllers_:
            &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
        pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
        pub context: &'a mut HostImplContext<'c>,
    }
    impl HostImplInputTree<'_> {
        pub fn MutationSlot(&mut self) -> HostImplTreeSlot<'_> {
            match self {
                Self::Slot(slot) => HostImplTreeSlot::Resident(&mut **slot),
                Self::Direct(tree) => HostImplTreeSlot::Direct(&mut **tree),
            }
        }
    }
    impl HostImplMutationFacade<'_, '_> {
        pub fn WithActiveTree<SkRegion>(
            &mut self,
            callback: impl FnOnce(&mut LayerTreeImpl, &mut HostImplMutationFacade<'_, '_>) -> SkRegion,
        ) -> SkRegion {
            let Self {
                core,
                active_tree_,
                pending_tree_,
                recycle_tree_,
                browser_controls_offset_manager_,
                scrollbar_animation_controllers_,
                image_animation_controller_,
                context,
            } = self;
            let tree = match active_tree_ {
                HostImplTreeSlot::Resident(slot) => {
                    slot.as_deref_mut().expect("source nonnull active tree")
                }
                HostImplTreeSlot::Direct(tree) => &mut **tree,
                HostImplTreeSlot::Reserved(_) => {
                    panic!("selected tree must be supplied as a synchronous Direct receiver")
                }
            };
            let selected_id = tree.id;
            let mut host = HostImplMutationFacade {
                core: core.reborrow(),
                active_tree_: HostImplTreeSlot::Reserved(selected_id),
                pending_tree_: pending_tree_.reborrow(),
                recycle_tree_: recycle_tree_.reborrow(),
                browser_controls_offset_manager_: browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut **scrollbar_animation_controllers_,
                image_animation_controller_: &mut **image_animation_controller_,
                context: &mut **context,
            };
            callback(tree, &mut host)
        }
        pub fn WithPendingTree<SkRegion>(
            &mut self,
            callback: impl FnOnce(&mut LayerTreeImpl, &mut HostImplMutationFacade<'_, '_>) -> SkRegion,
        ) -> SkRegion {
            let Self {
                core,
                active_tree_,
                pending_tree_,
                recycle_tree_,
                browser_controls_offset_manager_,
                scrollbar_animation_controllers_,
                image_animation_controller_,
                context,
            } = self;
            let tree = match pending_tree_ {
                HostImplTreeSlot::Resident(slot) => {
                    slot.as_deref_mut().expect("source nonnull pending tree")
                }
                HostImplTreeSlot::Direct(tree) => &mut **tree,
                HostImplTreeSlot::Reserved(_) => {
                    panic!("selected tree must be supplied as a synchronous Direct receiver")
                }
            };
            let selected_id = tree.id;
            let mut host = HostImplMutationFacade {
                core: core.reborrow(),
                active_tree_: active_tree_.reborrow(),
                pending_tree_: HostImplTreeSlot::Reserved(selected_id),
                recycle_tree_: recycle_tree_.reborrow(),
                browser_controls_offset_manager_: browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut **scrollbar_animation_controllers_,
                image_animation_controller_: &mut **image_animation_controller_,
                context: &mut **context,
            };
            callback(tree, &mut host)
        }
        pub fn WithRecycleTree<SkRegion>(
            &mut self,
            callback: impl FnOnce(&mut LayerTreeImpl, &mut HostImplMutationFacade<'_, '_>) -> SkRegion,
        ) -> SkRegion {
            let Self {
                core,
                active_tree_,
                pending_tree_,
                recycle_tree_,
                browser_controls_offset_manager_,
                scrollbar_animation_controllers_,
                image_animation_controller_,
                context,
            } = self;
            let tree = match recycle_tree_ {
                HostImplTreeSlot::Resident(slot) => {
                    slot.as_deref_mut().expect("source nonnull recycle tree")
                }
                HostImplTreeSlot::Direct(tree) => &mut **tree,
                HostImplTreeSlot::Reserved(_) => {
                    panic!("selected tree must be supplied as a synchronous Direct receiver")
                }
            };
            let selected_id = tree.id;
            let mut host = HostImplMutationFacade {
                core: core.reborrow(),
                active_tree_: active_tree_.reborrow(),
                pending_tree_: pending_tree_.reborrow(),
                recycle_tree_: HostImplTreeSlot::Reserved(selected_id),
                browser_controls_offset_manager_: browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut **scrollbar_animation_controllers_,
                image_animation_controller_: &mut **image_animation_controller_,
                context: &mut **context,
            };
            callback(tree, &mut host)
        }

        pub fn WithScrollbarController<SkRegion>(
            &mut self,
            receiver: &mut LayerTreeImpl,
            id: ElementId,
            callback: impl FnOnce(
                Option<&mut ScrollbarAnimationController>,
                &mut dyn ScrollbarAnimationControllerClient<
                    Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
                >,
            ) -> SkRegion,
        ) -> SkRegion {
            assert_eq!(self.active_tree_.identity(), Some(receiver.id));
            let key = ScrollbarControllerElementIdForTree(
                receiver,
                self.scrollbar_animation_controllers_,
                id,
            );
            let mut client = HostImplScrollbarClient {
                active_tree: receiver,
                settings: self.core.settings_,
                delegate: *self.core.delegate_,
                events: self.core.events_metrics_manager_,
                latency_monitors: self.core.latency_info_swap_promise_monitor_,
                context: self.context,
            };
            let controller = key
                .and_then(|key| self.scrollbar_animation_controllers_.get_mut(&key))
                .and_then(Option::as_deref_mut);
            callback(controller, &mut client)
        }
    }
    impl LayerTreeScrollHost for HostImplMutationFacade<'_, '_> {
        fn settings(&self) -> &LayerTreeSettings {
            self.core.settings_
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            self.context.services.IsCCSlimmingEnabled()
        }
        fn TreesInVizInClientProcess(&self) -> bool {
            self.core
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
        }
        fn IsActiveTree(&self, id: LayerTreeId) -> bool {
            self.active_tree_.identity() == Some(id)
        }
        fn HasPendingTree(&self) -> bool {
            self.pending_tree_.identity().is_some()
        }
        fn HasRecycleTree(&self) -> bool {
            self.recycle_tree_.identity().is_some()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:6250-6255.
        fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId) {
            self.core
                .pending_invalidation_raster_inducing_scrolls_
                .insert(id);
            self.context
                .services
                .SetNeedsImplSideInvalidation(*self.core.delegate_, true);
        }
        // Source: cc/trees/layer_tree_impl.cc:268-272.
        fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            self.WithPendingTree(|tree, host| tree.DidUpdateScrollOffsetWithHost(id, pushed, host));
        }
        // Source: cc/trees/layer_tree_impl.cc:275-277.
        fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            self.WithRecycleTree(|tree, host| tree.DidUpdateScrollOffsetWithHost(id, pushed, host));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:1587-1590.
        fn DidAnimateScrollOffset(&mut self) {
            let reason = self.context.services.BeginMainFrameReasonScroll();
            RequestCommitForHost(
                self.core.settings_,
                *self.core.delegate_,
                reason,
                self.context,
            );
            self.context
                .services
                .DelegateRenewTreePriority(*self.core.delegate_);
        }
    }
    impl LayerTreeScaleHost for HostImplMutationFacade<'_, '_> {
        fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32) {
            self.context
                .services
                .ReportUnexpectedOopifPageScaleOnce(scale)
        }
        // Source: cc/trees/layer_tree_impl.cc:1619-1622.
        fn PendingTreeDidUpdatePageScale(&mut self) {
            self.WithPendingTree(|tree, host| tree.DidUpdatePageScaleWithHost(host));
        }
        // Source: cc/trees/layer_tree_impl.cc:1623-1626.
        fn RecycleTreeDidUpdatePageScale(&mut self) {
            self.WithRecycleTree(|tree, host| tree.DidUpdatePageScaleWithHost(host));
        }
        fn OuterViewportScrollNode<'a>(
            &'a self,
            receiver: &'a LayerTreeImpl,
        ) -> Option<&'a ScrollNode> {
            receiver.OuterViewportScrollNode()
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5466-5472.
        fn OnPageScaleUpdated(&mut self, receiver: &mut LayerTreeImpl) {
            assert_eq!(self.active_tree_.identity(), Some(receiver.id));
            let mut client = HostImplScrollbarClient {
                active_tree: receiver,
                settings: self.core.settings_,
                delegate: *self.core.delegate_,
                events: self.core.events_metrics_manager_,
                latency_monitors: self.core.latency_info_swap_promise_monitor_,
                context: self.context,
            };
            OnPageScaleUpdatedForHost(
                self.core.settings_,
                self.scrollbar_animation_controllers_,
                self.core.flashed_scrollbars_,
                &mut client,
            );
        }
        fn WithScrollbarAnimationController(
            &mut self,
            receiver: &mut LayerTreeImpl,
            id: ElementId,
            callback: &mut dyn FnMut(
                Option<&mut ScrollbarAnimationController>,
                &mut dyn ScrollbarAnimationControllerClient<
                    Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
                >,
            ),
        ) {
            self.WithScrollbarController(receiver, id, |controller, client| {
                callback(controller, client)
            })
        }
    }
