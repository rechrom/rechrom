// Copyright 2024 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/page_container_layout_algorithm.cc:
// 535-779 and page_container_layout_algorithm.h:96-126.
use foundation::{LayoutUnit, PhysicalSize};
use layout_base::internal::{
    block_node::BlockNode,
    constraint_space::{
        ConstraintSpace, DecorationPercentageResolutionType, LayoutResultCacheSlot,
    },
    constraint_space_builder::ConstraintSpaceBuilder,
    length_utils::{
        CalculateInitialFragmentGeometry, ComputeMarginsForSelf,
        ComputeMinAndMaxContentContributionForSelf,
    },
};
use layout_geometry::geometry::logical_size::ToLogicalSize;
use std::ptr::null;

#[derive(Clone, Copy, Default)]
struct PreferredSize {
    min: LayoutUnit,
    max: LayoutUnit,
    margins: LayoutUnit,
    auto: bool,
}

impl PreferredSize {
    fn Doubled(self) -> Self {
        Self {
            min: self.min * 2,
            max: self.max * 2,
            margins: self.margins * 2,
            auto: self.auto,
        }
    }
}

// 535-585. Inline lengths use intrinsic contributions or the resolved
// width. Along the block axis only layout can determine the content size.
fn Preferred(
    parent: &ConstraintSpace,
    node: &BlockNode,
    size: PhysicalSize,
    horizontal: bool,
) -> PreferredSize {
    let style = node.Style();
    let mut builder = ConstraintSpaceBuilder::new(parent, style.GetWritingDirection(), true);
    builder.SetAvailableSize(ToLogicalSize(size, parent.GetWritingMode()));
    builder.SetDecorationPercentageResolutionType(
        DecorationPercentageResolutionType::kContainingBlockSize,
    );
    let space = builder.ToConstraintSpace();
    let margins = ComputeMarginsForSelf(&space, style);
    let (min, max, sum, auto) = if horizontal == style.IsHorizontalWritingMode() {
        let auto = style.LogicalWidth().IsAuto();
        let (min, max) = if auto {
            let mut intrinsic =
                ConstraintSpaceBuilder::new(parent, style.GetWritingDirection(), true);
            intrinsic.SetCacheSlot(LayoutResultCacheSlot::kMeasure);
            let sizes =
                ComputeMinAndMaxContentContributionForSelf(node, &intrinsic.ToConstraintSpace())
                    .sizes;
            (sizes.min_size, sizes.max_size)
        } else {
            let length = CalculateInitialFragmentGeometry(&space, node, null(), false)
                .border_box_size
                .inline_size;
            (length, length)
        };
        (min, max, margins.InlineSum(), auto)
    } else {
        let result = unsafe { &*node.Layout(&space, null(), null(), null()) };
        let length =
            ToLogicalSize(result.GetPhysicalFragment().Size(), space.GetWritingMode()).block_size;
        (
            length,
            length,
            margins.BlockSum(),
            style.LogicalHeight().IsAuto(),
        )
    };
    PreferredSize {
        min: min + sum,
        max: max + sum,
        margins: sum,
        auto,
    }
}

// 587-691. The center must fit with both side boxes mirrored separately.
// Keep the odd layout unit on the end side.
pub(super) fn EdgeSizes(
    parent: &ConstraintSpace,
    nodes: &[Option<BlockNode>; 3],
    size: PhysicalSize,
    horizontal: bool,
) -> [LayoutUnit; 3] {
    let length = if horizontal { size.width } else { size.height };
    let mut preferred = nodes.each_ref().map(|n| {
        n.as_ref()
            .map(|node| Preferred(parent, node, size, horizontal))
            .unwrap_or_default()
    });
    let mut sizes = preferred.map(|p| p.max);
    let mut auto_total = LayoutUnit::default();
    for p in &preferred {
        if p.auto {
            auto_total += p.max;
        }
    }
    if auto_total == LayoutUnit::default() {
        // Empty auto boxes share the remaining space equally.
        for p in &mut preferred {
            if p.auto {
                p.min = LayoutUnit::from_signed(1);
                p.max = p.min;
                p.margins = LayoutUnit::default();
            }
        }
    }
    let [start, center, end] = preferred;
    if nodes[1].is_some() {
        if center.auto {
            let before = ResolvePair(center, start.Doubled(), length);
            let after = ResolvePair(center, end.Doubled(), length);
            sizes[1] = before[0].min(after[0]);
        }
        let remaining = length - sizes[1];
        if start.auto {
            sizes[0] = remaining / 2;
        }
        if end.auto {
            sizes[2] = remaining - remaining / 2;
        }
    } else {
        [sizes[0], sizes[2]] = ResolvePair(start, end, length);
    }
    std::array::from_fn(|i| (sizes[i] - preferred[i].margins).ClampNegativeToZero())
}

// 693-779. The pair is either start and end, or center and one doubled
// side. Use the maximums, the flexible range or the minimums as weights.
fn ResolvePair(a: PreferredSize, b: PreferredSize, length: LayoutUnit) -> [LayoutUnit; 2] {
    match (a.auto, b.auto) {
        (false, false) => [a.max, b.max],
        (true, false) => [length - b.max, b.max],
        (false, true) => [a.max, length - a.max],
        (true, true) => {
            let min = a.min + b.min;
            let max = a.max + b.max;
            let (mut first, extra, weight, total) = if length > max {
                (a.max, length - max, a.max, max)
            } else if length > min {
                (a.min, length - min, a.max - a.min, max - min)
            } else {
                (a.min, length - min, a.min, min)
            };
            if total > LayoutUnit::default() {
                first += extra * weight / total;
            }
            [first, length - first]
        }
    }
}
