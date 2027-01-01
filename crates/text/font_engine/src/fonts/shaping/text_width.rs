#![allow(non_snake_case)]

use crate::fonts::font::Font;
use foundation::StringView;
use text_break::bidi_paragraph::BidiParagraph;

use super::harfbuzz_shaper::HarfBuzzShaper;

// cpp: font_engine/fonts/shaping/text_width.h:10-14
// cpp: font_engine/fonts/shaping/text_width.cc:13-26
pub fn ComputeTextWidth(text: &StringView, font: *const Font) -> f32 {
    if text.IsEmpty() {
        return 0.0;
    }
    // Use the shaper retained by the resolved face. Geometry queries must
    // not instantiate a native shaper or select a different font cache.
    let Some(font) = (unsafe { font.as_ref() }) else {
        return 0.0;
    };
    let Some(primary) = (unsafe { font.PrimaryFont().as_ref() }) else {
        return 0.0;
    };
    let Some(shaping) = primary.PlatformData().shaping.as_deref() else {
        return 0.0;
    };
    shaping.TextWidth(text, font)
}

pub(crate) fn MeasureWithFallback(text: &StringView, font: &Font) -> f32 {
    let shaper = HarfBuzzShaper::new(text.ToString());
    let shape = shaper.Shape(font, BidiParagraph::BaseDirectionForStringOrLtr(text));
    if shape.is_null() {
        0.0
    } else {
        unsafe { &*shape }.Width()
    }
}
