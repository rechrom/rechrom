//! The FrameScheduler services (frame_scheduler.h: the frame's task runners
//! and clocks, LocalFrameView::ScheduleAnimation, the compositor input
//! queue) the scrolling, select and popup units reach through
//! `interaction::embedder::frame::FrameScheduler`, served by the frame's
//! `FrameClient`. These are the R7 S3 methods; `impl FrameScheduler for
//! FrameClient` forwards to them once the slices are merged.
use super::popup_tasks::PageInteractionTask;
use super::*;
use dom_values::popup_types::PopupTaskId;
use interaction::embedder::frame::{FrameTask, FrameTaskHandle, FrameTaskType, InteractionFrameId};

#[allow(non_snake_case)]
impl FrameClient {
    /// FrameScheduler::GetTaskRunner(task_type)->PostDelayedTask: every frame
    /// task runs on the Page's ordered interaction task queue, keyed by the
    /// Document whose task it is.
    pub(crate) fn PostTask(
        &self,
        _frame: InteractionFrameId,
        _task_type: FrameTaskType,
        task: FrameTask,
        delay: std::time::Duration,
    ) -> io::Result<FrameTaskHandle> {
        let detached = || io::Error::other("frame task runner: the frame left its Page");
        let page = self.Page().ok_or_else(detached)?;
        let (document, task) = match task {
            // The frame's scrollbar timers are keyed by the main frame's
            // Document; a child's carry its frame identity and generation.
            FrameTask::ScrollbarTimer(task) => (
                page.MainDocument().document.borrow().GetDocument().RootHandle(),
                super::pointer_scroll_controls::TimerTask(self, task),
            ),
            // Element's popover / dialog tasks belong to the frame's own
            // active Document.
            FrameTask::Popup(task) => {
                let owners = self.BoundOwners().ok_or_else(detached)?;
                let document = {
                    let owner = owners.Doc().document.borrow();
                    let document = owner.GetDocument();
                    document.IsActive().then(|| document.RootHandle())
                };
                (document.ok_or_else(detached)?, PageInteractionTask::Popup(task))
            }
            // kUserInteraction closures (select restore), keyed by the main
            // frame's Document.
            FrameTask::Closure(task) => (
                page.MainDocument().document.borrow().GetDocument().RootHandle(),
                PageInteractionTask::FormRestore(Rc::new(RefCell::new(Some(task)))),
            ),
            FrameTask::EventHandlerTimer(_) => {
                return Err(io::Error::other(
                    "EventHandler timers post through the frame's EventHandlerTaskRunner",
                ))
            }
        };
        let id = page.popup_tasks.Post(document, delay.as_secs_f64(), task);
        Ok(FrameTaskHandle(id.0))
    }

    /// TaskHandle::Cancel.
    pub(crate) fn CancelTask(&self, _frame: InteractionFrameId, handle: FrameTaskHandle) {
        if let Some(page) = self.Page() {
            page.popup_tasks.Cancel(PopupTaskId(handle.0));
        }
    }

    /// The monotonic clock in microseconds (ScrollbarTheme animations): the
    /// main Window's performance timeline.
    pub(crate) fn MonotonicTimeMicros(&self) -> i64 {
        self.Page().map_or(0, |page| {
            page.MainWindowPerformanceTiming()
                .MonotonicElapsed()
                .as_micros()
                .min(i64::MAX as u128) as i64
        })
    }

    /// LocalFrameView::ScheduleAnimation → PageAnimator::
    /// ScheduleVisualUpdate: the Page schedules its next frame.
    pub(crate) fn ScheduleVisualUpdate(&self, _frame: InteractionFrameId) {
        if let Some(page) = self.Page() {
            page.ScheduleFrame();
        }
    }

    /// InputHandlerProxy scrollbar gesture injection through the compositor
    /// input queue (WidgetInputHandlerManager, InputToImpl).
    pub(crate) fn PostInputToImpl(
        &self,
        request: interaction::embedder::scroll::ScrollbarGesture,
    ) -> io::Result<()> {
        let page = self
            .Page()
            .ok_or_else(|| io::Error::other("scrollbar gesture: the frame left its Page"))?;
        page.InjectScrollbarGesture(request)
    }
}
