//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:669-714
//! and grid_lanes/stacking_baseline_accumulator.h:17-91.
use foundation::LayoutUnit;
use grid_tracks::{
    baselines::GridBaselineAccumulator, items::GridItemData, tracks::GridLayoutTrackCollection,
};
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder, logical_box_fragment::LogicalBoxFragment,
};
use layout_style::style::{
    computed_style::ComputedStyle, grid_enums::GridTrackSizingDirection::kForColumns,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Lane {
    first: Option<(LayoutUnit, LayoutUnit)>,
    last: Option<(LayoutUnit, LayoutUnit)>,
}

pub(super) enum Baselines {
    Rows(GridBaselineAccumulator),
    Columns(Vec<Lane>),
}

impl Baselines {
    pub fn new(style: &ComputedStyle, tracks: &GridLayoutTrackCollection) -> Self {
        if tracks.Direction() == kForColumns {
            Self::Columns(vec![
                Lane::default();
                tracks.EndLineOfImplicitGrid() as usize
            ])
        } else {
            Self::Rows(GridBaselineAccumulator::new(style.GetFontBaseline()))
        }
    }

    pub fn Accumulate(
        &mut self,
        item: &GridItemData,
        fragment: &LogicalBoxFragment,
        offset: LayoutUnit,
        position: LayoutUnit,
    ) {
        match self {
            Self::Rows(rows) => rows.AccumulateItem(item, fragment, offset),
            Self::Columns(columns) => {
                // Dense items can precede an item already visited. Compare
                // stacking positions before the fill-reverse reflection.
                let Some(first) = fragment.FirstBaseline() else {
                    return;
                };
                let last = fragment
                    .LastBaseline()
                    .expect("first baseline implies last baseline");
                let range =
                    item.StartLine(kForColumns) as usize..item.EndLine(kForColumns) as usize;
                for lane in &mut columns[range] {
                    if lane.first.is_none_or(|(start, _)| position < start) {
                        lane.first = Some((position, offset + first));
                    }
                    if lane.last.is_none_or(|(start, _)| position >= start) {
                        lane.last = Some((position, offset + last));
                    }
                }
            }
        }
    }

    pub fn Publish(self, builder: &mut BoxFragmentBuilder) {
        let (first, last) = match self {
            Self::Rows(rows) => (rows.FirstBaseline(), rows.LastBaseline()),
            Self::Columns(columns) => (
                columns
                    .iter()
                    .filter_map(|lane| lane.first.map(|(_, value)| value))
                    .min(),
                columns
                    .iter()
                    .filter_map(|lane| lane.last.map(|(_, value)| value))
                    .max(),
            ),
        };
        if let Some(value) = first {
            builder.SetFirstBaseline(value);
        }
        if let Some(value) = last {
            builder.SetLastBaseline(value);
        }
    }
}
