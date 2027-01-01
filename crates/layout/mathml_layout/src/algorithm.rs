//! Blink core/layout/block_node.cc:110-152 and core/layout/mathml/.
//! One selection for intrinsic widths and layout. The row and fraction
//! algorithms share the child constraints and fragment finalization.
use crate::{
    metrics::MathMetrics,
    operator::{self, Operator},
    stretch,
};
use font_engine::shaping::StretchAxis;
use foundation::{kIndefiniteSize, LayoutUnit, To, UnsupportedLayout, ValueForLength};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        algorithm_entry::LayoutAlgorithmImplementation,
        block_node::BlockNode,
        constraint_space::{LayoutResultCacheSlot, MathTargetStretchBlockSizes},
        constraint_space_builder::ConstraintSpaceBuilder,
        constraint_space_builder_style::MinMaxConstraintSpaceBuilder,
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            CalculateMinMaxSizesIgnoringChildren, ComputeBlockSizeForFragment, ComputeMarginsFor,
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
use style_values::EDisplay;

pub(super) type Base = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

#[derive(PartialEq, Eq)]
enum Kind {
    Row,
    Space,
    Fraction,
    Token,
    Operator(Operator),
}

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

// math_layout_utils.cc:68-94. Invalid fractions use ordinary row layout.
// Unsupported specialized content must not silently lose its text or glyphs.
fn Select(node: &BlockNode) -> Kind {
    if node.IsBlockFlow() {
        return Operator::SpecialShaping(node).map_or(Kind::Token, Kind::Operator);
    }
    let Some(element) = node.GetDOMNode().filter(|e| e.IsMathMLElement()) else {
        return Kind::Row;
    };
    match element.LocalName() {
        "mspace" => Kind::Space,
        "mfrac"
            if Children(node)
                .filter(|c| !c.IsOutOfFlowPositioned())
                .take(3)
                .count()
                == 2 =>
        {
            Kind::Fraction
        }
        "msqrt" | "mroot" | "mpadded" | "msub" | "msup" | "msubsup" | "munder" | "mover"
        | "munderover" | "mmultiscripts" => std::panic::panic_any(UnsupportedLayout::new(
            "mathml radicals, padded elements and scripts require specialized layout",
        )),
        _ => Kind::Row,
    }
}

pub(super) struct MathLayoutAlgorithm {
    base: Base,
    kind: Kind,
}

impl LayoutAlgorithmImplementation for MathLayoutAlgorithm {
    const LAYOUT_TRACE_NAME: &'static str = "mathml_layout.Layout";
    const MEASURE_TRACE_NAME: &'static str = "mathml_layout.Measure";

    fn new(params: &LayoutAlgorithmParams) -> Self {
        let kind = Select(&params.node);
        let mut base = Base::from_params(params);
        if kind == Kind::Fraction {
            base.container_builder_.SetIsMathMLFraction();
        } else if matches!(kind, Kind::Token | Kind::Operator(_)) {
            base.container_builder_.SetIsInlineFormattingContext(true);
        }
        Self { base, kind }
    }

    // math_space_layout_algorithm.cc:35-40, math_row_layout_algorithm.cc:233-271,
    // math_fraction_layout_algorithm.cc:274-298 and math_layout_utils.cc:47-66.
    fn compute_min_max_sizes(&mut self, _: &MinMaxSizesFloatInput) -> MinMaxSizesResult {
        let base = &self.base;
        if let Kind::Operator(op) = self.kind {
            return stretch::Measure(base, op);
        }
        if self.kind == Kind::Token {
            return crate::token::Measure(base);
        }
        let edges = base.BorderScrollbarPadding();
        if let Some(result) = CalculateMinMaxSizesIgnoringChildren(base.Node(), edges) {
            return result;
        }
        let parent = base.GetConstraintSpace();
        let add_space = self.kind == Kind::Row && operator::ShouldAddSpace(base.Node());
        let mut result = MinMaxSizesResult::default();
        for child in Children(base.Node()).filter(|c| !c.IsOutOfFlowPositioned()) {
            let mut builder = MinMaxConstraintSpaceBuilder::new(parent, base.Style(), &child, true);
            let available = base.ChildAvailableSize().block_size;
            builder.SetAvailableBlockSize(available);
            builder.SetPercentageResolutionBlockSize(available);
            let space = builder.ToConstraintSpace();
            let mut contribution = ComputeMinAndMaxContentContribution(
                base.Style(),
                &child,
                &space,
                MinMaxSizesFloatInput::default(),
            );
            contribution.sizes += ComputeMarginsFor(&space, child.Style(), parent).InlineSum();
            if self.kind == Kind::Fraction {
                result.sizes.Encompass(&contribution.sizes);
            } else {
                result.sizes += contribution.sizes;
                if add_space {
                    let (leading, trailing) = operator::Spacing(&child);
                    result.sizes += leading + trailing;
                }
            }
            result.depends_on_block_constraints |= contribution.depends_on_block_constraints;
        }
        result.sizes.EncompassValue(LayoutUnit::new());
        result.sizes += edges.InlineSum();
        result
    }

    fn layout(&mut self) -> *const LayoutResult {
        let base = &mut self.base;
        let (baseline, intrinsic) = match self.kind {
            // math_space_layout_algorithm.cc:18-33. The mspace presentation
            // attributes already supplied the CSS dimensions and baseline.
            Kind::Space => {
                let edges = base.BorderScrollbarPadding();
                (
                    edges.block_start
                        + ValueForLength(base.Style().GetMathBaseline(), LayoutUnit::new()),
                    edges.BlockSum(),
                )
            }
            Kind::Token => return crate::token::Layout(base, None),
            Kind::Operator(op) => return crate::token::Layout(base, Some(op)),
            Kind::Row => LayoutRow(base),
            Kind::Fraction => LayoutFraction(base),
        };
        Finish(base, baseline, intrinsic, self.kind != Kind::Space)
    }
}

// Finish inside the inline context when the result contains line items.
pub(super) fn Finish(
    base: &mut Base,
    baseline: LayoutUnit,
    intrinsic: LayoutUnit,
    handle_oofs: bool,
) -> *const LayoutResult {
    let block = ComputeBlockSizeForFragment(
        base.GetConstraintSpace(),
        base.Node(),
        base.BorderPadding(),
        intrinsic,
        base.container_builder_.InitialBorderBoxSize().inline_size,
        kIndefiniteSize,
    );
    let builder = &mut base.container_builder_;
    builder.SetBaselines(baseline);
    builder.SetIntrinsicBlockSize(intrinsic);
    builder.SetFragmentsTotalBlockSize(block);
    if handle_oofs {
        builder.HandleOofsAndSpecialDescendants();
    }
    builder.ToBoxFragment()
}

// Keep the child result alive in the layout scope until the row baseline or
// fraction shifts are known. Positions and dimensions are in the parent's axes.
struct Child {
    result: *const LayoutResult,
    margins: BoxStrut,
    width: LayoutUnit,
    height: LayoutUnit,
    ascent: LayoutUnit,
}

impl Child {
    // math_layout_utils.cc:20-45, math_fraction_layout_algorithm.cc:161-194.
    fn Layout(base: &Base, node: &BlockNode, slot: LayoutResultCacheSlot, target: Target) -> Self {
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
        let ascent = margins.block_start
            + fragment.FirstBaselineOrSynthesize(base.Style().GetFontBaseline());
        Self {
            result,
            margins,
            width: fragment.InlineSize(),
            height: fragment.BlockSize(),
            ascent,
        }
    }

    fn Place(&self, base: &mut Base, offset: LogicalOffset) {
        base.container_builder_.AddResult(
            unsafe { &*self.result },
            offset,
            Some(self.margins),
            None,
            null(),
        );
    }
}

fn AddPositioned(base: &mut Base, node: &BlockNode) {
    let position = LogicalStaticPosition::from_offset(base.BorderScrollbarPadding().StartOffset());
    base.container_builder_
        .AddOutOfFlowChildCandidateDefault(node, &position);
}

#[derive(Clone, Copy)]
enum Target {
    None,
    Block(MathTargetStretchBlockSizes),
    Inline(LayoutUnit),
}

impl Target {
    fn ForChild(self, node: &BlockNode) -> Self {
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

// math_row_layout_algorithm.cc:55-115. Measure the non-stretching
// siblings without their margins. If every child stretches vertically,
// use the children themselves with a zero target. Inherited constraints
// already describe the outer row's target.
fn RowTarget(base: &Base) -> Target {
    let parent = base.GetConstraintSpace();
    if let Some(sizes) = parent.TargetStretchBlockSizes() {
        return Target::Block(sizes);
    }
    if parent.HasTargetStretchInlineSize() {
        return Target::Inline(parent.TargetStretchInlineSize());
    }
    let children = || Children(base.Node()).filter(|c| !c.IsOutOfFlowPositioned());
    let stretches =
        |node: &BlockNode| operator::StretchDirection(node) == Some(StretchAxis::Vertical);
    if !children().any(|node| stretches(&node)) {
        return Target::None;
    }
    let zero = MathTargetStretchBlockSizes {
        ascent: LayoutUnit::new(),
        descent: LayoutUnit::new(),
    };
    let mut sizes = zero;
    let mut update = |node: &BlockNode, target| {
        let measured = Child::Layout(base, node, LayoutResultCacheSlot::kMeasure, target);
        let ascent = measured.ascent - measured.margins.block_start;
        sizes.ascent = sizes.ascent.max(ascent);
        sizes.descent = sizes.descent.max(measured.height - ascent);
    };
    let mut measured_sibling = false;
    for node in children().filter(|node| !stretches(node)) {
        update(&node, Target::None);
        measured_sibling = true;
    }
    if !measured_sibling {
        for node in children() {
            update(&node, Target::Block(zero));
        }
    }
    Target::Block(sizes)
}

// math_row_layout_algorithm.cc:20-54,116-230.
fn LayoutRow(base: &mut Base) -> (LayoutUnit, LayoutUnit) {
    let add_space = operator::ShouldAddSpace(base.Node());
    let target = RowTarget(base);
    let mut items = Vec::new();
    let mut baseline = LayoutUnit::new();
    let mut ascent = LayoutUnit::new();
    let mut descent = LayoutUnit::new();
    let mut advance = LayoutUnit::new();
    let mut width = LayoutUnit::new();
    for node in Children(base.Node()) {
        if node.IsOutOfFlowPositioned() {
            AddPositioned(base, &node);
            continue;
        }
        let child = Child::Layout(
            base,
            &node,
            LayoutResultCacheSlot::kLayout,
            target.ForChild(&node),
        );
        let (leading, trailing) = if add_space {
            operator::Spacing(&node)
        } else {
            Default::default()
        };
        let margins = child.margins;
        advance += margins.inline_start;
        advance += leading;
        baseline = baseline.max(child.ascent);
        let offset = LogicalOffset::new(advance, margins.block_start - child.ascent);
        advance += child.width + margins.inline_end;
        advance += trailing;
        width = width.max(advance);
        ascent = ascent.max(child.ascent + margins.block_start);
        descent = descent.max(child.height + margins.block_end - child.ascent);
        items.push((child, offset));
    }
    let mut adjust = base.BorderScrollbarPadding().StartOffset();
    if base.Node().IsMathRoot() && base.Style().Display() == EDisplay::kBlockMath {
        adjust.inline_offset +=
            ((base.container_builder_.InlineSize() - width) / 2i32).ClampNegativeToZero();
    }
    adjust.block_offset += baseline;
    for (child, offset) in items {
        child.Place(base, offset + adjust);
    }
    (
        adjust.block_offset,
        ascent + descent + base.BorderScrollbarPadding().BlockSum(),
    )
}

// math_fraction_layout_algorithm.cc:127-159,223-271. Selection already
// validated the in-flow pair. Register positioned descendants separately.
fn LayoutFraction(base: &mut Base) -> (LayoutUnit, LayoutUnit) {
    let mut pair = [BlockNode::null(), BlockNode::null()];
    let mut slots = pair.iter_mut();
    for node in Children(base.Node()) {
        if node.IsOutOfFlowPositioned() {
            AddPositioned(base, &node);
        } else {
            *slots.next().unwrap() = node;
        }
    }
    let numerator = Child::Layout(base, &pair[0], LayoutResultCacheSlot::kLayout, Target::None);
    let denominator = Child::Layout(base, &pair[1], LayoutResultCacheSlot::kLayout, Target::None);
    let upper_descent = numerator.height + numerator.margins.BlockSum() - numerator.ascent;
    let lower_descent = denominator.height + denominator.margins.BlockSum() - denominator.ascent;
    let (up, down) =
        MathMetrics::new(base.Style()).FractionShifts(upper_descent, denominator.ascent);
    let edges = *base.BorderScrollbarPadding();
    let ascent = (up + numerator.ascent)
        .max(-down + denominator.ascent)
        .ClampNegativeToZero()
        + edges.block_start;
    let descent = (-up + upper_descent)
        .max(down + lower_descent)
        .ClampNegativeToZero()
        + edges.block_end;
    for (child, shift) in [(numerator, -up), (denominator, down)] {
        let margins = child.margins;
        let center =
            (base.ChildAvailableSize().inline_size - (child.width + margins.InlineSum())) / 2;
        child.Place(
            base,
            LogicalOffset::new(
                edges.inline_start + margins.inline_start + center,
                margins.block_start + ascent + shift - child.ascent,
            ),
        );
    }
    (ascent, ascent + descent)
}
