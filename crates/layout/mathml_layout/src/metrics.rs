//! Blink core/layout/mathml/math_layout_utils.h:48-71 and .cc:161-192,268-299.
use layout_base::style_font::LayoutStyleFont as _;
use font_engine::{
    description::SimpleFontData,
    shaping::{MathConstants, OpenTypeMathSupport},
};
use foundation::{LayoutUnit, ValueForLength};
use layout_style::style::computed_style::ComputedStyle;
use style_values::EMathStyle;

pub(super) struct MathMetrics<'a> {
    style: &'a ComputedStyle,
    font: Option<&'a SimpleFontData>,
}

impl<'a> MathMetrics<'a> {
    pub(super) fn new(style: &'a ComputedStyle) -> Self {
        // The computed style retains its selected font for this operation.
        let font = unsafe { style.ResolvedFont().as_ref() }
            .and_then(|font| unsafe { font.PrimaryFont().as_ref() });
        Self { style, font }
    }

    pub(super) fn Constant(&self, key: MathConstants) -> Option<f32> {
        OpenTypeMathSupport::MathConstant(self.font?.PlatformData().GetHarfBuzzFace(), key)
    }

    pub(super) fn HasGlyph(&self, character: char) -> bool {
        self.font
            .is_some_and(|font| font.GlyphForCharacter(character as u32) != 0)
    }

    pub(super) fn DisplayStyle(&self) -> bool {
        self.style.MathStyle() == EMathStyle::kNormal
    }

    fn Parameter(
        &self,
        display: MathConstants,
        compact: MathConstants,
        fallback: f32,
    ) -> LayoutUnit {
        let key = if self.DisplayStyle() {
            display
        } else {
            compact
        };
        LayoutUnit::from_f32(self.Constant(key).unwrap_or(fallback))
    }

    pub(super) fn RuleThicknessFallback(&self) -> f32 {
        self.font
            .and_then(|f| f.GetFontMetrics().UnderlineThickness())
            .unwrap_or_default()
    }

    pub(super) fn XHeight(&self) -> f32 {
        self.font.map_or(0., |f| f.GetFontMetrics().XHeight())
    }

    pub(super) fn AxisHeight(&self) -> LayoutUnit {
        LayoutUnit::from_f32(
            self.Constant(MathConstants::kAxisHeight)
                .unwrap_or_else(|| self.XHeight() / 2.),
        )
    }

    pub(super) fn FractionLineThickness(&self) -> LayoutUnit {
        let default = self
            .Constant(MathConstants::kFractionRuleThickness)
            .unwrap_or_else(|| self.RuleThicknessFallback());
        ValueForLength(
            self.style.GetMathFractionBarThickness(),
            LayoutUnit::from_f32(default),
        )
        .ClampNegativeToZero()
    }

    pub(super) fn RadicalVerticalGapAndRuleThickness(&self) -> (LayoutUnit, LayoutUnit) {
        use MathConstants::*;
        let rule = self.RuleThicknessFallback();
        let gap = self.Parameter(
            kRadicalDisplayStyleVerticalGap,
            kRadicalVerticalGap,
            if self.DisplayStyle() {
                rule + self.XHeight() / 4.
            } else {
                5. * rule / 4.
            },
        );
        (
            gap,
            LayoutUnit::from_f32(self.Constant(kRadicalRuleThickness).unwrap_or(rule)),
        )
    }

    // Blink math_fraction_layout_algorithm.cc:16-116,196-221. The zero-rule
    // case uses the stack constants and distributes the deficit in raw
    // layout units, including any odd unit in the lower shift.
    pub(super) fn FractionShifts(
        &self,
        numerator_descent: LayoutUnit,
        denominator_ascent: LayoutUnit,
    ) -> (LayoutUnit, LayoutUnit) {
        use MathConstants::*;
        let thickness = self.FractionLineThickness();
        let rule = self.RuleThicknessFallback();
        if thickness > LayoutUnit::new() {
            let axis = self.AxisHeight();
            let above = self.Parameter(
                kFractionNumDisplayStyleGapMin,
                kFractionNumeratorGapMin,
                if self.DisplayStyle() { 3. * rule } else { rule },
            );
            let below = self.Parameter(
                kFractionDenomDisplayStyleGapMin,
                kFractionDenominatorGapMin,
                above.ToFloat(),
            );
            let top = self.Parameter(
                kFractionNumeratorDisplayStyleShiftUp,
                kFractionNumeratorShiftUp,
                0.,
            );
            let bottom = self.Parameter(
                kFractionDenominatorDisplayStyleShiftDown,
                kFractionDenominatorShiftDown,
                0.,
            );
            return (
                top.max(axis + thickness / 2 + above + numerator_descent),
                bottom.max(thickness / 2 + below + denominator_ascent - axis),
            );
        }
        let min_gap = self.Parameter(
            kStackDisplayStyleGapMin,
            kStackGapMin,
            if self.DisplayStyle() {
                7. * rule
            } else {
                3. * rule
            },
        );
        let top = self.Parameter(kStackTopDisplayStyleShiftUp, kStackTopShiftUp, 0.);
        let bottom = self.Parameter(kStackBottomDisplayStyleShiftDown, kStackBottomShiftDown, 0.);
        let gap = bottom - denominator_ascent + top - numerator_descent;
        let deficit = (min_gap - gap).ClampNegativeToZero();
        let delta = deficit / 2;
        (top + delta, bottom + (deficit - delta))
    }
}
