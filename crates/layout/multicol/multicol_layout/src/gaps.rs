// Copyright 2025 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in ../../../third_party/LICENSE.chromium.
//
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/column_gap_accumulator.{cc,h}.
use crate::geometry::ColumnGeometry;
use foundation::{kNotFound, LayoutUnit};
use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::internal::gap::{
    gap_geometry::{ContainerType, GapGeometry},
    gap_utils::{GapSegmentState, GapSegmentStateRange},
    main_gap::SpannerMainGapType,
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use layout_style::style::{computed_style::ComputedStyle, grid_enums::GridTrackSizingDirection};

// The algorithm owns this value until the fragment builder takes the
// geometry. Only accepted column lines contribute rows or intersections.
pub(super) struct ColumnGapAccumulator {
    column_gap: LayoutUnit,
    row_gap: LayoutUnit,
    specified_count: u32,
    auto_count: bool,
    geometry: GapGeometry,
    first_column: Option<LogicalOffset>,
    max_columns: u32,
    columns_per_row: Vec<u32>,
}

impl ColumnGapAccumulator {
    // column_gap_accumulator.cc:12-21.
    pub fn new(columns: &ColumnGeometry, style: &ComputedStyle) -> Self {
        Self {
            column_gap: columns.column_gap,
            row_gap: columns.row_gap,
            specified_count: u32::from(style.ColumnCount()),
            auto_count: style.HasAutoColumnCount(),
            geometry: GapGeometry::new(ContainerType::kMultiColumn),
            first_column: None,
            max_columns: 0,
            columns_per_row: Vec::new(),
        }
    }

    // column_gap_accumulator.cc:23-54,87-90. Consecutive spanners
    // occupy a single segment with two edges and no rule through it.
    pub fn AddMainGap(&mut self, start: LayoutUnit) {
        self.geometry.AddMainGap(start + self.row_gap / 2);
    }

    fn LastMainGapIsStartSpanner(&self) -> bool {
        self.geometry
            .GetMainGaps()
            .last()
            .is_some_and(|gap| gap.IsStartSpannerMainGap())
    }

    pub fn AddStartSpannerMainGapIfNeeded(&mut self, offset: LayoutUnit) {
        if !self.LastMainGapIsStartSpanner() {
            self.geometry
                .AddMainGapWithType(offset, SpannerMainGapType::kStart);
            self.columns_per_row.push(kNotFound);
        }
    }

    pub fn AddEndSpannerMainGapIfNeeded(&mut self, offset: LayoutUnit) {
        if self.LastMainGapIsStartSpanner() {
            self.geometry
                .AddMainGapWithType(offset, SpannerMainGapType::kEnd);
        }
    }

    // column_gap_accumulator.cc:54-86 and column_layout_algorithm.cc:1294-1318.
    // Column centers align across rows. Extend the existing set only
    // where this row has more columns than all previous ones.
    fn AddCrossGap(&mut self, start: LayoutUnit) {
        self.geometry.AddCrossGap(LogicalOffset {
            inline_offset: start - self.column_gap / 2,
            block_offset: self.first_column.expect("first column").block_offset,
        });
    }

    pub fn AddColumn(&mut self, index: u32, offset: LogicalOffset) {
        if index > 0 && index >= self.max_columns {
            self.AddCrossGap(offset.inline_offset);
        }
        self.first_column.get_or_insert(offset);
    }

    // column_gap_accumulator.cc:154-191. The gap above a short row
    // has content on just one side for its trailing segments.
    pub fn FinishRow(&mut self, count: u32) {
        self.max_columns = self.max_columns.max(count);
        self.columns_per_row.push(count);
        let Some(gap) = self.geometry.MainGapCount().checked_sub(1) else {
            return;
        };
        if self.geometry.MainGapAt(gap).IsSpannerMainGap() {
            return;
        }
        let Some(&above) = self
            .columns_per_row
            .iter()
            .rev()
            .skip(1)
            .find(|&&n| n != kNotFound)
        else {
            return;
        };
        if above == count {
            return;
        }
        let state = if above > count {
            GapSegmentState::kEmptyAfter
        } else {
            GapSegmentState::kEmptyBefore
        };
        self.geometry
            .MainGapAtMut(gap)
            .AddGapSegmentStateRange(&GapSegmentStateRange {
                start: above.min(count),
                end: above.max(count),
                state: GapSegmentState::new(state as u32),
            });
    }

    // column_gap_accumulator.cc:193-238. Each cross gap gets one
    // segment per row, including rows reserved for spanners.
    fn UpdateCrossGapSegmentStates(&mut self) {
        for index in 0..self.geometry.CrossGapCount() {
            let gap = self.geometry.CrossGapAt(index);
            let outside = !self.auto_count && index + 1 >= self.specified_count;
            for (row, &count) in self.columns_per_row.iter().enumerate() {
                if count != kNotFound && index + 1 < count {
                    continue;
                }
                let state = if count == kNotFound && !outside {
                    GapSegmentState::new(GapSegmentState::kBlocked as u32)
                } else if index + 1 == count {
                    GapSegmentState::new(GapSegmentState::kEmptyAfter as u32)
                } else {
                    GapSegmentState::default()
                };
                gap.AddGapSegmentStateRange(&GapSegmentStateRange {
                    start: row as u32,
                    end: row as u32 + 1,
                    state,
                });
            }
        }
    }

    // column_gap_accumulator.cc:92-152. Keep empty specified tracks
    // for rule visibility and intersections beyond the final filled column.
    pub fn BuildGapGeometry(
        mut self,
        builder: &BoxFragmentBuilder,
        width: LayoutUnit,
    ) -> Option<GapGeometry> {
        let first = self.first_column?;
        if self.geometry.CrossGapCount() == 0 && self.geometry.MainGapCount() == 0 {
            return None;
        }
        for _ in self.max_columns..self.specified_count {
            let start =
                self.geometry
                    .GetCrossGaps()
                    .last()
                    .map_or_else(LayoutUnit::default, |gap| {
                        gap.GetGapOffset().inline_offset
                            + self.column_gap / 2
                            + width
                            + self.column_gap
                    });
            self.AddCrossGap(start);
        }

        let mut inline_end =
            builder.FragmentInlineSize() - builder.BorderScrollbarPadding().inline_end;
        if let Some(last) = self.geometry.GetCrossGaps().last() {
            inline_end = inline_end.max(last.GetGapOffset().inline_offset);
            self.UpdateCrossGapSegmentStates();
            self.geometry.SetInlineGapSize(self.column_gap);
        }
        let mut block_end = builder.FragmentBlockSize()
            - builder.ApplicableBorders().block_end
            - builder.ApplicableScrollbar().block_end
            - builder.ApplicablePadding().block_end;
        if let Some(last) = self.geometry.GetMainGaps().last() {
            block_end = block_end.max(last.GetGapOffset());
            self.geometry.SetBlockGapSize(self.row_gap);
        }
        self.geometry
            .SetContentInlineOffsets(first.inline_offset, inline_end);
        self.geometry
            .SetContentBlockOffsets(first.block_offset, block_end);
        self.geometry
            .SetMainDirection(GridTrackSizingDirection::kForRows);
        Some(self.geometry)
    }
}
