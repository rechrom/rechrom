#![allow(non_camel_case_types, non_snake_case)]

use super::open_type_math_stretch_data::{GlyphPartRecord, StretchAxis};
use crate::fonts::glyph::Glyph;
use crate::fonts::shaping::harfbuzz_face::HarfBuzzFace;
use crate::text::implementation::opentype_layout;

fn MathTable(face: &HarfBuzzFace) -> Option<&[u8]> {
    face.Font()
        .Table(b"MATH")
        .filter(|data| opentype_layout::HasMathData(data))
}

// Values index the OpenType MATH constants subtable.
// cpp: font_engine/fonts/opentype/open_type_math_support.h:25-84
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathConstants {
    kScriptPercentScaleDown = 0,
    kScriptScriptPercentScaleDown = 1,
    kDelimitedSubFormulaMinHeight = 2,
    kDisplayOperatorMinHeight = 3,
    kMathLeading = 4,
    kAxisHeight = 5,
    kAccentBaseHeight = 6,
    kFlattenedAccentBaseHeight = 7,
    kSubscriptShiftDown = 8,
    kSubscriptTopMax = 9,
    kSubscriptBaselineDropMin = 10,
    kSuperscriptShiftUp = 11,
    kSuperscriptShiftUpCramped = 12,
    kSuperscriptBottomMin = 13,
    kSuperscriptBaselineDropMax = 14,
    kSubSuperscriptGapMin = 15,
    kSuperscriptBottomMaxWithSubscript = 16,
    kSpaceAfterScript = 17,
    kUpperLimitGapMin = 18,
    kUpperLimitBaselineRiseMin = 19,
    kLowerLimitGapMin = 20,
    kLowerLimitBaselineDropMin = 21,
    kStackTopShiftUp = 22,
    kStackTopDisplayStyleShiftUp = 23,
    kStackBottomShiftDown = 24,
    kStackBottomDisplayStyleShiftDown = 25,
    kStackGapMin = 26,
    kStackDisplayStyleGapMin = 27,
    kStretchStackTopShiftUp = 28,
    kStretchStackBottomShiftDown = 29,
    kStretchStackGapAboveMin = 30,
    kStretchStackGapBelowMin = 31,
    kFractionNumeratorShiftUp = 32,
    kFractionNumeratorDisplayStyleShiftUp = 33,
    kFractionDenominatorShiftDown = 34,
    kFractionDenominatorDisplayStyleShiftDown = 35,
    kFractionNumeratorGapMin = 36,
    kFractionNumDisplayStyleGapMin = 37,
    kFractionRuleThickness = 38,
    kFractionDenominatorGapMin = 39,
    kFractionDenomDisplayStyleGapMin = 40,
    kSkewedFractionHorizontalGap = 41,
    kSkewedFractionVerticalGap = 42,
    kOverbarVerticalGap = 43,
    kOverbarRuleThickness = 44,
    kOverbarExtraAscender = 45,
    kUnderbarVerticalGap = 46,
    kUnderbarRuleThickness = 47,
    kUnderbarExtraDescender = 48,
    kRadicalVerticalGap = 49,
    kRadicalDisplayStyleVerticalGap = 50,
    kRadicalRuleThickness = 51,
    kRadicalExtraAscender = 52,
    kRadicalKernBeforeDegree = 53,
    kRadicalKernAfterDegree = 54,
    kRadicalDegreeBottomRaisePercent = 55,
}

pub struct OpenTypeMathSupport;

impl OpenTypeMathSupport {
    // cpp: font_engine/fonts/opentype/open_type_math_support.cc:37-40
    pub fn HasMathData(face: *const HarfBuzzFace) -> bool {
        if face.is_null() {
            return false;
        }
        MathTable(unsafe { &*face }).is_some()
    }

    // cpp: font_engine/fonts/opentype/open_type_math_support.cc:42-59
    pub fn MathConstant(face: *const HarfBuzzFace, constant: MathConstants) -> Option<f32> {
        if !Self::HasMathData(face) {
            return None;
        }
        let face = unsafe { &*face };
        let (design, is_percent) =
            opentype_layout::MathConstant(MathTable(face)?, constant as u32)?;
        if is_percent {
            return Some(design as f32 / 100.0);
        }
        Some(Self::Scale(face, design))
    }

    fn Scale(face: &HarfBuzzFace, design: i32) -> f32 {
        // hb_font_t::em_scale_y on the scaled font of HarfBuzzFace::GetScaledFont.
        let upem = i64::from(face.Font().UnitsPerEm().max(1));
        let multiplier = (i64::from(face.ScaledFontScale()) << 16) / upem;
        let value = (i64::from(design) * multiplier + 32768) >> 16;
        value as f32 / 65536.0
    }

    // Blink platform/fonts/opentype/open_type_math_support.cc:30,137-255.
    const RECORD_LIMIT: usize = 20;

    pub(crate) fn MathItalicCorrection(face: &HarfBuzzFace, glyph: Glyph) -> f32 {
        MathTable(face)
            .and_then(|table| opentype_layout::MathItalicCorrection(table, glyph))
            .map_or(0., |v| Self::Scale(face, i32::from(v)))
    }

    // Blink considers the base glyph first, even for a font without MATH.
    pub(crate) fn GetGlyphVariantRecords(
        face: &HarfBuzzFace,
        glyph: Glyph,
        axis: StretchAxis,
    ) -> impl Iterator<Item = Glyph> + '_ {
        let variants = MathTable(face)
            .and_then(|table| {
                opentype_layout::MathGlyphConstruction(table, glyph, axis == StretchAxis::Vertical)
            })
            .and_then(|construction| construction.variants());
        std::iter::once(glyph).chain(variants.into_iter().flatten().take(Self::RECORD_LIMIT))
    }

    pub(crate) fn GetGlyphPartRecords(
        face: &HarfBuzzFace,
        glyph: Glyph,
        axis: StretchAxis,
    ) -> Option<GlyphAssembly> {
        let construction = opentype_layout::MathGlyphConstruction(
            MathTable(face)?,
            glyph,
            axis == StretchAxis::Vertical,
        )?;
        let (italics, parts) = construction.assembly()?;
        let scale = |value: u16| Self::Scale(face, i32::from(value));
        let parts = parts
            .take(Self::RECORD_LIMIT)
            .map(|part| GlyphPartRecord {
                glyph: part.glyph,
                start_connector_length: scale(part.start),
                end_connector_length: scale(part.end),
                full_advance: scale(part.advance),
                is_extender: part.extender,
            })
            .collect();
        Some(GlyphAssembly {
            parts,
            italic_correction: Self::Scale(face, i32::from(italics)),
            min_overlap: scale(construction.min_overlap),
        })
    }
}

pub(crate) struct GlyphAssembly {
    pub(crate) parts: Vec<GlyphPartRecord>,
    pub(crate) italic_correction: f32,
    pub(crate) min_overlap: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_face_has_no_math_table() {
        assert!(!OpenTypeMathSupport::HasMathData(std::ptr::null()));
        assert_eq!(
            OpenTypeMathSupport::MathConstant(
                std::ptr::null(),
                MathConstants::kScriptPercentScaleDown
            ),
            None
        );
    }
}
