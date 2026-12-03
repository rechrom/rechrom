// LayerTreeHostImpl: tree-host facade -> input mutation facade bridges.
    use super::*;
    impl<'a, 'c> HostImplTreeHostFacade<'a, 'c> {
        pub fn MutationHost(&mut self) -> HostImplMutationFacade<'_, 'c> {
            HostImplMutationFacade {
                core: self.core.reborrow(),
                active_tree_: self.active_tree_.reborrow(),
                pending_tree_: self.pending_tree_.reborrow(),
                recycle_tree_: self.recycle_tree_.reborrow(),
                browser_controls_offset_manager_: self.browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
                image_animation_controller_: &mut *self.image_animation_controller_,
                context: &mut *self.context,
            }
        }
    }
    impl HostImplInputFacade<'_> {
        pub fn WithActiveMutation<SkRegion>(
            &mut self,
            callback: impl FnOnce(&mut LayerTreeImpl, &mut HostImplMutationFacade<'_, '_>) -> SkRegion,
        ) -> SkRegion {
            let tree = self.active_tree_.as_mut().expect("source active tree");
            let id = tree.id;
            let mut host = HostImplMutationFacade {
                core: self.core.reborrow(),
                active_tree_: HostImplTreeSlot::Reserved(id),
                pending_tree_: self.pending_tree_.MutationSlot(),
                recycle_tree_: self.recycle_tree_.MutationSlot(),
                browser_controls_offset_manager_: self.browser_controls_offset_manager_.reborrow(),
                scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
                image_animation_controller_: &mut *self.image_animation_controller_,
                context: &mut self.context,
            };
            callback(tree, &mut host)
        }
        // Source: cc/trees/property_tree.cc:2371-2395; cc/input/viewport.cc:190-192.
        pub fn ScrollNodeByForViewport(&mut self, id: i32, delta: &Vector2dF) -> Vector2dF {
            self.WithActiveMutation(|tree, host| tree.ScrollNodeByWithHost(id, delta, host))
        }
        // Source: cc/trees/property_tree.cc:1946-1956; cc/input/viewport.cc:308-314.
        pub fn ClampScrollNodeForViewport(&mut self, id: i32) -> Vector2dF {
            self.WithActiveMutation(|tree, host| {
                tree.ClampScrollNodeToMaxScrollOffsetWithHost(id, host)
            })
        }
        // Source: cc/trees/layer_tree_impl.cc:1433-1450; cc/input/viewport.cc:326.
        pub fn SetPageScaleForViewport(&mut self, scale: f32) {
            self.WithActiveMutation(|tree, host| {
                tree.SetPageScaleOnActiveTreeWithHost(scale, host)
            });
        }
    }
