//! Shared MathML child constraints and fragment metrics.
//! Blink core/layout/mathml/math_layout_utils.cc:20-94,427-431.
use crate::{algorithm::Base, operator};
use font_engine::shaping::StretchAxis;
use foundation::{LayoutUnit, To};
use layout_base::{
    internal::{
        block_node::BlockNode,
        constraint_space::{LayoutResultCacheSlot, MathTargetStretchBlockSizes},
        constraint_space_builder::ConstraintSpaceBuilder,
        constraint_space_builder_style::MinMaxConstraintSpaceBuilder,
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            CalculateMinMaxSizesIgnoringChildren, ComputeMarginsFor,
            ComputeMinAndMaxContentContribution,
        },
        min_max_sizes::MinMaxSizesResult,
        space_utils::SetOrthogonalFallbackInlineSizeIfNeeded,
    },
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    box_strut::BoxStrut, logical_offset::LogicalOffset, static_position::LogicalStaticPosition,
};
use std::ptr::null;

pub(super) fn Children(node: &BlockNode) -> impl Iterator<Item = BlockNode> {
    let mut child = node.FirstChild();
    std::iter::from_fn(move || {
        if child.IsNull() {
            return None;
        }
        let next = child.NextSibling();
        Some(BlockNode::from(std::mem::replace(&mut child, next)))
    })
}

pub(super) fn InFlow(node: &BlockNode) -> impl Iterator<Item = BlockNode> {
    Children(node).filter(|child| !child.IsOutOfFlowPositioned())
}

pub(super) fn HasPair(node: &BlockNode) -> bool {
    InFlow(node).take(3).count() == 2
}

pub(super) fn Measure(base: &Base, child: &BlockNode) -> MinMaxSizesResult {
    let parent = base.GetConstraintSpace();
    let mut builder = MinMaxConstraintSpaceBuilder::new(parent, base.Style(), child, true);
    let available = base.ChildAvailableSize().block_size;
    builder.SetAvailableBlockSize(available);
    builder.SetPercentageResolutionBlockSize(available);
    let space = builder.ToConstraintSpace();
    let mut contribution = ComputeMinAndMaxContentContribution(
        base.Style(),
        child,
        &space,
        MinMaxSizesFloatInput::default(),
    );
    contribution.sizes += ComputeMarginsFor(&space, child.Style(), parent).InlineSum();
    contribution
}

// math_fraction_layout_algorithm.cc:274-298 and
// math_under_over_layout_algorithm.cc:403-429. Both use the widest contribution.
pub(super) fn MeasureStack(base: &Base) -> MinMaxSizesResult {
    let edges = base.BorderScrollbarPadding();
    if let Some(result) = CalculateMinMaxSizesIgnoringChildren(base.Node(), edges) {
        return result;
    }
    let mut result = MinMaxSizesResult::default();
    for node in InFlow(base.Node()) {
        let contribution = Measure(base, &node);
        result.sizes.Encompass(&contribution.sizes);
        result.depends_on_block_constraints |= contribution.depends_on_block_constraints;
    }
    result.sizes += edges.InlineSum();
    result
}

// Keep the child result alive in the layout scope until the row baseline or
// fraction shifts are known. Positions and dimensions are in the parent's axes.
pub(super) struct Child {
    result: *const LayoutResult,
    pub(super) margins: BoxStrut,
    pub(super) width: LayoutUnit,
    pub(super) height: LayoutUnit,
    pub(super) ascent: LayoutUnit,
}

impl Child {
    // math_layout_utils.cc:20-45, math_fraction_layout_algorithm.cc:161-194.
    pub(super) fn Layout(
        base: &Base,
        node: &BlockNode,
        slot: LayoutResultCacheSlot,
        target: Target,
    ) -> Self {
        Self::LayoutWithBaseline(base, node, slot, target, |fragment| {
            fragment.FirstBaselineOrSynthesize(base.Style().GetFontBaseline())
        })
    }

    pub(super) fn LayoutWithBaseline(
        base: &Base,
        node: &BlockNode,
        slot: LayoutResultCacheSlot,
        target: Target,
        baseline: impl FnOnce(&LogicalBoxFragment<'_>) -> LayoutUnit,
    ) -> Self {
        let parent = base.GetConstraintSpace();
        let mut builder =
            ConstraintSpaceBuilder::new(parent, node.Style().GetWritingDirection(), true);
        SetOrthogonalFallbackInlineSizeIfNeeded(base.Style(), node.base.clone(), &mut builder);
        builder.SetAvailableSize(*base.ChildAvailableSize());
        builder.SetPercentageResolutionSize(*base.ChildAvailableSize());
        builder.SetCacheSlot(slot);
        match target {
            Target::Block(sizes) => builder.SetTargetStretchBlockSizes(sizes),
            Target::Inline(size) => builder.SetTargetStretchInlineSize(size),
            Target::None => {}
        }
        let space = builder.ToConstraintSpace();
        let result = node.Layout(&space, null(), null(), null());
        let margins = ComputeMarginsFor(&space, node.Style(), parent);
        let physical = unsafe { &*To::<PhysicalBoxFragment>((*result).GetPhysicalFragment()) };
        let fragment = LogicalBoxFragment::new(parent.GetWritingDirection(), physical);
        let ascent = margins.block_start + baseline(&fragment);
        Self {
            result,
            margins,
            width: fragment.InlineSize(),
            height: fragment.BlockSize(),
            ascent,
        }
    }

    pub(super) fn OuterHeight(&self) -> LayoutUnit {
        self.height + self.margins.BlockSum()
    }

    pub(super) fn Descent(&self) -> LayoutUnit {
        self.OuterHeight() - self.ascent
    }

    pub(super) fn ItalicCorrection(&self) -> LayoutUnit {
        unsafe { &*self.result }.MathItalicCorrection()
    }

    pub(super) fn PlaceCentered(&self, base: &mut Base, top: LayoutUnit) {
        let center =
            (base.ChildAvailableSize().inline_size - (self.width + self.margins.InlineSum())) / 2;
        self.Place(
            base,
            LogicalOffset::new(
                base.BorderScrollbarPadding().inline_start + self.margins.inline_start + center,
                top,
            ),
        );
    }

    pub(super) fn Place(&self, base: &mut Base, offset: LogicalOffset) {
        base.container_builder_.AddResult(
            unsafe { &*self.result },
            offset,
            Some(self.margins),
            None,
            null(),
        );
    }
}

pub(super) fn AddPositioned(base: &mut Base, node: &BlockNode) {
    let position = LogicalStaticPosition::from_offset(base.BorderScrollbarPadding().StartOffset());
    base.container_builder_
        .AddOutOfFlowChildCandidateDefault(node, &position);
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    None,
    Block(MathTargetStretchBlockSizes),
    Inline(LayoutUnit),
}

impl Target {
    pub(super) fn Inherited(base: &Base) -> Self {
        let space = base.GetConstraintSpace();
        if let Some(sizes) = space.TargetStretchBlockSizes() {
            Self::Block(sizes)
        } else if space.HasTargetStretchInlineSize() {
            Self::Inline(space.TargetStretchInlineSize())
        } else {
            Self::None
        }
    }

    pub(super) fn ForChild(self, node: &BlockNode) -> Self {
        let axis = match self {
            Self::Block(_) => StretchAxis::Vertical,
            Self::Inline(_) => StretchAxis::Horizontal,
            Self::None => return Self::None,
        };
        if operator::StretchDirection(node) == Some(axis) {
            self
        } else {
            Self::None
        }
    }
}

// math_fraction_layout_algorithm.cc:127-159, math_radical_layout_algorithm.cc:31-62.
// Selection has checked the in-flow pair. An msqrt can have a single
// anonymous row or no children. Register positioned children only in Layout.
pub(super) fn LayoutPair(base: &mut Base) -> [Option<Child>; 2] {
    let mut pair = [None, None];
    let mut slots = pair.iter_mut();
    for node in Children(base.Node()) {
        if node.IsOutOfFlowPositioned() {
            AddPositioned(base, &node);
        } else {
            *slots.next().expect("validated math children") = Some(node);
        }
    }
    pair.map(|node| {
        node.map(|node| Child::Layout(base, &node, LayoutResultCacheSlot::kLayout, Target::None))
    })
}
