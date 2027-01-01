// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! ScrollTimeline and AnimationEffect timing for CSS scroll() and view().
//! Keep document-time CSS playback in seconds and normalize each attachment
//! against the scroll source's last post-layout snapshot.
use crate::engine::RetainedCSSAnimation;
use crate::sampling::ActiveDuration;
use animation_data::{
    CSSAnimationDefinition, CSSAnimationTimeline, CSSAnimationTiming, ScrollTimelineSnapshot,
};

// cpp: cc/animation/scroll_timeline.h:84, animation.cc:318,
// timing_calculations.cc:27-41.
const MICROSECONDS_PER_PIXEL: f64 = 16.0;
const SCROLL_BOUNDARY_TOLERANCE: f64 = 0.5;
const TIME_TOLERANCE: f64 = 0.000001;

#[derive(Debug, PartialEq)]
pub(crate) struct ScrollTiming {
    pub current_time: f64,
    pub start_time: f64,
    pub normalized: CSSAnimationTiming,
    pub end_aligned: bool,
}

impl ScrollTiming {
    // cpp: scroll_timeline.cc:157-166. Inactive timelines have no current
    // time. Blink represents active scroll time in whole microseconds.
    pub(crate) fn CurrentTime(snapshot: Option<ScrollTimelineSnapshot>) -> Option<f64> {
        let snapshot = snapshot.filter(|s| s.Range() > 0.0)?;
        Some(((snapshot.current - snapshot.Start()) * MICROSECONDS_PER_PIXEL).trunc() / 1e6)
    }

    // cpp: scroll_timeline.cc:130-166, scroll_snapshot_timeline.cc:89-122,
    // animation.cc:2917-2936,3128-3186. CSS has no end delay and the current
    // style timing representation only supplies time-based delays.
    pub fn Resolve(
        definition: &CSSAnimationDefinition,
        snapshot: ScrollTimelineSnapshot,
    ) -> Option<Self> {
        let CSSAnimationTimeline::Scroll {
            range_start,
            range_end,
            auto_duration,
            ..
        } = &definition.timeline
        else {
            return None;
        };
        let current_time = Self::CurrentTime(Some(snapshot))?;
        let duration = snapshot.Range() * MICROSECONDS_PER_PIXEL / 1e6;
        let start = range_start
            .as_ref()
            .map_or(0.0, |v| snapshot.FractionalOffset(v));
        let end = range_end
            .as_ref()
            .map_or(1.0, |v| snapshot.FractionalOffset(v));
        let mut normalized = definition.timing.clone();
        let count = normalized.iterations;
        let intrinsic = if count > 0.0 {
            duration * (1.0 - start - (1.0 - end)).max(0.0) / count
        } else {
            0.0
        };

        // cpp: animation_effect.cc:85-186 NormalizeTiming. Explicit durations
        // and delays scale together. An auto duration fills the attachment.
        if *auto_duration {
            normalized.duration = intrinsic;
            normalized.delay = 0.0;
        } else {
            let end_time = (normalized.delay + ActiveDuration(&normalized)).max(0.0);
            if end_time == 0.0 {
                normalized.delay = 0.0;
                normalized.duration = 0.0;
            } else if end_time.is_infinite() {
                normalized.delay = 0.0;
                normalized.duration = duration / count;
            } else {
                let range_duration = intrinsic * count;
                normalized.delay = normalized.delay / end_time * range_duration;
                normalized.duration = normalized.duration / end_time * range_duration;
            }
        }
        Some(Self {
            current_time,
            start_time: duration * start,
            normalized,
            end_aligned: snapshot.Start() + end * snapshot.Range() + SCROLL_BOUNDARY_TOLERANCE
                >= snapshot.extent,
        })
    }

    // cpp: timing_calculations.cc:83-131. Snap to both phase boundaries
    // before phase comparison. Only the aligned terminal boundary is inclusive.
    pub fn AtBoundary(&self, mut local: f64) -> f64 {
        let end = (self.normalized.delay + ActiveDuration(&self.normalized)).max(0.0);
        let start = self.normalized.delay.clamp(0.0, end);
        for boundary in [start, end] {
            if (local - boundary).abs() <= TIME_TOLERANCE {
                local = boundary;
            }
        }
        local
    }
}

impl RetainedCSSAnimation {
    pub(crate) fn Timing(&self) -> &CSSAnimationTiming {
        self.scroll
            .as_ref()
            .map_or(&self.definition.timing, |s| &s.normalized)
    }

    pub(crate) fn TimelineTime(&self, document_time: f64) -> f64 {
        self.scroll
            .as_ref()
            .map_or(document_time, |s| s.current_time)
    }

    pub(crate) fn HasDocumentTimeline(&self) -> bool {
        matches!(self.definition.timeline, CSSAnimationTimeline::Document)
    }

    pub(crate) fn HasActiveTimeline(&self) -> bool {
        // cpp: css_animations.cc:305-324. A new animation on a null
        // timeline is pending at hold time zero. A scroll timeline with
        // no active range has unresolved time instead.
        !matches!(
            self.definition.timeline,
            CSSAnimationTimeline::Scroll { .. } | CSSAnimationTimeline::Inactive
        ) || self.scroll.is_some()
    }

    pub(crate) fn EndAligned(&self) -> bool {
        self.scroll.as_ref().is_some_and(|s| s.end_aligned)
    }
}
