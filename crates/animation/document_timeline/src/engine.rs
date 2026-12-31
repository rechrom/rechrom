//! Blink core/animation/animation_clock.cc:45-63 and document_timeline.cc:111-144.
use animation_data::{AnimationError, DocumentTime, IAnimationTimelineEngine};
use std::time::{Duration, Instant};
/// DocumentTimeline::kMinimumDelay (document_timeline.cc:68), in seconds.
const DOCUMENT_TIMELINE_MINIMUM_DELAY: f64 = 0.04;

#[derive(Default)]
pub struct AnimationTimelineEngine {
    time: DocumentTime,
    origin: Option<Instant>,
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
        if self.time.frame_time.is_some_and(|last| frame < last) {
            return Err(AnimationError::OutOfOrderFrame);
        }
        self.last_begin_frame = Some((source, sequence));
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
    fn SetTimelineTime(&mut self, milliseconds: f64) {
        if self.origin.is_some() {
            self.time
                .css_timeline_offset
                .get_or_insert(milliseconds - self.time.css_time * 1000.0);
        }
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
