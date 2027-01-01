// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in ../../../third_party/LICENSE.chromium.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/column_layout_algorithm.{cc,h}.
use crate::token::MulticolBreakTokenData;
use foundation::{kIndefiniteSize, LayoutUnit, MinimumValueForLength};
use layout_base::block_break_token::BlockBreakToken;
use layout_base::internal::length_utils::{ResolveRowGapLength, ResolveUsedColumnCount};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::computed_style::ComputedStyle;
use style_values::EColumnWrap;

/// Resolved once per Layout. Every line, including a retry, starts with
/// the same column widths and percentage basis. Row offsets are logical.
pub(super) struct ColumnGeometry {
    pub count: i32,
    pub inline_stride: LayoutUnit,
    pub percentage_size: LogicalSize,
    pub wrap: bool,
    pub outer_space: Option<LayoutUnit>,
    pub consumed: LayoutUnit,
    row_progress: LayoutUnit,
    block_start: LayoutUnit,
    content_height: LayoutUnit,
    column_height: Option<LayoutUnit>,
    pub column_gap: LayoutUnit,
    pub row_gap: LayoutUnit,
}

impl ColumnGeometry {
    // column_layout_algorithm.cc:265-286,318-331 and .h:182-199.
    pub fn new(
        style: &ComputedStyle,
        available: LogicalSize,
        content_height: LayoutUnit,
        block_start: LayoutUnit,
        outer_space: Option<LayoutUnit>,
        previous: Option<&BlockBreakToken>,
    ) -> Self {
        let count = ResolveUsedColumnCount(style, available.inline_size);
        let gaps = CombinedColumnGapSize(style, available.inline_size, count - 1);
        let combined_width = (available.inline_size - gaps).ClampNegativeToZero();
        let gaps_until_overflow = CombinedColumnGapSize(style, available.inline_size, count);
        let column_height =
            (!style.HasAutoColumnHeight()).then(|| LayoutUnit::from_f32(style.ColumnHeight()));
        let wrap = match style.ColumnWrap() {
            EColumnWrap::kWrap => true,
            EColumnWrap::kNowrap => false,
            EColumnWrap::kAuto => column_height.is_some(),
        };
        // length_utils.cc:1362-1374. Normal is one em in a multicol.
        let row_gap = ResolveRowGapLength(style, available.block_size).unwrap_or_else(|| {
            LayoutUnit::from_signed(style.GetFontDescription().ComputedPixelSize())
        });
        let consumed = previous
            .map(BlockBreakToken::ConsumedBlockSize)
            .unwrap_or_default();
        let row_progress = previous
            .map(MulticolBreakTokenData::RowProgress)
            .unwrap_or_default();
        Self {
            outer_space,
            consumed,
            row_progress,
            count,
            inline_stride: combined_width + gaps_until_overflow,
            column_gap: gaps_until_overflow / count,
            percentage_size: LogicalSize::new(combined_width / count, available.block_size),
            wrap,
            block_start,
            content_height: if content_height == kIndefiniteSize {
                kIndefiniteSize
            } else if outer_space.is_some() {
                (content_height - consumed).ClampNegativeToZero()
            } else {
                content_height.ClampNegativeToZero()
            },
            column_height,
            row_gap,
        }
    }

    // column_layout_algorithm.h:227-243. Forced breaks may start a new
    // row even when neither the row nor the container has a fixed height.
    fn RowHeight(&self) -> Option<LayoutUnit> {
        self.column_height.or_else(|| {
            (self.content_height > LayoutUnit::default()).then_some(self.content_height)
        })
    }

    // column_layout_algorithm.cc:1919-1941. Only the unfinished row's
    // progress carries over, excluding earlier rows and any gaps.
    fn OffsetInCurrentRow(&self, offset: LayoutUnit, height: LayoutUnit) -> LayoutUnit {
        let stride = height + self.row_gap;
        if stride == LayoutUnit::default() {
            return LayoutUnit::default();
        }
        (offset + self.row_progress - self.block_start) % stride
    }

    pub fn RemainingRowHeight(&self, offset: LayoutUnit) -> Option<LayoutUnit> {
        self.RowHeight()
            .map(|height| height - self.OffsetInCurrentRow(offset, height))
    }

    // column_layout_algorithm.cc:709-749,1943-1956. A wrapped line
    // consumes the unused part of the preceding row, then the row gap.
    pub fn LineOffset(&self, offset: LayoutUnit, wrapped: bool) -> LayoutUnit {
        if !self.wrap {
            return offset;
        }
        if let Some(height) = self.RowHeight() {
            let progress = self.OffsetInCurrentRow(offset, height);
            let remaining = height - progress;
            if wrapped || (height > LayoutUnit::default() && remaining <= LayoutUnit::default()) {
                let tail = if progress == LayoutUnit::default() {
                    LayoutUnit::default()
                } else {
                    remaining
                };
                return offset + tail + self.row_gap;
            }
        } else if wrapped {
            return offset + self.row_gap;
        }
        offset
    }

    // column_layout_algorithm.cc:738-745,762-773. A following row
    // must fit in full. The first row can span outer fragmentainers.
    pub fn FitsNextRow(&self, offset: LayoutUnit) -> bool {
        match (self.outer_space, self.RowHeight()) {
            (Some(space), Some(height)) => height <= space - offset,
            _ => true,
        }
    }

    pub fn SplitRowProgress(&self, offset: LayoutUnit) -> Option<LayoutUnit> {
        let height = self.RowHeight()?;
        let consumed = self.OffsetInCurrentRow(offset, height) + (self.outer_space? - offset);
        (consumed < height).then_some(consumed)
    }

    // column_layout_algorithm.cc:1822-1841. An inner container whose
    // definite size fits here can overflow in the inline direction.
    pub fn AllowsInlineOverflow(&self, height: LayoutUnit, available: Option<LayoutUnit>) -> bool {
        !self.wrap && available.is_none_or(|space| height != kIndefiniteSize && height <= space)
    }

    // column_layout_algorithm.cc:803-818,1795-1817.
    pub fn PreviousContentSize(&self, offset: LayoutUnit) -> LayoutUnit {
        if self.wrap {
            LayoutUnit::default()
        } else {
            offset - self.block_start
        }
    }

    pub fn InitialColumnSize(&self, offset: LayoutUnit) -> LogicalSize {
        let height = if let Some(height) = self.column_height {
            height - self.OffsetInCurrentRow(offset, height)
        } else if self.content_height != kIndefiniteSize {
            (self.content_height - self.PreviousContentSize(offset)).ClampNegativeToZero()
        } else {
            kIndefiniteSize
        };
        LogicalSize::new(self.percentage_size.inline_size, height)
    }

    // column_layout_algorithm.cc:1364-1393. Try the following row only
    // once. A spanner taller than an entire row is allowed to overflow.
    pub fn SpannerOffset(
        &self,
        offset: LayoutUnit,
        margin: LayoutUnit,
        size: LayoutUnit,
    ) -> LayoutUnit {
        let start = offset + margin;
        if self.wrap {
            if let Some(height) = self.RowHeight() {
                let remaining = height - self.OffsetInCurrentRow(offset, height);
                if self.OffsetInCurrentRow(start, height) != LayoutUnit::default()
                    && remaining < margin + size
                {
                    return start + remaining + self.row_gap;
                }
            }
        }
        start
    }

    // column_layout_algorithm.cc:346-365. A specified column height
    // reserves the rest of a partially filled final row.
    pub fn EndOffset(&self, offset: LayoutUnit) -> LayoutUnit {
        let end = offset.max(self.block_start);
        if let Some(height) = self.column_height {
            let mut remaining = height - self.OffsetInCurrentRow(end, height);
            if let Some(space) = self.outer_space {
                remaining = remaining.min(space - end).ClampNegativeToZero();
            }
            if remaining < height {
                return end + remaining;
            }
        }
        end
    }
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
