use layout_base::{
    engine::scroll::scroll_source::NativeScrollTimelineOffsets,
    internal::{layout_box::LayoutBox, layout_object_builder::LayoutObjectTree},
    layout_engine::IScrollTimelineEngine,
};

pub struct ScrollTimelineEngine;
impl IScrollTimelineEngine for ScrollTimelineEngine {
    /// cpp: css_animations.cc:933-953, scroll_timeline.cc:206-269,389-415,
    /// scroll_snapshot_timeline.cc:167-181,297-306. For nearest, resolve the
    /// logical axis with the any-axis ancestor's writing mode first, then
    /// select the ancestor scrolling that physical axis.
    fn Offsets(
        &self,
        tree: &LayoutObjectTree,
        node_id: u64,
        scroller: style_values::TimelineScroller,
        axis: style_values::TimelineAxis,
        view_inset: Option<&style_values::TimelineInset>,
    ) -> Option<NativeScrollTimelineOffsets> {
        use layout_geometry::geometry::axis::{
            kPhysicalAxesHorizontal, kPhysicalAxesNone, kPhysicalAxesVertical, PhysicalAxis,
        };
        use style_values::{TimelineAxis, TimelineScroller};
        let view = unsafe { foundation::DynamicTo::<LayoutBox>(tree.Root()).as_ref() }?;
        let (reference, nearest) = match scroller {
            TimelineScroller::kRoot => (view, None),
            TimelineScroller::kSelf => {
                let object = tree.GetScrollerObjectForNode(node_id)?;
                let source = unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }?;
                (source, None)
            }
            TimelineScroller::kNearest => {
                let object = tree.GetLayoutObjectForNode(node_id)?;
                let source = unsafe { object.ContainingScrollContainerAnyAxisDefault().as_ref() };
                (source.unwrap_or(view), Some(object))
            }
        };
        let horizontal = match axis {
            TimelineAxis::kBlock => !reference.StyleRef().IsHorizontalWritingMode(),
            TimelineAxis::kInline => reference.StyleRef().IsHorizontalWritingMode(),
            TimelineAxis::kX => true,
            TimelineAxis::kY => false,
        };
        let (physical_axis, axes) = if horizontal {
            (PhysicalAxis::kHorizontal, kPhysicalAxesHorizontal)
        } else {
            (PhysicalAxis::kVertical, kPhysicalAxesVertical)
        };
        let source = if let Some(object) = nearest {
            unsafe { object.ContainingScrollContainer(physical_axis).as_ref() }.unwrap_or(view)
        } else {
            reference
        };
        let area = unsafe { source.GetScrollableArea().as_ref() }?;
        if area.ScrollableAxes() & axes == kPhysicalAxesNone {
            return None;
        }
        let minimum = area.MinimumScrollOffset();
        let maximum = area.MaximumScrollOffset();
        let current = area.GetScrollOffset();
        let (current, extent) = if horizontal {
            (current.x(), maximum.x() - minimum.x())
        } else {
            (current.y(), maximum.y() - minimum.y())
        };
        Some(NativeScrollTimelineOffsets {
            current: f64::from(current.abs()),
            extent: f64::from(extent),
            view: if let Some(inset) = view_inset {
                Some(self.CalculateOffsets(nearest?, source, area, physical_axis, inset)?)
            } else {
                None
            },
        })
    }
}
