//! The timing facts the Page reports to a Window's Performance timeline:
//! Blink's calls into WindowPerformance from core/paint/timing
//! (PaintTiming, PaintTimingDetector / LargestContentfulPaintCalculator,
//! the element timing detectors), core/layout (LayoutShiftTracker),
//! PerformanceMonitor (long tasks) and PageVisibilityObserver, as values.
//!
//! Each report carries the Page clock's TimeTicks; the timeline converts
//! them on the Window's time origin (Performance::
//! MonotonicTimeToDOMHighResTimeStamp) and creates the entry, as the Blink
//! callee does. Nodes cross as their DOM node ids (the identity a node
//! wrapper has in the Window's store), already checked exposable by the
//! reporter (LargestContentfulPaint::element, PerformanceElementTiming::
//! element, LayoutShiftAttribution::node: connected, not in a shadow tree).

use super::entry::{
    DOMPaintTimingInfo, ElementTimingData, LargestContentfulPaintData, LayoutShiftAttribution,
    LayoutShiftData, TimingRect,
};
use super::timeline::PerformanceTimeline;
use super::WindowPerformanceTiming;
use interaction::events::TimeTicks;
use javascript::javascript_runtime::HostObjectRef;
use std::rc::Rc;

/// A gfx::RectF of a report: x, y, width, height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReportedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// PaintTimingInfo (paint_timing.h): the end of the rendering update that
/// painted and the presentation time of its frame (null when the frame
/// reported no presentation).
#[derive(Clone, Copy)]
pub struct ReportedPaintTiming {
    pub paint_time: TimeTicks,
    pub presentation_time: TimeTicks,
}

/// LayoutShiftTracker's Attribution (layout_shift_tracker.h): a shifted
/// node and its visible rects before and after, in the root frame.
#[derive(Clone, Debug)]
pub struct ReportedLayoutShiftSource {
    pub node: Option<u64>,
    pub previous_rect: ReportedRect,
    pub current_rect: ReportedRect,
}

/// One timing fact for the Window's Performance.
pub enum PerformanceTimelineReport {
    /// PaintTiming::SetFirstPaintPresentation /
    /// SetFirstContentfulPaintPresentation → WindowPerformance::
    /// AddFirstPaintTiming / AddFirstContentfulPaintTiming
    /// (paint_timing.cc:643-700, window_performance.cc:1412-1422).
    PaintTiming {
        first_contentful: bool,
        timing: ReportedPaintTiming,
    },
    /// LargestContentfulPaintCalculator::UpdateWebExposedLargestContentful*
    /// → WindowPerformance::OnLargestContentfulPaintUpdated
    /// (largest_contentful_paint_calculator.cc:180-267,
    /// window_performance.cc:1728-1768).
    LargestContentfulPaint {
        timing: ReportedPaintTiming,
        size: u64,
        load_time: TimeTicks,
        id: String,
        url: String,
        element: Option<u64>,
    },
    /// LayoutShiftTracker::SubmitPerformanceEntry (layout_shift_tracker.cc:
    /// 634-652).
    LayoutShift {
        start_time: TimeTicks,
        value: f64,
        had_recent_input: bool,
        last_input_time: TimeTicks,
        sources: Vec<ReportedLayoutShiftSource>,
    },
    /// WindowPerformance::ReportLongTask → Performance::AddLongTaskTiming
    /// (window_performance.cc:610-636, performance.cc:821-853).
    LongTask {
        start_time: TimeTicks,
        end_time: TimeTicks,
        name: &'static str,
        container_type: &'static str,
        container_src: String,
        container_id: String,
        container_name: String,
    },
    /// The element timing detectors' WindowPerformance::AddElementTiming
    /// (window_performance.cc:1432-1463): `name` is "text-paint" or
    /// "image-paint".
    ElementTiming {
        name: &'static str,
        url: String,
        rect: ReportedRect,
        timing: ReportedPaintTiming,
        load_time: TimeTicks,
        identifier: String,
        natural_width: u32,
        natural_height: u32,
        id: String,
        element: Option<u64>,
    },
    /// WindowPerformance::PageVisibilityChangedWithTimestamp →
    /// AddVisibilityStateEntry (window_performance.cc:1595-1650).
    VisibilityState { visible: bool, time: TimeTicks },
}

fn Rect(rect: ReportedRect) -> TimingRect {
    TimingRect::new(rect.x, rect.y, rect.width, rect.height)
}

fn Node(id: Option<u64>) -> Option<HostObjectRef> {
    id.map(|id| HostObjectRef { id })
}

impl PerformanceTimeline {
    /// DOMPaintTimingInfo of a reported PaintTimingInfo
    /// (PaintTimingInfo::ToDOMPaintTimingInfo: both times on the Window's
    /// origin, a null presentation time as null).
    fn PaintTimingInfo(timing: &WindowPerformanceTiming, info: ReportedPaintTiming) -> DOMPaintTimingInfo {
        DOMPaintTimingInfo {
            paint_time: timing.TicksToDOMHighResTimeStamp(info.paint_time),
            presentation_time: (!info.presentation_time.is_null())
                .then(|| timing.TicksToDOMHighResTimeStamp(info.presentation_time)),
        }
    }

    /// An image entry's loadTime: the reported load end, or, when the
    /// reporter has none (Rechrom's image resources keep no
    /// ImageResourceContent::LoadEnd), the image's resource timing
    /// responseEnd; 0 for text.
    fn LoadTime(&self, timing: &WindowPerformanceTiming, load_time: TimeTicks, url: &str) -> f64 {
        if !load_time.is_null() {
            return timing.TicksToDOMHighResTimeStamp(load_time);
        }
        self.ResourceResponseEnd(url).unwrap_or(0.0)
    }

    /// Create and add the entry of `report` (observers, buffer, drops).
    pub fn Report(&self, timing: &WindowPerformanceTiming, report: PerformanceTimelineReport) {
        match report {
            PerformanceTimelineReport::PaintTiming {
                first_contentful,
                timing: info,
            } => self.AddPaintTiming(first_contentful, Self::PaintTimingInfo(timing, info)),
            PerformanceTimelineReport::LargestContentfulPaint {
                timing: info,
                size,
                load_time,
                id,
                url,
                element,
            } => {
                let paint_timing = Self::PaintTimingInfo(timing, info);
                let load_time = self.LoadTime(timing, load_time, &url);
                self.OnLargestContentfulPaintUpdated(LargestContentfulPaintData {
                    render_time: paint_timing.DefaultPaintTimestamp(),
                    load_time,
                    size,
                    id,
                    url,
                    element: Node(element),
                    paint_timing,
                })
            }
            PerformanceTimelineReport::LayoutShift {
                start_time,
                value,
                had_recent_input,
                last_input_time,
                sources,
            } => self.AddLayoutShiftEntry(
                timing.TicksToDOMHighResTimeStamp(start_time),
                LayoutShiftData {
                    value,
                    had_recent_input,
                    // LayoutShiftTracker::LastInputTimestamp
                    // (layout_shift_tracker.cc:827-838): 0 before any input.
                    last_input_time: timing.TicksToDOMHighResTimeStamp(last_input_time),
                    sources: sources
                        .into_iter()
                        .map(|source| {
                            Rc::new(LayoutShiftAttribution {
                                node: Node(source.node),
                                previous_rect: Rect(source.previous_rect),
                                current_rect: Rect(source.current_rect),
                            })
                        })
                        .collect(),
                },
            ),
            PerformanceTimelineReport::LongTask {
                start_time,
                end_time,
                name,
                container_type,
                container_src,
                container_id,
                container_name,
            } => self.AddLongTaskTiming(
                timing.TicksToDOMHighResTimeStamp(start_time),
                timing.TicksToDOMHighResTimeStamp(end_time),
                name,
                container_type,
                &container_src,
                &container_id,
                &container_name,
            ),
            PerformanceTimelineReport::ElementTiming {
                name,
                url,
                rect,
                timing: info,
                load_time,
                identifier,
                natural_width,
                natural_height,
                id,
                element,
            } => {
                let paint_timing = Self::PaintTimingInfo(timing, info);
                let load_time = self.LoadTime(timing, load_time, &url);
                self.AddElementTiming(
                    name.into(),
                    ElementTimingData {
                        // PerformanceElementTiming::Create's render time is
                        // the presentation time (window_performance.cc:
                        // 1448-1451).
                        render_time: paint_timing.DefaultPaintTimestamp(),
                        load_time,
                        intersection_rect: Rect(rect),
                        identifier,
                        natural_width,
                        natural_height,
                        id,
                        element: Node(element),
                        url,
                        paint_timing,
                    },
                )
            }
            PerformanceTimelineReport::VisibilityState { visible, time } => {
                // The constructor's entry precedes every change.
                self.EnsureInitialVisibilityState(timing);
                self.AddVisibilityStateEntry(visible, timing.TicksToDOMHighResTimeStamp(time))
            }
        }
    }
}
