//! The facade side of the DefaultActionsUnit (crate `interaction_default`,
//! `default_actions_unit`): Document's retained FormController assembly over
//! the live DOM and the unit's values Page and the bindings name.

pub mod form_controller;
pub mod input_type;
/// SelectType's frame services and lifecycle owner over the frame's doors.
pub(crate) mod select_controls;

pub use interaction_default::default_actions_unit::{
    form_validation, select_control, temporal_input_locale,
};

/// Element's popover / dialog task runner (kMiscPlatformAPI,
/// element.cc:12910-12977) over the frame's FrameScheduler: each posted
/// toggle / close / interest task goes to the frame's task runner and comes
/// back as `InteractionMutation::PopupTask`.
pub struct FramePopupTaskRunner {
    frame: crate::InteractionFrameId,
    scheduler: std::rc::Rc<dyn crate::frame_host::FrameScheduler>,
}

impl FramePopupTaskRunner {
    pub fn new(
        frame: crate::InteractionFrameId,
        scheduler: std::rc::Rc<dyn crate::frame_host::FrameScheduler>,
    ) -> Self {
        Self { frame, scheduler }
    }
}

#[allow(non_snake_case)]
impl interaction_default::default_actions_unit::popup_lifecycle::PopupLifecycleServices
    for FramePopupTaskRunner
{
    fn PostTask(
        &self,
        delay_seconds: f64,
        task: interaction_default::default_actions_unit::popup_lifecycle::PopupTask,
    ) -> dom_values::popup_types::PopupTaskId {
        let handle = self
            .scheduler
            .PostTask(
                self.frame,
                crate::frame_host::FrameTaskType::UserInteraction,
                crate::frame_host::FrameTask::Popup(task),
                std::time::Duration::from_secs_f64(delay_seconds.max(0.0)),
            )
            .expect("live popup task runner");
        dom_values::popup_types::PopupTaskId(handle.0)
    }
    fn CancelTask(&self, task: dom_values::popup_types::PopupTaskId) {
        self.scheduler
            .CancelTask(self.frame, crate::frame_host::FrameTaskHandle(task.0));
    }
}
