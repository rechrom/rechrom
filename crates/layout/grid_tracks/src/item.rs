//! Placement and sizing state for one real or virtual grid item.
use crate::alignment::{AxisEdge, AxisEdgeFromItemPosition};
use crate::tracks::{GridLayoutTrackCollection, PropertyId, TrackSpanProperties};
use font_engine::description::FontBaseline;
use foundation::{
    IsParallelWritingMode, LayoutUnit, LogicalToLogical, MakeGarbageCollected, Member,
    TextDirection, Visitor, WritingDirectionMode, WritingMode,
};
use layout_base::internal::{
    baseline_utils::{BaselineGroup, DetermineBaselineGroupDefault, DetermineBaselineWritingMode},
    block_node::BlockNode,
    constraint_space::AutoSizeBehavior,
    min_max_sizes::MinMaxSizes,
};
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::{GridArea, GridSpan},
    grid_enums::GridTrackSizingDirection::{self, kForColumns, kForRows},
};

// Blink's wtf_size_t is an unsigned 32-bit index in this standalone input.
// cpp: layoutng/internal/grid_item.h:22-25
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridItemIndices {
    pub begin: u32,
    pub end: u32,
}

impl Default for GridItemIndices {
    fn default() -> Self {
        Self {
            begin: u32::MAX,
            end: u32::MAX,
        }
    }
}

// cpp: layoutng/internal/grid_item.h:325-417
#[derive(Clone, Debug, Default)]
pub struct GridItemDataVirtualItemContributions {
    pub min_max_contribution: MinMaxSizes,
    pub intrinsic_min_assuming_track_placement: LayoutUnit,
    pub intrinsic_min_ignoring_track_placement: LayoutUnit,
    pub intrinsic_min_ignoring_track_placement_unclamped: LayoutUnit,
    pub min_clamp_size: LayoutUnit,
    pub group_shared_baseline: LayoutUnit,
}

impl GridItemDataVirtualItemContributions {
    // cpp: layoutng/internal/grid_item.h:329-362
    pub fn Trace(&self, _visitor: &mut Visitor) {}

    pub fn EncompassContributionSize(&mut self, sizes: MinMaxSizes) {
        self.min_max_contribution.Encompass(&sizes);
    }

    pub fn EncompassIntrinsicMinIgnoringTrackPlacement(&mut self, size: LayoutUnit) {
        self.intrinsic_min_ignoring_track_placement =
            self.intrinsic_min_ignoring_track_placement.max(size);
    }

    pub fn EncompassIntrinsicMinIgnoringTrackPlacementUnclamped(&mut self, size: LayoutUnit) {
        self.intrinsic_min_ignoring_track_placement_unclamped = self
            .intrinsic_min_ignoring_track_placement_unclamped
            .max(size);
    }

    pub fn EncompassIntrinsicMinAssumingTrackPlacement(&mut self, size: LayoutUnit) {
        self.intrinsic_min_assuming_track_placement =
            self.intrinsic_min_assuming_track_placement.max(size);
    }

    pub fn EncompassMinClampSize(&mut self, min_clamp: LayoutUnit) {
        self.min_clamp_size = self.min_clamp_size.max(min_clamp);
    }

    pub fn SetSharedBaseline(&mut self, baseline: LayoutUnit) {
        self.group_shared_baseline = baseline;
    }
}

// cpp: layoutng/internal/grid_item.h:32-42,271-319,417-418
#[derive(Clone)]
pub struct GridItemData {
    pub node: BlockNode,
    pub resolved_position: GridArea,
    pub has_subgridded_columns: bool,
    pub has_subgridded_rows: bool,
    pub is_auto_placed: bool,
    pub is_considered_for_column_sizing: bool,
    pub is_considered_for_row_sizing: bool,
    pub is_opposite_direction_in_root_grid_columns: bool,
    pub is_opposite_direction_in_root_grid_rows: bool,
    pub is_overflow_safe_for_columns: bool,
    pub is_overflow_safe_for_rows: bool,
    pub is_parallel_with_root_grid: bool,
    pub is_sizing_dependent_on_block_size: bool,
    pub is_subgridded_to_parent_grid: bool,
    pub must_consider_grid_items_for_column_sizing: bool,
    pub must_consider_grid_items_for_row_sizing: bool,
    pub parent_grid_font_baseline: FontBaseline,
    pub column_alignment: AxisEdge,
    pub row_alignment: AxisEdge,
    pub column_fallback_alignment: Option<AxisEdge>,
    pub row_fallback_alignment: Option<AxisEdge>,
    pub column_auto_behavior: AutoSizeBehavior,
    pub row_auto_behavior: AutoSizeBehavior,
    pub column_baseline_group: BaselineGroup,
    pub row_baseline_group: BaselineGroup,
    pub column_baseline_writing_mode: WritingMode,
    pub row_baseline_writing_mode: WritingMode,
    pub column_span_properties: TrackSpanProperties,
    pub row_span_properties: TrackSpanProperties,
    pub column_set_indices: GridItemIndices,
    pub row_set_indices: GridItemIndices,
    pub column_range_indices: GridItemIndices,
    pub row_range_indices: GridItemIndices,
    pub contribution_sizes: Member<GridItemDataVirtualItemContributions>,
}

impl Default for GridItemData {
    // C++ leaves several enum members uninitialized in the default constructor;
    // Rust gives them safe values until the grid owner populates them.
    // cpp: layoutng/internal/grid_item.h:33-33,274-287
    fn default() -> Self {
        Self {
            node: BlockNode::null(),
            resolved_position: GridArea::default(),
            has_subgridded_columns: false,
            has_subgridded_rows: false,
            is_auto_placed: false,
            is_considered_for_column_sizing: true,
            is_considered_for_row_sizing: true,
            is_opposite_direction_in_root_grid_columns: false,
            is_opposite_direction_in_root_grid_rows: false,
            is_overflow_safe_for_columns: false,
            is_overflow_safe_for_rows: false,
            is_parallel_with_root_grid: false,
            is_sizing_dependent_on_block_size: false,
            is_subgridded_to_parent_grid: false,
            must_consider_grid_items_for_column_sizing: false,
            must_consider_grid_items_for_row_sizing: false,
            parent_grid_font_baseline: FontBaseline::kAlphabeticBaseline,
            column_alignment: AxisEdge::kStart,
            row_alignment: AxisEdge::kStart,
            column_fallback_alignment: None,
            row_fallback_alignment: None,
            column_auto_behavior: AutoSizeBehavior::kFitContent,
            row_auto_behavior: AutoSizeBehavior::kFitContent,
            column_baseline_group: BaselineGroup::kMajor,
            row_baseline_group: BaselineGroup::kMajor,
            column_baseline_writing_mode: WritingMode::kHorizontalTb,
            row_baseline_writing_mode: WritingMode::kHorizontalTb,
            column_span_properties: TrackSpanProperties::default(),
            row_span_properties: TrackSpanProperties::default(),
            column_set_indices: GridItemIndices::default(),
            row_set_indices: GridItemIndices::default(),
            column_range_indices: GridItemIndices::default(),
            row_range_indices: GridItemIndices::default(),
            contribution_sizes: Member::default(),
        }
    }
}

impl GridItemData {
    // cpp: layoutng_grid/grid_item.cc:159-271
    pub fn new(
        node: BlockNode,
        parent: &ComputedStyle,
        root: &ComputedStyle,
        consider_columns: bool,
        consider_rows: bool,
    ) -> Self {
        let mut item = Self {
            node,
            is_considered_for_column_sizing: false,
            is_considered_for_row_sizing: false,
            parent_grid_font_baseline: parent.GetFontBaseline(),
            ..Self::default()
        };
        let style = item.node.Style();
        let root_direction = root.GetWritingDirection();
        let mode = style.GetWritingMode();
        item.is_parallel_with_root_grid =
            IsParallelWritingMode(root_direction.GetWritingMode(), mode);
        item.column_baseline_writing_mode =
            DetermineBaselineWritingMode(root_direction, mode, false);
        item.row_baseline_writing_mode = DetermineBaselineWritingMode(root_direction, mode, true);
        if item.node.IsGrid()
            && !item.node.ShouldApplyLayoutContainment()
            && !item.node.ShouldApplyPaintContainment()
            && !style.IsContainerForSizeContainerQueries()
        {
            item.has_subgridded_columns = if item.is_parallel_with_root_grid {
                style.GridTemplateColumns().IsSubgriddedAxis()
            } else {
                style.GridTemplateRows().IsSubgriddedAxis()
            };
            item.has_subgridded_rows = if item.is_parallel_with_root_grid {
                style.GridTemplateRows().IsSubgriddedAxis()
            } else {
                style.GridTemplateColumns().IsSubgriddedAxis()
            };
            if parent.IsDisplayGridLanes() {
                if parent.GridLanesTrackSizingDirection() == kForColumns {
                    item.has_subgridded_rows = false;
                } else {
                    item.has_subgridded_columns = false;
                }
            }
        }
        let out_of_flow = item.node.IsOutOfFlowPositioned();
        let replaced = item.node.IsReplaced();
        let mut safe = false;
        item.column_alignment = AxisEdgeFromItemPosition(
            kForColumns,
            item.has_subgridded_columns,
            replaced,
            out_of_flow,
            style,
            parent,
            root,
            &mut item.column_auto_behavior,
            &mut safe,
        );
        item.is_overflow_safe_for_columns = safe;
        item.column_baseline_group = DetermineBaselineGroupDefault(
            root_direction,
            item.column_baseline_writing_mode,
            false,
            item.column_alignment == AxisEdge::kLastBaseline,
        );
        item.row_alignment = AxisEdgeFromItemPosition(
            kForRows,
            item.has_subgridded_rows,
            replaced,
            out_of_flow,
            style,
            parent,
            root,
            &mut item.row_auto_behavior,
            &mut safe,
        );
        item.is_overflow_safe_for_rows = safe;
        item.row_baseline_group = DetermineBaselineGroupDefault(
            root_direction,
            item.row_baseline_writing_mode,
            true,
            item.row_alignment == AxisEdge::kLastBaseline,
        );
        let converter = LogicalToLogical::new(
            style.GetWritingDirection(),
            root_direction,
            false,
            true,
            false,
            true,
        );
        item.is_opposite_direction_in_root_grid_columns = converter.InlineStart();
        item.is_opposite_direction_in_root_grid_rows = converter.BlockStart();
        if consider_columns {
            item.must_consider_grid_items_for_column_sizing = item.has_subgridded_columns;
            item.is_considered_for_column_sizing = !item.has_subgridded_columns;
        }
        if consider_rows {
            item.must_consider_grid_items_for_row_sizing = item.has_subgridded_rows;
            item.is_considered_for_row_sizing = !item.has_subgridded_rows;
        }
        item
    }

    // cpp: layoutng_grid/grid_item.cc:273-328
    pub fn SetAlignmentFallback(&mut self, direction: GridTrackSizingDirection, synthesized: bool) {
        if !self.IsBaselineSpecified(direction) {
            return;
        }
        let can_participate = if synthesized
            && (self.IsSpanningIntrinsicTrack(direction) || self.IsSpanningFlexibleTrack(direction))
        {
            let style = self.node.Style();
            let parallel = self.is_parallel_with_root_grid == (direction == kForRows);
            if parallel {
                !style.LogicalHeight().HasPercentOrStretch()
                    && !style.LogicalMinHeight().HasPercentOrStretch()
                    && !style.LogicalMaxHeight().HasPercentOrStretch()
            } else {
                !style.LogicalWidth().HasPercentOrStretch()
                    && !style.LogicalMinWidth().HasPercentOrStretch()
                    && !style.LogicalMaxWidth().HasPercentOrStretch()
            }
        } else {
            true
        };
        let fallback = if can_participate {
            None
        } else {
            Some(if self.BaselineGroup(direction) == BaselineGroup::kMajor {
                AxisEdge::kStart
            } else {
                AxisEdge::kEnd
            })
        };
        if direction == kForColumns {
            self.column_fallback_alignment = fallback;
        } else {
            self.row_fallback_alignment = fallback;
        }
    }
    // cpp: layoutng_grid/grid_item.cc:330-339
    pub fn UpdateSpan(
        &mut self,
        span: &GridSpan,
        direction: GridTrackSizingDirection,
        start_offset: u32,
        tracks: &GridLayoutTrackCollection,
    ) {
        self.resolved_position.SetSpan(span, direction);
        self.MaybeTranslateSpan(start_offset, direction);
        self.ResetPlacementIndices();
        self.ComputeSetIndices(tracks);
    }
    // cpp: layoutng_grid/grid_item.cc:341-381
    pub fn ComputeSetIndices(&mut self, tracks: &GridLayoutTrackCollection) {
        debug_assert!(!self.IsOutOfFlow());
        let direction = tracks.Direction();
        debug_assert!(self.MustCachePlacementIndices(direction));
        let start = self.StartLine(direction);
        let end = self.EndLine(direction);
        let range = self.RangeIndices(direction);
        if cfg!(debug_assertions) && range.begin != u32::MAX {
            debug_assert_eq!(tracks.RangeIndexFromGridLine(start), range.begin);
            debug_assert_eq!(tracks.RangeIndexFromGridLine(end - 1), range.end);
        }
        if range.begin == u32::MAX {
            debug_assert_eq!(range.end, u32::MAX);
            range.begin = tracks.RangeIndexFromGridLine(start);
            range.end = tracks.RangeIndexFromGridLine(end - 1);
        }
        debug_assert!(range.end < tracks.RangeCount());
        debug_assert!(range.begin <= range.end);
        let begin = tracks.RangeBeginSetIndex(range.begin);
        let end = tracks.RangeBeginSetIndex(range.end) + tracks.RangeSetCount(range.end);
        let set = if direction == kForColumns {
            &mut self.column_set_indices
        } else {
            &mut self.row_set_indices
        };
        set.begin = begin;
        set.end = end;
    }
    // cpp: layoutng_grid/grid_item.cc:454-469
    pub fn CalculateAvailableSize(
        &self,
        tracks: &GridLayoutTrackCollection,
        start_offset: Option<&mut LayoutUnit>,
    ) -> LayoutUnit {
        debug_assert!(!self.is_subgridded_to_parent_grid);
        debug_assert!(!self.IsOutOfFlow());
        let indices = self.SetIndices(tracks.Direction());
        if let Some(offset) = start_offset {
            *offset = tracks.GetSetOffset(indices.begin);
        }
        let available = tracks.CalculateSetSpanSizeRange(indices.begin, indices.end);
        if available.MightBeSaturated() {
            LayoutUnit::default()
        } else {
            available
        }
    }

    // cpp: layoutng/internal/grid_item.h:58-87
    pub fn Alignment(&self, direction: GridTrackSizingDirection) -> AxisEdge {
        if direction == kForColumns {
            self.column_fallback_alignment
                .unwrap_or(self.column_alignment)
        } else {
            self.row_fallback_alignment.unwrap_or(self.row_alignment)
        }
    }

    pub fn IsOverflowSafe(&self, direction: GridTrackSizingDirection) -> bool {
        if direction == kForColumns {
            self.column_fallback_alignment.is_some() || self.is_overflow_safe_for_columns
        } else {
            self.row_fallback_alignment.is_some() || self.is_overflow_safe_for_rows
        }
    }

    pub fn IsBaselineAligned(&self, direction: GridTrackSizingDirection) -> bool {
        matches!(
            self.Alignment(direction),
            AxisEdge::kFirstBaseline | AxisEdge::kLastBaseline
        )
    }

    pub fn IsBaselineSpecified(&self, direction: GridTrackSizingDirection) -> bool {
        matches!(
            if direction == kForColumns {
                self.column_alignment
            } else {
                self.row_alignment
            },
            AxisEdge::kFirstBaseline | AxisEdge::kLastBaseline
        )
    }

    pub fn IsLastBaselineSpecified(&self, direction: GridTrackSizingDirection) -> bool {
        (if direction == kForColumns {
            self.column_alignment
        } else {
            self.row_alignment
        }) == AxisEdge::kLastBaseline
    }

    // cpp: layoutng/internal/grid_item.h:109-128
    pub fn BaselineGroup(&self, direction: GridTrackSizingDirection) -> BaselineGroup {
        if direction == kForColumns {
            self.column_baseline_group
        } else {
            self.row_baseline_group
        }
    }

    pub fn BaselineWritingDirection(
        &self,
        direction: GridTrackSizingDirection,
    ) -> WritingDirectionMode {
        let mode = if direction == kForColumns {
            self.column_baseline_writing_mode
        } else {
            self.row_baseline_writing_mode
        };
        WritingDirectionMode::new(mode, TextDirection::kLtr)
    }

    pub fn SetIndices(&self, direction: GridTrackSizingDirection) -> &GridItemIndices {
        if direction == kForColumns {
            &self.column_set_indices
        } else {
            &self.row_set_indices
        }
    }

    // cpp: layoutng/internal/grid_item.h:130-145
    pub(crate) fn SetRange(&self, direction: GridTrackSizingDirection) -> std::ops::Range<usize> {
        let indices = self.SetIndices(direction);
        indices.begin as usize..indices.end as usize
    }

    pub fn RangeIndices(&mut self, direction: GridTrackSizingDirection) -> &mut GridItemIndices {
        if direction == kForColumns {
            &mut self.column_range_indices
        } else {
            &mut self.row_range_indices
        }
    }

    pub fn ResetPlacementIndices(&mut self) {
        self.column_range_indices = GridItemIndices::default();
        self.row_range_indices = GridItemIndices::default();
        self.column_set_indices = GridItemIndices::default();
        self.row_set_indices = GridItemIndices::default();
    }

    // cpp: layoutng/internal/grid_item.h:147-163
    pub fn MaybeTranslateSpan(
        &mut self,
        start_offset: u32,
        direction: GridTrackSizingDirection,
    ) -> &GridSpan {
        self.resolved_position
            .MaybeTranslateSpan(start_offset, direction)
    }

    pub fn Span(&self, direction: GridTrackSizingDirection) -> &GridSpan {
        self.resolved_position.Span(direction)
    }
    pub fn StartLine(&self, direction: GridTrackSizingDirection) -> u32 {
        self.resolved_position.StartLine(direction)
    }
    pub fn EndLine(&self, direction: GridTrackSizingDirection) -> u32 {
        self.resolved_position.EndLine(direction)
    }
    pub fn SpanSize(&self, direction: GridTrackSizingDirection) -> u32 {
        self.resolved_position.SpanSize(direction)
    }

    // cpp: layoutng/internal/grid_item.h:165-195
    pub fn IsSubgrid(&self) -> bool {
        self.has_subgridded_columns || self.has_subgridded_rows
    }
    pub fn IsConsideredForSizing(&self, direction: GridTrackSizingDirection) -> bool {
        if direction == kForColumns {
            self.is_considered_for_column_sizing
        } else {
            self.is_considered_for_row_sizing
        }
    }
    pub fn IsOppositeDirectionInRootGrid(&self, direction: GridTrackSizingDirection) -> bool {
        if direction == kForColumns {
            self.is_opposite_direction_in_root_grid_columns
        } else {
            self.is_opposite_direction_in_root_grid_rows
        }
    }
    pub fn MustCachePlacementIndices(&self, direction: GridTrackSizingDirection) -> bool {
        !self.is_subgridded_to_parent_grid
            || self.IsConsideredForSizing(direction)
            || self.MustConsiderGridItemsForSizing(direction)
    }
    pub fn MustConsiderGridItemsForSizing(&self, direction: GridTrackSizingDirection) -> bool {
        if direction == kForColumns {
            self.must_consider_grid_items_for_column_sizing
        } else {
            self.must_consider_grid_items_for_row_sizing
        }
    }
    pub fn IsOutOfFlow(&self) -> bool {
        !self.node.GetLayoutBox().is_null() && self.node.IsOutOfFlowPositioned()
    }

    // cpp: layoutng/internal/grid_item.h:197-234
    pub fn GetTrackSpanProperties(
        &self,
        direction: GridTrackSizingDirection,
    ) -> &TrackSpanProperties {
        if direction == kForColumns {
            &self.column_span_properties
        } else {
            &self.row_span_properties
        }
    }
    pub fn SetTrackSpanProperty(
        &mut self,
        property: PropertyId,
        direction: GridTrackSizingDirection,
    ) {
        if direction == kForColumns {
            self.column_span_properties.SetProperty(property)
        } else {
            self.row_span_properties.SetProperty(property)
        }
    }
    pub fn IsSpanningFlexibleTrack(&self, direction: GridTrackSizingDirection) -> bool {
        self.GetTrackSpanProperties(direction)
            .HasProperty(PropertyId::kHasFlexibleTrack)
    }
    pub fn IsSpanningIntrinsicTrack(&self, direction: GridTrackSizingDirection) -> bool {
        self.GetTrackSpanProperties(direction)
            .HasProperty(PropertyId::kHasIntrinsicTrack)
    }
    pub fn IsSpanningAutoMinimumTrack(&self, direction: GridTrackSizingDirection) -> bool {
        self.GetTrackSpanProperties(direction)
            .HasProperty(PropertyId::kHasAutoMinimumTrack)
    }
    pub fn IsSpanningFixedMinimumTrack(&self, direction: GridTrackSizingDirection) -> bool {
        self.GetTrackSpanProperties(direction)
            .HasProperty(PropertyId::kHasFixedMinimumTrack)
    }
    pub fn IsSpanningFixedMaximumTrack(&self, direction: GridTrackSizingDirection) -> bool {
        self.GetTrackSpanProperties(direction)
            .HasProperty(PropertyId::kHasFixedMaximumTrack)
    }

    // cpp: layoutng/internal/grid_item.h:236-256
    pub fn RelativeDirectionInSubgrid(
        &self,
        direction: GridTrackSizingDirection,
    ) -> GridTrackSizingDirection {
        debug_assert!(self.IsSubgrid());
        if self.is_parallel_with_root_grid == (direction == kForColumns) {
            kForColumns
        } else {
            kForRows
        }
    }
    pub fn RelativeDirectionFilterInSubgrid(
        &self,
        direction: Option<GridTrackSizingDirection>,
    ) -> Option<GridTrackSizingDirection> {
        debug_assert!(self.IsSubgrid());
        direction.map(|direction| self.RelativeDirectionInSubgrid(direction))
    }

    // cpp: layoutng/internal/grid_item.h:258-269
    pub fn ResetContributionSizes(&mut self) {
        self.contribution_sizes = Member::from_ptr(MakeGarbageCollected(
            GridItemDataVirtualItemContributions::default(),
        ));
    }
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.node);
        visitor.Trace(&self.contribution_sizes);
    }
}

impl foundation::Traceable for GridItemData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        Self::Trace(self, visitor);
    }
}

impl foundation::Traceable for GridItemDataVirtualItemContributions {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        Self::Trace(self, visitor);
    }
}
