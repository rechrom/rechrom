//! Per-document cancellable tasks for default actions.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! element.cc:12910-12977, spin_button_element.cc:54-56,219-221.
use crate::default_actions_unit::InteractionDocument;
use dom_values::popup_types::PopupTaskId;
use interaction_hit_testing::{
    frame::{FrameScheduler, FrameTaskHandle, FrameTaskType},
    FrameHostBinding,
};
use popup::{IPopupServices, PopupTask};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

#[derive(Clone, Copy, Debug)]
pub enum DefaultActionTask {
    Popup(PopupTask),
    /// SpinButtonElement::RepeatingTimerFired (spin_button_element.cc:
    /// 219-221): one firing of the spin button's repeating_timer_, a
    /// HeapTaskRunnerTimer on the Document's kInternalDefault task runner
    /// (spin_button_element.cc:54-56).
    SpinButtonRepeatingTimer {
        spin: u64,
    },
}

/// The scheduler retains the handle. The Document retains the task body
/// until cancellation or one delivery to the installed action engine.
pub struct DocumentTasks {
    binding: FrameHostBinding,
    scheduler: Rc<dyn FrameScheduler>,
    tasks: RefCell<HashMap<FrameTaskHandle, DefaultActionTask>>,
}

impl IPopupServices for DocumentTasks {
    fn Binding(&self) -> &FrameHostBinding {
        &self.binding
    }
    fn PostTask(&self, delay_seconds: f64, task: PopupTask) -> PopupTaskId {
        let delay = Duration::try_from_secs_f64(delay_seconds.max(0.0)).unwrap_or(Duration::MAX);
        self.PostDelayedTask(
            FrameTaskType::UserInteraction,
            delay,
            DefaultActionTask::Popup(task),
        )
        .map_or(PopupTaskId(0), |handle| PopupTaskId(handle.0))
    }
    fn CancelTask(&self, task: PopupTaskId) {
        self.CancelHandle(FrameTaskHandle(task.0));
    }
}

impl DocumentTasks {
    pub fn Install(
        document: &InteractionDocument,
        binding: FrameHostBinding,
        scheduler: Rc<dyn FrameScheduler>,
    ) {
        let mut owner = document.borrow_mut();
        let state = owner.GetDocumentMut().PopupLifecycleStateMut();
        state.pointer_dom_services.get_or_insert_with(|| {
            Rc::new(Self {
                binding,
                scheduler,
                tasks: RefCell::new(HashMap::new()),
            })
        });
    }
    pub fn Get(document: &InteractionDocument) -> Option<Rc<Self>> {
        document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .pointer_dom_services
            .clone()?
            .downcast::<Self>()
            .ok()
    }
    pub fn PostSpinTimer(&self, spin: u64, delay: Duration) -> Option<crate::SpinButtonTimer> {
        self.PostDelayedTask(
            FrameTaskType::InternalDefault,
            delay,
            DefaultActionTask::SpinButtonRepeatingTimer { spin },
        )
        .map(|handle| crate::SpinButtonTimer(handle.0))
    }
    pub fn CancelSpinTimer(&self, timer: crate::SpinButtonTimer) {
        self.CancelHandle(FrameTaskHandle(timer.0));
    }
    /// Document::GetTaskRunner(task_type)->PostDelayedTask for a UA
    /// element's own timer (SpinButtonElement's repeating_timer_ runs on
    /// kInternalDefault, spin_button_element.cc:54-56).
    fn PostDelayedTask(
        &self,
        task_type: FrameTaskType,
        delay: Duration,
        task: DefaultActionTask,
    ) -> Option<FrameTaskHandle> {
        let handle = self
            .scheduler
            .PostDelayedTask(self.binding.frame, task_type, delay)
            .ok()?;
        self.tasks.borrow_mut().insert(handle, task);
        Some(handle)
    }
    /// TaskHandle::Cancel.
    fn CancelHandle(&self, handle: FrameTaskHandle) {
        if self.tasks.borrow_mut().remove(&handle).is_some() {
            self.scheduler.CancelTask(self.binding.frame, handle);
        }
    }
    /// The body of the due task `handle`, once; None when it was cancelled,
    /// already ran or is not a default action.
    pub fn Take(&self, handle: FrameTaskHandle) -> Option<DefaultActionTask> {
        self.tasks.borrow_mut().remove(&handle)
    }
}
