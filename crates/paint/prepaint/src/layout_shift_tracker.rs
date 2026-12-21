//! LayoutShiftTracker's geometry half (Chromium core/layout/
//! layout_shift_tracker.{h,cc} at 6c1d401f): the shifts PrePaint observes
//! for the boxes whose layout moved them, accumulated into the frame's
//! impact region and maximum move distance, and the layout shift score of
//! the walk (NotifyPrePaintFinished).
//!
//! Blink's LocalFrameView owns one tracker with both halves; Rechrom keeps
//! the input half (NotifyInput, HasRecentInput, the 500 ms exclusion timer)
//! with the frame's Interaction, and this geometry half with PrePaint, which
//! reports the walk's score and attributions as a value
//! ([`LayoutShiftReport`]). The Page adds the input facts and hands the
//! LayoutShift entry to the frame's Window (ReportShift /
//! SubmitPerformanceEntry).
//!
//! Not translated: text shifts (NotifyTextPrePaint and its
//! ContainingBlockScope), the layout shift root deltas (the 2d-translation,
//! scroll and scroll-anchor indifferent starting points: an object that
//! moves only through its own or an ancestor's PaintOffsetTranslation is
//! not observed; scroll and transform changes move no local paint offset
//! and so report nothing, as Blink excludes them), writing-mode starting
//! points (the physical top-left is used), the subframe weighting factor,
//! the pointerdown buffering of score deltas and the HUD rects.
#![allow(non_upper_case_globals, non_snake_case)]

use paint_artifact::PaintRect;

/// kMovementThreshold (layout_shift_tracker.cc:48), in CSS pixels.
pub const kMovementThreshold: f64 = 3.0;

/// The number of attribution slots (layout_shift_tracker.h:
/// `attributions_`, kMaxAttributions).
const kMaxAttributions: usize = 5;

/// An integer rect of the impact region (gfx::Rect).
#[derive(Clone, Copy, Debug, PartialEq)]
struct RegionRect {
    x: i64,
    y: i64,
    right: i64,
    bottom: i64,
}

impl RegionRect {
    /// gfx::ToRoundedRect of a visible rect.
    fn Rounded(rect: &PaintRect) -> Self {
        let x = rect.x.round() as i64;
        let y = rect.y.round() as i64;
        Self {
            x,
            y,
            right: (rect.x + rect.width).round() as i64,
            bottom: (rect.y + rect.height).round() as i64,
        }
    }
    fn IsEmpty(&self) -> bool {
        self.right <= self.x || self.bottom <= self.y
    }
}

/// LayoutShiftTracker::Attribution (layout_shift_tracker.h): a shifted
/// node and its visible rects before and after, in the root.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutShiftSource {
    pub node_id: u64,
    pub old_visual_rect: PaintRect,
    pub new_visual_rect: PaintRect,
}

fn Area(rect: &PaintRect) -> f64 {
    rect.width.max(0.0) * rect.height.max(0.0)
}

fn Contains(outer: &PaintRect, inner: &PaintRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

pub fn IntersectRects(a: &PaintRect, b: &PaintRect) -> PaintRect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    PaintRect {
        x,
        y,
        width: (right - x).max(0.0),
        height: (bottom - y).max(0.0),
    }
}

impl LayoutShiftSource {
    /// Attribution::Encloses (layout_shift_tracker.cc:399-402).
    fn Encloses(&self, other: &Self) -> bool {
        Contains(&self.old_visual_rect, &other.old_visual_rect)
            && Contains(&self.new_visual_rect, &other.new_visual_rect)
    }
    /// Attribution::Area (layout_shift_tracker.cc:404-413).
    pub fn Area(&self) -> u64 {
        let shared = Area(&IntersectRects(&self.old_visual_rect, &self.new_visual_rect));
        (Area(&self.old_visual_rect) + Area(&self.new_visual_rect) - shared) as u64
    }
    /// Attribution::MoreImpactfulThan (layout_shift_tracker.cc:415-418).
    fn MoreImpactfulThan(&self, other: &Self) -> bool {
        self.Area() > other.Area()
    }
}

/// One walk's layout shift: LayoutShiftTracker::NotifyPrePaintFinished's
/// score delta and the attributions sorted by impact area
/// (SortedLayoutShiftSourcesByImpactArea).
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutShiftReport {
    pub score: f64,
    pub sources: Vec<LayoutShiftSource>,
}

/// One box's shift as PrePaint observed it, in the root's space: the
/// visible (viewport-clipped) old and new visual rects and the starting
/// points (ObjectShifted's `*_in_root` values).
pub struct ObservedShift {
    pub node_id: Option<u64>,
    pub old_rect_in_root: PaintRect,
    pub new_rect_in_root: PaintRect,
    pub old_starting_point: (f64, f64),
    pub new_starting_point: (f64, f64),
    pub clip_rect: PaintRect,
    pub threshold: f64,
    pub horizontal_writing_mode: bool,
}

/// EqualWithinMovementThreshold (layout_shift_tracker.cc:98-103).
pub fn EqualWithinMovementThreshold(a: (f64, f64), b: (f64, f64), threshold: f64) -> bool {
    (a.0 - b.0).abs() < threshold && (a.1 - b.1).abs() < threshold
}

/// LayoutShiftTracker's per-walk state (`region_`, `frame_max_distance_`,
/// `attributions_`).
#[derive(Default)]
pub struct LayoutShiftTracker {
    region: Vec<RegionRect>,
    frame_max_distance: f64,
    attributions: Vec<LayoutShiftSource>,
    /// The walk's report, until the paint engine takes it.
    pending: Option<LayoutShiftReport>,
}

impl LayoutShiftTracker {
    /// The rest of LayoutShiftTracker::ObjectShifted (layout_shift_tracker.cc:
    /// 243-393) once the rects are mapped into the root: the threshold on the
    /// root starting points, the viewport clip, the inline-direction-only
    /// move from or to out of view, then the region, the distance and the
    /// attribution.
    pub fn ObjectShifted(&mut self, shift: ObservedShift) {
        if EqualWithinMovementThreshold(
            shift.old_starting_point,
            shift.new_starting_point,
            shift.threshold,
        ) {
            return;
        }
        if shift.clip_rect.width <= 0.0 || shift.clip_rect.height <= 0.0 {
            return;
        }
        let visible_old_f = IntersectRects(&shift.old_rect_in_root, &shift.clip_rect);
        let visible_new_f = IntersectRects(&shift.new_rect_in_root, &shift.clip_rect);
        let visible_old = RegionRect::Rounded(&visible_old_f);
        let visible_new = RegionRect::Rounded(&visible_new_f);
        if visible_old.IsEmpty() && visible_new.IsEmpty() {
            return;
        }
        if visible_old.IsEmpty() || visible_new.IsEmpty() {
            let mut old = shift.old_starting_point;
            if shift.horizontal_writing_mode {
                old.0 = shift.new_starting_point.0;
            } else {
                old.1 = shift.new_starting_point.1;
            }
            if EqualWithinMovementThreshold(old, shift.new_starting_point, shift.threshold) {
                return;
            }
        }
        // GetMoveDistance (layout_shift_tracker.cc:92-96).
        let move_distance = (shift.new_starting_point.0 - shift.old_starting_point.0)
            .abs()
            .max((shift.new_starting_point.1 - shift.old_starting_point.1).abs());
        if !move_distance.is_finite() {
            return;
        }
        self.frame_max_distance = self.frame_max_distance.max(move_distance);
        if !visible_old.IsEmpty() {
            self.region.push(visible_old);
        }
        if !visible_new.IsEmpty() {
            self.region.push(visible_new);
        }
        if let Some(node_id) = shift.node_id.filter(|id| *id != 0) {
            self.MaybeRecordAttribution(LayoutShiftSource {
                node_id,
                old_visual_rect: visible_old_f,
                new_visual_rect: visible_new_f,
            });
        }
    }

    /// LayoutShiftTracker::MaybeRecordAttribution (layout_shift_tracker.cc:
    /// 420-436).
    fn MaybeRecordAttribution(&mut self, attribution: LayoutShiftSource) {
        if self.attributions.len() < kMaxAttributions {
            for slot in self.attributions.iter_mut() {
                if attribution.Encloses(slot) {
                    *slot = attribution;
                    return;
                }
                if slot.Encloses(&attribution) {
                    return;
                }
            }
            self.attributions.push(attribution);
            return;
        }
        let mut smallest = 0;
        for (index, slot) in self.attributions.iter().enumerate() {
            if attribution.Encloses(slot) {
                self.attributions[index] = attribution;
                return;
            }
            if slot.Encloses(&attribution) {
                return;
            }
            if self.attributions[smallest].MoreImpactfulThan(slot) {
                smallest = index;
            }
        }
        if attribution.MoreImpactfulThan(&self.attributions[smallest]) {
            self.attributions[smallest] = attribution;
        }
    }

    /// LayoutShiftRegion::Area: the area of the union of the region's
    /// rects (a sweep over the distinct x edges, merging the y intervals of
    /// the rects spanning each slab).
    fn RegionArea(&self) -> f64 {
        let mut xs: Vec<i64> = self
            .region
            .iter()
            .flat_map(|rect| [rect.x, rect.right])
            .collect();
        xs.sort_unstable();
        xs.dedup();
        let mut area = 0.0;
        for slab in xs.windows(2) {
            let (left, right) = (slab[0], slab[1]);
            let mut spans: Vec<(i64, i64)> = self
                .region
                .iter()
                .filter(|rect| rect.x <= left && rect.right >= right)
                .map(|rect| (rect.y, rect.bottom))
                .collect();
            spans.sort_unstable();
            let mut covered = 0i64;
            let mut current: Option<(i64, i64)> = None;
            for (top, bottom) in spans {
                match &mut current {
                    Some((_, end)) if top <= *end => *end = (*end).max(bottom),
                    _ => {
                        if let Some((start, end)) = current {
                            covered += end - start;
                        }
                        current = Some((top, bottom));
                    }
                }
            }
            if let Some((start, end)) = current {
                covered += end - start;
            }
            area += (covered as f64) * ((right - left) as f64);
        }
        area
    }

    /// LayoutShiftTracker::NotifyPrePaintFinished
    /// (layout_shift_tracker.cc:537-592) over the frame's visible content
    /// rect `viewport`: impact fraction × move distance factor, then the
    /// accumulated state resets. The attributions are sorted by impact area
    /// (ReportShift, SortedLayoutShiftSourcesByImpactArea).
    pub fn NotifyPrePaintFinished(&mut self, viewport: Option<PaintRect>) {
        let region_area = self.RegionArea();
        let max_distance = self.frame_max_distance;
        let mut attributions = std::mem::take(&mut self.attributions);
        self.region.clear();
        self.frame_max_distance = 0.0;
        let Some(viewport) = viewport.filter(|viewport| viewport.width > 0.0 && viewport.height > 0.0)
        else {
            return;
        };
        if region_area <= 0.0 || max_distance <= 0.0 {
            return;
        }
        let viewport_area = viewport.width * viewport.height;
        let impact_fraction = region_area / viewport_area;
        let viewport_max_dimension = viewport.width.max(viewport.height);
        let move_distance_factor = if max_distance < viewport_max_dimension {
            max_distance / viewport_max_dimension
        } else {
            1.0
        };
        let score = impact_fraction * move_distance_factor;
        attributions.sort_by(|a, b| b.Area().cmp(&a.Area()));
        let report = self.pending.get_or_insert(LayoutShiftReport {
            score: 0.0,
            sources: Vec::new(),
        });
        // Two walks before the engine took the first (a PrePaint barrier
        // then the rendering update's walk) each submit an entry in Blink;
        // they are reported as one here.
        report.score += score;
        if report.sources.is_empty() {
            report.sources = attributions;
        }
    }

    /// The pending report of the walks since the last call.
    pub fn TakeReport(&mut self) -> Option<LayoutShiftReport> {
        self.pending.take()
    }
}
