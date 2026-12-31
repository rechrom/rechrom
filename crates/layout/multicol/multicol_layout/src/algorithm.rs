// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in ../../../third_party/LICENSE.chromium.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/column_layout_algorithm.{cc,h}.
// This translation admits non-nested column lines separated by spanners. Unsupported
// source branches are rejected explicitly, never replaced by ordinary blocks.
use foundation::{
    kIndefiniteSize, HeapVector, LayoutUnit, Member, To, Traceable, UnsupportedLayout, Visitor,
};
use foundation::{IsParallelWritingMode, Length, MarginStrut, MinimumValueForLength};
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
            BlockSizeForFragmentation, ClampedToValidFragmentainerCapacity,
            CreateConstraintSpaceForFragmentainer, CreateConstraintSpaceForFragmentainerDefault,
            UpdateMinimalSpaceShortage,
        },
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_algorithm_set::{BlockAlgorithm, BlockLayoutParams, BlockMeasureParams},
        layout_alignment_utils::AlignBlockContent,
        layout_input_node::MinMaxSizesFloatInput,
        layout_object_factory_set::ColumnBalancing,
        length_utils::{
            CalculateInitialFragmentGeometry, ClampIntrinsicBlockSize, ComputeBlockSizeForFragment,
            ComputeMarginsForInlineSize, ComputeMinAndMaxContentContribution,
            ResolveColumnGapForMulticol, ResolveInitialMaxBlockLength,
            ResolveInitialMinBlockLength, ResolveInlineAutoMargins, ResolveMainBlockLength,
            ResolveUsedColumnCount, ShrinkLogicalSize,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
        oof_positioned_node::FragmentedOofData,
        space_utils::{
            SetOrthogonalFallbackInlineSizeIfNeeded, SetTextBoxTrimOnChildSpaceBuilder,
            SetTextBoxTrimOnChildSpaceBuilderWithKnownContent,
            ShouldBlockContainerChildStretchAutoInlineSize,
        },
    },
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
use style_values::{EBreakBetween, EColumnFill, EColumnWrap};

fn unsupported(reason: &'static str) -> ! {
    std::panic::panic_any(UnsupportedLayout::new(reason))
}

// column_layout_algorithm.cc:229-244. Multiply before conversion to LayoutUnit,
// preserving the source's percentage-gap and subpixel rounding behavior.
fn CombinedColumnGapSize(style: &ComputedStyle, available: LayoutUnit, count: i32) -> LayoutUnit {
    if count < 1 {
        return LayoutUnit::default();
    }
    if let Some(gap) = style.ColumnGap() {
        return MinimumValueForLength(
            &gap.Multiplied(available.ToFloat(), count as f64),
            available,
        );
    }
    LayoutUnit::from_signed(style.GetFontDescription().ComputedPixelSize() * count)
}

// column_layout_algorithm.cc:499-519. Positioned descendants can require
// columns beyond the last in-flow child. Use the previous column's actual
// size for both the available space and percentage resolution.
pub(super) fn CreateEmptyColumn(
    container: &BoxFragmentBuilder,
    previous: &PhysicalBoxFragment,
    layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const PhysicalBoxFragment,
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
    let mut params = LayoutAlgorithmParams::new(node, &geometry, &space);
    params.break_token = token;
    layout(&params)
}

// A line can be empty before a leading spanner. Its fragment still
// carries the path and token needed to start the next part.
struct ColumnLine {
    height: Option<LayoutUnit>,
    spanner: Option<BlockNode>,
    continuation: *const BlockBreakToken,
}

pub(super) struct ColumnLayoutAlgorithm<'a> {
    content: &'a BlockAlgorithm,
    base: LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>,
    used_column_count_: i32,
    combined_column_inline_size_: LayoutUnit,
    remaining_content_block_size_: LayoutUnit,
    inline_stride_: LayoutUnit,
    tallest_unbreakable_block_size_: LayoutUnit,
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
impl<'a> ColumnLayoutAlgorithm<'a> {
    pub fn new(params: &LayoutAlgorithmParams, content: &'a BlockAlgorithm) -> Self {
        let mut base = LayoutAlgorithm::from_params(params);
        base.container_builder_.SetInitialTextBoxTrim();
        Self {
            content,
            base,
            used_column_count_: 1,
            combined_column_inline_size_: LayoutUnit::default(),
            remaining_content_block_size_: kIndefiniteSize,
            inline_stride_: LayoutUnit::default(),
            tallest_unbreakable_block_size_: LayoutUnit::default(),
        }
    }

    // Outer fragmentation, wrapped rows and decoration geometry need
    // additional state beyond the current sequence of column lines.
    fn CheckSupported(&self) {
        if self.GetConstraintSpace().HasBlockFragmentation() || !self.GetBreakToken().is_null() {
            unsupported("multicol: nested fragmentation is not translated");
        }
        if self.Style().ColumnWrap() == EColumnWrap::kWrap || !self.Style().HasAutoColumnHeight() {
            unsupported("multicol: column wrapping and column-height are not translated");
        }
        if self.Style().CanGeneratePseudoElement(
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdColumn,
        ) || self.Style().HasScrollMarkerGroupBefore()
            || self.Style().HasScrollMarkerGroupAfter()
        {
            unsupported("multicol: column pseudo-elements and scroll markers are not translated");
        }
        if self.Style().HasGapRule() {
            unsupported("multicol: gap decorations are not translated");
        }
        if self.GetConstraintSpace().IsTableCell() {
            unsupported("multicol: table-cell finalization is not translated");
        }
        if !self
            .Node()
            .ListMarkerBlockNodeIfListItem()
            .GetLayoutBox()
            .is_null()
        {
            unsupported("multicol: container list-marker placement is not translated");
        }
    }

    // column_layout_algorithm.cc:265-429, non-nested branch.
    pub fn Layout(&mut self) -> *const LayoutResult {
        self.CheckSupported();
        let border_box = *self.container_builder_.InitialBorderBoxSize();
        let available = self.ChildAvailableSize().inline_size;
        self.used_column_count_ = ResolveUsedColumnCount(self.Style(), available);
        let gaps = CombinedColumnGapSize(self.Style(), available, self.used_column_count_ - 1);
        self.combined_column_inline_size_ = (available - gaps).ClampNegativeToZero();
        self.inline_stride_ = self.combined_column_inline_size_
            + CombinedColumnGapSize(self.Style(), available, self.used_column_count_);
        self.remaining_content_block_size_ =
            ShrinkLogicalSize(border_box, self.BorderScrollbarPadding()).block_size;
        if self.remaining_content_block_size_ != kIndefiniteSize {
            self.remaining_content_block_size_ =
                self.remaining_content_block_size_.ClampNegativeToZero();
        }
        self.container_builder_.SetIsBlockFragmentationContextRoot();
        let end = self.LayoutChildren();
        self.container_builder_.SetHasSeenAllChildren();
        let unconstrained = end + self.BorderScrollbarPadding().block_end;
        let intrinsic = ClampIntrinsicBlockSize(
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
            intrinsic,
            border_box.inline_size,
            kIndefiniteSize,
        );
        self.container_builder_
            .SetFragmentsTotalBlockSize(block_size);
        self.container_builder_.SetIntrinsicBlockSize(intrinsic);
        #[cfg(debug_assertions)]
        self.container_builder_.CheckNoBlockFragmentation();
        let style = self.Style() as *const ComputedStyle;
        AlignBlockContent(
            unsafe { &*style },
            std::ptr::null(),
            unconstrained,
            &mut self.container_builder_,
        );
        self.container_builder_.HandleOofsAndSpecialDescendants();
        self.container_builder_.ToBoxFragment()
    }

    // column_layout_algorithm.cc:550-704. In the non-nested case each
    // column line ends either at a spanner or at the end of the container.
    // Always lay out the first line, even before a leading spanner, so
    // the column algorithm can produce the token for following content.
    fn LayoutChildren(&mut self) -> LayoutUnit {
        let mut offset = self.BorderScrollbarPadding().block_start;
        let mut margins = MarginStrut::default();
        let trim = self.Style().MarginTrim();
        margins.trim_leading_margins =
            trim & EMarginTrim::kMarginTrimBlockStart.value() as u32 != 0;
        let mut next_column = std::ptr::null();
        loop {
            let line_offset = offset + margins.Sum();
            let line = self.LayoutLine(next_column, line_offset);
            if let Some(height) = line.height {
                offset = line_offset + height;
                margins = MarginStrut::default();
                self.container_builder_
                    .SetPreviousBreakAfter(EBreakBetween::kAuto);
            }
            let Some(mut spanner) = line.spanner else {
                break;
            };
            if self.Node().FirstChild().GetLayoutBox() != spanner.GetLayoutBox() {
                self.container_builder_.ClearShouldTextBoxTrimNodeStart();
                margins.trim_leading_margins = false;
            }
            next_column = line.continuation;
            loop {
                // Positioned content can append a column and replace the
                // token used to resume after this group of spanners.
                self.container_builder_.HandleColumnFragmentation(None);
                if let Some(last) = self.container_builder_.Children().last() {
                    if last.IsColumnBox() && !last.GetBreakToken().is_null() {
                        next_column = To::<BlockBreakToken>(last.GetBreakToken());
                    }
                }
                offset = self.LayoutSpanner(&spanner, offset, &mut margins);
                let sibling = spanner.NextSibling();
                if sibling.IsNull() || !sibling.IsColumnSpanAll() {
                    break;
                }
                spanner = BlockNode::from(sibling);
            }
            if next_column.is_null() {
                break;
            }
        }
        if trim & EMarginTrim::kMarginTrimBlockEnd.value() as u32 == 0 {
            offset += margins.Sum();
        }
        offset
    }

    // column_layout_algorithm.cc:1333-1445. Spanners use their own node
    // algorithms in the multicol content box. Only adjacent margins collapse.
    fn LayoutSpanner(
        &mut self,
        spanner: &BlockNode,
        offset: LayoutUnit,
        strut: &mut MarginStrut,
    ) -> LayoutUnit {
        let direction = self.GetConstraintSpace().GetWritingDirection();
        let available = self.ChildAvailableSize().inline_size;
        let mut margins = ComputeMarginsForInlineSize(spanner.Style(), available, direction);
        strut.Append(&margins.block_start, false);
        let block_offset = offset + strut.Sum();
        let space = self.CreateConstraintSpaceForSpanner(spanner);
        let result = spanner.Layout(&space, std::ptr::null(), std::ptr::null(), std::ptr::null());
        let result = unsafe { result.as_ref() }.expect("spanner must return a layout result");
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
        *strut = MarginStrut::default();
        strut.Append(&margins.block_end, false);
        block_offset + logical.BlockSize()
    }

    // column_layout_algorithm.cc:1864-1894, without outer fragmentation.
    fn CreateConstraintSpaceForSpanner(&self, spanner: &BlockNode) -> ConstraintSpace {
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

    fn ColumnInlineSize(&self) -> LayoutUnit {
        self.combined_column_inline_size_ / self.used_column_count_
    }
    fn ColumnPercentageResolutionSize(&self) -> LogicalSize {
        LogicalSize {
            inline_size: self.ColumnInlineSize(),
            block_size: self.ChildAvailableSize().block_size,
        }
    }

    // column_layout_algorithm.cc:798-1331. Retries always start at the
    // incoming token, even after a later column discovered a spanner.
    fn LayoutLine(&mut self, start: *const BlockBreakToken, line_offset: LayoutUnit) -> ColumnLine {
        let mut balance = self.Style().GetColumnFill() == EColumnFill::kBalance;
        let consumed = line_offset - self.BorderScrollbarPadding().block_start;
        let mut size = LogicalSize {
            inline_size: self.ColumnInlineSize(),
            block_size: self.remaining_content_block_size_,
        };
        if size.block_size != kIndefiniteSize {
            size.block_size = (size.block_size - consumed).ClampNegativeToZero();
        }
        let mut path = std::ptr::null();
        if balance || size.block_size == kIndefiniteSize {
            size.block_size =
                self.ResolveColumnAutoBlockSize(size, balance, start, consumed, &mut path);
        }
        let columns = loop {
            let mut columns = HeapVector::<ResultWithOffset>::default();
            let mut token = start;
            let mut found_spanner = false;
            let mut has_fragmented_oofs = false;
            let mut violating_break = false;
            let mut forced_break_count = 0;
            let mut shortage = kIndefiniteSize;
            let mut inline_offset = self.BorderScrollbarPadding().inline_start;
            let mut diffuser =
                LayoutUnitDiffuser::new(self.inline_stride_, self.used_column_count_ as u32);
            loop {
                let space = CreateConstraintSpaceForFragmentainer(
                    self.GetConstraintSpace(),
                    FragmentationType::kFragmentColumn,
                    size,
                    self.ColumnPercentageResolutionSize(),
                    balance,
                    BreakAppeal::kBreakAppealLastResort,
                    &self.container_builder_,
                );
                let geometry = CalculateInitialFragmentGeometry(
                    &space,
                    self.Node(),
                    self.GetBreakToken(),
                    false,
                );
                let mut params = LayoutAlgorithmParams::new(self.Node().clone(), &geometry, &space);
                params.break_token = token;
                params.column_spanner_path = path;
                // Blink column_layout_algorithm.cc:935-948. Every retry and
                // continuation receives the same engine and its own token.
                let result_ref = self.LayoutColumn(&params);
                let column = unsafe {
                    &*To::<PhysicalBoxFragment>(result_ref.GetPhysicalFragment() as *const _)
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
                    break;
                }
                violating_break |= result_ref.GetBreakAppeal() != kBreakAppealPerfect;
                inline_offset += diffuser.Next();
                if columns.len() % self.used_column_count_ as usize == 0 {
                    diffuser = LayoutUnitDiffuser::new(
                        self.inline_stride_,
                        self.used_column_count_ as u32,
                    );
                }
                if result_ref.HasForcedBreak() {
                    forced_break_count += 1;
                }
                token = column.GetBreakToken();
                if token.is_null() {
                    break;
                }
            }
            if !balance && found_spanner {
                // Even column-fill:auto balances the line before a spanner.
                balance = true;
                path = std::ptr::null();
                size.block_size =
                    self.ResolveColumnAutoBlockSize(size, balance, start, consumed, &mut path);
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
            if !balance
                || (!violating_break && count <= self.used_column_count_ as usize)
                || self.used_column_count_ <= forced_break_count + 1
            {
                break columns;
            }
            let mut new_size = size.block_size;
            if shortage > LayoutUnit::default() {
                new_size += shortage;
            }
            new_size = self.ConstrainColumnBlockSize(new_size, consumed);
            if new_size <= size.block_size {
                break columns;
            }
            size.block_size = new_size;
        };
        for entry in columns.iter() {
            let result = entry.result.Get();
            let offset = entry.offset;
            let column = unsafe {
                &*To::<PhysicalBoxFragment>((&*result).GetPhysicalFragment() as *const _)
            };
            self.container_builder_
                .AddChild(column, offset, None, false, None, std::ptr::null());
            self.PropagateBaselineFromChild(column, offset.block_offset);
        }
        let last = unsafe { &*columns.last().expect("column line").result.Get() };
        let fragment =
            unsafe { &*To::<PhysicalBoxFragment>(last.GetPhysicalFragment() as *const _) };
        let empty = size.block_size == LayoutUnit::default()
            && columns.len() == 1
            && (fragment.Children().is_empty() || last.IsEmptySpannerParent());
        let spanner = unsafe { last.GetColumnSpannerPath().as_ref() }.map(|mut path| {
            // column_layout_algorithm.cc:224-229. The leaf is the actual
            // spanner, even when several ordinary blocks enclose it.
            while let Some(child) = unsafe { path.Child().as_ref() } {
                path = child;
            }
            path.GetBlockNode()
        });
        ColumnLine {
            height: (!empty).then_some(size.block_size),
            spanner,
            continuation: fragment.GetBreakToken(),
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

    fn LayoutColumn(&self, params: &LayoutAlgorithmParams) -> &LayoutResult {
        // The supplied algorithm must return a live column from the current
        // layout heap. A failed call cannot be used to continue a break token.
        let result = unsafe { self.content.Layout(params).as_ref() }
            .expect("column content must return a layout result");
        assert_eq!(
            result.Status(),
            EStatus::kSuccess,
            "column block algorithm must not abort"
        );
        assert!(
            result.GetPhysicalFragment().IsColumnBox(),
            "expected a column fragment"
        );
        result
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
        size: LogicalSize,
        balance: bool,
        start: *const BlockBreakToken,
        consumed: LayoutUnit,
        path: &mut *const ColumnSpannerPath,
    ) -> LayoutUnit {
        let space = self.CreateConstraintSpaceForBalancing(size);
        let geometry =
            CalculateInitialFragmentGeometry(&space, self.Node(), self.GetBreakToken(), false);
        let mut token = start;
        let mut runs = Vec::new();
        let mut tallest_content = LayoutUnit::default();
        self.tallest_unbreakable_block_size_ = LayoutUnit::default();
        loop {
            let mut params = LayoutAlgorithmParams::new(self.Node().clone(), &geometry, &space);
            params.break_token = token;
            params.column_spanner_path = *path;
            // Blink column_layout_algorithm.cc:1628-1642. Balancing needs
            // a real fragment, including break data and unbreakable heights.
            let result = self.LayoutColumn(&params);
            let fragment =
                unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment() as *const _) };
            let logical =
                LogicalFragment::new(self.GetConstraintSpace().GetWritingDirection(), fragment);
            let height =
                BlockSizeForFragmentation(result, self.GetConstraintSpace().GetWritingDirection())
                    .max(logical.BlockSize());
            runs.push(ContentRun {
                size: height,
                breaks: 0,
            });
            tallest_content = tallest_content.max(height);
            let spanner = result.GetColumnSpannerPath();
            token = fragment.GetBreakToken();
            self.tallest_unbreakable_block_size_ = self
                .tallest_unbreakable_block_size_
                .max(result.TallestUnbreakableBlockSize());
            if !spanner.is_null() {
                // A forced break before first discovering the path may
                // have admitted a parallel flow. Retry with the path known.
                let retry = path.is_null() && runs.len() > 1;
                *path = spanner;
                if retry {
                    return self.ResolveColumnAutoBlockSize(size, balance, start, consumed, path);
                }
                break;
            }
            if token.is_null() {
                break;
            }
        }
        if self.tallest_unbreakable_block_size_ >= tallest_content {
            return self.ConstrainColumnBlockSize(self.tallest_unbreakable_block_size_, consumed);
        }
        if balance {
            for _ in runs.len()..self.used_column_count_ as usize {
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
            runs.iter().map(ContentRun::ColumnBlockSize).max().unwrap(),
            consumed,
        )
    }

    // column_layout_algorithm.cc:1735-1820, unconstrained outer context.
    fn ConstrainColumnBlockSize(&self, size: LayoutUnit, consumed: LayoutUnit) -> LayoutUnit {
        let extra = self.BorderScrollbarPadding().BlockSum();
        let size = size.max(self.tallest_unbreakable_block_size_) + extra;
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
        if max != LayoutUnit::Max() {
            max -= consumed;
        }
        let mut size = (size.min(max) - extra).ClampNegativeToZero();
        if self.remaining_content_block_size_ > LayoutUnit::default() {
            size = size.min((self.remaining_content_block_size_ - consumed).ClampNegativeToZero());
        }
        size
    }

    // column_layout_algorithm.cc:1843-1862.
    fn CreateConstraintSpaceForBalancing(&self, size: LogicalSize) -> ConstraintSpace {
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
        builder.SetPercentageResolutionSize(self.ColumnPercentageResolutionSize());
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
