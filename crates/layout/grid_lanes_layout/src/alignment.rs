//! Stacking-axis alignment after normal and dense placement.
//! Blink core/layout/grid_lanes/grid_lanes_node.cc:168-220,
//! grid_lanes_layout_algorithm.cc:448-506,730-825,1014-1209.
use crate::{algorithm::Base, placement::RunningPositions, space::ChildSpace};
use foundation::{kIndefiniteSize, LayoutUnit, To};
use grid_tracks::{
    items::{AlignmentOffset, AxisEdge, GridItems},
    lanes::LaneTracks,
};
use layout_base::{
    internal::constraint_space::LayoutResultCacheSlot, logical_fragment::LogicalFragment,
    logical_fragment_link::LogicalFragmentLink, physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{box_strut::BoxStrut, logical_offset::LogicalOffset};
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::{
        ContentDistributionType, ContentPosition, ItemPosition, OverflowAlignment,
    },
    computed_style_initial_values::ComputedStyleInitialValues,
    grid_enums::GridTrackSizingDirection::{kForColumns, kForRows},
    style_content_alignment_data::StyleContentAlignmentData,
    style_self_alignment_data::StyleSelfAlignmentData,
};

pub(super) fn ContainerHasAlignment(style: &ComputedStyle, columns: bool) -> bool {
    let alignment = if columns {
        style.AlignItems()
    } else {
        style.JustifyItems()
    };
    !matches!(
        alignment.GetPosition(),
        ItemPosition::kNormal | ItemPosition::kLegacy
    )
}

pub(super) fn ItemHasAlignment(style: &ComputedStyle, columns: bool) -> bool {
    let alignment = if columns {
        style.AlignSelf()
    } else {
        style.JustifySelf()
    };
    !matches!(
        alignment.GetPosition(),
        ItemPosition::kNormal | ItemPosition::kAuto
    )
}

// The whole stack is a single alignment subject. Distributed alignment
// therefore uses its single-subject fallback.
fn ContentOffset(
    alignment: &StyleContentAlignmentData,
    mut free: LayoutUnit,
    baseline: LayoutUnit,
    reverse: bool,
) -> LayoutUnit {
    use ContentPosition::*;
    if alignment.Overflow() == OverflowAlignment::kSafe {
        free = free.ClampNegativeToZero();
    }
    let offset = match alignment.Distribution() {
        ContentDistributionType::kSpaceAround | ContentDistributionType::kSpaceEvenly => free / 2,
        _ => match alignment.GetPosition() {
            kLeft | kStart | kFlexStart | kNormal => LayoutUnit::new(),
            kCenter => free / 2,
            kRight | kEnd | kFlexEnd => free,
            kBaseline | kLastBaseline => baseline,
        },
    };
    if reverse {
        offset - free
    } else {
        offset
    }
}

// Lines 441-446,1442-1486. Rows and definite columns can be reflected
// during placement. Auto-height columns need the final stacking extent.
pub(super) struct StackingAxis {
    columns: bool,
    reverse: bool,
    available: LayoutUnit,
    origin: LayoutUnit,
}

impl StackingAxis {
    pub fn new(base: &Base, tracks: &LaneTracks) -> Self {
        let columns = tracks.Direction() == kForColumns;
        let size = base.ChildAvailableSize();
        let edges = base.BorderScrollbarPadding();
        Self {
            columns,
            reverse: base.Style().IsReverseGridLanesFillDirection(),
            available: if columns {
                size.block_size
            } else {
                size.inline_size
            },
            origin: if columns {
                edges.block_start
            } else {
                edges.inline_start
            },
        }
    }

    pub fn Extent(&self, content: LayoutUnit) -> LayoutUnit {
        if self.columns && self.available == kIndefiniteSize {
            content
        } else {
            self.available
        }
    }

    pub fn DefersReversal(&self) -> bool {
        self.reverse && self.columns && self.available == kIndefiniteSize
    }

    pub fn Offset(
        &self,
        grid: LayoutUnit,
        start: LayoutUnit,
        outer: LayoutUnit,
        margins: &BoxStrut,
    ) -> LogicalOffset {
        let stack = self.origin
            + if self.reverse && !self.DefersReversal() {
                self.available - start - outer
            } else {
                start
            };
        if self.columns {
            LogicalOffset::new(grid, stack + margins.block_start)
        } else {
            LogicalOffset::new(stack + margins.inline_start, grid)
        }
    }

    // Blink length_utils.cc:1984-2002, logical_fragment_link.cc:12-35.
    // Reflect a border-box offset in content coordinates, retaining margins
    // on their original physical sides.
    pub fn Reverse(
        &self,
        offset: &mut LogicalOffset,
        size: LayoutUnit,
        margins: &BoxStrut,
        extent: LayoutUnit,
    ) {
        debug_assert!(self.DefersReversal());
        let start = offset.block_offset - self.origin;
        offset.block_offset =
            extent - start - size + self.origin + (margins.block_start - margins.block_end);
    }

    pub fn Align(
        &self,
        base: &mut Base,
        positions: &RunningPositions,
        items: &GridItems,
        tracks: &LaneTracks,
        extent: LayoutUnit,
        mut offsets: Option<&mut [LogicalOffset]>,
    ) -> Option<LayoutUnit> {
        let columns = self.columns;
        let reverse = self.reverse;
        let content = if columns {
            base.Style().AlignContent()
        } else {
            base.Style().JustifyContent()
        };
        // An explicit zero translation still bounds rules to the aligned stack.
        let translation =
            (*content != ComputedStyleInitialValues::InitialAlignContent()).then(|| {
                ContentOffset(
                    content,
                    extent - positions.Size(),
                    base.container_builder_.FirstBaseline().unwrap_or_default(),
                    reverse,
                )
            });
        // Lines 751-818. Only the common translation moves baselines. Reversal
        // acts on the builder's child links, including relative positioning.
        if translation.is_some() || self.DefersReversal() {
            let delta = translation.unwrap_or_default();
            if let Some(offsets) = offsets.as_deref_mut() {
                let delta = if self.DefersReversal() {
                    delta + extent
                } else {
                    delta
                };
                for offset in offsets {
                    if columns {
                        offset.block_offset += delta;
                    } else {
                        offset.inline_offset += delta;
                    }
                }
            } else if self.DefersReversal() {
                let builder = &mut base.container_builder_;
                let direction = builder.GetWritingDirection();
                builder.MoveChildrenInDirection(
                    delta,
                    true,
                    Some(&mut |child: &mut LogicalFragmentLink| {
                        let physical = unsafe { &*To::<PhysicalBoxFragment>(child.get()) };
                        let margins = physical.Margins().ConvertToLogical(direction);
                        let size = LogicalFragment::new(direction, physical).BlockSize();
                        self.Reverse(&mut child.offset, size, &margins, extent);
                    }),
                );
            } else {
                base.container_builder_
                    .MoveChildrenInDirection(delta, columns, None);
            }
        }
        if !items.HasStackingAxisAlignment() {
            return translation;
        }
        let normal = StyleSelfAlignmentData::new_nonlegacy(
            ItemPosition::kNormal,
            OverflowAlignment::kDefault,
        );
        let stack_axis = if columns { kForRows } else { kForColumns };
        for (index, free) in positions.AlignmentCandidates(items, tracks, extent) {
            let item = items.AtConst(index);
            let index = index as usize;
            let style = item.node.Style();
            let alignment = if columns {
                style.ResolvedAlignSelf(&normal, base.Style())
            } else {
                style.ResolvedJustifySelf(&normal, base.Style())
            };
            let mut offset = match &offsets {
                Some(offsets) => offsets[index],
                None => base.container_builder_.Children()[index].offset,
            };
            let stack = if columns {
                &mut offset.block_offset
            } else {
                &mut offset.inline_offset
            };
            if alignment.GetPosition() == ItemPosition::kStretch {
                // Lines 1070-1077. Collection has no builder child to replace.
                if offsets.is_some() {
                    continue;
                }
                let child = &base.container_builder_.Children()[index];
                let automatic = if columns {
                    style.LogicalHeight()
                } else {
                    style.LogicalWidth()
                };
                if !automatic.IsAuto() {
                    continue;
                }
                // Use the measured grid-axis extent. Stretching the stack
                // neither changes the span nor triggers a new placement pass.
                let mut size =
                    LogicalFragment::new(base.GetConstraintSpace().GetWritingDirection(), child)
                        .Size();
                if columns {
                    size.block_size += free;
                } else {
                    size.inline_size += free;
                }
                let space = ChildSpace::Tracks(tracks).Build(
                    base,
                    item,
                    size,
                    LayoutResultCacheSlot::kLayout,
                    size,
                );
                let result = unsafe {
                    &*item
                        .node
                        .Layout(&space, std::ptr::null(), std::ptr::null(), std::ptr::null())
                };
                if reverse {
                    *stack -= free;
                }
                base.container_builder_
                    .ReplaceChild(index, result.GetPhysicalFragment(), offset);
                continue;
            }
            let edge = match (reverse, item.Alignment(stack_axis)) {
                (true, AxisEdge::kStart) => AxisEdge::kEnd,
                (true, AxisEdge::kEnd) => AxisEdge::kStart,
                (_, edge) => edge,
            };
            let zero = LayoutUnit::new();
            let delta = AlignmentOffset(free, zero, zero, zero, zero, edge, false);
            if delta != zero {
                *stack += if reverse { -delta } else { delta };
                if let Some(offsets) = offsets.as_deref_mut() {
                    offsets[index] = offset;
                } else {
                    base.container_builder_.SetChildOffset(index, offset);
                }
            }
        }
        translation
    }
}
