//! Shared item measurements and minimum-size rules from Blink grid_layout_utils.cc.
//! The caller owns the placement and the sizing pass.
use crate::{
    items::{GridItemData, GridItems},
    track_sizing::SizingConstraint,
    tracks::GridSizingTrackCollection,
};
use font_engine::description::FontBaseline;
use foundation::{kIndefiniteSize, LayoutUnit, LengthType};
use layout_base::{
    internal::{
        block_node::BlockNode,
        constraint_space::ConstraintSpace,
        disable_layout_side_effects_scope::DisableLayoutSideEffectsScope,
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            ComputeBlockSizeForFragment, ComputeBorders, ComputePadding, FitContentMode,
            ResolveInitialMinBlockLength, ResolveMinInlineLength,
        },
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
};
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_style::style::{computed_style::ComputedStyle, grid_enums::GridTrackSizingDirection};

// cpp: layoutng_grid/grid_layout_utils.cc:144-151
pub fn GetLogicalBaseline(
    fragment: &LogicalBoxFragment,
    font: FontBaseline,
    last: bool,
) -> LayoutUnit {
    if last {
        fragment.BlockSize() - fragment.LastBaselineOrSynthesize(font)
    } else {
        fragment.FirstBaselineOrSynthesize(font)
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:266-293
pub fn LayoutGridItemForMeasure(
    item: &GridItemData,
    space: &ConstraintSpace,
    constraint: SizingConstraint,
    after_layout: bool,
) -> *const LayoutResult {
    let _disable = if !unsafe { &*item.node.GetLayoutBox() }.NeedsLayout()
        && (after_layout
            || constraint != SizingConstraint::kLayout
            || item.is_subgridded_to_parent_grid)
    {
        Some(DisableLayoutSideEffectsScope::new())
    } else {
        None
    };
    item.node
        .Layout(space, std::ptr::null(), std::ptr::null(), std::ptr::null())
}

// cpp: layoutng_grid/grid_layout_utils.cc:664-759
pub fn CalculateIntrinsicMinimumContribution(
    parallel: bool,
    special: bool,
    min_content: &mut dyn FnMut() -> LayoutUnit,
    max_content: &mut dyn FnMut() -> LayoutUnit,
    subgrid_minmax: &mut dyn FnMut() -> MinMaxSizesResult,
    space: &ConstraintSpace,
    item: *const GridItemData,
    maybe_clamp: &mut bool,
) -> LayoutUnit {
    let (node, is_subgrid) = {
        let item = unsafe { &*item };
        (item.node.clone(), item.IsSubgrid())
    };
    let style = node.Style();
    *maybe_clamp = false;
    let main = if parallel {
        style.LogicalWidth()
    } else {
        style.LogicalHeight()
    };
    let min = if parallel {
        style.LogicalMinWidth()
    } else {
        style.LogicalMinHeight()
    };
    match main.GetType() {
        LengthType::kAuto
        | LengthType::kFitContent
        | LengthType::kStretch
        | LengthType::kPercent
        | LengthType::kCalculated => {
            let bp = ComputeBorders(space, &node) + ComputePadding(space, style);
            let scroll = if parallel {
                style.IsOverflowValueScrollableInline()
            } else {
                style.IsOverflowValueScrollableBlock()
            };
            if !min.HasAuto() || scroll || special {
                if parallel {
                    let callback = std::cell::RefCell::new(subgrid_minmax);
                    let sizes = |kind| {
                        if is_subgrid {
                            (callback.borrow_mut())()
                        } else {
                            node.ComputeMinMaxSizes(
                                style.GetWritingMode(),
                                kind,
                                space,
                                MinMaxSizesFloatInput::default(),
                            )
                        }
                    };
                    return ResolveMinInlineLength(
                        space,
                        style,
                        &bp,
                        &sizes,
                        min,
                        None,
                        kIndefiniteSize,
                        FitContentMode::kNormal,
                    );
                }
                return ResolveInitialMinBlockLength(space, style, &bp, min, kIndefiniteSize);
            }
            *maybe_clamp = true;
            min_content()
        }
        LengthType::kMinContent | LengthType::kMaxContent | LengthType::kFixed => {
            if main.IsMaxContent() {
                max_content()
            } else {
                min_content()
            }
        }
        LengthType::kMinIntrinsic
        | LengthType::kFlex
        | LengthType::kNone
        | LengthType::kContent
        | LengthType::kOverlapJoin => unreachable!("invalid grid contribution length"),
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:761-774
pub fn ClampIntrinsicMinSize(content: LayoutUnit, min: LayoutUnit, max: LayoutUnit) -> LayoutUnit {
    assert_ne!(max, kIndefiniteSize);
    debug_assert!(content >= min);
    content.min(max.max(min))
}

// cpp: layoutng_grid/grid_layout_utils.cc:994-1023
pub fn NeedsAdditionalLayoutPass(
    style: &ComputedStyle,
    space: &ConstraintSpace,
    node: &BlockNode,
    bp: &BoxStrut,
    tracks: &GridSizingTrackCollection,
    inline: LayoutUnit,
) -> bool {
    let mut needed = style.RowGap().as_ref().is_some_and(|gap| gap.HasPercent())
        || tracks.base.IsDependentOnAvailableSize();
    if space.IsInitialBlockSizeIndefinite() {
        needed |=
            ComputeBlockSizeForFragment(space, node, bp, kIndefiniteSize, inline, kIndefiniteSize)
                != kIndefiniteSize;
    }
    needed
}
// cpp: layoutng_grid/grid_layout_utils.cc:1025-1037
pub fn GetSynthesizedLogicalBaseline(
    item: &GridItemData,
    size: LayoutUnit,
    direction: GridTrackSizingDirection,
) -> LayoutUnit {
    let baseline = LogicalBoxFragment::SynthesizedBaseline(
        item.parent_grid_font_baseline,
        item.BaselineWritingDirection(direction).IsFlippedLines(),
        size,
    );
    if item.IsLastBaselineSpecified(direction) {
        size - baseline
    } else {
        baseline
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:943-950
pub fn HasBlockSizeDependentGridItem(items: &GridItems) -> bool {
    let range = items.IncludeSubgriddedItemsConst();
    let mut it = range.begin();
    let end = range.end();
    while it.NotEqual(&end) {
        if unsafe { &*it.Get() }.is_sizing_dependent_on_block_size {
            return true;
        }
        it.Advance();
    }
    false
}
