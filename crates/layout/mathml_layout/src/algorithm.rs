//! Blink core/layout/block_node.cc:110-152 and core/layout/mathml/.
//! One selection for intrinsic widths and layout. Each algorithm uses
//! the same child constraints and fragment finalization.
use crate::{
    child::{self, AddPositioned, Child, Children, InFlow, Target},
    metrics::MathMetrics,
    operator::{self, Operator},
    radical, stretch,
};
use font_engine::shaping::StretchAxis;
use foundation::{kIndefiniteSize, LayoutUnit, UnsupportedLayout, ValueForLength};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        algorithm_entry::LayoutAlgorithmImplementation,
        block_node::BlockNode,
        constraint_space::{LayoutResultCacheSlot, MathTargetStretchBlockSizes},
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{CalculateMinMaxSizesIgnoringChildren, ComputeBlockSizeForFragment},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use style_values::EDisplay;

pub(super) type Base = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

#[derive(PartialEq, Eq)]
enum Kind {
    Row,
    Space,
    Fraction,
    Radical,
    Token,
    Operator(Operator),
}

// math_layout_utils.cc:68-94,142-145. Invalid pairs use ordinary row layout.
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
        "mfrac" if child::HasPair(node) => Kind::Fraction,
        "mroot" if child::HasPair(node) => Kind::Radical,
        "msqrt" => Kind::Radical,
        "mpadded" | "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover"
        | "mmultiscripts" => std::panic::panic_any(UnsupportedLayout::new(
            "mathml padded elements and scripts require specialized layout",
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
        match self.kind {
            Kind::Radical => return radical::Measure(base),
            Kind::Operator(op) => return stretch::Measure(base, op),
            Kind::Token => return crate::token::Measure(base),
            _ => {}
        }
        let edges = base.BorderScrollbarPadding();
        if let Some(result) = CalculateMinMaxSizesIgnoringChildren(base.Node(), edges) {
            return result;
        }
        let add_space = self.kind == Kind::Row && operator::ShouldAddSpace(base.Node());
        let mut result = MinMaxSizesResult::default();
        for child in InFlow(base.Node()) {
            let contribution = child::Measure(base, &child);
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
            Kind::Radical => radical::Layout(base),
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
    let children = || InFlow(base.Node());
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
    let [Some(numerator), Some(denominator)] = child::LayoutPair(base) else {
        unreachable!("validated fraction")
    };
    let upper_descent = numerator.OuterHeight() - numerator.ascent;
    let lower_descent = denominator.OuterHeight() - denominator.ascent;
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
