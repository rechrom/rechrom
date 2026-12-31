//! [`FrameScheduler`]: Blink's FrameScheduler (frame_scheduler.h: the
//! frame's task runners), the clocks a frame reads (base::TimeTicks::Now in
//! the event and compositor clock domains, the input event timestamp) and
//! PageAnimator's visual-update request (local_frame_view.cc
//! ScheduleAnimation, page_animator.cc ScheduleVisualUpdate), plus the
//! compositor input queue a scrollbar gesture is injected through
//! (WidgetInputHandlerManager, InputToImpl).
//!
//! Tasks carry no payload across this door: Blink's task runner only holds
//! and fires a cancellable task whose body is core's. The frame's
//! Interaction keeps the typed task under the returned [`FrameTaskHandle`]
//! and the embedder runs it back through `InteractionMutation::RunTask`.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/platform/scheduler/public/frame_scheduler.h,
//! third_party/blink/public/platform/task_type.h,
//! third_party/blink/renderer/core/frame/local_frame_view.cc
//! (ScheduleAnimation), core/page/page_animator.cc (ScheduleVisualUpdate),
//! core/scroll/scrollbar.cc (InjectScrollGestureForPressedPart).
use std::{io, time::Duration};

use foundation::CompositorElementId;
use gfx::Vector2dF;
use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::web_input_event::Type,
    ui::events::types::scroll_types::ScrollGranularity,
};

use super::InteractionFrameId;

/// What a frame posts to its task runners (TaskType, task_type.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTaskType {
    /// kUserInteraction (EventHandler timers, select restore, popups).
    UserInteraction,
    /// kInternalDefault (scrollbar timers).
    InternalDefault,
    /// kInternalUserInteraction (Document's clear_focused_element_timer_,
    /// document.cc:995-998).
    InternalUserInteraction,
    /// kNavigation (delayed anchor navigation).
    Navigation,
    /// kDOMManipulation (Frame::ScheduleFormSubmission, frame.cc:639-668).
    DOMManipulation,
}

/// A posted task's handle, for cancellation (TaskHandle) and for running it
/// back through the frame's Interaction (`InteractionMutation::RunTask`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameTaskHandle(pub u64);

/// A scroll gesture Scrollbar injects for a pressed part
/// (scrollbar.cc:386-429 InjectScrollGestureForPressedPart /
/// InjectGestureScrollUpdateForThumbMove), posted to the compositor input
/// queue.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarGesture {
    pub scroll_element_id: CompositorElementId,
    pub delta: Vector2dF,
    pub granularity: ScrollGranularity,
    pub gesture_type: Type,
}

/// The frame's task runners, clocks and visual-update request
/// (frame_scheduler.h; page_animator.cc).
// Kept: embedder service (the Page's event loop, clocks and compositor
// input queue live in browser).
pub trait FrameScheduler {
    /// FrameScheduler::GetTaskRunner(task_type)->PostDelayedTask with a
    /// cancellable handle (PostCancellableTask). The task body stays with
    /// the frame's Interaction under the returned handle; when the task is
    /// due the embedder applies `InteractionMutation::RunTask(handle)` to
    /// `frame`. A detached frame's tasks are discarded.
    fn PostDelayedTask(
        &self,
        frame: InteractionFrameId,
        task_type: FrameTaskType,
        delay: Duration,
    ) -> io::Result<FrameTaskHandle>;
    /// TaskHandle::Cancel.
    fn CancelTask(&self, frame: InteractionFrameId, handle: FrameTaskHandle);
    /// base::TimeTicks::Now() on the frame's event clock (EventClock, the
    /// clock Event::timeStamp and EventTiming read).
    fn Now(&self) -> TimeTicks;
    /// base::TimeTicks::Now() in the compositor clock domain the user
    /// ScrollAnimators tick in (scroll_animator.cc); None once the frame
    /// left its Page.
    fn AnimationTime(&self) -> Option<scroll_animation::TimeTicks>;
    /// The event clock's TimeTicks for a host input timestamp
    /// (WebInputEvent::TimeStamp, WidgetInputHandlerManager's input clock).
    fn InputTime(&self, instant: std::time::Instant) -> TimeTicks;
    /// LocalFrameView::ScheduleAnimation → PageAnimator::
    /// ScheduleVisualUpdate for `frame`.
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId);
    /// ChromeClient::ScheduleAnimation for an animation the frame ticks
    /// itself (ScrollAnimatorBase::RegisterAndScheduleAnimation,
    /// AutoscrollController::StartAutoscroll): the next BeginFrame runs the
    /// frame's animations (`InteractionEngine::TickAnimations`).
    fn RequestAnimationFrame(&self, frame: InteractionFrameId);
    /// InputHandlerProxy scrollbar gesture injection through the compositor
    /// input queue (WidgetInputHandlerManager, InputToImpl).
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()>;
}
