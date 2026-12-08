//! The frame's outward clients Interaction reaches through
//! `interaction::embedder::frame`: ChromeClient (chrome_client.h) and
//! FrameScheduler (frame_scheduler.h: the frame's task runners and clocks,
//! LocalFrameView::ScheduleAnimation, the compositor input queue), served by
//! the frame's `FrameClient`.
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
                    let owner = owners.document.document.borrow();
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

#[allow(non_snake_case)]
impl FrameClient {
    /// ChromeClient::InteractionTextSettings: Page::GetSettings's editing
    /// behavior and the platform UI locale (Settings::GetEditingBehaviorType,
    /// Platform::DefaultLocale), as the embedder installed them
    /// (`Page::SetInteractionTextSettings`). None while the frame has no
    /// Page or the embedder installed none.
    pub(super) fn PageInteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        let page = self.Page()?;
        let settings = page.interaction_text_settings.borrow().clone();
        settings
    }
}

impl interaction::embedder::frame::FrameScheduler for FrameClient {
    fn PostTask(
        &self,
        frame: InteractionFrameId,
        task_type: FrameTaskType,
        task: FrameTask,
        delay: std::time::Duration,
    ) -> io::Result<FrameTaskHandle> {
        FrameClient::PostTask(self, frame, task_type, task, delay)
    }
    fn CancelTask(&self, frame: InteractionFrameId, handle: FrameTaskHandle) {
        FrameClient::CancelTask(self, frame, handle)
    }
    fn MonotonicTimeMicros(&self) -> i64 {
        FrameClient::MonotonicTimeMicros(self)
    }
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId) {
        FrameClient::ScheduleVisualUpdate(self, frame)
    }
    fn PostInputToImpl(
        &self,
        request: interaction::embedder::scroll::ScrollbarGesture,
    ) -> io::Result<()> {
        FrameClient::PostInputToImpl(self, request)
    }
    fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        FrameClient::AnimationTime(self)
    }
}

// ---------------------------------------------------------------------------
// R7b-3 (scroll, popup and navigation slice): FrameScheduler clock and the
// LocalFrameClient navigation calls this slice moved onto the frame clients.
// ---------------------------------------------------------------------------

#[allow(non_snake_case)]
impl FrameClient {
    /// base::TimeTicks::Now() in the Page's compositor clock domain (the
    /// clock user ScrollAnimators tick in); None once the frame left its
    /// Page.
    pub(crate) fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        let page = self.Page()?;
        Some(page.compositor_executor.TimeTicks(std::time::Instant::now()))
    }
}

// ---------------------------------------------------------------------------
// R9 P0: the frame's upward doors (`interaction::embedder::frame::doors`).
// FrameHost is the frame tree's `FrameViewHost` (frame_view_host.rs); the
// ChromeClient, LocalFrameClient and handle-only FrameScheduler are the frame
// client's, forwarding to the per-area implementations until the slices move
// their callers onto these doors.
// ---------------------------------------------------------------------------

#[allow(non_snake_case)]
impl FrameClient {
    /// FrameScheduler::PostCancellableDelayedTask with no payload: the frame's
    /// Interaction keeps the task body under the returned handle, and the
    /// Page's ordered interaction task queue runs it back as
    /// `InteractionMutation::RunTask(handle)` on the frame, keyed by the
    /// frame's active Document (a replaced Document's tasks are discarded).
    pub(crate) fn PostHandleTask(
        &self,
        frame: InteractionFrameId,
        delay: std::time::Duration,
    ) -> io::Result<FrameTaskHandle> {
        let detached = || io::Error::other("frame task runner: the frame left its Page");
        let page = self.Page().ok_or_else(detached)?;
        let doc = self.Document().ok_or_else(detached)?;
        let key = {
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            document.IsActive().then(|| document.RootHandle())
        }
        .ok_or_else(detached)?;
        // The handle is the Page task's own id; the body stays in the
        // frame's Interaction under it.
        let id = page.popup_tasks.Reserve();
        let handle = FrameTaskHandle(id.0);
        page.popup_tasks.PostReserved(
            id,
            key,
            delay.as_secs_f64(),
            PageInteractionTask::Interaction { frame, handle },
        );
        Ok(handle)
    }
}

impl interaction::embedder::frame::doors::FrameScheduler for FrameClient {
    fn PostDelayedTask(
        &self,
        frame: InteractionFrameId,
        _task_type: FrameTaskType,
        delay: std::time::Duration,
    ) -> io::Result<FrameTaskHandle> {
        FrameClient::PostHandleTask(self, frame, delay)
    }
    fn CancelTask(&self, frame: InteractionFrameId, handle: FrameTaskHandle) {
        FrameClient::CancelTask(self, frame, handle)
    }
    fn Now(&self) -> interaction::events::TimeTicks {
        self.Page().map_or_else(interaction::events::TimeTicks::new, |page| {
            let clock = page.InteractionEventClock();
            interaction::events::EventClock::Now(&*clock)
        })
    }
    fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        FrameClient::AnimationTime(self)
    }
    fn InputTime(&self, instant: std::time::Instant) -> interaction::events::TimeTicks {
        self.Page().map_or_else(interaction::events::TimeTicks::new, |page| {
            interaction::input_events::HostInputClock::TimeForInstant(
                &*page.compositor_executor,
                instant,
            )
        })
    }
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId) {
        FrameClient::ScheduleVisualUpdate(self, frame)
    }
    /// ChromeClient::ScheduleAnimation for an animation the frame ticks
    /// itself: the Page's next BeginFrame runs the animations.
    fn RequestAnimationFrame(&self, _frame: InteractionFrameId) {
        if let Some(page) = self.Page() {
            page.animation_begin_frame_requested.set(true);
        }
    }
    fn PostInputToImpl(
        &self,
        request: interaction::embedder::frame::doors::ScrollbarGesture,
    ) -> io::Result<()> {
        FrameClient::PostInputToImpl(self, request)
    }
}

