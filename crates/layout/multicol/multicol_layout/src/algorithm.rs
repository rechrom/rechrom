// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in ../../../third_party/LICENSE.chromium.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/column_layout_algorithm.{cc,h}.
use crate::gaps::ColumnGapAccumulator;
use crate::geometry::ColumnGeometry;
use crate::parts::{MulticolPart, MulticolPartWalker};
use crate::token::MulticolBreakTokenData;
use foundation::{
    kIndefiniteSize, HeapVector, LayoutUnit, MakeGarbageCollected, Member, To, Traceable,
    UnsupportedLayout, Visitor,
};
use foundation::{IsParallelWritingMode, Length, MarginStrut};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        break_appeal::{kBreakAppealPerfect, BreakAppeal},
        column_spanner_path::ColumnSpannerPath,
        constraint_space::{AutoSizeBehavior, ConstraintSpace, FragmentationType},
        constraint_space_builder::ConstraintSpaceBuilder,
        constraint_space_builder_style::MinMaxConstraintSpaceBuilder,
        fragmentation_utils::{
            AdjustMarginsForFragmentation, BlockSizeForFragmentation, BreakStatus,
            ClampedToValidFragmentainerCapacity, CreateConstraintSpaceForFragmentainer,
            CreateConstraintSpaceForFragmentainerDefault, EnterEarlyBreakInChild,
            FinishFragmentation, InvolvedInBlockFragmentationForBuilder, IsBreakInside,
            IsEarlyBreakTarget, SetupSpaceBuilderForFragmentationFromBuilder,
            UpdateMinimalSpaceShortage,
        },
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams, RelayoutAlgorithm},
        layout_algorithm_set::{BlockAlgorithm, BlockLayoutParams, BlockMeasureParams},
        layout_alignment_utils::AlignBlockContent,
        layout_input_node::MinMaxSizesFloatInput,
        layout_object_factory_set::{ColumnBalancing, OutsideMarkerPlacement},
        unpositioned_list_marker::UnpositionedListMarker,
        length_utils::{
            CalculateInitialFragmentGeometry, ClampIntrinsicBlockSize, ComputeBlockSizeForFragment,
            ComputeMarginsForInlineSize, ComputeMinAndMaxContentContribution,
            ResolveColumnGapForMulticol, ResolveInitialMaxBlockLength,
            ResolveInitialMinBlockLength, ResolveInlineAutoMargins, ResolveMainBlockLength,
            ShrinkLogicalSize,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
        oof_positioned_node::FragmentedOofData,
        space_utils::{
            SetOrthogonalFallbackInlineSizeIfNeeded, SetTextBoxTrimOnChildSpaceBuilder,
            SetTextBoxTrimOnChildSpaceBuilderWithKnownContent,
            ShouldBlockContainerChildStretchAutoInlineSize,
        },
    },
    layout_engine::FragmentainerPass,
    layout_result::{EStatus, LayoutResult},
    logical_box_fragment::LogicalBoxFragment,
    logical_fragment::LogicalFragment,
    logical_fragment_link::LogicalFragmentLink,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    layout_unit_diffuser::LayoutUnitDiffuser,
    logical_offset::LogicalOffset,
    logical_size::{LogicalSize, ToLogicalSize},
};
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::EMarginTrim};
use std::ops::{Deref, DerefMut};
use style_values::{EBreakBetween, EColumnFill};

fn unsupported(reason: &'static str) -> ! {
    std::panic::panic_any(UnsupportedLayout::new(reason))
}

// column_layout_algorithm.cc:499-519. Positioned descendants can require
// columns beyond the last in-flow child. Use the previous column's actual
// size for both the available space and percentage resolution.
pub(super) fn CreateEmptyColumn(
    container: &BoxFragmentBuilder,
    previous: &PhysicalBoxFragment,
    layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const LayoutResult,
) -> *const PhysicalBoxFragment {
    debug_assert!(previous.IsColumnBox());
    let parent = container.GetConstraintSpace();
    let size = ToLogicalSize(previous.Size(), parent.GetWritingMode());
    let space = CreateConstraintSpaceForFragmentainerDefault(
        parent,
        FragmentationType::kFragmentColumn,
        size,
        size,
        false,
        BreakAppeal::kBreakAppealLastResort,
    );
    let node = container.Node();
    let token = previous.GetBreakToken();
    let geometry = CalculateInitialFragmentGeometry(&space, &node, token, false);
    let params = LayoutAlgorithmParams::new(node, &geometry, &space);
    let mut flow = FragmentainerPass::Positioned(token, layout);
    flow.Layout(params).1
}

// column_layout_algorithm.cc:550-563,1234-1249,1433-1443. Adjacent
// parts share their margin strut and position within this fragment.
struct ColumnFlow {
    offset: LayoutUnit,
    margins: MarginStrut,
    processed_child: bool,
}

// A line can be empty before a leading spanner. Its fragment still
// carries the path and token needed to start the next part.
struct ColumnLine {
    height: Option<LayoutUnit>,
    spanner: Option<BlockNode>,
    continuation: *const BlockBreakToken,
}

// column_layout_algorithm.cc:798-912,1531-1546. Retries share the
// incoming token and outer capacity. Only this line owns its discovered
// spanner path and tallest unbreakable content.
struct LineConstraints<'a> {
    geometry: &'a ColumnGeometry,
    start: *const BlockBreakToken,
    offset: LayoutUnit,
    available: Option<LayoutUnit>,
    path: *const ColumnSpannerPath,
    tallest_unbreakable: LayoutUnit,
}

pub(super) struct ColumnLayoutAlgorithm<'a> {
    content: &'a BlockAlgorithm,
    gaps: Option<ColumnGapAccumulator>,
    base: LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>,
}
impl Deref for ColumnLayoutAlgorithm<'_> {
    type Target = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}
impl DerefMut for ColumnLayoutAlgorithm<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base
    }
}
impl RelayoutAlgorithm<BlockNode> for ColumnLayoutAlgorithm<'_> {
    fn new_for_relayout(&self, params: &LayoutAlgorithmParams) -> Self {
        // The content engine belongs to the parent. Gap geometry belongs to one attempt.
        Self::new(params, self.content)
    }

    fn layout_for_relayout(&mut self) -> *const LayoutResult {
        self.Layout()
    }
}

impl<'a> ColumnLayoutAlgorithm<'a> {
    pub fn new(params: &LayoutAlgorithmParams, content: &'a BlockAlgorithm) -> Self {
        let mut base = LayoutAlgorithm::from_params(params);
        // Blink column_layout_algorithm.cc:254-259. The list item owns
        // the marker across all its anonymous columns.
        if let Some(marker) = UnpositionedListMarker::ForListItem(
            &params.node,
            unsafe { params.break_token.as_ref() },
        ) {
            base.container_builder_.SetUnpositionedListMarker(&marker);
        }
        base.container_builder_.SetInitialTextBoxTrim();
        Self {
            content,
            gaps: None,
            base,
        }
    }

    fn CheckSupported(&self) {
        if self.Style().CanGeneratePseudoElement(
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdColumn,
        ) || self.Style().HasScrollMarkerGroupBefore()
            || self.Style().HasScrollMarkerGroupAfter()
        {
            unsupported("multicol: column pseudo-elements and scroll markers are not translated");
        }
        if self.GetConstraintSpace().IsTableCell() {
            unsupported("multicol: table-cell finalization is not translated");
        }
    }

    // column_layout_algorithm.cc:265-429.
    pub fn Layout(&mut self) -> *const LayoutResult {
        self.CheckSupported();
        let border_box = *self.container_builder_.InitialBorderBoxSize();
        let geometry = ColumnGeometry::new(
            self.Style(),
            *self.ChildAvailableSize(),
            ShrinkLogicalSize(border_box, self.BorderScrollbarPadding()).block_size,
            self.BorderScrollbarPadding().block_start,
            self.GetConstraintSpace()
                .HasKnownFragmentainerBlockSize()
                .then(|| self.FragmentainerSpaceLeftForChildren()),
            unsafe { self.GetBreakToken().as_ref() },
        );
        // column_layout_algorithm.cc:275-293. Only decorated containers
        // need the accumulator, and every relayout gets a fresh one.
        if self.Style().HasGapRule() {
            self.gaps = Some(ColumnGapAccumulator::new(&geometry, self.Style()));
        }
        self.container_builder_.SetIsBlockFragmentationContextRoot();
        let mut flow = ColumnFlow {
            offset: self.BorderScrollbarPadding().block_start,
            margins: MarginStrut::default(),
            processed_child: false,
        };
        if self.LayoutChildren(&geometry, &mut flow) == BreakStatus::kNeedsEarlierBreak {
            // column_layout_algorithm.cc:335-342.
            return self.RelayoutAndBreakEarlier(self.container_builder_.GetEarlyBreak(), None);
        }
        let end = geometry.EndOffset(flow.offset);
        let unconstrained = end + self.BorderScrollbarPadding().block_end;
        let mut intrinsic = ClampIntrinsicBlockSize(
            self.GetConstraintSpace(),
            self.Node(),
            self.GetBreakToken(),
            self.BorderScrollbarPadding(),
            unconstrained,
            None,
        );
        let block_size = ComputeBlockSizeForFragment(
            self.GetConstraintSpace(),
            self.Node(),
            self.BorderPadding(),
            geometry.consumed + intrinsic,
            border_box.inline_size,
            kIndefiniteSize,
        );
        self.container_builder_
            .SetFragmentsTotalBlockSize(block_size);
        self.container_builder_.SetIntrinsicBlockSize(intrinsic);
        self.PositionAnyUnclaimedListMarker(&mut intrinsic);
        // column_layout_algorithm.cc:388-405. The outermost context
        // places positioned descendants after all fragments are known.
        if InvolvedInBlockFragmentationForBuilder(&self.container_builder_) {
            FinishFragmentation(&mut self.container_builder_);
            if self
                .container_builder_
                .HasOutOfFlowFragmentainerDescendants()
            {
                let node = self.Node().clone();
                self.container_builder_
                    .AddMulticolWithPendingOOFsDefault(&node);
            }
        } else {
            #[cfg(debug_assertions)]
            self.container_builder_.CheckNoBlockFragmentation();
        }
        let style = self.Style() as *const ComputedStyle;
        AlignBlockContent(
            unsafe { &*style },
            self.GetBreakToken(),
            unconstrained,
            &mut self.container_builder_,
        );
        self.container_builder_.HandleOofsAndSpecialDescendants();
        // column_layout_algorithm.cc:420-427. Publish the logical gaps
        // with the finished fragment. Paint resolves rules from live style.
        if let Some(gaps) = self.gaps.take() {
            if let Some(data) = gaps.BuildGapGeometry(
                &self.container_builder_,
                geometry.percentage_size.inline_size,
            ) {
                self.container_builder_
                    .SetGapGeometry(MakeGarbageCollected(data));
            }
        }
        self.container_builder_.ToBoxFragment()
    }

    // column_layout_algorithm.cc:550-704. Always enter the column
    // algorithm first, even when a leading spanner splits off an empty
    // column. The column result supplies the token after the spanners.
    fn LayoutChildren(&mut self, geometry: &ColumnGeometry, flow: &mut ColumnFlow) -> BreakStatus {
        let trim = self.Style().MarginTrim();
        flow.margins.trim_leading_margins =
            trim & EMarginTrim::kMarginTrimBlockStart.value() as u32 != 0;
        let mut parts = MulticolPartWalker::new(self.Node().clone(), unsafe {
            self.GetBreakToken().as_ref()
        });
        while let Some(part) = parts.next() {
            match part {
                MulticolPart::Columns(token) => {
                    let Some(line) = self.LayoutFragmentationContext(geometry, flow, token) else {
                        MulticolPart::Columns(token).Defer(&mut self.container_builder_);
                        break;
                    };
                    if let Some(spanner) = line.spanner {
                        if self.Node().FirstChild().GetLayoutBox() != spanner.GetLayoutBox() {
                            self.container_builder_.ClearShouldTextBoxTrimNodeStart();
                            flow.margins.trim_leading_margins = false;
                        }
                        parts.MoveToSpanner(spanner, line.continuation);
                        continue;
                    }
                    if !line.continuation.is_null() {
                        MulticolPart::Columns(line.continuation)
                            .Defer(&mut self.container_builder_);
                    }
                    break;
                }
                MulticolPart::Spanner(spanner, token) => {
                    if unsafe { self.early_break_.as_ref() }.is_some_and(|early| {
                        IsEarlyBreakTarget(early, &self.container_builder_, &spanner.base)
                    }) {
                        MulticolPart::Spanner(spanner, token).Defer(&mut self.container_builder_);
                        break;
                    }
                    self.container_builder_.HandleColumnFragmentation(None);
                    parts.UpdateNextColumnBreakToken(&self.container_builder_);
                    let status = self.LayoutSpanner(geometry, flow, &spanner, token);
                    self.container_builder_.ClearShouldTextBoxTrimNodeStart();
                    if status == BreakStatus::kNeedsEarlierBreak {
                        return status;
                    }
                    if status == BreakStatus::kBrokeBefore
                        || self.container_builder_.HasInflowChildBreakInside()
                    {
                        break;
                    }
                }
            }
        }
        // A break before or inside the last spanner has already produced
        // its token. Append only the parts we have not visited yet.
        for part in parts {
            part.Defer(&mut self.container_builder_);
        }
        if self.container_builder_.HasInflowChildBreakInside() {
            flow.offset = flow.offset.max(self.FragmentainerSpaceLeftForChildren());
        } else {
            self.container_builder_.SetHasSeenAllChildren();
            if trim & EMarginTrim::kMarginTrimBlockEnd.value() as u32 == 0 {
                flow.offset += flow.margins.Sum();
            }
        }
        BreakStatus::kContinue
    }

    // column_layout_algorithm.cc:709-777. The last accepted line owns
    // the continuation if a subsequent row cannot fit in this fragment.
    fn LayoutFragmentationContext(
        &mut self,
        geometry: &ColumnGeometry,
        flow: &mut ColumnFlow,
        mut next_column: *const BlockBreakToken,
    ) -> Option<ColumnLine> {
        let mut previous = None;
        loop {
            let wrapped = previous.is_some();
            // column_layout_algorithm.cc:723-733. The next column run
            // closes any preceding group of spanners before row wrapping.
            let offset = flow.offset + flow.margins.Sum();
            if !wrapped {
                if let Some(gaps) = &mut self.gaps {
                    gaps.AddEndSpannerMainGapIfNeeded(offset);
                }
            }
            let line_offset = geometry.LineOffset(offset, wrapped);
            if wrapped && !geometry.FitsNextRow(line_offset) {
                return previous;
            }
            let Some(line) = self.LayoutLine(
                geometry,
                next_column,
                line_offset,
                LayoutUnit::default(),
                wrapped,
            ) else {
                return previous;
            };
            if geometry.wrap && !wrapped {
                if let Some(progress) = geometry.SplitRowProgress(line_offset) {
                    self.container_builder_.SetBreakTokenData(
                        MakeGarbageCollected(MulticolBreakTokenData::new(progress)).cast(),
                    );
                }
            }
            if let Some(height) = line.height {
                flow.processed_child = true;
                flow.offset = line_offset + height;
                flow.margins = MarginStrut::default();
                self.container_builder_
                    .SetPreviousBreakAfter(EBreakBetween::kAuto);
            }
            next_column = line.continuation;
            if next_column.is_null() || !geometry.wrap || line.spanner.is_some() {
                return Some(line);
            }
            previous = Some(line);
        }
    }

    // column_layout_algorithm.cc:1333-1445. A spanner has its own node,
    // break token and outer constraint space, independent of the columns.
    fn LayoutSpanner(
        &mut self,
        geometry: &ColumnGeometry,
        flow: &mut ColumnFlow,
        spanner: &BlockNode,
        token: *const BlockBreakToken,
    ) -> BreakStatus {
        let direction = self.GetConstraintSpace().GetWritingDirection();
        let available = self.ChildAvailableSize().inline_size;
        let mut margins = ComputeMarginsForInlineSize(spanner.Style(), available, direction);
        AdjustMarginsForFragmentation(token, &mut margins);
        flow.margins.Append(&margins.block_start, false);
        let early = unsafe { self.early_break_.as_ref() }.map_or(std::ptr::null(), |early| {
            EnterEarlyBreakInChild(spanner, early)
        });
        let layout = |this: &Self, offset| {
            let space = this.CreateConstraintSpaceForSpanner(spanner, offset);
            let result = spanner.Layout(&space, token, early, std::ptr::null());
            unsafe { result.as_ref() }.expect("spanner must return a layout result")
        };
        let mut block_offset = flow.offset + flow.margins.Sum();
        let mut result = layout(self, block_offset);
        if geometry.wrap && result.Status() == EStatus::kSuccess {
            let logical = LogicalFragment::new(direction, result.GetPhysicalFragment());
            let start =
                geometry.SpannerOffset(flow.offset, flow.margins.Sum(), logical.BlockSize());
            if start != block_offset {
                block_offset = start;
                flow.offset = start - flow.margins.Sum();
                // column_layout_algorithm.cc:1372-1380.
                if let Some(gaps) = &mut self.gaps {
                    gaps.AddMainGap(flow.offset - geometry.row_gap);
                }
                if !geometry.FitsNextRow(flow.offset) {
                    self.container_builder_.AddBreakBeforeChild(
                        spanner.base.clone(),
                        Some(kBreakAppealPerfect),
                        false,
                        LogicalOffset::default(),
                    );
                    return BreakStatus::kBrokeBefore;
                }
                // The offset changes the outer space available to the child.
                if self.GetConstraintSpace().HasBlockFragmentation() {
                    result = layout(self, block_offset);
                }
            }
        }
        if self.GetConstraintSpace().HasBlockFragmentation() && self.early_break_.is_null() {
            let offset = self.FragmentainerOffsetForChildren() + block_offset;
            let status = self.BreakBeforeChildIfNeeded(
                spanner.base.clone(),
                result,
                offset,
                flow.processed_child,
            );
            if status != BreakStatus::kContinue {
                return status;
            }
        }
        assert_eq!(result.Status(), EStatus::kSuccess);
        let fragment =
            unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
        let logical = LogicalFragment::new(direction, fragment);
        ResolveInlineAutoMargins(
            spanner.Style(),
            self.Style(),
            available,
            logical.InlineSize(),
            &mut margins,
        );
        let position = LogicalOffset {
            inline_offset: self.BorderScrollbarPadding().inline_start + margins.inline_start,
            block_offset,
        };
        self.container_builder_
            .AddResult(result, position, None, None, std::ptr::null());
        self.PropagateBaselineFromChild(fragment, block_offset);
        self.AttemptToPositionListMarker(fragment, block_offset);
        flow.margins = MarginStrut::default();
        flow.margins.Append(&margins.block_end, false);
        // column_layout_algorithm.cc:1435-1443.
        if let Some(gaps) = &mut self.gaps {
            gaps.AddStartSpannerMainGapIfNeeded(flow.offset);
        }
        flow.offset = block_offset + logical.BlockSize();
        flow.processed_child = true;
        BreakStatus::kContinue
    }

    // column_layout_algorithm.cc:1864-1894.
    fn CreateConstraintSpaceForSpanner(
        &self,
        spanner: &BlockNode,
        offset: LayoutUnit,
    ) -> ConstraintSpace {
        let parent = self.GetConstraintSpace();
        let direction = spanner.Style().GetWritingDirection();
        let mut builder = ConstraintSpaceBuilder::new(parent, direction, true);
        if !IsParallelWritingMode(parent.GetWritingMode(), direction.GetWritingMode()) {
            SetOrthogonalFallbackInlineSizeIfNeeded(
                self.Style(),
                spanner.base.clone(),
                &mut builder,
            );
        } else if ShouldBlockContainerChildStretchAutoInlineSize(spanner) {
            builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
        }
        builder.SetAvailableSize(*self.ChildAvailableSize());
        builder.SetPercentageResolutionSize(*self.ChildAvailableSize());
        builder.SetBaselineAlgorithmType(parent.GetBaselineAlgorithmType());
        if self.container_builder_.ShouldTextBoxTrim() {
            SetTextBoxTrimOnChildSpaceBuilderWithKnownContent(
                &self.container_builder_,
                spanner.NextSibling().is_non_null(),
                &mut builder,
            );
        }
        if parent.HasBlockFragmentation() {
            SetupSpaceBuilderForFragmentationFromBuilder(
                &self.container_builder_,
                &spanner.base,
                offset,
                &mut builder,
            );
        }
        builder.ToConstraintSpace()
    }

    // column_layout_algorithm.cc:522-548. A descendant can span only in
    // this formatting context. Its width participates once, after the
    // ordinary column widths and gaps have been combined.
    fn ComputeSpannersMinMaxSizes(&self, parent: &BlockNode) -> MinMaxSizes {
        let mut sizes = MinMaxSizes::default();
        let mut child = parent.FirstChild();
        while child.is_non_null() {
            if child.IsBlock() {
                let node = BlockNode::from(child.clone());
                if node.IsColumnSpanAll() {
                    let mut builder = MinMaxConstraintSpaceBuilder::new(
                        self.GetConstraintSpace(),
                        self.Style(),
                        &child,
                        true,
                    );
                    builder.SetAvailableBlockSize(self.ChildAvailableSize().block_size);
                    let size = ComputeMinAndMaxContentContribution(
                        self.Style(),
                        &node,
                        &builder.ToConstraintSpace(),
                        MinMaxSizesFloatInput::default(),
                    );
                    sizes.Encompass(&size.sizes);
                } else if !node.CreatesNewFormattingContext() {
                    sizes.Encompass(&self.ComputeSpannersMinMaxSizes(&node));
                }
            }
            child = child.NextSibling();
        }
        sizes
    }

    // column_layout_algorithm.cc:798-1331. Retries always start at the
    // incoming token, even after a later column discovered a spanner.
    fn LayoutLine(
        &mut self,
        geometry: &ColumnGeometry,
        start: *const BlockBreakToken,
        line_offset: LayoutUnit,
        minimum: LayoutUnit,
        wrapped: bool,
    ) -> Option<ColumnLine> {
        // column_layout_algorithm.cc:820-903. An unconstrained outer
        // balancing pass needs the balanced size of auto-filled columns.
        let space = self.GetConstraintSpace();
        let mut balance = self.Style().GetColumnFill() == EColumnFill::kBalance
            || space.IsInitialColumnBalancingPass();
        let mut size = geometry.InitialColumnSize(line_offset);
        let available = geometry
            .outer_space
            .map(|space| (space - line_offset).max(minimum));
        let overflow_inline = geometry.AllowsInlineOverflow(size.block_size, available);
        let can_push = !IsBreakInside(self.GetBreakToken())
            && available.is_some()
            && !overflow_inline
            && (line_offset != LayoutUnit::default() || !space.IsAtFragmentainerStart());
        let mut line = LineConstraints {
            geometry,
            start,
            offset: line_offset,
            available,
            path: std::ptr::null(),
            tallest_unbreakable: LayoutUnit::default(),
        };
        let mut shrink = false;
        if balance || (size.block_size == kIndefiniteSize && available.is_none()) {
            size.block_size = self.ResolveColumnAutoBlockSize(&mut line, size, balance);
        } else if let Some(limit) = available {
            shrink = size.block_size == kIndefiniteSize;
            if shrink || size.block_size > limit {
                size.block_size = limit;
            }
        }
        let (columns, contribution, appeal) = loop {
            let mut contribution;
            let mut min_appeal = None;
            let mut columns = HeapVector::<ResultWithOffset>::default();
            // A balancing retry discards every provisional column in the line.
            let mut flow = FragmentainerPass::new(self.content, line.start);
            let mut found_spanner = false;
            let mut has_fragmented_oofs = false;
            let mut violating_break = false;
            let mut forced_break_count = 0;
            let mut shortage = kIndefiniteSize;
            let mut inline_offset = self.BorderScrollbarPadding().inline_start;
            let mut diffuser =
                LayoutUnitDiffuser::new(geometry.inline_stride, geometry.count as u32);
            let has_more = loop {
                let space = CreateConstraintSpaceForFragmentainer(
                    self.GetConstraintSpace(),
                    FragmentationType::kFragmentColumn,
                    size,
                    geometry.percentage_size,
                    balance,
                    min_appeal.unwrap_or(BreakAppeal::kBreakAppealLastResort),
                    &self.container_builder_,
                );
                let fragment_geometry = CalculateInitialFragmentGeometry(
                    &space,
                    self.Node(),
                    self.GetBreakToken(),
                    false,
                );
                let mut params =
                    LayoutAlgorithmParams::new(self.Node().clone(), &fragment_geometry, &space);
                params.column_spanner_path = line.path;
                let (result_ref, column) = flow.Layout(params);
                // column_layout_algorithm.cc:948-970. Keep the full
                // anonymous column for positioning. Only the container's
                // contribution shrinks if the line ends after one column.
                contribution = if shrink && columns.is_empty() {
                    size.block_size.min(result_ref.BlockSizeForFragmentation())
                } else {
                    size.block_size
                };
                if balance && !has_fragmented_oofs {
                    has_fragmented_oofs =
                        FragmentedOofData::HasOutOfFlowPositionedFragmentainerDescendants(column);
                }
                columns.push(ResultWithOffset {
                    result: Member::from_ptr(result_ref as *const LayoutResult as *mut _),
                    offset: LogicalOffset {
                        inline_offset,
                        block_offset: line_offset,
                    },
                });
                UpdateMinimalSpaceShortage(result_ref.MinimalSpaceShortage(), &mut shortage);
                if !result_ref.GetColumnSpannerPath().is_null() {
                    found_spanner = true;
                    break false;
                }
                violating_break |= result_ref.GetBreakAppeal() != kBreakAppealPerfect;
                inline_offset += diffuser.Next();
                if columns.len() % geometry.count as usize == 0 {
                    diffuser =
                        LayoutUnitDiffuser::new(geometry.inline_stride, geometry.count as u32);
                }
                if result_ref.HasForcedBreak() {
                    forced_break_count += 1;
                }
                // column_layout_algorithm.cc:1007-1066. Preserve this
                // token for either the next row or the next outer fragment.
                if !overflow_inline
                    && columns.len() >= geometry.count as usize
                    && !column.GetBreakToken().is_null()
                {
                    break true;
                }
                if can_push {
                    min_appeal = Some(
                        min_appeal
                            .unwrap_or(kBreakAppealPerfect)
                            .min(result_ref.GetBreakAppeal()),
                    );
                    let overflow = LogicalBoxFragment::new(
                        self.GetConstraintSpace().GetWritingDirection(),
                        column,
                    )
                    .BlockEndScrollableOverflow();
                    if line_offset + overflow > self.FragmentainerSpaceLeftForChildren() {
                        self.PropagateShortage(shortage);
                        if minimum == LayoutUnit::default() && overflow > size.block_size {
                            return self.LayoutLine(
                                geometry,
                                start,
                                line_offset,
                                overflow,
                                wrapped,
                            );
                        }
                    }
                }
                if !flow.Advance() {
                    break false;
                }
            };
            if !balance && found_spanner {
                // Even column-fill:auto balances the line before a spanner.
                balance = true;
                line.path = std::ptr::null();
                size.block_size = self.ResolveColumnAutoBlockSize(&mut line, size, balance);
                continue;
            }
            let mut count = columns.len();
            if has_fragmented_oofs {
                let mut trial = ColumnBalancing {
                    containing_block_adjustment: -self.TotalColumnBlockSize(),
                    ..Default::default()
                };
                for entry in columns.iter() {
                    let result = unsafe { &*entry.result.Get() };
                    trial.columns.push(LogicalFragmentLink::new(
                        result.GetPhysicalFragment(),
                        entry.offset,
                    ));
                }
                self.container_builder_
                    .HandleColumnFragmentation(Some(&mut trial));
                count += trial.additional_columns as usize;
                violating_break |= trial.has_violating_break;
                UpdateMinimalSpaceShortage(trial.minimal_space_shortage, &mut shortage);
            }
            if !balance || (!violating_break && count <= geometry.count as usize && !has_more) {
                break (columns, contribution, min_appeal);
            }
            // column_layout_algorithm.cc:1150-1189. Forced breaks
            // inside an outer fragmentainer still consume its capacity.
            let mut new_size = size.block_size;
            if geometry.count <= forced_break_count + 1 {
                if available.is_none() {
                    break (columns, contribution, min_appeal);
                }
                new_size = LayoutUnit::Max();
            } else if shortage > LayoutUnit::default() {
                new_size += shortage;
            }
            new_size = self.ConstrainColumnBlockSize(&line, new_size);
            if new_size <= size.block_size {
                self.PropagateShortage(shortage);
                break (columns, contribution, min_appeal);
            }
            size.block_size = new_size;
        };
        let last = unsafe { &*columns.last().expect("column line").result.Get() };
        // column_layout_algorithm.cc:1194-1214. Test the break before
        // committing any provisional columns to the builder.
        if self.GetConstraintSpace().HasBlockFragmentation() && line_offset > LayoutUnit::default()
        {
            let offset = self.FragmentainerOffsetForChildren() + line_offset;
            if !self.MovePastBreakpointWithoutChild(last, offset, kBreakAppealPerfect) {
                return None;
            }
        }
        // column_layout_algorithm.cc:1261-1318. Trials rejected during
        // balancing cannot add rules or alter segment visibility.
        if wrapped && geometry.row_gap > LayoutUnit::default() {
            if let Some(gaps) = &mut self.gaps {
                gaps.AddMainGap(line_offset - geometry.row_gap);
            }
        }
        for (index, entry) in columns.iter().enumerate() {
            let result = entry.result.Get();
            let offset = entry.offset;
            let column = unsafe {
                &*To::<PhysicalBoxFragment>((&*result).GetPhysicalFragment() as *const _)
            };
            self.container_builder_
                .AddChild(column, offset, None, false, None, std::ptr::null());
            self.PropagateBaselineFromChild(column, offset.block_offset);
            if let Some(gaps) = &mut self.gaps {
                gaps.AddColumn(index as u32, offset);
            }
        }
        if let Some(gaps) = &mut self.gaps {
            gaps.FinishRow(columns.len() as u32);
        }
        let fragment =
            unsafe { &*To::<PhysicalBoxFragment>(last.GetPhysicalFragment() as *const _) };
        let empty = size.block_size == LayoutUnit::default()
            && columns.len() == 1
            && (fragment.Children().is_empty() || last.IsEmptySpannerParent());
        // Blink column_layout_algorithm.cc:1233-1242. Only the first
        // column of a committed, non-empty line can claim the marker.
        if !empty && self.container_builder_.GetUnpositionedListMarker().is_present() {
            let first = unsafe { &*columns[0].result.Get() }.GetPhysicalFragment();
            self.AttemptToPositionListMarker(first, line_offset);
        }
        let spanner = unsafe { last.GetColumnSpannerPath().as_ref() }.map(|mut path| {
            // column_layout_algorithm.cc:224-229. The leaf is the actual
            // spanner, even when several ordinary blocks enclose it.
            while let Some(child) = unsafe { path.Child().as_ref() } {
                path = child;
            }
            path.GetBlockNode()
        });
        // column_layout_algorithm.cc:1327-1329. The outer context must
        // see the weakest break among the accepted columns.
        if let Some(appeal) = appeal {
            self.container_builder_.ClampBreakAppeal(appeal);
        }
        Some(ColumnLine {
            height: (!empty).then_some(contribution),
            spanner,
            continuation: fragment.GetBreakToken(),
        })
    }

    // Blink column_layout_algorithm.cc:1448-1474. A taller marker
    // adjusts only this local copy of the accepted column or spanner offset.
    fn AttemptToPositionListMarker(
        &mut self,
        child: &layout_base::physical_fragment::PhysicalFragment,
        mut block_offset: LayoutUnit,
    ) {
        let marker = self.container_builder_.GetUnpositionedListMarker();
        if !marker.is_present() {
            return;
        }
        let marker = marker.clone();
        let space = self.GetConstraintSpace();
        let Some(content_baseline) = marker.ContentAlignmentBaseline(space, child) else {
            return;
        };
        let result = marker.Layout(space, self.container_builder_.Style());
        marker.Position(result, &mut self.container_builder_, OutsideMarkerPlacement::Aligned {
            content_baseline,
            block_offset: &mut block_offset,
        });
        self.container_builder_.ClearUnpositionedListMarker();
    }

    // Blink column_layout_algorithm.cc:1476-1493. A list item without
    // a usable baseline can still grow to contain its marker.
    fn PositionAnyUnclaimedListMarker(&mut self, intrinsic_block_size: &mut LayoutUnit) {
        let marker = self.container_builder_.GetUnpositionedListMarker();
        if !self.Node().IsListItem() || !marker.is_present() {
            return;
        }
        let marker = marker.clone();
        let result = marker.Layout(self.GetConstraintSpace(), self.Style());
        marker.Position(result, &mut self.container_builder_, OutsideMarkerPlacement::WithoutLineBoxes {
            intrinsic_block_size,
        });
        self.container_builder_.ClearUnpositionedListMarker();
    }

    // column_layout_algorithm.cc:1178-1186. Only a subsequent balancing
    // pass can use a shortage. The first pass needs the unbreakable size.
    fn PropagateShortage(&mut self, shortage: LayoutUnit) {
        let space = self.GetConstraintSpace();
        if space.IsInsideBalancedColumns() && !space.IsInitialColumnBalancingPass() {
            self.container_builder_
                .PropagateSpaceShortage(Some(shortage));
        }
    }

    // column_layout_algorithm.cc:1905-1917. Offsets on a trial line are
    // relative to its first column, excluding all previous lines.
    fn TotalColumnBlockSize(&self) -> LayoutUnit {
        let mut total = LayoutUnit::default();
        for child in self.container_builder_.Children().iter() {
            if child.IsFragmentainerBox() {
                let size = ToLogicalSize(child.Size(), self.Style().GetWritingMode());
                total += ClampedToValidFragmentainerCapacity(size.block_size);
            }
        }
        total
    }

    // column_layout_algorithm.cc:1495-1517.
    fn PropagateBaselineFromChild(&mut self, child: &PhysicalBoxFragment, offset: LayoutUnit) {
        let fragment =
            LogicalBoxFragment::new(self.GetConstraintSpace().GetWritingDirection(), child);
        if let Some(baseline) = fragment.FirstBaseline() {
            let value = (offset + baseline).min(
                self.container_builder_
                    .FirstBaseline()
                    .unwrap_or(LayoutUnit::Max()),
            );
            self.container_builder_.SetFirstBaseline(value);
        }
        if let Some(baseline) = fragment.LastBaseline() {
            let value = (offset + baseline).max(
                self.container_builder_
                    .LastBaseline()
                    .unwrap_or(LayoutUnit::Min()),
            );
            self.container_builder_.SetLastBaseline(value);
        }
        self.container_builder_
            .SetUseLastBaselineForInlineBaseline();
    }

    // column_layout_algorithm.cc:1531-1730. First measure forced-break content
    // runs without soft breaks, distribute implicit breaks, then let LayoutLine
    // stretch by the block algorithm's actual minimum shortage.
    fn ResolveColumnAutoBlockSize(
        &mut self,
        line: &mut LineConstraints<'_>,
        size: LogicalSize,
        balance: bool,
    ) -> LayoutUnit {
        let geometry = line.geometry;
        let space = self.CreateConstraintSpaceForBalancing(geometry, size);
        let fragment_geometry =
            CalculateInitialFragmentGeometry(&space, self.Node(), self.GetBreakToken(), false);
        let mut flow = FragmentainerPass::new(self.content, line.start);
        let mut runs = Vec::new();
        let mut tallest_content = LayoutUnit::default();
        let mut forced_breaks = 0;
        line.tallest_unbreakable = LayoutUnit::default();
        loop {
            let mut params =
                LayoutAlgorithmParams::new(self.Node().clone(), &fragment_geometry, &space);
            params.column_spanner_path = line.path;
            // Blink column_layout_algorithm.cc:1628-1642. Balancing needs
            // a real fragment, including break data and unbreakable heights.
            let (result, fragment) = flow.Layout(params);
            let logical =
                LogicalFragment::new(self.GetConstraintSpace().GetWritingDirection(), fragment);
            let height =
                BlockSizeForFragmentation(result, self.GetConstraintSpace().GetWritingDirection())
                    .max(logical.BlockSize());
            // column_layout_algorithm.cc:1646-1675. Forced breaks can
            // place entire runs on later rows. Only this row contributes
            // to the current estimate, but keep looking for a spanner.
            if (!geometry.wrap && line.available.is_none()) || forced_breaks < geometry.count {
                runs.push(ContentRun {
                    size: height,
                    breaks: 0,
                });
                tallest_content = tallest_content.max(height);
            }
            let spanner = result.GetColumnSpannerPath();
            let forced = result.HasForcedBreak();
            line.tallest_unbreakable = line
                .tallest_unbreakable
                .max(result.TallestUnbreakableBlockSize());
            if !spanner.is_null() {
                // A forced break before first discovering the path may
                // have admitted a parallel flow. Retry with the path known.
                let retry = line.path.is_null() && forced_breaks > 0;
                line.path = spanner;
                if retry {
                    return self.ResolveColumnAutoBlockSize(line, size, balance);
                }
                break;
            }
            if forced {
                forced_breaks += 1;
            }
            if !flow.Advance() {
                break;
            }
        }
        // column_layout_algorithm.cc:1702-1708.
        if self.GetConstraintSpace().IsInitialColumnBalancingPass() {
            self.container_builder_
                .PropagateTallestUnbreakableBlockSize(line.tallest_unbreakable);
        }
        if line.tallest_unbreakable >= tallest_content {
            return self.ConstrainColumnBlockSize(line, line.tallest_unbreakable);
        }
        if balance {
            for _ in runs.len()..geometry.count as usize {
                // max_element retains the first of equal maxima.
                let mut tallest = 0;
                for i in 1..runs.len() {
                    if runs[i].ColumnBlockSize() > runs[tallest].ColumnBlockSize() {
                        tallest = i;
                    }
                }
                runs[tallest].breaks += 1;
            }
        }
        self.ConstrainColumnBlockSize(
            line,
            runs.iter().map(ContentRun::ColumnBlockSize).max().unwrap(),
        )
    }

    // column_layout_algorithm.cc:1735-1820.
    fn ConstrainColumnBlockSize(&self, line: &LineConstraints<'_>, size: LayoutUnit) -> LayoutUnit {
        let geometry = line.geometry;
        let extra = self.BorderScrollbarPadding().BlockSum();
        let mut size = size.max(line.tallest_unbreakable);
        if let Some(limit) = line.available {
            size = size.min(limit);
        }
        size += extra;
        let space = self.GetConstraintSpace();
        let style = self.Style();
        let mut max = ResolveInitialMaxBlockLength(
            space,
            style,
            self.BorderPadding(),
            style.LogicalMaxHeight(),
            kIndefiniteSize,
        );
        let auto = if space.IsBlockAutoBehaviorStretch() {
            Length::Stretch()
        } else {
            Length::FitContent()
        };
        let extent = ResolveMainBlockLength(
            space,
            style,
            self.BorderPadding(),
            style.LogicalHeight(),
            Some(&auto),
            &|_| kIndefiniteSize,
            kIndefiniteSize,
        );
        if extent != kIndefiniteSize {
            max = max.min(extent);
        }
        max = max.max(ResolveInitialMinBlockLength(
            space,
            style,
            self.BorderPadding(),
            style.LogicalMinHeight(),
            kIndefiniteSize,
        ));
        if max != LayoutUnit::Max() && !geometry.wrap {
            max -= geometry.consumed + geometry.PreviousContentSize(line.offset);
        }
        let mut size = (size.min(max) - extra).ClampNegativeToZero();
        if let Some(remaining) = geometry.RemainingRowHeight(line.offset) {
            size = size.min(remaining);
        }
        size
    }

    // column_layout_algorithm.cc:1843-1862.
    fn CreateConstraintSpaceForBalancing(
        &self,
        geometry: &ColumnGeometry,
        size: LogicalSize,
    ) -> ConstraintSpace {
        let mut builder = ConstraintSpaceBuilder::new(
            self.GetConstraintSpace(),
            self.Style().GetWritingDirection(),
            true,
        );
        builder.SetFragmentationType(FragmentationType::kFragmentColumn);
        builder.SetShouldPropagateChildBreakValues(true);
        builder.SetAvailableSize(LogicalSize {
            inline_size: size.inline_size,
            block_size: kIndefiniteSize,
        });
        builder.SetInlineAutoBehavior(AutoSizeBehavior::kStretchImplicit);
        builder.SetPercentageResolutionSize(geometry.percentage_size);
        builder.SetIsAnonymous(true);
        builder.SetIsInColumnBfc();
        builder.SetIsInsideBalancedColumns();
        if self.container_builder_.ShouldTextBoxTrim() {
            SetTextBoxTrimOnChildSpaceBuilder(&self.container_builder_, &mut builder);
        }
        builder.ToConstraintSpace()
    }

    // column_layout_algorithm.cc:432-497.
    pub fn Measure(&self) -> MinMaxSizesResult {
        self.CheckSupported();
        let override_size = self.Node().OverrideIntrinsicContentInlineSize();
        if override_size != kIndefiniteSize {
            let size = self.BorderScrollbarPadding().InlineSum() + override_size;
            return MinMaxSizesResult {
                sizes: MinMaxSizes {
                    min_size: size,
                    max_size: size,
                },
                depends_on_block_constraints: false,
                ..Default::default()
            };
        }
        let mut builder = ConstraintSpaceBuilder::new(
            self.GetConstraintSpace(),
            self.Style().GetWritingDirection(),
            true,
        );
        builder.SetIsAnonymous(true);
        builder.SetIsInColumnBfc();
        let space = builder.ToConstraintSpace();
        let geometry =
            CalculateInitialFragmentGeometry(&space, self.Node(), std::ptr::null(), true);
        let params = LayoutAlgorithmParams::new(self.Node().clone(), &geometry, &space);
        let mut result = self.content.Measure(BlockMeasureParams {
            params: &params,
            float_input: &MinMaxSizesFloatInput::default(),
        });
        if !self.Style().HasAutoColumnWidth() {
            let width = LayoutUnit::from_f32(self.Style().ColumnWidth());
            result.sizes.min_size = result.sizes.min_size.min(width);
            result.sizes.max_size = result.sizes.max_size.max(width).max(result.sizes.min_size);
        }
        let count = i32::from(self.Style().ColumnCount());
        let extra = ResolveColumnGapForMulticol(self.Style(), LayoutUnit::default()) * (count - 1);
        if self.Style().HasAutoColumnWidth() {
            result.sizes.min_size = result.sizes.min_size * count + extra;
        }
        result.sizes.max_size = result.sizes.max_size * count + extra;
        if !self.Node().ShouldApplyInlineSizeContainment() {
            result
                .sizes
                .Encompass(&self.ComputeSpannersMinMaxSizes(self.Node()));
        }
        result.sizes += self.BorderScrollbarPadding().InlineSum();
        result
    }
}
struct ContentRun {
    size: LayoutUnit,
    breaks: i32,
}
impl ContentRun {
    fn ColumnBlockSize(&self) -> LayoutUnit {
        LayoutUnit::FromFloatCeil(self.size.ToFloat() / (self.breaks + 1) as f32)
    }
}

// Same traced, temporary ownership as Chromium's HeapVector<ResultWithOffset>.
struct ResultWithOffset {
    result: Member<LayoutResult>,
    offset: LogicalOffset,
}
impl Traceable for ResultWithOffset {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.result);
    }
}
