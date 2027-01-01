//! Resolve grid item alignment in the root grid's writing direction.
use foundation::{IsParallelWritingMode, LayoutUnit, LogicalToPhysical, PhysicalToLogical};
use layout_base::internal::constraint_space::AutoSizeBehavior;
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::{ItemPosition, OverflowAlignment},
    grid_enums::GridTrackSizingDirection::{self, *},
    style_self_alignment_data::StyleSelfAlignmentData,
};

// cpp: layoutng/internal/grid_item.h:20-20
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisEdge {
    kStart,
    kCenter,
    kEnd,
    kFirstBaseline,
    kLastBaseline,
}

// cpp: layoutng_grid/grid_layout_utils.h:41-48
// cpp: layoutng_grid/grid_layout_utils.cc:30-56
pub fn AlignmentOffset(
    container: LayoutUnit,
    size: LayoutUnit,
    start: LayoutUnit,
    end: LayoutUnit,
    baseline: LayoutUnit,
    edge: AxisEdge,
    safe: bool,
) -> LayoutUnit {
    let mut free = container - size - start - end;
    if safe {
        free = free.ClampNegativeToZero();
    }
    match edge {
        AxisEdge::kStart => start,
        AxisEdge::kCenter => start + free / 2,
        AxisEdge::kEnd => start + free,
        AxisEdge::kFirstBaseline | AxisEdge::kLastBaseline => baseline,
    }
}

// cpp: layoutng_grid/grid_item.cc:19-154
pub(super) fn AxisEdgeFromItemPosition(
    direction: GridTrackSizingDirection,
    subgridded: bool,
    replaced: bool,
    out_of_flow: bool,
    style: &ComputedStyle,
    parent: &ComputedStyle,
    root: &ComputedStyle,
    auto_behavior: &mut AutoSizeBehavior,
    safe: &mut bool,
) -> AxisEdge {
    if subgridded {
        *auto_behavior = AutoSizeBehavior::kStretchImplicit;
        *safe = true;
        return AxisEdge::kStart;
    }
    let columns = direction == kForColumns;
    let root_direction = root.GetWritingDirection();
    let normal =
        StyleSelfAlignmentData::new_nonlegacy(ItemPosition::kNormal, OverflowAlignment::kDefault);
    let alignment = if columns
        == IsParallelWritingMode(root_direction.GetWritingMode(), parent.GetWritingMode())
    {
        style.ResolvedJustifySelf(&normal, parent)
    } else {
        style.ResolvedAlignSelf(&normal, parent)
    };
    *auto_behavior = AutoSizeBehavior::kFitContent;
    *safe = alignment.Overflow() == OverflowAlignment::kSafe;
    let applies = if !parent.IsDisplayGridLanes() {
        true
    } else {
        parent.GridLanesTrackSizingDirection() == direction
    };
    if style.MayHaveMargin() && !out_of_flow {
        let start_auto = if columns {
            style.MarginInlineStartUsing(root).IsAuto()
        } else {
            style.MarginBlockStartUsing(root).IsAuto()
        };
        let end_auto = if columns {
            style.MarginInlineEndUsing(root).IsAuto()
        } else {
            style.MarginBlockEndUsing(root).IsAuto()
        };
        if start_auto || end_auto {
            *safe = true;
        }
        if start_auto && end_auto {
            return AxisEdge::kCenter;
        } else if start_auto {
            return AxisEdge::kEnd;
        } else if end_auto {
            return AxisEdge::kStart;
        }
    }
    match alignment.GetPosition() {
        ItemPosition::kSelfStart | ItemPosition::kSelfEnd => {
            let physical = LogicalToPhysical::new(
                style.GetWritingDirection(),
                AxisEdge::kStart,
                AxisEdge::kEnd,
                AxisEdge::kStart,
                AxisEdge::kEnd,
            );
            let logical = PhysicalToLogical::new(
                root_direction,
                physical.Top(),
                physical.Right(),
                physical.Bottom(),
                physical.Left(),
            );
            if alignment.GetPosition() == ItemPosition::kSelfStart {
                if columns {
                    logical.InlineStart()
                } else {
                    logical.BlockStart()
                }
            } else if columns {
                logical.InlineEnd()
            } else {
                logical.BlockEnd()
            }
        }
        ItemPosition::kAnchorCenter | ItemPosition::kCenter => AxisEdge::kCenter,
        ItemPosition::kFlexStart | ItemPosition::kStart => AxisEdge::kStart,
        ItemPosition::kFlexEnd | ItemPosition::kEnd => AxisEdge::kEnd,
        ItemPosition::kStretch => {
            if applies {
                *auto_behavior = AutoSizeBehavior::kStretchExplicit;
            }
            AxisEdge::kStart
        }
        ItemPosition::kBaseline => AxisEdge::kFirstBaseline,
        ItemPosition::kLastBaseline => AxisEdge::kLastBaseline,
        ItemPosition::kLeft => {
            debug_assert!(columns);
            if root_direction.IsLtr() {
                AxisEdge::kStart
            } else {
                AxisEdge::kEnd
            }
        }
        ItemPosition::kRight => {
            debug_assert!(columns);
            if root_direction.IsRtl() {
                AxisEdge::kStart
            } else {
                AxisEdge::kEnd
            }
        }
        ItemPosition::kNormal => {
            if applies {
                *auto_behavior = if replaced {
                    AutoSizeBehavior::kFitContent
                } else {
                    AutoSizeBehavior::kStretchImplicit
                };
            }
            AxisEdge::kStart
        }
        ItemPosition::kLegacy | ItemPosition::kAuto => unreachable!("unresolved alignment"),
    }
}
