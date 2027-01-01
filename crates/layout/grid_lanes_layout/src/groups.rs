//! Blink core/layout/grid_lanes/grid_lanes_node.cc:14-126,
//! grid_lanes_item_group.h:22-125, grid_lanes_layout_algorithm.cc:1830-1966.
//! One track pass borrows the direct items and owns every projected
//! descendant, group measurement and candidate position.
use crate::{
    algorithm::Base,
    contributions::{Contributions, Measurement},
    space::ChildSpace,
    Unsupported,
};
use foundation::{kIndefiniteSize, HashInts, LayoutUnit, MakeGarbageCollected, Member};
use grid_tracks::{
    items::{GridItemData, GridItems},
    lanes::LaneTracks,
    lines::GridLineResolver,
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    tracks::{GridRangeBuilder, GridSizingTrackCollection, GridTrackBaselines},
};
use layout_base::internal::{
    baseline_utils::BaselineGroup, layout_object_factory_set::GridSubgridItemMargins,
};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::GridSpan,
    grid_enums::GridTrackSizingDirection::{self, kForColumns},
    grid_track_list::GridTrackRepeatType,
};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct GroupKey {
    span: GridSpan,
    baseline: Option<BaselineGroup>,
}

// grid_lanes_item_group.h:35-54. Rust's map owns empty and deleted slots.
impl Hash for GroupKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let span = self.span.GetHash();
        state.write_u32(
            self.baseline
                .map_or(span, |group| HashInts(span, group as u32)),
        );
    }
}

impl GroupKey {
    fn new(item: &GridItemData, axis: GridTrackSizingDirection) -> Self {
        Self {
            span: *item.Span(axis),
            baseline: item
                .IsBaselineAligned(axis)
                .then(|| item.BaselineGroup(axis)),
        }
    }
}

struct ProjectedItem {
    item: GridItemData,
    margins: GridSubgridItemMargins,
}

#[derive(Clone, Copy)]
enum ItemIndex {
    Direct(u32),
    Projected(usize),
}

struct Sources<'a> {
    direct: &'a mut GridItems,
    projected: Vec<ProjectedItem>,
}

impl Sources<'_> {
    fn Get(&mut self, index: ItemIndex) -> (&mut GridItemData, GridSubgridItemMargins) {
        match index {
            ItemIndex::Direct(i) => (self.direct.At(i), GridSubgridItemMargins::default()),
            ItemIndex::Projected(i) => {
                let child = &mut self.projected[i];
                (&mut child.item, child.margins)
            }
        }
    }
}

struct ItemGroup {
    key: GroupKey,
    members: Vec<ItemIndex>,
    contributions: Contributions,
}

impl ItemGroup {
    // Blink grid_lanes_layout_algorithm.cc:1968-2004. Compute the shared
    // baseline first so that each member contributes its own baseline shim.
    fn Measure(&mut self, measure: &Measurement<'_>, sources: &mut Sources<'_>) {
        let mut shared = LayoutUnit::Min();
        if self.key.baseline.is_some() {
            for &index in &self.members {
                let (item, margins) = sources.Get(index);
                if let Some(baseline) = measure.Baseline(item, margins) {
                    shared = shared.max(baseline);
                }
            }
        }
        self.contributions = Contributions::new(shared);
        for &index in &self.members {
            let (item, margins) = sources.Get(index);
            measure.Add(item, margins, &mut self.contributions);
        }
    }
}

// A trial's zero-contribution tracks have no originating group.
#[derive(Default)]
struct VirtualItems {
    items: GridItems,
    groups: Vec<Option<u32>>,
}

impl VirtualItems {
    fn Append(&mut self, item: GridItemData, group: Option<u32>) {
        self.items.AppendItem(item);
        self.groups.push(group);
    }
}

pub(super) struct Groups<'a> {
    sources: Sources<'a>,
    subgrids: Vec<u32>,
    repetitions: u32,
    index: HashMap<GroupKey, usize>,
    ordered: Vec<ItemGroup>,
    candidates: Option<VirtualItems>,
    axis: GridTrackSizingDirection,
    pub offset: u32,
    end: u32,
    unplaced: u32,
    auto_fit: Option<GridSpan>,
    pub intrinsic_repeat: bool,
}

impl<'a> Groups<'a> {
    pub fn Collect(
        items: &'a mut GridItems,
        style: &ComputedStyle,
        axis: GridTrackSizingDirection,
        repetitions: u32,
        intrinsic_repeat: bool,
    ) -> Self {
        let resolver = GridLineResolver::for_grid_lanes(style, repetitions);
        let list = style.TemplateTracks(axis).GetTrackList();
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
        let mut offset = 0;
        for item in items.DirectItemsMut() {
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
            sources: Sources {
                direct: items,
                projected: Vec::new(),
            },
            subgrids: Vec::new(),
            repetitions,
            index: HashMap::new(),
            ordered: Vec::new(),
            candidates: None,
            axis,
            offset,
            end: offset + resolver.ExplicitGridTrackCount(axis),
            unplaced: 0,
            auto_fit,
            intrinsic_repeat,
        };
        let direct_count = groups.sources.direct.DirectItems().len() as u32;
        for index in 0..direct_count {
            let item = groups.sources.direct.At(index);
            let span = *item.MaybeTranslateSpan(offset, axis);
            let end = if span.IsIndefinite() {
                groups.unplaced = groups.unplaced.saturating_add(span.SpanSize());
                span.SpanSize()
            } else {
                span.EndLine()
            };
            groups.end = groups.end.max(end);
            if item.IsSubgrid() {
                groups.subgrids.push(index);
            }
            let key = GroupKey::new(item, axis);
            groups.Add(key, ItemIndex::Direct(index));
        }
        groups
    }

    pub fn IsEmpty(&self) -> bool {
        self.sources.direct.IsEmpty()
    }

    // Visit groups in first-item order even after Grid projects a descendant
    // into an existing group.
    fn Add(&mut self, key: GroupKey, index: ItemIndex) {
        let group = self.index.entry(key).or_insert_with(|| {
            self.ordered.push(ItemGroup {
                key,
                members: Vec::new(),
                contributions: Contributions::default(),
            });
            self.ordered.len() - 1
        });
        self.ordered[*group].members.push(index);
    }

    pub fn EnsureTrackCoverage(&self, ranges: &mut GridRangeBuilder<'_>) {
        // Single-track, zero-contribution virtual items in the trial pass
        // make each growth limit individually addressable.
        // Split only the ranges a subgrid can inherit. An automatic
        // subgrid can land anywhere. Overlapping spans share boundaries.
        let mut spans = Vec::new();
        if self.intrinsic_repeat && !self.IsEmpty() {
            spans.push((0, self.end));
        } else {
            for &index in &self.subgrids {
                let span = self.sources.direct.AtConst(index).Span(self.axis);
                if span.IsIndefinite() {
                    spans.clear();
                    spans.push((0, self.end));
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
        for group in &self.ordered {
            for span in self.Positions(group.key.span) {
                ranges.EnsureUncachedTrackCoverage(span.StartLine(), span.SpanSize());
            }
        }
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
            layout_object_factory_set::GridSubgridItemsRequest, layout_pass_scope::LayoutPassScope,
        };
        if self.subgrids.is_empty() {
            return;
        }
        let axis = tracks.Direction();
        let columns = axis == kForColumns;
        let mut containing = *available;
        if columns {
            containing.inline_size = kIndefiniteSize;
        } else {
            containing.block_size = kIndefiniteSize;
        }
        for index in std::mem::take(&mut self.subgrids) {
            let mut owner = self.sources.direct.AtConst(index).clone();
            if owner.is_auto_placed {
                let span = tracks.InitialSubgridSpan(owner.Span(axis).SpanSize());
                owner.resolved_position.SetSpan(&span, axis);
            }
            owner.ComputeSetIndices(tracks);
            let space = ChildSpace::Tracks(tracks).Build(
                base,
                &owner,
                containing,
                LayoutResultCacheSlot::kMeasure,
                LogicalSize::new(kIndefiniteSize, kIndefiniteSize),
            );
            LayoutPassScope::WithAlgorithms(|installed| {
                let Some(grid) = installed.grid.as_deref() else {
                    Unsupported("Grid Lanes subgrid requires the Grid package");
                };
                grid.VisitSubgridItems(GridSubgridItemsRequest {
                    space: &space,
                    visit: &mut |node, parent, span, extra| {
                        let mut item = GridItemData::new(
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
                        if for_sizing {
                            let key = GroupKey::new(&item, axis);
                            self.Add(key, ItemIndex::Projected(self.sources.projected.len()));
                        }
                        self.sources.projected.push(ProjectedItem {
                            item,
                            margins: extra,
                        });
                    },
                });
            });
        }
    }

    // Blink grid_lanes_layout_algorithm.cc:1898-1964. Explicit items occupy their own span. An automatic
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

    fn BuildVirtualItems(&mut self) -> VirtualItems {
        let axis = self.axis;
        let mut result = VirtualItems::default();
        if self.intrinsic_repeat && !self.ordered.is_empty() {
            for start in 0..self.end {
                let mut item = GridItemData::default();
                item.resolved_position.SetSpan(
                    &GridSpan::TranslatedDefiniteGridSpan(start, start + 1),
                    axis,
                );
                result.Append(item, None);
            }
        }
        for (index, group) in self.ordered.iter().enumerate() {
            let (first, _) = self.sources.Get(group.members[0]);
            let template = GridItemData {
                column_alignment: first.column_alignment,
                column_baseline_group: first.column_baseline_group,
                row_alignment: first.row_alignment,
                row_baseline_group: first.row_baseline_group,
                ..GridItemData::default()
            };
            for span in self.Positions(group.key.span) {
                let mut item = template.clone();
                item.resolved_position.SetSpan(&span, axis);
                result.Append(item, Some(index as u32));
            }
        }
        result
    }

    // Blink grid_lanes_layout_algorithm.cc:1968-2004,2207-2230.
    // A second row pass keeps each position, but measures the group again
    // against the now definite available size.
    pub fn ComputeUsedTrackSizes(
        &mut self,
        base: &Base,
        available: &LogicalSize,
        constraint: SizingConstraint,
        algorithm: &GridTrackSizingAlgorithm,
        tracks: &mut GridSizingTrackCollection,
    ) {
        if self.candidates.is_none() {
            if !self.subgrids.is_empty() {
                let initial = LaneTracks::ForMeasure(&tracks.base, self.repetitions, self.offset);
                self.CollectSubgriddedItems(base, available, &initial, true);
            }
            self.candidates = Some(self.BuildVirtualItems());
        }
        let VirtualItems { items, groups } = self.candidates.as_mut().unwrap();
        GridTrackSizingAlgorithm::CacheGridItemsProperties(&tracks.base, items);
        let axis = self.axis;
        let measure = Measurement::new(base, available, constraint, axis);
        let mut baselines = GridTrackBaselines::default();
        for group in &mut self.ordered {
            if group.key.baseline.is_some() && baselines.major.is_empty() {
                baselines.Reset(tracks.base.GetSetCount());
            }
            group.Measure(&measure, &mut self.sources);
        }
        if !baselines.major.is_empty() {
            for (item, &group) in items.DirectItems().zip(groups.iter()) {
                let Some(group) = group else {
                    continue;
                };
                if item.IsBaselineAligned(axis) {
                    let sizes = &self.ordered[group as usize].contributions;
                    baselines.SetTrackBaseline(item, axis, sizes.SharedBaseline());
                }
            }
        }
        algorithm.ComputeUsedTrackSizes(
            &mut |kind, index, item, geometry| {
                let Some(group) = groups[index as usize] else {
                    return LayoutUnit::new();
                };
                self.ordered[group as usize]
                    .contributions
                    .Size(kind, item, geometry, &baselines)
            },
            tracks,
            items,
            self.intrinsic_repeat,
        );
    }

    // Blink grid_lanes_layout_algorithm.cc:2560-2579,2917-2977. Fixed
    // tracks can skip sizing altogether and still need projected baselines.
    pub fn CollectBaselines(
        &mut self,
        base: &Base,
        available: &LogicalSize,
        tracks: &mut LaneTracks,
    ) {
        self.CollectSubgriddedItems(base, available, tracks, false);
        let axis = self.axis;
        let mut projected = self
            .sources
            .projected
            .iter_mut()
            .filter(|p| p.item.IsBaselineSpecified(axis) && p.item.IsConsideredForSizing(axis))
            .peekable();
        if projected.peek().is_none() && !self.ordered.iter().any(|g| g.key.baseline.is_some()) {
            return;
        }
        let mut baselines =
            crate::algorithm::CollectTrackBaselines(base, self.sources.direct, tracks);
        let measure = Measurement::new(base, available, SizingConstraint::kLayout, axis);
        for child in projected {
            measure.StoreBaseline(&mut child.item, child.margins, tracks, &mut baselines);
        }
        tracks.baselines = Member::from_ptr(MakeGarbageCollected(baselines));
    }
}
