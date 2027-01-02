//! Blink core/layout/mathml/math_radical_layout_algorithm.cc:18-238.
//! A square root has one anonymous row when nonempty. An indexed root
//! has a radicand and a degree, in that order in the fragment tree.
use layout_base::style_font::LayoutStyleFont as _;
use crate::{algorithm::Base, child, metrics::MathMetrics};
use font_engine::shaping::{
    MathConstants::*, ShapeResultView, StretchAxis, StretchyOperatorShaper,
};
use foundation::{LayoutUnit, MakeGarbageCollected};
use layout_base::internal::{mathml_paint_info::MathMLPaintInfo, min_max_sizes::MinMaxSizesResult};
use layout_geometry::geometry::logical_offset::LogicalOffset;

fn Shaper(base: &Base, metrics: &MathMetrics) -> Option<StretchyOperatorShaper> {
    metrics.HasGlyph('√').then(|| {
        StretchyOperatorShaper::new(
            '√',
            StretchAxis::Vertical,
            base.GetConstraintSpace().Direction(),
        )
    })
}

// math_layout_utils.cc:147-159. Negative kerning after the degree may
// overlap at most its own width. Measure clamps each intrinsic width.
struct DegreeKerns {
    before: LayoutUnit,
    after: LayoutUnit,
}

impl DegreeKerns {
    fn new(base: &Base, metrics: &MathMetrics) -> Self {
        let unit = f64::from(base.Style().FontSize()) / 18.;
        Self {
            before: LayoutUnit::from_f32(
                metrics
                    .Constant(kRadicalKernBeforeDegree)
                    .unwrap_or((5. * unit) as f32),
            )
            .ClampNegativeToZero(),
            after: LayoutUnit::from_f32(
                metrics
                    .Constant(kRadicalKernAfterDegree)
                    .unwrap_or((-10. * unit) as f32),
            ),
        }
    }

    fn Offset(&self, width: LayoutUnit) -> LayoutUnit {
        self.before + width + self.after.max(-width)
    }
}

// math_radical_layout_algorithm.cc:199-238. The final height is unknown
// here, so reserve the widest vertical variant or part of the radical.
pub(super) fn Measure(base: &Base) -> MinMaxSizesResult {
    let metrics = MathMetrics::new(base.Style());
    let mut children = child::InFlow(base.Node());
    let radicand = children.next();
    let mut result = MinMaxSizesResult::default();
    if let Some(index) = children.next() {
        let kern = DegreeKerns::new(base, &metrics);
        let degree = child::Measure(base, &index);
        result.sizes.min_size = kern.Offset(degree.sizes.min_size);
        result.sizes.max_size = kern.Offset(degree.sizes.max_size);
        result.depends_on_block_constraints = degree.depends_on_block_constraints;
    }
    if let Some(shaper) = Shaper(base, &metrics) {
        let primary = unsafe { &*(*base.Style().GetFont()).PrimaryFont() };
        result.sizes += LayoutUnit::from_f32(shaper.MaxGlyphWidth(primary));
    }
    if let Some(node) = radicand {
        let content = child::Measure(base, &node);
        result.sizes += content.sizes;
        result.depends_on_block_constraints |= content.depends_on_block_constraints;
    }
    result.sizes += base.BorderScrollbarPadding().InlineSum();
    result
}

// math_radical_layout_algorithm.cc:64-196, math_layout_utils.cc:161-192.
pub(super) fn Layout(base: &mut Base) -> (LayoutUnit, LayoutUnit) {
    let [radicand, index] = child::LayoutPair(base);
    let metrics = MathMetrics::new(base.Style());
    let (gap, rule) = metrics.RadicalVerticalGapAndRuleThickness();
    let extra = metrics
        .Constant(kRadicalExtraAscender)
        .map(LayoutUnit::from_f32)
        .unwrap_or(rule);
    let (base_ascent, base_height, margins) = radicand
        .as_ref()
        .map(|c| (c.ascent, c.OuterHeight(), c.margins))
        .unwrap_or_default();
    let (before, offset) = index
        .as_ref()
        .map(|degree| {
            let kern = DegreeKerns::new(base, &metrics);
            (
                kern.before,
                kern.Offset(degree.width + degree.margins.InlineSum()),
            )
        })
        .unwrap_or_default();

    // The degree never contributes to the stretch target. Preserve base
    // margins and the symbol offset for the bar drawn by MathMLPainter.
    let mut advance = LayoutUnit::new();
    let mut symbol_height = LayoutUnit::new();
    let raise_percent = index
        .as_ref()
        .map(|_| {
            LayoutUnit::from_f32(
                metrics
                    .Constant(kRadicalDegreeBottomRaisePercent)
                    .unwrap_or(0.6),
            )
        })
        .unwrap_or_default();
    if let Some(shaper) = Shaper(base, &metrics) {
        let font = unsafe { &*base.Style().GetFont() };
        let target = base_height + gap + rule;
        let (result, glyph) = shaper.Shape(font, target.ToFloat());
        advance = LayoutUnit::from_f32(glyph.advance);
        symbol_height = LayoutUnit::from_f32(glyph.ascent + glyph.descent);
        let info = MathMLPaintInfo::new(
            '√' as u16,
            ShapeResultView::CreateFromResult(result),
            advance,
            LayoutUnit::from_f32(glyph.ascent),
            LayoutUnit::from_f32(glyph.descent),
            margins,
            Some(offset),
        );
        base.container_builder_
            .SetMathMLPaintInfo(MakeGarbageCollected(info));
    }

    // Blink quantizes the percentage to LayoutUnit before multiplying.
    let raise = raise_percent * symbol_height;
    let mut ascent = base_ascent + gap + rule + extra;
    let mut descent = (base_height - base_ascent).max(symbol_height + extra - ascent);
    if let Some(degree) = &index {
        let height = degree.OuterHeight();
        ascent = ascent.max(-descent + raise + height);
        descent = descent.max(descent - raise + height);
    }
    let edges = *base.BorderScrollbarPadding();
    ascent += edges.block_start;
    if let Some(content) = radicand {
        content.Place(
            base,
            LogicalOffset::new(
                edges.inline_start + advance + offset + margins.inline_start,
                margins.block_start - base_ascent + ascent,
            ),
        );
    }
    if let Some(degree) = index {
        degree.Place(
            base,
            LogicalOffset::new(
                edges.inline_start + degree.margins.inline_start + before,
                degree.margins.block_start + ascent + descent - raise - degree.OuterHeight(),
            ),
        );
    }
    (ascent, ascent + descent + edges.block_end)
}
