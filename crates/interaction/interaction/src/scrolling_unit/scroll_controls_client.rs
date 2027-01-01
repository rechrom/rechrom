//! The widget client holds only a weak frame. Timer callbacks return through
//! the same document task queue as the other input managers.
use crate::frame_host::{
    FrameClients, FrameHostBinding, FrameTask, FrameTaskHandle, FrameTaskType,
};
use interaction_event_handling::IScrollControlsClient;
use interaction_input::host::input_preferences::ScrollPreferences;
use interaction_scrolling::core::scroll::{
    frame_scrollbars::ScrollbarTimerTask, scrollbar::ScrollbarGesture,
};
use std::{io, rc::Weak, time::Duration};

pub(super) struct ScrollControlsClient(pub(super) Weak<crate::frame::FrameUnits>);

impl ScrollControlsClient {
    fn Clients(&self) -> Option<FrameClients> {
        self.0.upgrade()?.frame_clients.borrow().clone()
    }
}

impl IScrollControlsClient for ScrollControlsClient {
    fn Host(&self) -> Option<FrameHostBinding> {
        self.0.upgrade()?.frame_host.borrow().clone()
    }
    fn MousePositionInRootFrame(&self) -> Option<gfx::Point> {
        let units = self.0.upgrade()?;
        let point = units
            .Input()?
            .source_input
            .mouse
            .LastKnownMousePositionInRootFrame();
        Some(gfx::Point::new(
            point.x().floor() as i32,
            point.y().floor() as i32,
        ))
    }
    fn Preferences(&self) -> ScrollPreferences {
        self.0
            .upgrade()
            .map(|units| units.InputPreferences().scroll)
            .unwrap_or_default()
    }
    fn DesiredTargetOffset(&self, area: usize) -> Option<gfx::Vector2dF> {
        let input = self.0.upgrade()?.scrolling.Input()?;
        input
            .Animators()
            .Get(area)?
            .Snapshot()
            .desired_target_offset
    }
    fn ApplyMutation(&self, mutation: dom::dom_mutation::DOMMutation) -> io::Result<()> {
        let units = self
            .0
            .upgrade()
            .ok_or_else(|| io::Error::other("pointer resize: the frame has no view"))?;
        (units.emit)(crate::interaction_contract::InteractionOutput::DocumentMutation(&mutation));
        Ok(())
    }
    /// The monotonic clock ScrollbarTheme animations read (FrameScheduler).
    fn MonotonicTimeMicros(&self) -> i64 {
        self.Clients()
            .map_or(0, |clients| clients.scheduler.MonotonicTimeMicros())
    }
    /// Scrollbar::SetNeedsPaintInvalidation's
    /// PaintArtifactCompositor::SetNeedsUpdate: LocalFrameView::
    /// ScheduleAnimation (FrameScheduler::ScheduleVisualUpdate).
    fn ScheduleVisualUpdate(&self) {
        if let (Some(host), Some(clients)) = (self.Host(), self.Clients()) {
            clients.scheduler.ScheduleVisualUpdate(host.frame);
        }
    }
    /// One of the Scrollbar's timers, on the frame's task runner.
    fn StartScrollbarTimer(&self, delay: Duration, task: ScrollbarTimerTask) -> io::Result<u64> {
        let (Some(host), Some(clients)) = (self.Host(), self.Clients()) else {
            return Err(io::Error::other(
                "scrollbar timer: the frame has no FrameScheduler",
            ));
        };
        clients
            .scheduler
            .PostTask(
                host.frame,
                FrameTaskType::InternalDefault,
                FrameTask::ScrollbarTimer(task),
                delay,
            )
            .map(|handle| handle.0)
    }
    fn CancelScrollbarTimer(&self, token: u64) {
        if let (Some(host), Some(clients)) = (self.Host(), self.Clients()) {
            clients
                .scheduler
                .CancelTask(host.frame, FrameTaskHandle(token));
        }
    }
    /// InputHandlerProxy scrollbar gesture injection (WidgetInputHandlerManager).
    fn InjectScrollbarGesture(&self, request: ScrollbarGesture) -> io::Result<()> {
        let Some(clients) = self.Clients() else {
            return Err(io::Error::other(
                "scrollbar gesture: the frame has no FrameScheduler",
            ));
        };
        clients.scheduler.PostInputToImpl(request)
    }
}
