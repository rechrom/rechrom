//! Blink core/animation/animation_clock.cc:37-87 and document_timeline.cc:111-144.
use animation_data::{AnimationError, DocumentTime, IAnimationTimelineEngine};
use std::cell::Cell;
use std::time::{Duration, Instant};

// animation_clock.h:80-88 and controller/blink_initializer.cc:104-110.
// Blink has one main thread per renderer. Each Rechrom document sequence
// may run on its own thread. All local documents on it see the same task.
thread_local! {
    static CURRENT_TASK: Cell<u64> = const { Cell::new(0) };
}

pub fn NotifyAnimationTaskStart() {
    CURRENT_TASK.set(CURRENT_TASK.get().wrapping_add(1));
}

// base::Seconds(1 / 60.0), in TimeDelta's whole microseconds.
const APPROXIMATE_FRAME_US: u64 = 1_000_000 / 60;

/// DocumentTimeline::kMinimumDelay (document_timeline.cc:68), in seconds.
const DOCUMENT_TIMELINE_MINIMUM_DELAY: f64 = 0.04;

#[derive(Default)]
pub struct AnimationTimelineEngine {
    time: DocumentTime,
    origin: Option<Instant>,
    last_frame: Option<Instant>,
    window_time: Option<f64>,
    sampled_task: Option<u64>,
    pending_raf: bool,
    last_begin_frame: Option<(u64, u64)>,
    last_time: f64,
    next_service: Option<Instant>,
}

impl AnimationTimelineEngine {
    fn CheckSequence(&self, source: u64, sequence: u64) -> Result<(), AnimationError> {
        if self
            .last_begin_frame
            .is_some_and(|(id, last)| id == source && sequence < last)
        {
            return Err(AnimationError::OutOfOrderFrame);
        }
        Ok(())
    }
}

impl IAnimationTimelineEngine for AnimationTimelineEngine {
    fn for_document(&self) -> Box<dyn IAnimationTimelineEngine> {
        Box::new(Self::default())
    }
    fn Time(&self) -> &DocumentTime {
        &self.time
    }
    fn LastTime(&self) -> f64 {
        self.last_time
    }
    fn BeginFrame(
        &mut self,
        source: u64,
        sequence: u64,
        frame: Instant,
    ) -> Result<(), AnimationError> {
        self.CheckSequence(source, sequence)?;
        if self.last_frame.is_some_and(|last| frame < last) {
            return Err(AnimationError::OutOfOrderFrame);
        }
        self.last_begin_frame = Some((source, sequence));
        // A predicted animation time can be ahead of a delayed BeginFrame.
        // Validate the real input sequence separately from the animation clock.
        self.last_frame = Some(frame);
        let frame = self.time.frame_time.map_or(frame, |time| time.max(frame));
        self.time.frame_time = Some(frame);
        self.time.css_time = frame
            .saturating_duration_since(*self.origin.get_or_insert(frame))
            .as_secs_f64();
        self.time.in_rendering_update = true;
        Ok(())
    }
    fn Tick(
        &mut self,
        source: u64,
        sequence: u64,
        monotonic_time: f64,
    ) -> Result<(), AnimationError> {
        if !monotonic_time.is_finite() || monotonic_time < self.last_time {
            return Err(AnimationError::InvalidTime);
        }
        if source != 0 && sequence != 0 {
            self.CheckSequence(source, sequence)?;
            self.last_begin_frame = Some((source, sequence));
        }
        self.last_time = monotonic_time;
        Ok(())
    }
    fn SetTimelineTime(&mut self, milliseconds: f64) -> f64 {
        // AnimationClock::UpdateTime (animation_clock.cc:45-53).
        // DocumentTimeline::CurrentAnimationTime (document_timeline.cc:47-61).
        let time = milliseconds.max(self.window_time.unwrap_or(0.0));
        self.window_time = Some(time);
        self.sampled_task = Some(CURRENT_TASK.get());
        if self.origin.is_some() {
            self.time
                .css_timeline_offset
                .get_or_insert(time - self.time.css_time * 1000.0);
        }
        time
    }
    fn CurrentTime(&mut self, now: &dyn Fn() -> f64) -> f64 {
        // AnimationClock::CurrentTime (animation_clock.cc:55-87).
        let task = CURRENT_TASK.get();
        let Some(previous) = self.window_time else {
            // Before the first frame the document clock is still at its origin.
            return 0.0;
        };
        if self.time.in_rendering_update || self.pending_raf || self.sampled_task == Some(task) {
            return previous;
        }
        self.sampled_task = Some(task);
        let elapsed_us = ((now() - previous) * 1000.0).round() as u64;
        let advance_us = elapsed_us - elapsed_us % APPROXIMATE_FRAME_US;
        if advance_us == 0 {
            return previous;
        }
        let advance = Duration::from_micros(advance_us);
        if let (Some(frame), Some(origin)) = (self.time.frame_time, self.origin) {
            let Some(predicted) = frame.checked_add(advance) else {
                return previous;
            };
            self.time.frame_time = Some(predicted);
            self.time.css_time = predicted.duration_since(origin).as_secs_f64();
        }
        let current = previous + advance_us as f64 / 1000.0;
        self.window_time = Some(current);
        current
    }
    fn PostAnimate(&mut self, pending_raf: bool) {
        // page_animator.cc:360-374.
        self.pending_raf = pending_raf;
    }
    fn RenderingUpdateFinished(&mut self) {
        self.time.in_rendering_update = false;
    }

    fn ScheduleNextService(&mut self, delay: Option<f64>) -> bool {
        self.next_service = None;
        let Some(delay) = delay else { return false };
        let immediate = delay < DOCUMENT_TIMELINE_MINIMUM_DELAY || self.time.frame_time.is_none();
        if !immediate {
            self.next_service = self.time.frame_time.and_then(|time| {
                time.checked_add(
                    Duration::try_from_secs_f64(delay - DOCUMENT_TIMELINE_MINIMUM_DELAY).ok()?,
                )
            });
        }
        browser_tracing::instant(
            "animation",
            "Animation.ScheduleNextService",
            &[
                ("timeline_time", self.time.css_time),
                ("time_to_next_effect", delay),
                ("next_frame", immediate as u8 as f64),
            ],
        );
        immediate
    }
    fn NextServiceDeadline(&self) -> Option<Instant> {
        self.next_service
    }
    fn TakeDueService(&mut self, now: Instant) -> bool {
        if self.next_service.is_some_and(|deadline| deadline <= now) {
            self.next_service = None;
            return true;
        }
        false
    }
}
