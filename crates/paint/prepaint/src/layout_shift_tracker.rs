//! LayoutShiftTracker's geometry half (Chromium core/layout/
//! layout_shift_tracker.{h,cc} at 6c1d401f) and the layout shift part of
//! PaintInvalidator::UpdateLayoutShiftTracking / PaintPropertyTreeBuilder's
//! layout shift root deltas (core/paint/paint_invalidator.cc:77-205,
//! paint_property_tree_builder.cc): the shifts PrePaint observes for the
//! boxes and texts whose layout moved them, accumulated per LocalFrameView
//! into the frame's impact region and maximum move distance, and the layout
//! shift score of each walk (NotifyPrePaintFinished).
//!
//! Blink's LocalFrameView owns one tracker with both halves; Rechrom keeps
//! the input half (NotifyInput, HasRecentInput, the 500 ms exclusion timer,
//! the pointerdown counts) with the frame's Interaction, and this geometry
//! half with PrePaint, which reports each walk's score and attributions per
//! frame as a value ([`LayoutShiftReport`]). The Page adds the input facts,
//! buffers the score while a pointer is down (pointerdown_pending_data_) and
//! hands the LayoutShift entry to the frame's Window (ReportShift /
//! SubmitPerformanceEntry).
//!
//! Units: Rechrom's layout coordinates are Blink's DIPs (CSS pixels times
//! the layout zoom, without the device scale factor). The region, the
//! distances and the viewport are accumulated in Blink's space (DIPs times
//! the device scale factor), as Blink's zoom-for-DSF layout has them, so the
//! rounding of ToRoundedRect matches; the attribution rects return to DIPs
//! (CreateAttributionList's BlinkSpaceToDIPs).
//!
//! Not translated: ReattachHookScope (geometry kept across a reattach), the
//! scroll anchor adjustment of the starting point, the transform isolation
//! node layout shift root (Rechrom builds no isolation slots), the HUD rects.
#![allow(non_upper_case_globals, non_snake_case)]

use foundation::StableSort;
use std::rc::Rc;
use std::sync::Arc;

use paint_artifact::paint_property_tree::{ClipPaintPropertyNode, TransformPaintPropertyNode};
use paint_artifact::PaintRect;

use crate::object_paint_properties::ObjectPaintProperties;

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

fn Scaled(rect: &PaintRect, scale: f64) -> PaintRect {
    PaintRect {
        x: rect.x * scale,
        y: rect.y * scale,
        width: rect.width * scale,
        height: rect.height * scale,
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

/// One frame's layout shift of one PrePaint walk:
/// LayoutShiftTracker::NotifyPrePaintFinished's score delta, its subframe
/// weighted delta and the attributions sorted by impact area
/// (SortedLayoutShiftSourcesByImpactArea), in DIPs (CreateAttributionList).
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutShiftReport {
    /// The LocalFrameView whose tracker reported: None for the local root,
    /// else the DisplayItemClient of the child frame's owner
    /// (LayoutEmbeddedContent).
    pub frame: Option<u64>,
    pub score: f64,
    /// `score_delta * SubframeWeightingFactor()` (layout_shift_tracker.cc:
    /// 497-535,559): the frame's contribution to the main frame's CLS.
    pub weighted_score: f64,
    pub sources: Vec<LayoutShiftSource>,
}

/// One object's shift as PrePaint observed it, in its frame's layout shift
/// root space (DIPs): the rects and starting points ObjectShifted maps into
/// the root (`*_in_root`), and the clip of its clip chain (and, in the main
/// frame, the visual viewport).
pub struct ObservedShift {
    pub node_id: Option<u64>,
    pub old_rect_in_root: PaintRect,
    pub new_rect_in_root: PaintRect,
    pub old_starting_point: (f64, f64),
    pub new_starting_point: (f64, f64),
    pub clip_rect: PaintRect,
    /// kMovementThreshold * EffectiveZoom, in DIPs.
    pub threshold: f64,
    pub horizontal_writing_mode: bool,
}

/// EqualWithinMovementThreshold (layout_shift_tracker.cc:98-103).
pub fn EqualWithinMovementThreshold(a: (f64, f64), b: (f64, f64), threshold: f64) -> bool {
    (a.0 - b.0).abs() < threshold && (a.1 - b.1).abs() < threshold
}

fn IsZero(v: (f64, f64)) -> bool {
    v.0 == 0.0 && v.1 == 0.0
}

fn Plus(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

/// The checks of LayoutShiftTracker::ObjectShifted (layout_shift_tracker.cc:
/// 257-292) in the object's own transform space, before the mapping into the
/// root: the starting point, then the 2d-translation-, scroll- and
/// 2d-translation-and-scroll-indifferent starting points. True when the
/// shift is not one.
pub fn ExcludedInLocalSpace(
    old_starting_point: (f64, f64),
    new_starting_point: (f64, f64),
    translation_delta: (f64, f64),
    scroll_delta: (f64, f64),
    threshold: f64,
) -> bool {
    if EqualWithinMovementThreshold(old_starting_point, new_starting_point, threshold) {
        return true;
    }
    if !IsZero(translation_delta)
        && EqualWithinMovementThreshold(
            Plus(old_starting_point, translation_delta),
            new_starting_point,
            threshold,
        )
    {
        return true;
    }
    if !IsZero(scroll_delta)
        && EqualWithinMovementThreshold(Plus(old_starting_point, scroll_delta), new_starting_point, threshold)
    {
        return true;
    }
    let translation_and_scroll_delta = Plus(scroll_delta, translation_delta);
    !IsZero(translation_and_scroll_delta)
        && EqualWithinMovementThreshold(
            Plus(old_starting_point, translation_and_scroll_delta),
            new_starting_point,
            threshold,
        )
}

/// StartingPoint (layout_shift_tracker.cc:56-71): the physical coordinates
/// of the box's starting corner, which depends on the writing mode and the
/// direction (https://wicg.github.io/layout-instability/#starting-point).
pub fn StartingPoint(
    paint_offset: (f64, f64),
    writing_direction: foundation::WritingDirectionMode,
    size: (f64, f64),
) -> (f64, f64) {
    let mut starting_point = paint_offset;
    if writing_direction.IsFlippedBlocks() {
        starting_point.0 += size.0;
    }
    if writing_direction.IsRtl() {
        if writing_direction.IsHorizontal() {
            starting_point.0 += size.0;
        } else {
            starting_point.1 += size.1;
        }
    }
    starting_point
}

/// RectBelowStartingPoint (layout_shift_tracker.cc:74-90): the part of the
/// containing block's rect logically below a text's starting point.
pub fn RectBelowStartingPoint(
    rect: &PaintRect,
    starting_point: (f64, f64),
    logical_height: f64,
    writing_direction: foundation::WritingDirectionMode,
) -> PaintRect {
    let mut result = *rect;
    if writing_direction.IsHorizontal() {
        // PhysicalRect::ShiftTopEdgeTo, then SetHeight.
        result.y = starting_point.1;
        result.height = logical_height;
    } else {
        result.width = logical_height;
        if writing_direction.IsFlippedBlocks() {
            // PhysicalRect::ShiftRightEdgeTo.
            let delta = starting_point.0 - (result.x + result.width);
            result.width = (result.width + delta).max(0.0);
        } else {
            // PhysicalRect::ShiftLeftEdgeTo.
            let delta = starting_point.0 - result.x;
            result.x = starting_point.0;
            result.width = (result.width - delta).max(0.0);
        }
    }
    result
}

/// LayoutShiftTracker::ContainingBlockScope (layout_shift_tracker.h): the
/// block flow with inline children whose texts report against its rects.
/// Rechrom also keeps the paint offset Blink's text objects inherit from it
/// (LayoutText has no PaintOffset of its own in Blink: it is its containing
/// block's children's `context_.current.paint_offset`), old and new.
#[derive(Clone, Debug)]
pub(crate) struct ContainingBlockScope {
    pub old_size: (f64, f64),
    pub new_size: (f64, f64),
    pub old_rect: PaintRect,
    pub new_rect: PaintRect,
    pub old_children_paint_offset: (f64, f64),
    pub new_children_paint_offset: (f64, f64),
}

/// The PaintPropertyTreeBuilder and PaintInvalidatorContext fields the
/// layout shift tracking of one visited object reads and hands its
/// children, kept on the walk's stack of visited ancestors.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayoutShiftContext {
    /// PaintInvalidatorContext::transform_: the object's
    /// `tree_builder_context.current.transform` (its LocalBorderBox
    /// transform), by address.
    pub transform_key: usize,
    /// `fragment_data->PaintOffset() - old_paint_offset` of the object.
    pub paint_offset_delta: (f64, f64),
    /// ContainingBlockContext::additional_offset_to_layout_shift_root_delta
    /// the children inherit.
    pub additional_offset: (f64, f64),
    /// PaintPropertyTreeBuilderFragmentContext::
    /// translation_2d_to_layout_shift_root_delta the children inherit.
    pub translation_2d: (f64, f64),
    /// ContainingBlockContext::scroll_offset_to_layout_shift_root_delta the
    /// children inherit.
    pub scroll_offset: (f64, f64),
    /// ContainingBlockContext::layout_shift_root_changed.
    pub layout_shift_root_changed: bool,
    /// PaintPropertyTreeBuilderFragmentContext::
    /// this_or_ancestor_opacity_is_zero.
    pub opacity_is_zero: bool,
    /// PaintInvalidatorContext::inside_opaque_layout_shift_root.
    pub inside_opaque_layout_shift_root: bool,
    /// The innermost live ContainingBlockScope (ContainingBlockScope::top_).
    pub containing_block: Option<Rc<ContainingBlockScope>>,
}

/// The values of an object's ObjectPaintProperties the layout shift root
/// deltas read, captured before PrePaint updates the live nodes in place
/// (PaintPropertyTreeBuilder::InitPaintProperties reads the old ones) and
/// after (UpdatePaintOffsetTranslation, UpdateIndividualTransform,
/// UpdateScrollAndScrollTranslation read the new ones).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LayoutShiftPropertyValues {
    /// PaintOffsetTranslation's 2d translation.
    pub paint_offset_translation: Option<(f64, f64)>,
    /// InitPaintProperties' sum of the CSS transforms' 2d translations, zero
    /// when one of them is a layout shift root transform
    /// (paint_property_tree_builder.cc:4481-4491).
    pub init_translation_2d: (f64, f64),
    /// UpdateIndividualTransform's additions: the 2d translation of each CSS
    /// transform that is no layout shift root transform (:1594-1597).
    pub update_translation_2d: (f64, f64),
    /// ScrollTranslation's 2d translation (`old_scroll_offset` before).
    pub scroll_translation: Option<(f64, f64)>,
    /// IsLayoutShiftRoot (paint_property_tree_builder.cc:4182-4217).
    pub is_layout_shift_root: bool,
    /// The object's Effect has opacity 0 (:2355-2357).
    pub opacity_is_zero: bool,
}

/// IsLayoutShiftRootTransform (paint_property_tree_builder.cc:1443-1448).
fn IsLayoutShiftRootTransform(
    node: &TransformPaintPropertyNode,
    access: &paint_artifact::property_cell::PropertyAccess,
) -> bool {
    let state = node.state(access);
    state.HasActiveTransformAnimation() || !state.IsIdentityOr2dTranslation()
}

fn Translation2d(
    node: &TransformPaintPropertyNode,
    access: &paint_artifact::property_cell::PropertyAccess,
) -> (f64, f64) {
    let state = node.state(access);
    if !state.IsIdentityOr2dTranslation() {
        return (0.0, 0.0);
    }
    let translation = state.Get2dTranslation();
    (f64::from(translation[0]), f64::from(translation[1]))
}

impl LayoutShiftPropertyValues {
    pub(crate) fn Of(
        object: Option<&layout::object::LayoutObject>,
        properties: Option<&ObjectPaintProperties>,
    ) -> Self {
        let Some(properties) = properties else {
            return Self::default();
        };
        paint_artifact::property_cell::with_access(|access| {
            let mut values = Self {
                paint_offset_translation: properties
                    .PaintOffsetTranslation()
                    .map(|node| Translation2d(node, access)),
                scroll_translation: properties
                    .ScrollTranslation()
                    .map(|node| Translation2d(node, access)),
                opacity_is_zero: properties
                    .Effect()
                    .is_some_and(|effect| effect.state(access).opacity == 0.0),
                ..Self::default()
            };
            let mut has_root_transform = false;
            for transform in properties.CSSTransformPropertiesOutsideToInside() {
                if IsLayoutShiftRootTransform(transform, access) {
                    has_root_transform = true;
                    continue;
                }
                values.update_translation_2d =
                    Plus(values.update_translation_2d, Translation2d(transform, access));
                if !has_root_transform {
                    values.init_translation_2d =
                        Plus(values.init_translation_2d, Translation2d(transform, access));
                }
            }
            if has_root_transform {
                values.init_translation_2d = (0.0, 0.0);
            }
            // IsLayoutShiftRoot. A transform isolation node has no Rechrom
            // slot; the anchor position scroll translation is carried by the
            // PaintOffsetTranslation's state (ObjectPaintPropertySlot::
            // FromRole).
            values.is_layout_shift_root = object.is_some_and(|object| object.IsLayoutView())
                || object.is_some_and(|object| object.IsOverscrollContainer())
                || has_root_transform
                || properties.ReplacedContentTransform().is_some()
                || properties.PaintOffsetTranslation().is_some_and(|translation| {
                    let state = translation.state(access);
                    state.GetAnchorPositionScrollData().is_some()
                        || (state.RequiresCompositingForFixedPosition()
                            // This keeps the de facto CLS behavior with
                            // crrev.com/1036822.
                            && object.is_some_and(LayoutViewportHasOverflow))
                })
                || properties.StickyTranslation().is_some()
                || properties.OverflowClip().is_some();
            values
        })
    }
}

/// `object.GetFrameView()->LayoutViewport()->HasOverflow()`: the frame's
/// LayoutView scrollable area has overflow.
fn LayoutViewportHasOverflow(object: &layout::object::LayoutObject) -> bool {
    let Some(view) = (unsafe { object.View().as_ref() }) else {
        return false;
    };
    unsafe { view.GetScrollableArea().as_ref() }.is_some_and(|area| area.HasOverflow())
}

/// LayoutShiftTracker's per-frame state (`region_`, `frame_max_distance_`,
/// `attributions_`).
pub struct LayoutShiftTracker {
    region: Vec<RegionRect>,
    frame_max_distance: f64,
    attributions: Vec<LayoutShiftSource>,
    /// The device scale factor between Rechrom's DIPs and Blink's space.
    device_scale: f64,
}

impl Default for LayoutShiftTracker {
    fn default() -> Self {
        Self {
            region: Vec::new(),
            frame_max_distance: 0.0,
            attributions: Vec::new(),
            device_scale: 1.0,
        }
    }
}

impl LayoutShiftTracker {
    /// The device scale factor of the frame (FrameWidget's
    /// BlinkSpaceToDIPs scale).
    pub fn SetDeviceScaleFactor(&mut self, scale: f64) {
        self.device_scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    }

    /// The rest of LayoutShiftTracker::ObjectShifted (layout_shift_tracker.cc:
    /// 294-393) once the rects are mapped into the root: the threshold on the
    /// root starting points, the clip, the inline-direction-only move from
    /// or to out of view, then the region, the distance and the attribution.
    pub fn ObjectShifted(&mut self, shift: ObservedShift) {
        let scale = self.device_scale;
        let threshold = shift.threshold * scale;
        let clip_rect = Scaled(&shift.clip_rect, scale);
        if clip_rect.width <= 0.0 || clip_rect.height <= 0.0 {
            return;
        }
        let old_starting_point = (shift.old_starting_point.0 * scale, shift.old_starting_point.1 * scale);
        let new_starting_point = (shift.new_starting_point.0 * scale, shift.new_starting_point.1 * scale);
        if EqualWithinMovementThreshold(old_starting_point, new_starting_point, threshold) {
            return;
        }
        let visible_old_f = IntersectRects(&Scaled(&shift.old_rect_in_root, scale), &clip_rect);
        let visible_new_f = IntersectRects(&Scaled(&shift.new_rect_in_root, scale), &clip_rect);
        let visible_old = RegionRect::Rounded(&visible_old_f);
        let visible_new = RegionRect::Rounded(&visible_new_f);
        if visible_old.IsEmpty() && visible_new.IsEmpty() {
            return;
        }
        if visible_old.IsEmpty() || visible_new.IsEmpty() {
            let mut old = old_starting_point;
            if shift.horizontal_writing_mode {
                old.0 = new_starting_point.0;
            } else {
                old.1 = new_starting_point.1;
            }
            if EqualWithinMovementThreshold(old, new_starting_point, threshold) {
                return;
            }
        }
        // GetMoveDistance (layout_shift_tracker.cc:92-96).
        let move_distance = (new_starting_point.0 - old_starting_point.0)
            .abs()
            .max((new_starting_point.1 - old_starting_point.1).abs());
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
    /// (layout_shift_tracker.cc:537-592) of one walk over the frame's
    /// visible content rect `viewport` (DIPs): impact fraction × move
    /// distance factor, the subframe weighting, then the accumulated state
    /// resets. The attributions are sorted by impact area (ReportShift,
    /// SortedLayoutShiftSourcesByImpactArea) and returned in DIPs
    /// (CreateAttributionList). Each walk reports its own entry.
    pub fn NotifyPrePaintFinished(
        &mut self,
        viewport: Option<PaintRect>,
        frame: Option<u64>,
        subframe_weighting_factor: impl FnOnce() -> f64,
    ) -> Option<LayoutShiftReport> {
        if self.region.is_empty() {
            self.Reset();
            return None;
        }
        let region_area = self.RegionArea();
        let max_distance = self.frame_max_distance;
        let mut attributions = std::mem::take(&mut self.attributions);
        self.Reset();
        let scale = self.device_scale;
        // VisibleContentRect(kExcludeScrollbars): an integer gfx::Rect.
        let viewport = viewport.map(|viewport| {
            (
                (viewport.width * scale).round().max(0.0),
                (viewport.height * scale).round().max(0.0),
            )
        })?;
        if viewport.0 <= 0.0 || viewport.1 <= 0.0 || region_area <= 0.0 || max_distance <= 0.0 {
            return None;
        }
        let viewport_area = viewport.0 * viewport.1;
        let impact_fraction = region_area / viewport_area;
        let viewport_max_dimension = viewport.0.max(viewport.1);
        let move_distance_factor = if max_distance < viewport_max_dimension {
            max_distance / viewport_max_dimension
        } else {
            1.0
        };
        let score = impact_fraction * move_distance_factor;
        let weighted_score = score * subframe_weighting_factor();
        // std::stable_sort by MoreImpactfulThan.
        attributions.stable_sort_by(|a, b| b.Area().cmp(&a.Area()));
        for attribution in &mut attributions {
            attribution.old_visual_rect = Scaled(&attribution.old_visual_rect, 1.0 / scale);
            attribution.new_visual_rect = Scaled(&attribution.new_visual_rect, 1.0 / scale);
        }
        Some(LayoutShiftReport {
            frame,
            score,
            weighted_score,
            sources: attributions,
        })
    }

    /// The reset at the end of NotifyPrePaintFinished (:588-591).
    fn Reset(&mut self) {
        self.region.clear();
        self.frame_max_distance = 0.0;
        self.attributions.clear();
    }
}

/// One LocalFrameView's tracker as the local root's walk reaches the frame:
/// its geometry state and the layout shift root (its LayoutView's
/// LocalBorderBoxProperties, layout_shift_tracker.cc:294-297) the frame's
/// shifts map into.
#[derive(Default)]
pub(crate) struct LayoutShiftFrame {
    pub tracker: LayoutShiftTracker,
    pub root_transform: Option<Arc<TransformPaintPropertyNode>>,
    pub root_clip: Option<Arc<ClipPaintPropertyNode>>,
    /// A child frame's VisibleContentRect(kExcludeScrollbars), in its root
    /// space (the local root uses the walk's viewport).
    pub viewport: Option<PaintRect>,
    /// A child frame's LocalFrameView size (SubframeWeightingFactor).
    pub frame_size: (f64, f64),
}
