// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink core/animation/timeline_range.cc:15-124.
use crate::{AnimationRangeOffset, ScrollTimelineSnapshot};
use style_values::TimelineNamedRange;

impl ScrollTimelineSnapshot {
    pub fn Start(&self) -> f64 {
        self.view.map_or(0.0, |v| v.start)
    }

    pub fn Range(&self) -> f64 {
        self.view.map_or(self.extent, |v| v.end - v.start)
    }

    // cpp: timeline_range.cc:20-44. A zero-size subject with no crossing
    // distances has the same range for every name, as does scroll().
    pub fn FractionalOffset(&self, offset: &AnimationRangeOffset) -> f64 {
        let size = self.Range();
        // TimingCalculations::TimingCalculationEpsilon (timing_calculations.cc:21-25).
        if size <= 2.0 * f64::EPSILON {
            return 0.0;
        }
        let (start, end) = self.ConvertNamedRange(offset.name);
        let distance = foundation::MinimumValueForLength(
            &offset.offset,
            foundation::LayoutUnit::from_f64(end - start),
        );
        (start + distance.ToDouble() - self.Start()) / size
    }

    // cpp: timeline_range.cc:46-124. For subjects larger than the viewport
    // the ordering of the two contained alignments reverses.
    fn ConvertNamedRange(&self, name: TimelineNamedRange) -> (f64, f64) {
        use TimelineNamedRange::*;
        let Some(view) = self.view else {
            return (0.0, self.extent);
        };
        if view.entry_crossing_distance == 0.0 && view.exit_crossing_distance == 0.0 {
            return (view.start, view.end);
        }
        let start_start = view.end - view.exit_crossing_distance;
        let end_end = view.start + view.entry_crossing_distance;
        let contain_start = start_start.min(end_end);
        let contain_end = start_start.max(end_end);
        match name {
            kNone | kCover => (view.start, view.end),
            kContain => (contain_start, contain_end),
            kEntry => (view.start, contain_start),
            kEntryCrossing => (view.start, end_end),
            kExit => (contain_end, view.end),
            kExitCrossing => (start_start, view.end),
            kScroll => (0.0, self.extent),
        }
    }
}
