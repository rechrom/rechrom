//! Blink platform/fonts/shaping/stretchy_operator_shaper.cc:24-208.
use super::{glyph_data::HarfBuzzRunGlyphData, shape_result::ShapeResult};
use crate::fonts::{
    font::Font,
    opentype::{
        open_type_math_stretch_data::{AssemblyParameters, StretchAxis},
        open_type_math_support::{GlyphAssembly, OpenTypeMathSupport},
    },
    simple_font_data::SimpleFontData,
};
use foundation::TextDirection;

#[derive(Default)]
pub struct StretchMetrics {
    pub advance: f32,
    pub ascent: f32,
    pub descent: f32,
    pub italic_correction: f32,
}

pub struct StretchyOperatorShaper {
    character: char,
    axis: StretchAxis,
    direction: TextDirection,
}

impl StretchyOperatorShaper {
    pub fn new(character: char, axis: StretchAxis, direction: TextDirection) -> Self {
        Self {
            character,
            axis,
            direction,
        }
    }

    // math_layout_utils.cc:194-223. Vertical stretch must leave room for
    // the widest possible variant or part before a row knows its height.
    pub fn MaxGlyphWidth(&self, primary: &SimpleFontData) -> f32 {
        let glyph = primary.GlyphForMathCharacter(self.character as u32, self.direction);
        if glyph == 0 {
            return 0.;
        }
        let face = unsafe { &*primary.PlatformData().GetHarfBuzzFace() };
        let variants = OpenTypeMathSupport::GetGlyphVariantRecords(face, glyph, self.axis);
        let parts = OpenTypeMathSupport::GetGlyphPartRecords(face, glyph, self.axis);
        variants
            .chain(parts.into_iter().flat_map(|a| a.parts).map(|p| p.glyph))
            .map(|g| primary.WidthForGlyph(g))
            .fold(0., f32::max)
    }

    // The caller has selected an operator whose primary face has a glyph.
    pub fn Shape(&self, font: &Font, target: f32) -> (*const ShapeResult, StretchMetrics) {
        let primary = unsafe { font.PrimaryFont().as_ref() }.expect("operator has a primary font");
        let face = unsafe { &*primary.PlatformData().GetHarfBuzzFace() };
        let glyph = primary.GlyphForMathCharacter(self.character as u32, self.direction);
        let horizontal = self.axis == StretchAxis::Horizontal;
        // Use ink extents to choose a variant. Its advance can be different.
        let mut variants =
            OpenTypeMathSupport::GetGlyphVariantRecords(face, glyph, self.axis).map(|g| {
                let bounds = primary.BoundsForGlyph(g);
                let size = if horizontal {
                    bounds.width()
                } else {
                    bounds.height()
                };
                (g, size, bounds)
            });
        let mut chosen = variants.next().expect("base glyph comes first");
        while chosen.1 < target {
            let Some(next) = variants.next() else { break };
            chosen = next;
        }
        let (variant, size, bounds) = chosen;
        if size < target {
            if let Some(assembly) = OpenTypeMathSupport::GetGlyphPartRecords(face, glyph, self.axis)
            {
                let italic_correction = assembly.italic_correction;
                if let Some(params) = Assembly(assembly, target) {
                    let result = ShapeResult::CreateForStretchyMathOperatorAssembly(
                        font,
                        self.direction,
                        self.axis,
                        &params,
                    );
                    let ink = unsafe { &*result }.ComputeInkBounds();
                    let (advance, ascent, descent) = if horizontal {
                        (ink.width(), -ink.y(), ink.bottom())
                    } else {
                        (ink.height(), ink.width(), 0.)
                    };
                    return (
                        result,
                        StretchMetrics {
                            advance,
                            ascent,
                            descent,
                            italic_correction,
                        },
                    );
                }
            }
        }
        let metrics = StretchMetrics {
            advance: primary.WidthForGlyph(variant),
            ascent: -bounds.y(),
            descent: bounds.bottom(),
            italic_correction: OpenTypeMathSupport::MathItalicCorrection(face, variant),
        };
        (
            ShapeResult::CreateForStretchyMathOperatorGlyph(font, self.direction, variant, size),
            metrics,
        )
    }
}

// Repeat each extender equally. Start and end connectors exposed on the
// outside of the assembly impose no limit on its overlap.
fn Assembly(assembly: GlyphAssembly, target: f32) -> Option<AssemblyParameters> {
    let GlyphAssembly {
        parts, min_overlap, ..
    } = assembly;
    let mut max_overlap = f32::MAX;
    let (mut fixed, mut extenders) = (0u32, 0u32);
    let (mut fixed_size, mut extender_size) = (0., 0.);
    for (i, part) in parts.iter().enumerate() {
        if part.is_extender {
            extenders += 1;
            extender_size += part.full_advance;
        } else {
            fixed += 1;
            fixed_size += part.full_advance;
        }
        if part.is_extender || i > 0 {
            max_overlap = max_overlap.min(part.start_connector_length);
        }
        if part.is_extender || i + 1 < parts.len() {
            max_overlap = max_overlap.min(part.end_connector_length);
        }
    }
    let step = extender_size - min_overlap * extenders as f32;
    if extenders == 0 || max_overlap < min_overlap || step <= 0. {
        return None;
    }
    let needed = (target - fixed_size + min_overlap * (fixed as f32 - 1.)) / step;
    let repetition_count =
        (needed.ceil() as u32).min((HarfBuzzRunGlyphData::kMaxGlyphs - fixed) / extenders);
    let glyph_count = fixed + repetition_count * extenders;
    let joins = glyph_count.checked_sub(1)? as f32;
    let extent = fixed_size + repetition_count as f32 * extender_size;
    let connector_overlap = if joins > 0. {
        ((extent - target) / joins).clamp(min_overlap, max_overlap)
    } else {
        max_overlap
    };
    Some(AssemblyParameters {
        connector_overlap,
        repetition_count,
        glyph_count,
        stretch_size: extent - connector_overlap * joins,
        parts,
    })
}
