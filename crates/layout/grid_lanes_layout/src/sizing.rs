//! Grid-axis track sizing. Blink core/layout/grid_lanes/grid_lanes_node.cc:14-115,
//! grid_lanes_layout_algorithm.cc:43-75,1830-1966,2595-2656,2884-2916,3020-3134.
use crate::{
    algorithm::Base,
    contributions::{ContributionSize, MeasureGroups},
    space::ChildSpace,
    Unsupported,
};
use foundation::{
    kIndefiniteSize, HashMap, LayoutUnit, MakeGarbageCollected, Member, MinimumValueForLength,
};
use grid_tracks::{
    contributions::NeedsAdditionalLayoutPass,
    groups::{
        GridLanesItemGroup, GridLanesItemGroupMap, GridLanesItemGroupProperties, VirtualItems,
    },
    items::{
        GridItemData, GridItemDataComputeSetIndicesProvider, GridItemDataNewProvider, GridItems,
    },
    lanes::LaneTracks,
    lines::GridLineResolver,
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    track_style::{
        CalculateAutomaticRepetitions, ComputeAvailableSizes, GridRangeBuilderNew,
        GridSizingTrackCollectionBuildSets,
    },
    tracks::GridSizingTrackCollection,
};
use layout_base::internal::length_utils::{ClampIntrinsicBlockSize, ComputeBlockSizeForFragment};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::GridSpan,
    grid_enums::GridTrackSizingDirection::{self, kForColumns, kForRows},
    grid_track_list::GridTrackRepeatType,
    grid_track_size::{GridTrackSize, GridTrackSizeHashTraits},
};

pub(super) fn Axis(size: &LogicalSize, direction: GridTrackSizingDirection) -> LayoutUnit {
    if direction == kForColumns {
        size.inline_size
    } else {
        size.block_size
    }
}

// Blink core/layout/length_utils.cc:1376-1398. Percentages resolve
// against the grid axis. 'normal' resolves to the computed font size.
pub(super) fn Tolerance(style: &ComputedStyle, available: &LogicalSize) -> LayoutUnit {
    let tolerance = style.GetFlowTolerance();
    if tolerance.IsNormal() {
        LayoutUnit::from_signed(style.GetFontDescription().ComputedPixelSize())
    } else if tolerance.IsInfinite() {
        LayoutUnit::Max()
    } else {
        MinimumValueForLength(
            tolerance.GetLength(),
            Axis(available, style.GridLanesTrackSizingDirection()).ClampIndefiniteToZero(),
        )
    }
}

pub(super) struct SizedTracks {
    pub tracks: LaneTracks,
    pub intrinsic_block_size: LayoutUnit,
}

pub(super) fn SizeTracks(
    base: &Base,
    items: &mut GridItems,
    constraint: SizingConstraint,
) -> SizedTracks {
    let style = base.Style();
    let axis = style.GridLanesTrackSizingDirection();
    let list = style.TemplateTracks(axis).GetTrackList();

    let mut available = *base.ChildAvailableSize();
    let mut min = available;
    let mut max = available;
    ComputeAvailableSizes(
        base.BorderScrollbarPadding(),
        base.Node(),
        base.GetConstraintSpace(),
        &base.container_builder_,
        &mut available,
        &mut min,
        &mut max,
    );
    let sizing = TrackSizing {
        base,
        axis,
        constraint,
    };
    // Blink grid_lanes_layout_algorithm.cc:3080-3129. A Grid Lanes
    // container has no inherited span for repeating subgrid line names.
    let repetitions = if list.HasAutoRepeater() && !list.IsSubgriddedAxis() {
        let intrinsic = list
            .HasIntrinsicSizedRepeater()
            .then(|| sizing.IntrinsicRepeatSizes(items, &available, &min));
        let count = CalculateAutomaticRepetitions(
            list,
            GridTrackSizingAlgorithm::CalculateGutterSize(style, &available, axis),
            Axis(&available, axis),
            Axis(&min, axis),
            Axis(&max, axis),
            intrinsic.as_ref(),
        );
        if count == 0 {
            Unsupported("Grid Lanes intrinsic tracks outside an automatic repetition");
        }
        count
    } else {
        0
    };
    let mut pass = sizing.Build(items, repetitions, false);
    sizing.Resolve(&mut pass, &available, &min);
    let tracks = &pass.tracks;

    // Blink grid_lanes_layout_algorithm.cc:2466-2556. Resolve percentage
    // rows, gaps and flexible rows against the first pass's used height.
    // Keep the original intrinsic height and auto-repeat count.
    // Chromium 156 grid_lanes_layout_algorithm.cc:2643-2650. Empty row
    // tracks still define grid lines but contribute no intrinsic height.
    let intrinsic_block_size = if axis == kForRows && !items.IsEmpty() {
        tracks.base.CalculateSetSpanSize()
    } else {
        LayoutUnit::new()
    };
    if axis == kForRows
        && (available.block_size == kIndefiniteSize
            || (!style.AspectRatio().IsAuto()
                && !style.IsOverflowValueScrollableBlock()
                && style.LogicalMinHeight().HasAuto()))
    {
        let space = base.GetConstraintSpace();
        let edges = base.BorderScrollbarPadding();
        let inline = base.container_builder_.InlineSize();
        let intrinsic = ClampIntrinsicBlockSize(
            space,
            base.Node(),
            base.GetBreakToken(),
            edges,
            intrinsic_block_size + edges.BlockSum(),
            None,
        );
        let height = ComputeBlockSizeForFragment(
            space,
            base.Node(),
            base.BorderPadding(),
            intrinsic,
            inline,
            kIndefiniteSize,
        );
        available.block_size = (height - edges.BlockSum()).ClampNegativeToZero();
        min.block_size = available.block_size;
        if NeedsAdditionalLayoutPass(
            style,
            space,
            base.Node(),
            base.BorderPadding(),
            tracks,
            inline,
        ) {
            sizing.Resolve(&mut pass, &available, &min);
        } else {
            Finalize(base, &mut pass.tracks, &available);
        }
    }
    // Blink grid_lanes_layout_algorithm.cc:2560-2579,2917-2977.
    // Collect only after the final geometry is known, including in Measure.
    let mut tracks = LaneTracks::new(pass.tracks.base, repetitions, pass.groups.offset);
    let groups = &mut pass.groups;
    // Definite tracks skip intrinsic measurement. Grid still resolves the
    // positions of descendants that can contribute to the final baseline.
    groups.CollectSubgriddedItems(base, &available, &tracks, false);
    if !groups.baseline_items.is_empty()
        || groups
            .keys
            .iter()
            .any(|key| key.GetBaselineGroup().is_some())
    {
        let mut baselines = crate::algorithm::CollectTrackBaselines(base, items, &tracks);
        crate::contributions::StoreSubgriddedItemBaselines(
            base,
            &available,
            &tracks,
            &groups.baseline_items,
            &groups.extra_margins,
            &mut baselines,
        );
        tracks.baselines = Member::from_ptr(MakeGarbageCollected(baselines));
    }
    SizedTracks {
        tracks,
        intrinsic_block_size,
    }
}

struct TrackSizing<'a> {
    base: &'a Base,
    axis: GridTrackSizingDirection,
    constraint: SizingConstraint,
}

struct TrackPass {
    tracks: GridSizingTrackCollection,
    groups: Groups,
    candidates: Option<VirtualItems>,
}

impl TrackSizing<'_> {
    // Blink grid_lanes_node.cc:318-342, grid_lanes_layout_algorithm.cc:3020-3134.
    // One repetition estimates line-dependent spans. The trial grid then
    // covers every possible placement, including explicitly placed items.
    fn IntrinsicRepeatSizes(
        &self,
        items: &mut GridItems,
        available: &LogicalSize,
        min: &LogicalSize,
    ) -> HashMap<GridTrackSize, LayoutUnit, GridTrackSizeHashTraits> {
        let style = self.base.Style();
        let list = style.TemplateTracks(self.axis).GetTrackList();
        let resolver = GridLineResolver::for_grid_lanes(style, 1);
        let largest = (0..items.Size())
            .map(|i| {
                resolver
                    .ResolveGridPositionsFromStyle(items.AtConst(i).node.Style(), self.axis)
                    .SpanSize()
            })
            .max()
            .unwrap_or(0);
        let width = list.AutoRepeatTrackCount();
        let count = 2 + largest.saturating_sub(2) / width;
        let mut pass = self.Build(items, count, true);
        self.Resolve(&mut pass, available, min);

        let mut sizes = HashMap::<GridTrackSize, LayoutUnit, GridTrackSizeHashTraits>::default();
        let start = list.TrackCountBeforeAutoRepeat();
        // Blink excludes the last trial track. With no items only one
        // expansion is needed to register the zero-sized definitions.
        let end = if items.IsEmpty() {
            width
        } else {
            count * width - 1
        };
        for i in 0..end {
            let size = if items.IsEmpty() {
                LayoutUnit::new()
            } else {
                let set = &pass.tracks.sets_[(start + i) as usize];
                debug_assert_eq!(set.track_count, 1);
                set.GrowthLimit()
            };
            let definition = list.RepeatTrackSize(list.AutoRepeatTrackIndex(), i % width);
            sizes
                .entry(definition.clone())
                .and_modify(|v| *v = (*v).max(size))
                .or_insert(size);
        }
        sizes
    }

    fn Build(&self, items: &mut GridItems, repetitions: u32, intrinsic_repeat: bool) -> TrackPass {
        let axis = self.axis;
        let style = self.base.Style();
        let list = style.TemplateTracks(axis).GetTrackList();
        let resolver = GridLineResolver::for_grid_lanes(style, repetitions);
        let auto_fit = if !intrinsic_repeat
            && list.HasAutoRepeater()
            && list.RepeatType(list.AutoRepeatTrackIndex()) == GridTrackRepeatType::kAutoFit
        {
            let start = list.TrackCountBeforeAutoRepeat();
            Some(GridSpan::TranslatedDefiniteGridSpan(
                start,
                start + repetitions,
            ))
        } else {
            None
        };
        let groups = Groups::Collect(items, &resolver, axis, auto_fit, intrinsic_repeat);
        let mut ranges = GridRangeBuilderNew(style, axis, repetitions, groups.offset);
        // Single-track, zero-contribution virtual items in the trial pass
        // make each growth limit individually addressable.
        // Split only the ranges a subgrid can inherit. An automatic
        // subgrid can land anywhere. Overlapping spans share boundaries.
        let mut spans = Vec::new();
        if intrinsic_repeat && !items.IsEmpty() {
            spans.push((0, groups.end));
        } else {
            for member in &groups.subgrids {
                let span = unsafe { &*member.Get() }.Span(axis);
                if span.IsIndefinite() {
                    spans.clear();
                    spans.push((0, groups.end));
                    break;
                }
                spans.push((span.StartLine(), span.EndLine()));
            }
            spans.sort_unstable();
        }
        let mut covered = 0;
        for (start, end) in spans {
            for line in start.max(covered)..end {
                ranges.EnsureUncachedTrackCoverage(line, 1);
            }
            covered = covered.max(end);
        }
        for key in &groups.keys {
            for span in groups.Positions(*key.Span()) {
                ranges.EnsureUncachedTrackCoverage(span.StartLine(), span.SpanSize());
            }
        }
        TrackPass {
            tracks: GridSizingTrackCollection::new(
                ranges.FinalizeRanges(intrinsic_repeat),
                axis,
                true,
            ),
            groups,
            candidates: None,
        }
    }

    fn Resolve(&self, pass: &mut TrackPass, available: &LogicalSize, min: &LogicalSize) {
        let TrackPass {
            tracks,
            groups,
            candidates,
        } = pass;
        let style = self.base.Style();
        GridSizingTrackCollectionBuildSets(tracks, style, available);
        if tracks.base.HasNonDefiniteTrack() {
            let algorithm = GridTrackSizingAlgorithm::new(style, available, min, self.constraint);
            // Definite tracks need only the range boundaries. Percentage
            // rows can resolve twice using the same virtual items.
            let edges = self.base.BorderScrollbarPadding();
            tracks.CacheInitializedSetsGeometry(if self.axis == kForColumns {
                edges.inline_start
            } else {
                edges.block_start
            });
            let candidates = candidates.get_or_insert_with(|| {
                if !groups.subgrids.is_empty() {
                    let initial =
                        LaneTracks::ForMeasure(&tracks.base, groups.repetitions, groups.offset);
                    groups.CollectSubgriddedItems(self.base, available, &initial, true);
                }
                groups.BuildVirtualItems(self.axis)
            });
            let items = unsafe { &mut *candidates.items.Get() };
            GridTrackSizingAlgorithm::CacheGridItemsProperties(&tracks.base, items);
            let baselines = MeasureGroups(
                self.base,
                available,
                self.constraint,
                &candidates.item_groups,
                &groups.extra_margins,
                items,
                &tracks.base,
            );
            algorithm.ComputeUsedTrackSizes(
                &mut |kind, item, geometry| ContributionSize(kind, item, geometry, &baselines),
                tracks,
                items,
                groups.intrinsic_repeat,
            );
        }
        if !groups.intrinsic_repeat {
            Finalize(self.base, tracks, available);
        }
    }
}

fn Finalize(base: &Base, tracks: &mut GridSizingTrackCollection, available: &LogicalSize) {
    let first = GridTrackSizingAlgorithm::ComputeFirstSetGeometry(
        tracks,
        base.Style(),
        available,
        base.BorderScrollbarPadding(),
    );
    tracks.FinalizeSetsGeometry(first.start_offset, first.gutter_size);
}

// Blink grid_lanes_node.cc:33-126. Keep group iteration in first-item
// order. Each member refers to the original item, including dependency bits.
pub(super) type SubgridMargins = std::collections::HashMap<
    *const GridItemData,
    layout_base::internal::layout_object_factory_set::GridSubgridItemMargins,
>;

struct Groups {
    extra_margins: SubgridMargins,
    subgrids: Vec<Member<GridItemData>>,
    baseline_items: Vec<Member<GridItemData>>,
    repetitions: u32,
    members: GridLanesItemGroupMap,
    keys: Vec<GridLanesItemGroupProperties>,
    offset: u32,
    end: u32,
    unplaced: u32,
    auto_fit: Option<GridSpan>,
    intrinsic_repeat: bool,
}

impl Groups {
    fn Collect(
        items: &mut GridItems,
        resolver: &GridLineResolver,
        axis: GridTrackSizingDirection,
        auto_fit: Option<GridSpan>,
        intrinsic_repeat: bool,
    ) -> Self {
        let mut offset = 0;
        for index in 0..items.Size() {
            let item = items.At(index);
            // A preceding intrinsic pass can have placed items on a
            // different expansion of an auto-repeat.
            item.ResetPlacementIndices();
            let span = resolver.ResolveGridPositionsFromStyle(item.node.Style(), axis);
            item.is_auto_placed = span.IsIndefinite();
            if !item.is_auto_placed {
                offset = offset.max((-span.UntranslatedStartLine()).max(0) as u32);
            }
            item.resolved_position.SetSpan(&span, axis);
        }
        let mut groups = Self {
            extra_margins: SubgridMargins::default(),
            subgrids: Vec::new(),
            baseline_items: Vec::new(),
            repetitions: resolver.AutoRepetitions(axis),
            members: GridLanesItemGroupMap::default(),
            keys: Vec::new(),
            offset,
            end: offset + resolver.ExplicitGridTrackCount(axis),
            unplaced: 0,
            auto_fit,
            intrinsic_repeat,
        };
        for index in 0..items.Size() {
            let item = items.At(index);
            let span = *item.MaybeTranslateSpan(offset, axis);
            let end = if span.IsIndefinite() {
                groups.unplaced = groups.unplaced.saturating_add(span.SpanSize());
                span.SpanSize()
            } else {
                span.EndLine()
            };
            groups.end = groups.end.max(end);
            let subgrid = item.IsSubgrid();
            let member = *items.GetMember(index);
            if subgrid {
                groups.subgrids.push(member);
            }
            groups.Add(member, span, axis);
        }
        groups
    }

    fn Add(
        &mut self,
        member: Member<GridItemData>,
        span: GridSpan,
        axis: GridTrackSizingDirection,
    ) {
        let item = unsafe { &*member.Get() };
        let baseline = item
            .IsBaselineAligned(axis)
            .then(|| item.BaselineGroup(axis));
        let key = GridLanesItemGroupProperties::new(&span, baseline);
        let members = self.members.entry(key).or_default();
        if members.is_empty() {
            self.keys.push(key);
        }
        members.push(member);
    }

    // Blink grid_lanes_node.cc:58-85,247-281. Grid projects the descendants
    // onto the resolved span. Count the outer item only once for auto-fit.
    fn CollectSubgriddedItems(
        &mut self,
        base: &Base,
        available: &LogicalSize,
        tracks: &LaneTracks,
        for_sizing: bool,
    ) {
        use layout_base::internal::{
            constraint_space::LayoutResultCacheSlot,
            layout_object_factory_set::GridSubgridItemsRequest,
        };
        if self.subgrids.is_empty() {
            return;
        }
        let algorithms = layout_base::internal::layout_pass_scope::LayoutPassScope::Algorithms();
        let Some(grid) = (unsafe { algorithms.as_ref() }).and_then(|set| set.grid.as_deref())
        else {
            Unsupported("Grid Lanes subgrid requires the Grid package");
        };
        let axis = tracks.Direction();
        let columns = axis == kForColumns;
        let mut containing = *available;
        if columns {
            containing.inline_size = kIndefiniteSize;
        } else {
            containing.block_size = kIndefiniteSize;
        }
        for member in std::mem::take(&mut self.subgrids) {
            let mut owner = unsafe { &*member.Get() }.clone();
            if owner.is_auto_placed {
                let span = tracks.InitialSubgridSpan(owner.Span(axis).SpanSize());
                owner.resolved_position.SetSpan(&span, axis);
            }
            GridItemDataComputeSetIndicesProvider(&mut owner, tracks);
            let space = ChildSpace::Tracks(tracks).Build(
                base,
                &owner,
                containing,
                LayoutResultCacheSlot::kMeasure,
                LogicalSize::new(kIndefiniteSize, kIndefiniteSize),
            );
            grid.VisitSubgridItems(GridSubgridItemsRequest {
                space: &space,
                visit: &mut |node, parent, span, extra| {
                    let mut item = GridItemDataNewProvider(
                        node.clone(),
                        parent,
                        base.Style(),
                        columns,
                        !columns,
                    );
                    item.is_subgridded_to_parent_grid = true;
                    item.is_auto_placed = span.IsIndefinite();
                    item.resolved_position.SetSpan(&span, axis);
                    let baseline =
                        item.IsBaselineSpecified(axis) && item.IsConsideredForSizing(axis);
                    if !for_sizing && !baseline {
                        return;
                    }
                    let member = Member::from_ptr(MakeGarbageCollected(item));
                    self.extra_margins.insert(member.Get(), extra);
                    if baseline {
                        self.baseline_items.push(member);
                    }
                    if for_sizing {
                        self.Add(member, span, axis);
                    }
                },
            });
        }
    }

    // Lines 1898-1964. Explicit items occupy their own span. An automatic
    // group's copies slide across every possible start. In auto-fit the
    // sum of automatic spans limits coverage inside the repeat range.
    fn Positions(&self, span: GridSpan) -> impl Iterator<Item = GridSpan> + '_ {
        let width = span.SpanSize();
        let lines = if span.IsIndefinite() || self.intrinsic_repeat {
            0..=self.end - width
        } else {
            span.StartLine()..=span.StartLine()
        };
        lines
            .map(move |start| GridSpan::TranslatedDefiniteGridSpan(start, start + width))
            .filter(move |candidate| {
                !span.IsIndefinite()
                    || candidate.StartLine() == 0
                    || candidate.EndLine() <= self.unplaced
                    || !self.auto_fit.is_some_and(|fit| candidate.Intersects(fit))
            })
    }

    fn BuildVirtualItems(&mut self, axis: GridTrackSizingDirection) -> VirtualItems {
        let mut result = VirtualItems::default();
        let virtual_items = unsafe { &mut *result.items.Get() };
        if self.intrinsic_repeat && !self.keys.is_empty() {
            let mut zero = GridItemData::default();
            zero.ResetContributionSizes();
            for start in 0..self.end {
                let mut item = zero.clone();
                item.resolved_position.SetSpan(
                    &GridSpan::TranslatedDefiniteGridSpan(start, start + 1),
                    axis,
                );
                virtual_items.AppendItem(MakeGarbageCollected(item));
            }
        }
        for &key in &self.keys {
            let group = GridLanesItemGroup::new(self.members.Take(&key), key);
            let first = unsafe { &*group.items[0].Get() };
            for span in self.Positions(*key.Span()) {
                let mut item = GridItemData {
                    column_alignment: first.column_alignment,
                    column_baseline_group: first.column_baseline_group,
                    row_alignment: first.row_alignment,
                    row_baseline_group: first.row_baseline_group,
                    contribution_sizes: group.contribution_sizes,
                    ..GridItemData::default()
                };
                item.resolved_position.SetSpan(&span, axis);
                virtual_items.AppendItem(MakeGarbageCollected(item));
            }
            result
                .item_groups
                .push(Member::from_ptr(MakeGarbageCollected(group)));
        }
        result
    }
}
