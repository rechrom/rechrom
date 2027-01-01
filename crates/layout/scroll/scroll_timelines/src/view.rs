// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Geometry used by Blink core/animation/view_timeline.cc, read under
//! the layout scroll pass. No layout object survives the snapshot.
use crate::ScrollTimelineEngine;
use foundation::{DynamicTo, LayoutUnit, MinimumValueForLength};
use layout_base::engine::scroll::scroll_source::NativeViewTimelineOffsets;
use layout_base::internal::{
    layout_box::LayoutBox,
    layout_box_model_object::LayoutBoxModelObject,
    layout_inline::LayoutInline,
    layout_object::LayoutObject,
    layout_scrollable_area::PaintLayerScrollableArea,
    map_coordinates_flags::{MapCoordinatesFlags, MapCoordinatesMode},
};
use layout_geometry::geometry::axis::PhysicalAxis;
use style_values::TimelineInset;

// cpp: view_timeline.cc:480-512.
fn SubjectSize(subject: &LayoutObject) -> Option<(f32, f32)> {
    let object = subject as *const LayoutObject;
    if subject.IsSVGChild() {
        let mut root = subject.Parent();
        while !unsafe { root.as_ref() }?.IsSVGRoot() {
            root = unsafe { &*root }.Parent();
        }
        let bounds = subject
            .LocalToAncestorQuad(
                &gfx::QuadF::from(subject.DecoratedBoundingBox()),
                root.cast(),
                MapCoordinatesFlags::default(),
            )
            .BoundingBox();
        return Some((bounds.width(), bounds.height()));
    }
    if let Some(box_) = unsafe { DynamicTo::<LayoutBox>(object).as_ref() } {
        let size = box_.StitchedSize();
        return Some((size.width.ToFloat(), size.height.ToFloat()));
    }
    let inline = unsafe { DynamicTo::<LayoutInline>(object).as_ref() }?;
    let bounds = inline.LocalBoundingBoxRectF();
    Some((bounds.width(), bounds.height()))
}

// cpp: view_timeline.cc:514-539. Both coordinates are zoomed. Subtract
// the padding-box origin only after mapping the untransformed subject.
fn SubjectPosition(subject: &LayoutObject, source: &LayoutBox) -> (f32, f32) {
    let mut flags = MapCoordinatesFlags::from_mode(MapCoordinatesMode::kIgnoreScrollOffset);
    flags.insert(MapCoordinatesMode::kIgnoreStickyOffset);
    flags.insert(MapCoordinatesMode::kIgnoreTransforms);
    let point = subject.LocalToAncestorPoint(
        &gfx::PointF::default(),
        (source as *const LayoutBox).cast::<LayoutBoxModelObject>(),
        flags,
    );
    let padding = source.PhysicalPaddingBoxRect().offset;
    (
        point.x() - padding.left.ToFloat(),
        point.y() - padding.top.ToFloat(),
    )
}

// cpp: view_timeline.cc:303-378.
impl ScrollTimelineEngine {
    pub(crate) fn CalculateOffsets(
        &self,
        subject: &LayoutObject,
        source: &LayoutBox,
        area: &PaintLayerScrollableArea,
        axis: PhysicalAxis,
        inset: &TimelineInset,
    ) -> Option<NativeViewTimelineOffsets> {
        let size = SubjectSize(subject)?;
        let position = SubjectPosition(subject, source);
        let viewport = area.LayoutContentRectDefault();
        let horizontal = axis == PhysicalAxis::kHorizontal;
        let (offset, size, viewport) = if horizontal {
            (f64::from(position.0), f64::from(size.0), viewport.Width())
        } else {
            (f64::from(position.1), f64::from(size.1), viewport.Height())
        };

        // ResolveAuto / ComputeInset (view_timeline.cc:47-78).
        let style = source.StyleRef();
        let (mut start, mut end) = (inset.GetStart(), inset.GetEnd());
        let block = horizontal != style.IsHorizontalWritingMode();
        if start.IsAuto() {
            start = if block {
                style.ScrollPaddingBlockStart()
            } else {
                style.ScrollPaddingInlineStart()
            };
        }
        if end.IsAuto() {
            end = if block {
                style.ScrollPaddingBlockEnd()
            } else {
                style.ScrollPaddingInlineEnd()
            };
        }
        let end_side = MinimumValueForLength(end, viewport).ToDouble();
        let start_side = MinimumValueForLength(start, viewport).ToDouble();
        let mut offsets = NativeViewTimelineOffsets {
            start: offset - viewport.ToDouble() + end_side,
            end: offset + size - start_side,
            entry_crossing_distance: size,
            exit_crossing_distance: size,
        };
        ApplyStickyAdjustments(subject, source, axis, viewport, size, offset, &mut offsets);
        Some(offsets)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StickinessRange {
    BeforeEntry,
    DuringEntry,
    WhileContained,
    WhileCovering,
    DuringExit,
    AfterExit,
}

// cpp: view_timeline.cc:199-228.
fn ComputeStickinessRange(
    stuck: LayoutUnit,
    position: LayoutUnit,
    viewport: f64,
    size: f64,
    offset: f64,
) -> StickinessRange {
    use StickinessRange::*;
    let top = stuck.ToDouble() + offset - position.ToDouble();
    if top < 0.0 && top + size > viewport {
        WhileCovering
    } else if top > viewport {
        BeforeEntry
    } else if top + size > viewport {
        DuringEntry
    } else if top + size < 0.0 {
        AfterExit
    } else if top < 0.0 {
        DuringExit
    } else {
        WhileContained
    }
}

// cpp: view_timeline.cc:380-478. Blink accounts for the first sticky
// container between the subject and the scroller (crbug.com/1448801).
fn ApplyStickyAdjustments(
    subject: &LayoutObject,
    source: &LayoutBox,
    axis: PhysicalAxis,
    viewport: LayoutUnit,
    size: f64,
    offset: f64,
    offsets: &mut NativeViewTimelineOffsets,
) {
    use StickinessRange::*;
    let Some(box_) = (unsafe { DynamicTo::<LayoutBox>(subject as *const LayoutObject).as_ref() })
    else {
        return;
    };
    let Some(container) = (unsafe { box_.FindFirstStickyContainer(source).as_ref() }) else {
        return;
    };
    let constraints = container.StickyConstraints();
    let Some(data) = (unsafe { constraints.AxisData(axis).as_ref() }) else {
        return;
    };
    let block = &data.scroll_container_relative_containing_block_range;
    let sticky = &data.scroll_container_relative_sticky_box_range;
    let range = |pos| ComputeStickinessRange(pos, sticky.offset, viewport.ToDouble(), size, offset);
    if let Some(min) = data.min_inset {
        let forward = range(min);
        let adjustment = (block.End() - sticky.End()).ToDouble();
        if forward == BeforeEntry {
            offsets.start += adjustment;
        }
        if matches!(forward, DuringEntry | WhileCovering) {
            offsets.entry_crossing_distance += adjustment;
        }
        if matches!(forward, DuringExit | WhileCovering) {
            offsets.exit_crossing_distance += adjustment;
        }
        if forward != AfterExit {
            offsets.end += adjustment;
        }
    }
    if let Some(max) = data.max_inset {
        let backward = range(viewport - max - sticky.size);
        let adjustment = (block.offset - sticky.offset).ToDouble();
        if backward != BeforeEntry {
            offsets.start += adjustment;
        }
        if matches!(backward, DuringEntry | WhileCovering) {
            offsets.entry_crossing_distance -= adjustment;
        }
        if matches!(backward, DuringExit | WhileCovering) {
            offsets.exit_crossing_distance -= adjustment;
        }
        if backward == AfterExit {
            offsets.end += adjustment;
        }
    }
}
