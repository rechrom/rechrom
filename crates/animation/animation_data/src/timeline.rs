use crate::AnimationError;
use std::time::Instant;

/// The CSS clock uses seconds since the first frame. The Web Animations
/// timestamp uses milliseconds since the Window's time origin.
#[derive(Default)]
pub struct DocumentTime {
    pub frame_time: Option<Instant>,
    pub css_time: f64,
    pub css_timeline_offset: Option<f64>,
    pub in_rendering_update: bool,
}
impl DocumentTime {
    /// The document timeline's time of the CSS timeline's zero
    /// (milliseconds): the CSS engine counts from its first frame, the
    /// document timeline from the time origin.
    pub fn CSSTimelineOffset(&self) -> f64 {
        self.css_timeline_offset.unwrap_or(0.0)
    }

    /// The document timeline's current time (milliseconds) at the CSS
    /// engine's last frame, once a frame ran.
    pub fn CSSTimelineTime(&self) -> Option<f64> {
        self.frame_time
            .map(|_| self.css_time * 1000.0 + self.CSSTimelineOffset())
    }
}

/// Blink animation.cc:3269-3295, animation_effect.cc:321-375.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TimingUpdateReason {
    ForAnimationFrame,
    OnDemand,
}

/// A fresh instance preserves the embedding's clock selection across navigation.
// Kept: DocumentTimeline and AnimationClock embedder service, impl in document_timeline.
pub trait IAnimationTimelineEngine {
    fn for_document(&self) -> Box<dyn IAnimationTimelineEngine>;
    fn Time(&self) -> &DocumentTime;
    fn BeginFrame(
        &mut self,
        source: u64,
        sequence: u64,
        frame: Instant,
    ) -> Result<(), AnimationError>;
    fn Tick(
        &mut self,
        source: u64,
        sequence: u64,
        monotonic_time: f64,
    ) -> Result<(), AnimationError>;
    fn LastTime(&self) -> f64;
    fn SetTimelineTime(&mut self, milliseconds: f64) -> f64;
    /// Use the Window's time origin. Read the clock only on the first
    /// query of a task outside rendering, without a pending rAF.
    fn CurrentTime(&mut self, now: &dyn Fn() -> f64) -> f64;
    fn PostAnimate(&mut self, pending_raf: bool);
    fn RenderingUpdateFinished(&mut self);
    /// True requests service on the next animation frame.
    fn ScheduleNextService(&mut self, delay: Option<f64>) -> bool;
    fn NextServiceDeadline(&self) -> Option<Instant>;
    fn TakeDueService(&mut self, now: Instant) -> bool;
}
