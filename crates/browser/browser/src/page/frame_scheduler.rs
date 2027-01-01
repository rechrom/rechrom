//! LocalFrame::GetFrameScheduler for a frame's Interaction
//! (`interaction::embedder::frame::doors::FrameScheduler`): the frame's task
//! runners, clocks, PageAnimator's visual-update request and the compositor
//! input queue. Tasks carry no payload: the frame's Interaction keeps every
//! body under the returned handle, and the Page's ordered interaction task
//! queue runs the handle back as `InteractionMutation::RunTask` in the frame
//! while the Document that posted it is still the frame's active one.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/platform/scheduler/public/frame_scheduler.h,
//! platform/scheduler/public/post_cancellable_task.h,
//! core/frame/local_frame_view.cc (ScheduleAnimation),
//! core/page/page_animator.cc (ScheduleVisualUpdate),
//! core/page/chrome_client.h (ScheduleAnimation).
use super::local_frame::LocalFrame;
use super::popup_tasks::PageInteractionTask;
use super::*;
use dom_values::popup_types::PopupTaskId;
use interaction::embedder::frame::doors::{FrameTaskHandle, FrameTaskType, ScrollbarGesture};
use interaction::embedder::frame::InteractionFrameId;

/// One frame's FrameScheduler, bound to the Document it was created for
/// (LocalFrame::DidAttachDocument); a replaced Document's scheduler posts
/// nothing.
pub(crate) struct LocalFrameScheduler {
    frame: Weak<LocalFrame>,
    document: Weak<FrameDocument>,
    root: dom::Node,
    lifecycle: Weak<dom::document_lifecycle::DocumentLifecycle>,
}

#[allow(non_snake_case)]
impl LocalFrameScheduler {
    /// Bind the document identity once. Document::HoveredElementDetached
    /// posts while mutating the DOM, so posting must not borrow it again.
    pub(crate) fn For(frame: &Rc<LocalFrame>, document: &Rc<FrameDocument>) -> Rc<Self> {
        let owner = document.engines.document.borrow();
        let dom = owner.GetDocument();
        Rc::new(Self {
            frame: Rc::downgrade(frame),
            document: Rc::downgrade(document),
            root: dom.RootHandle(),
            lifecycle: Rc::downgrade(dom.Lifecycle()),
        })
    }
    fn IsCurrent(&self, frame: &LocalFrame) -> bool {
        frame.CurrentDocument().is_some_and(|current| {
            self.document.ptr_eq(&Rc::downgrade(&current))
                && self.lifecycle.upgrade().is_some_and(|lifecycle| lifecycle.IsActive())
        })
    }
}

impl interaction::embedder::frame::doors::FrameScheduler for LocalFrameScheduler {
    /// FrameScheduler::GetTaskRunner(task_type)->PostCancellableDelayedTask
    /// with no payload: the handle is the Page task's own id, keyed by the
    /// frame's active Document (a replaced Document's tasks are discarded).
    fn PostDelayedTask(
        &self,
        frame: InteractionFrameId,
        _task_type: FrameTaskType,
        delay: std::time::Duration,
    ) -> io::Result<FrameTaskHandle> {
        let detached = || io::Error::other("frame task runner: the frame left its Page");
        let frame_owner = self.frame.upgrade().ok_or_else(detached)?;
        let page = frame_owner.Page().ok_or_else(detached)?;
        if !self.IsCurrent(&frame_owner) {
            return Err(detached());
        }
        let id = page.chrome_client.popup_tasks.Reserve();
        let handle = FrameTaskHandle(id.0);
        page.chrome_client.popup_tasks.PostReserved(
            id,
            self.root,
            delay.as_secs_f64(),
            PageInteractionTask::Interaction { frame, handle },
        );
        Ok(handle)
    }
    /// TaskHandle::Cancel.
    fn CancelTask(&self, _frame: InteractionFrameId, handle: FrameTaskHandle) {
        if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
            page.chrome_client.popup_tasks.Cancel(PopupTaskId(handle.0));
        }
    }
    /// base::TimeTicks::Now() on the Page's event clock.
    fn Now(&self) -> interaction::events::TimeTicks {
        self.frame.upgrade().and_then(|frame| frame.Page()).map_or_else(interaction::events::TimeTicks::new, |page| {
            let clock = page.InteractionEventClock();
            interaction::events::EventClock::Now(&*clock)
        })
    }
    /// base::TimeTicks::Now() in the Page's compositor clock domain (the
    /// clock user ScrollAnimators tick in).
    fn AnimationTime(&self) -> Option<CompositorTimeTicks> {
        let page = self.frame.upgrade()?.Page()?;
        Some(page.compositor_executor.TimeTicks(std::time::Instant::now()))
    }
    /// WebInputEvent::TimeStamp through the widget's input clock.
    fn InputTime(&self, instant: std::time::Instant) -> interaction::events::TimeTicks {
        self.frame.upgrade().and_then(|frame| frame.Page()).map_or_else(interaction::events::TimeTicks::new, |page| {
            interaction::input_events::HostInputClock::TimeForInstant(
                &*page.compositor_executor,
                instant,
            )
        })
    }
    /// LocalFrameView::ScheduleAnimation and PageAnimator::ScheduleVisualUpdate
    /// (local_frame_view.cc:3906-3914, page_animator.cc:427-434). An input
    /// can invalidate paint without a DOM change, e.g. a scrollbar release
    /// (scrollbar.cc:566-591,858-871, local_frame_view.cc:2228-2240).
    /// Keep the requesting frame in the lifecycle update. Requesting only
    /// the widget tick lets AllFramesPaintClean reuse the previous artifact.
    fn ScheduleVisualUpdate(&self, _frame: InteractionFrameId) {
        if let Some(frame) = self.frame.upgrade() {
            frame.ScheduleAnimation();
        }
    }
    /// ChromeClient::ScheduleAnimation for an animation the frame ticks
    /// itself: the Page's next BeginFrame runs the animations
    /// (`InteractionEngine::TickAnimations`).
    fn RequestAnimationFrame(&self, _frame: InteractionFrameId) {
        if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
            page.animation_begin_frame_requested.set(true);
        }
    }
    /// InputHandlerProxy scrollbar gesture injection through the compositor
    /// input queue (WidgetInputHandlerManager, InputToImpl).
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()> {
        let page = self
            .frame
            .upgrade()
            .and_then(|frame| frame.Page())
            .ok_or_else(|| io::Error::other("scrollbar gesture: the frame left its Page"))?;
        page.widget.InjectScrollbarGesture(request)
    }
}
