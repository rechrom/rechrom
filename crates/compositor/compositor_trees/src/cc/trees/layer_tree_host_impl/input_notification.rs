// LayerTreeHostImpl: input-event notification
// (cc/trees/layer_tree_host_impl.cc:963-967).
    use super::*;
    // Source: cc/trees/layer_tree_host_impl.cc:963-967. Schedules the same
    // canonical notifier and mutates only resident owner flags.
    pub fn NotifyInputEventForHost(
        has_input: &mut bool,
        notifier: &Arc<crate::cc::base::delayed_unique_notifier::DelayedUniqueNotifier>,
        has_non_fling: &mut bool,
        is_fling: bool,
    ) {
        *has_input = true;
        notifier.Schedule();
        *has_non_fling |= !is_fling;
    }
    impl LayerTreeHostImpl {
        pub fn WithInputRuntime<SkRegion>(
            &mut self,
            context: &mut HostImplContext<'_>,
            callback: impl FnOnce(&mut HostImplInputFacade<'_>) -> SkRegion,
        ) -> SkRegion {
            let HostImplRuntimeParts {
                core,
                active_tree_,
                pending_tree_,
                recycle_tree_,
                input_delegate_: _,
                browser_controls_offset_manager_,
                viewport_,
                scrollbar_animation_controllers_,
                image_animation_controller_,
            } = self.BorrowRuntime();
            let mut host = HostImplInputFacade {
                animation_reentry: None,
                core,
                active_tree_: HostImplInputTree::Slot(active_tree_),
                pending_tree_: HostImplInputTree::Slot(pending_tree_),
                recycle_tree_: HostImplInputTree::Slot(recycle_tree_),
                browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                    browser_controls_offset_manager_,
                ),
                viewport_: HostImplViewportSlot::Resident(viewport_),
                scrollbar_animation_controllers_,
                image_animation_controller_,
                context: HostImplContext {
                    services: context.services,
                },
            };
            callback(&mut host)
        }
        pub fn WithInputRuntimeView<SkRegion>(
            &mut self,
            context: &mut HostImplContext<'_>,
            callback: impl FnOnce(
                &mut HostImplInputFacade<'_>,
                &crate::cc::input::input_handler::InputHandlerView<'_>,
            ) -> SkRegion,
        ) -> SkRegion {
            let HostImplRuntimeParts {
                core,
                active_tree_,
                pending_tree_,
                recycle_tree_,
                input_delegate_,
                browser_controls_offset_manager_,
                viewport_,
                scrollbar_animation_controllers_,
                image_animation_controller_,
            } = self.BorrowRuntime();
            let view = input_delegate_
                .as_ref()
                .expect("source GetInputHandler")
                .View();
            let mut host = HostImplInputFacade {
                animation_reentry: None,
                core,
                active_tree_: HostImplInputTree::Slot(active_tree_),
                pending_tree_: HostImplInputTree::Slot(pending_tree_),
                recycle_tree_: HostImplInputTree::Slot(recycle_tree_),
                browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                    browser_controls_offset_manager_,
                ),
                viewport_: HostImplViewportSlot::Resident(viewport_),
                scrollbar_animation_controllers_,
                image_animation_controller_,
                context: HostImplContext {
                    services: context.services,
                },
            };
            callback(&mut host, &view)
        }
    }
