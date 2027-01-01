use super::*;

impl FrameScheduler for RoutedClients {
    fn PostDelayedTask(
        &self,
        frame: u64,
        kind: FrameTaskType,
        delay: Duration,
    ) -> io::Result<FrameTaskHandle> {
        self.scheduler.PostDelayedTask(frame, kind, delay)
    }
    fn CancelTask(&self, frame: u64, handle: FrameTaskHandle) {
        self.scheduler.CancelTask(frame, handle)
    }
    fn Now(&self) -> TimeTicks {
        self.scheduler.Now()
    }
    fn AnimationTime(
        &self,
    ) -> Option<interaction_scrolling::core::frame::local_frame_scroll::TimeTicks> {
        self.scheduler.AnimationTime()
    }
    fn InputTime(&self, instant: Instant) -> TimeTicks {
        self.scheduler.InputTime(instant)
    }
    fn ScheduleVisualUpdate(&self, frame: u64) {
        self.EmitTo(frame, HostMutation::ScheduleVisualUpdate);
    }
    fn RequestAnimationFrame(&self, frame: u64) {
        self.EmitTo(frame, HostMutation::RequestAnimationFrame);
    }
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()> {
        let mut result = Err(io::ErrorKind::NotConnected.into());
        self.Emit(HostMutation::ScrollbarGesture(request, &mut result));
        result
    }
}
