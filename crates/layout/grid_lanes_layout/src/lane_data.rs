//! Blink core/layout/grid_lanes/grid_lane_data.cc:34-77,132-149 and
//! grid_lanes_layout_algorithm.cc:1735-1784 (Chromium 156).
//! Fragmentation and gap decorations both need the final occupants of
//! a lane. Tracks between consecutive span boundaries share one sequence.
use foundation::LayoutUnit;
use std::ops::Range;

pub(super) struct LaneItems {
    ends: Vec<usize>,
    items: Vec<u32>,
}

impl LaneItems {
    // Remap item spans to groups in place. Only gap decorations need the
    // physical track range of each group, never retained by a break token.
    pub fn new(
        spans: &mut [Range<u32>],
        reverse: bool,
        mut ranges: Option<&mut Vec<Range<u32>>>,
    ) -> Self {
        enum Edge {
            Start(u32),
            End(u32),
        }
        let mut edges = Vec::with_capacity(2 * spans.len());
        for (index, span) in spans.iter().enumerate() {
            if !span.is_empty() {
                let index = index as u32;
                edges.push((span.start, Edge::Start(index)));
                edges.push((span.end, Edge::End(index)));
            }
        }
        edges.sort_unstable_by_key(|&(line, _)| line);

        // Count memberships while mapping physical boundaries to group
        // indices. Closing and opening at the same line share one index.
        let mut ends = Vec::new();
        let mut previous = 0;
        let mut active = 0usize;
        let mut count = 0usize;
        for (line, edge) in edges {
            if line != previous && active != 0 {
                if let Some(ranges) = &mut ranges {
                    ranges.push(previous..line);
                }
                ends.push(count);
                count += active;
            }
            previous = line;
            let group = ends.len() as u32;
            match edge {
                Edge::Start(index) => {
                    spans[index as usize].start = group;
                    active += 1;
                }
                Edge::End(index) => {
                    spans[index as usize].end = group;
                    active -= 1;
                }
            }
        }
        debug_assert_eq!(active, 0);

        // Each write advances a group's start until it becomes its end.
        // Filling in placement order keeps shared items ordered identically
        // in every group, including when the fill direction is reversed.
        let mut items = vec![0; count];
        for i in 0..spans.len() {
            let index = if reverse { spans.len() - i - 1 } else { i };
            let span = &spans[index];
            for end in &mut ends[span.start as usize..span.end as usize] {
                items[*end] = index as u32;
                *end += 1;
            }
        }
        debug_assert_eq!(ends.last().copied().unwrap_or(0), count);
        Self { ends, items }
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn Items(&self, lane: usize) -> &[u32] {
        let start = if lane == 0 { 0 } else { self.ends[lane - 1] };
        &self.items[start..self.ends[lane]]
    }

    // Dense items can move above earlier placements. Only gap decorations
    // visit these nested items. Reflect the whole sequence, including ties.
    pub fn SortByStart(&mut self, starts: &[LayoutUnit], reverse: bool) {
        let mut first = 0;
        for &end in &self.ends {
            let lane = &mut self.items[first..end];
            lane.sort_unstable_by_key(|&index| (starts[index as usize], index));
            if reverse {
                lane.reverse();
            }
            first = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_spans_store_one_item_sequence_per_occupied_interval() {
        let mut spans = vec![4..4100; 128];
        spans.extend([0..0, 1..3, 4100..4101]);
        let mut ranges = Vec::new();
        let lanes = LaneItems::new(&mut spans, true, Some(&mut ranges));
        assert_eq!(ranges, [1..3, 4..4100, 4100..4101]);
        assert_eq!(lanes.items.len(), 130);
        assert_eq!(lanes.Items(0), [129]);
        assert!(lanes.Items(1).iter().copied().eq((0..128).rev()));
        assert_eq!(lanes.Items(2), [130]);
        assert_eq!(spans[0], 1..2);
        assert_eq!(spans[128], 0..0);
    }

    #[test]
    fn packed_items_keep_placement_order_at_equal_offsets_before_reversal() {
        let starts = [12, 4, 4, 0].map(LayoutUnit::from_signed);
        for reverse in [false, true] {
            let mut spans = [0..5, 0..3, 0..5, 3..5];
            let mut lanes = LaneItems::new(&mut spans, false, None);
            lanes.SortByStart(&starts, reverse);
            assert_eq!(lanes.Items(0), if reverse { [0, 2, 1] } else { [1, 2, 0] });
            assert_eq!(lanes.Items(1), if reverse { [0, 2, 3] } else { [3, 2, 0] });
        }
    }
}
