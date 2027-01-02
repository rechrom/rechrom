//! Blink core/layout/mathml/math_operator_layout_algorithm.cc:24-247.
//! The inline line stays in the fragment. The operator's own ink, baseline
//! and paint data use the glyph variant or assembly chosen by FontEngine.
use layout_base::style_font::LayoutStyleFont as _;
use crate::{
    algorithm::{Base, Finish},
    metrics::MathMetrics,
    operator::Operator,
};
use font_engine::shaping::{MathConstants, ShapeResultView, StretchAxis, StretchyOperatorShaper};
use foundation::{LayoutUnit, MakeGarbageCollected, ValueForLength};
use layout_base::{
    internal::{
        constraint_space::MathTargetStretchBlockSizes, mathml_paint_info::MathMLPaintInfo,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};

fn DisplayMinHeight(base: &Base) -> LayoutUnit {
    LayoutUnit::from_f32(
        MathMetrics::new(base.Style())
            .Constant(MathConstants::kDisplayOperatorMinHeight)
            .unwrap_or_default(),
    )
}

pub(super) fn Measure(base: &Base, op: Operator) -> MinMaxSizesResult {
    let font = unsafe { &*base.Style().GetFont() };
    let axis = if op.stretchy {
        op.axis
    } else {
        StretchAxis::Vertical
    };
    let shaper =
        StretchyOperatorShaper::new(op.character, axis, base.GetConstraintSpace().Direction());
    let advance = if op.stretchy && axis == StretchAxis::Vertical {
        shaper.MaxGlyphWidth(unsafe { &*font.PrimaryFont() })
    } else {
        let target = if op.stretchy {
            0.
        } else {
            DisplayMinHeight(base).ToFloat()
        };
        shaper.Shape(font, target).1.advance
    };
    let mut result = MinMaxSizesResult::default();
    result.sizes.EncompassValue(LayoutUnit::from_f32(advance));
    result.sizes += base.BorderScrollbarPadding().InlineSum();
    result
}

// Clamp the requested height while keeping the portions above and below
// the math axis in proportion. Percentages use the original glyph's ink.
fn BlockTarget(
    base: &Base,
    op: Operator,
    mut target: MathTargetStretchBlockSizes,
    axis: LayoutUnit,
) -> MathTargetStretchBlockSizes {
    if op.symmetric {
        let half = (target.ascent - axis).max(target.descent + axis);
        target.ascent = half + axis;
        target.descent = half - axis;
    }
    let style = base.Style();
    let primary = unsafe { &*(*style.GetFont()).PrimaryFont() };
    let glyph = primary.GlyphForCharacter(op.character as u32);
    let original = LayoutUnit::from_f32(primary.BoundsForGlyph(glyph).height());
    let min = ValueForLength(style.GetMathMinSize(), original).ClampNegativeToZero();
    let max = if style.GetMathMaxSize().IsAuto() {
        LayoutUnit::Max()
    } else {
        ValueForLength(style.GetMathMaxSize(), original).max(min)
    };
    let size = target.ascent + target.descent;
    if size <= LayoutUnit::new() {
        target.ascent = min / 2i32 + axis;
        target.descent = min - target.ascent;
    } else if size < min || size > max {
        let clamped = size.clamp(min, max);
        target.ascent = (target.ascent - axis)
            .ClampNegativeToZero()
            .MulDiv(clamped, size)
            + axis;
        target.descent = clamped - target.ascent;
    }
    target
}

pub(super) fn Layout(base: &mut Base, op: Operator) -> *const LayoutResult {
    let space = base.GetConstraintSpace();
    let axis = MathMetrics::new(base.Style()).AxisHeight();
    let mut target_difference = LayoutUnit::new();
    let size = if !op.stretchy {
        DisplayMinHeight(base)
    } else if op.axis == StretchAxis::Horizontal {
        if space.HasTargetStretchInlineSize() {
            space.TargetStretchInlineSize()
        } else {
            LayoutUnit::new()
        }
    } else if let Some(request) = space.TargetStretchBlockSizes() {
        let target = BlockTarget(base, op, request, axis);
        target_difference = target.ascent - target.descent;
        target.ascent + target.descent
    } else {
        LayoutUnit::new()
    };
    let font = unsafe { &*base.Style().GetFont() };
    let shaper = StretchyOperatorShaper::new(op.character, op.axis, space.Direction());
    let (result, metrics) = shaper.Shape(font, size.ToFloat());
    let view = ShapeResultView::CreateFromResult(result);
    let ascent = LayoutUnit::FromFloatFloor(metrics.ascent);
    let descent = LayoutUnit::FromFloatFloor(metrics.descent);
    let delta = if op.stretchy && op.axis == StretchAxis::Vertical {
        (ascent - descent - target_difference) / 2i32
    } else if op.large && op.symmetric {
        (ascent - descent - axis * 2i32) / 2i32
    } else {
        LayoutUnit::new()
    };
    let baseline = base.BorderScrollbarPadding().block_start + ascent - delta;
    let intrinsic = base.BorderScrollbarPadding().BlockSum() + ascent + descent;
    let builder = &mut base.container_builder_;
    if metrics.italic_correction != 0. {
        builder.SetMathItalicCorrection(LayoutUnit::from_f32(metrics.italic_correction));
    }
    builder.SetMathMLPaintInfo(MakeGarbageCollected(MathMLPaintInfo::new_without_radical(
        op.character as u16,
        view,
        LayoutUnit::from_f32(metrics.advance),
        ascent,
        descent,
    )));
    builder.SetIsMathMLOperator();
    Finish(base, baseline, intrinsic, false)
}
