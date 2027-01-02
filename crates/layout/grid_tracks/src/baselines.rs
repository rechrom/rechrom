use crate::contributions::GetLogicalBaseline;
use crate::items::GridItemData;
use crate::tracks::GridLayoutTrackCollection;
use font_engine::description::FontBaseline;
use foundation::{LayoutUnit, Vector, Visitor};
use layout_base::internal::baseline_utils::BaselineGroup;
use layout_base::internal::layout_object_factory_set::GridBaselineMargin;
use layout_base::logical_box_fragment::LogicalBoxFragment;
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_style::style::grid_area::GridArea;
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, kForColumns, kForRows};

// Blink core/layout/grid/grid_track_collection.h:87-108. Both groups
// have the same set domain and are always reset or projected together.
#[derive(Clone, Copy, PartialEq)]
struct SetBaselines {
    major: LayoutUnit,
    minor: LayoutUnit,
}

impl Default for SetBaselines {
    fn default() -> Self {
        Self {
            major: LayoutUnit::Min(),
            minor: LayoutUnit::Min(),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct GridTrackBaselines {
    sets: Vector<SetBaselines>,
}

impl foundation::Traceable for GridTrackBaselines {
    fn Trace(&self, _visitor: &mut Visitor<'_>) {}
}

impl GridTrackBaselines {
    pub fn Reset(&mut self, set_count: u32) {
        self.sets.clear();
        self.sets
            .resize(set_count as usize, SetBaselines::default());
    }

    pub fn IsEmpty(&self) -> bool {
        self.sets.is_empty()
    }

    // Blink grid_track_collection.cc:863-927. Read in child order. Exchanging
    // the groups first lets both adjustments stay in the child's coordinates.
    pub(crate) fn Project(
        &self,
        indices: impl ExactSizeIterator<Item = usize>,
        opposite: bool,
        start: LayoutUnit,
        end: LayoutUnit,
        half_delta: LayoutUnit,
    ) -> Self {
        let count = indices.len();
        let sets = indices
            .enumerate()
            .map(|(i, index)| {
                let SetBaselines {
                    mut major,
                    mut minor,
                } = self.sets[index];
                if opposite {
                    std::mem::swap(&mut major, &mut minor);
                }
                // Blink subtracts even from a missing baseline. Keep LayoutUnit's
                // saturating arithmetic for reversed spans and negative margins.
                major -= if i == 0 { start } else { half_delta };
                minor -= if i + 1 == count { end } else { half_delta };
                SetBaselines { major, minor }
            })
            .collect();
        Self { sets }
    }

    // Blink grid_layout_utils.cc:102-143. A spanning item shares the first
    // set for the major group and the last set for the minor group.
    pub fn GetTrackBaseline(
        &self,
        item: &GridItemData,
        direction: GridTrackSizingDirection,
    ) -> LayoutUnit {
        let (index, group) = item.BaselineSet(direction);
        let entry = self.sets.get(index).copied().unwrap_or_default();
        match group {
            BaselineGroup::kMajor => entry.major,
            BaselineGroup::kMinor => entry.minor,
        }
    }

    pub fn SetTrackBaseline(
        &mut self,
        item: &GridItemData,
        direction: GridTrackSizingDirection,
        candidate: LayoutUnit,
    ) {
        let (index, group) = item.BaselineSet(direction);
        let value = match group {
            BaselineGroup::kMajor => &mut self.sets[index].major,
            BaselineGroup::kMinor => &mut self.sets[index].minor,
        };
        *value = (*value).max(candidate);
    }

    // Blink grid_layout_utils.cc:164-181.
    pub fn StoreItemBaseline(
        &mut self,
        item: &mut GridItemData,
        direction: GridTrackSizingDirection,
        fragment: &LogicalBoxFragment,
        extra: LayoutUnit,
    ) {
        item.SetAlignmentFallback(direction, fragment.FirstBaseline().is_none());
        let baseline = GetLogicalBaseline(
            fragment,
            item.parent_grid_font_baseline,
            item.IsLastBaselineSpecified(direction),
        );
        self.SetTrackBaseline(item, direction, extra + baseline);
    }
}

impl GridItemData {
    fn BaselineSet(&self, direction: GridTrackSizingDirection) -> (usize, BaselineGroup) {
        let indices = self.SetIndices(direction);
        let group = self.BaselineGroup(direction);
        let index = match group {
            BaselineGroup::kMajor => indices.begin,
            BaselineGroup::kMinor => indices.end.wrapping_sub(1),
        };
        (index as usize, group)
    }

    // Blink grid_layout_utils.cc:144-163. Choose the baseline group and
    // margin edge on the requesting axis. Only the set indices are local
    // to the containing subgrid, whose tracks can be orthogonal.
    pub fn TrackBaselineMargin(
        &self,
        direction: GridTrackSizingDirection,
        tracks: &GridLayoutTrackCollection,
    ) -> GridBaselineMargin {
        let indices = self.SetIndices(tracks.Direction());
        let extra = if self.BaselineGroup(direction) == BaselineGroup::kMajor {
            tracks.StartExtraMargin(indices.begin)
        } else {
            tracks.EndExtraMargin(indices.end)
        };
        GridBaselineMargin {
            extra,
            is_last: self.IsLastBaselineSpecified(direction),
        }
    }

    pub fn BaselineMargin(
        &self,
        direction: GridTrackSizingDirection,
        margins: &BoxStrut,
    ) -> LayoutUnit {
        GridBaselineMargin {
            is_last: self.IsLastBaselineSpecified(direction),
            ..Default::default()
        }
        .Resolve(margins)
    }

    pub fn GetExtraMarginForBaseline(
        &self,
        direction: GridTrackSizingDirection,
        margins: &BoxStrut,
        tracks: &GridLayoutTrackCollection,
    ) -> LayoutUnit {
        self.TrackBaselineMargin(direction, tracks).Resolve(margins)
    }

    // Blink core/layout/grid/grid_layout_utils.cc:210-237. Read the baseline
    // in the item's baseline writing direction, the extent in its parent's.
    pub fn ComputeBaselineOffset(
        &self,
        baselines: Option<&GridTrackBaselines>,
        fragment: &LogicalBoxFragment,
        direction: GridTrackSizingDirection,
        available: LayoutUnit,
    ) -> LayoutUnit {
        if !self.IsBaselineAligned(direction) {
            return LayoutUnit::default();
        }
        let logical = LogicalBoxFragment::new(
            self.BaselineWritingDirection(direction),
            fragment.GetPhysicalBoxFragment(),
        );
        let track = baselines.map_or_else(LayoutUnit::Min, |b| b.GetTrackBaseline(self, direction));
        let delta = track
            - GetLogicalBaseline(
                &logical,
                self.parent_grid_font_baseline,
                self.IsLastBaselineSpecified(direction),
            );
        if self.BaselineGroup(direction) == BaselineGroup::kMajor {
            return delta;
        }
        let size = if direction == kForColumns {
            fragment.InlineSize()
        } else {
            fragment.BlockSize()
        };
        available - delta - size
    }
}

// cpp: layoutng_grid/grid_baseline_accumulator.h:158-170
struct SetIndexAndBaseline {
    set_index: u32,
    baseline: LayoutUnit,
}
struct PositionAndBaseline {
    resolved_position: GridArea,
    baseline: LayoutUnit,
}

// cpp: layoutng_grid/grid_baseline_accumulator.h:23-187
pub struct GridBaselineAccumulator {
    font_baseline_: FontBaseline,
    first_set_index_: u32,
    last_set_index_: u32,
    first_major_baseline_: Option<SetIndexAndBaseline>,
    first_minor_baseline_: Option<SetIndexAndBaseline>,
    first_fallback_baseline_: Option<PositionAndBaseline>,
    last_major_baseline_: Option<SetIndexAndBaseline>,
    last_minor_baseline_: Option<SetIndexAndBaseline>,
    last_fallback_baseline_: Option<PositionAndBaseline>,
}
impl GridBaselineAccumulator {
    // cpp: layoutng_grid/grid_baseline_accumulator.h:27-28,172-182
    pub fn new(font_baseline: FontBaseline) -> Self {
        Self {
            font_baseline_: font_baseline,
            first_set_index_: u32::MAX,
            last_set_index_: u32::MAX,
            first_major_baseline_: None,
            first_minor_baseline_: None,
            first_fallback_baseline_: None,
            last_major_baseline_: None,
            last_minor_baseline_: None,
            last_fallback_baseline_: None,
        }
    }
    // cpp: layoutng_grid/grid_baseline_accumulator.h:38-104
    pub fn AccumulateItem(
        &mut self,
        grid_item: &GridItemData,
        fragment: &LogicalBoxFragment,
        block_offset: LayoutUnit,
    ) {
        let StartsBefore = |a: &GridArea, b: &GridArea| {
            if a.rows.IsTranslatedDefinite() && b.rows.IsTranslatedDefinite() {
                if a.rows.StartLine() < b.rows.StartLine() {
                    return true;
                }
                if a.rows.StartLine() > b.rows.StartLine() {
                    return false;
                }
            }
            if a.columns.IsTranslatedDefinite() && b.columns.IsTranslatedDefinite() {
                return a.columns.StartLine() < b.columns.StartLine();
            }
            false
        };
        let EndsAfter = |a: &GridArea, b: &GridArea| {
            if a.rows.IsTranslatedDefinite() && b.rows.IsTranslatedDefinite() {
                if a.rows.EndLine() > b.rows.EndLine() {
                    return true;
                }
                if a.rows.EndLine() < b.rows.EndLine() {
                    return false;
                }
            }
            if a.columns.IsTranslatedDefinite() && b.columns.IsTranslatedDefinite() {
                return a.columns.EndLine() >= b.columns.EndLine();
            }
            false
        };
        if self.first_fallback_baseline_.as_ref().map_or(true, |b| {
            StartsBefore(&grid_item.resolved_position, &b.resolved_position)
        }) {
            self.first_fallback_baseline_ = Some(PositionAndBaseline {
                resolved_position: grid_item.resolved_position.clone(),
                baseline: block_offset + fragment.FirstBaselineOrSynthesize(self.font_baseline_),
            });
        }
        if self.last_fallback_baseline_.as_ref().map_or(true, |b| {
            EndsAfter(&grid_item.resolved_position, &b.resolved_position)
        }) {
            self.last_fallback_baseline_ = Some(PositionAndBaseline {
                resolved_position: grid_item.resolved_position.clone(),
                baseline: block_offset + fragment.LastBaselineOrSynthesize(self.font_baseline_),
            });
        }
        let set_indices = grid_item.SetIndices(kForRows);
        if self.first_set_index_ == u32::MAX || set_indices.begin < self.first_set_index_ {
            self.first_set_index_ = set_indices.begin;
        }
        if self.last_set_index_ == u32::MAX
            || set_indices.end.wrapping_sub(1) > self.last_set_index_
        {
            self.last_set_index_ = set_indices.end.wrapping_sub(1);
        }
    }
    // cpp: layoutng_grid/grid_baseline_accumulator.h:106-131
    pub fn AccumulateRows(
        &mut self,
        rows: &GridLayoutTrackCollection,
        baselines: &GridTrackBaselines,
    ) {
        for i in 0..rows.GetSetCount() {
            let set_offset = rows.GetSetOffset(i);
            let major_baseline = baselines.sets[i as usize].major;
            if major_baseline != LayoutUnit::Min() {
                let baseline_offset = set_offset + major_baseline;
                if self.first_major_baseline_.is_none() {
                    self.first_major_baseline_ = Some(SetIndexAndBaseline {
                        set_index: i,
                        baseline: baseline_offset,
                    });
                }
                self.last_major_baseline_ = Some(SetIndexAndBaseline {
                    set_index: i,
                    baseline: baseline_offset,
                });
            }
            let minor_baseline = baselines.sets[i as usize].minor;
            if minor_baseline != LayoutUnit::Min() {
                let baseline_offset =
                    set_offset + rows.CalculateSetSpanSizeRange(i, i + 1) - minor_baseline;
                if self.first_minor_baseline_.is_none() {
                    self.first_minor_baseline_ = Some(SetIndexAndBaseline {
                        set_index: i,
                        baseline: baseline_offset,
                    });
                }
                self.last_minor_baseline_ = Some(SetIndexAndBaseline {
                    set_index: i,
                    baseline: baseline_offset,
                });
            }
        }
    }
    // cpp: layoutng_grid/grid_baseline_accumulator.h:133-144
    pub fn FirstBaseline(&self) -> Option<LayoutUnit> {
        if let Some(b) = &self.first_major_baseline_ {
            if b.set_index == self.first_set_index_ {
                return Some(b.baseline);
            }
        }
        if let Some(b) = &self.first_minor_baseline_ {
            if b.set_index == self.first_set_index_ {
                return Some(b.baseline);
            }
        }
        self.first_fallback_baseline_.as_ref().map(|b| b.baseline)
    }
    // cpp: layoutng_grid/grid_baseline_accumulator.h:146-157
    pub fn LastBaseline(&self) -> Option<LayoutUnit> {
        if let Some(b) = &self.last_minor_baseline_ {
            if b.set_index == self.last_set_index_ {
                return Some(b.baseline);
            }
        }
        if let Some(b) = &self.last_major_baseline_ {
            if b.set_index == self.last_set_index_ {
                return Some(b.baseline);
            }
        }
        self.last_fallback_baseline_.as_ref().map(|b| b.baseline)
    }
}
