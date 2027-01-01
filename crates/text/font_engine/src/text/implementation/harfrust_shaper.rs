//! Text shaping through HarfRust, the HarfBuzz project's Rust port.
//!
//! The default shaping engine receives the same
//! inputs Blink gives `hb_shape_full`: a font scaled to 16.16 pixels, the
//! specified CSS size as ptem (for AAT `trak`), an optional platform
//! font-functions override, and a UTF-16 range with its surrounding context.

use harfrust::{
    Buffer, ClusterLevel, Direction, Feature, FontFuncs, Language, Script, ShapeOptions, Tag,
};

use crate::fonts::shaping::font_features::FontFeatureRange;

use super::opentype_font::OpenTypeFont;

pub use crate::engine::components::{TextDirection, Utf16Glyph, Utf16Run};

/// One glyph of a plain `shape_run`, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapedGlyph {
    pub id: u32,
    pub cluster: u32,
    pub x_advance: f64,
    pub y_advance: f64,
    pub x_offset: f64,
    pub y_offset: f64,
}

/// The glyphs and total advance of a plain `shape_run`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub advance: f64,
}

pub(crate) fn direction(value: TextDirection) -> Direction {
    match value {
        TextDirection::kLtr => Direction::LeftToRight,
        TextDirection::kRtl => Direction::RightToLeft,
        TextDirection::kTtb => Direction::TopToBottom,
        TextDirection::kBtt => Direction::BottomToTop,
    }
}

// hb_direction_t values, which the translated Blink shaper stores.
fn hb_direction(value: Direction) -> u32 {
    match value {
        Direction::LeftToRight => 4,
        Direction::RightToLeft => 5,
        Direction::TopToBottom => 6,
        Direction::BottomToTop => 7,
        Direction::Invalid => 0,
    }
}

fn language(value: &str) -> Language {
    value.parse().expect("invalid HarfBuzz language")
}

fn script(value: &str) -> Script {
    value.parse().expect("invalid ISO 15924 script")
}

fn to_feature(feature: &FontFeatureRange) -> Feature {
    // Keep the hb_feature_t half-open cluster range verbatim. HarfRust
    // 0.16 Feature::new subtracts one from an excluded end, but set_masks
    // still compares cluster < end. A single-cluster halt would disappear.
    Feature {
        tag: Tag::from_u32(feature.tag),
        value: feature.value,
        start: feature.start,
        end: feature.end,
    }
}

/// Decodes `units[start..end]` as `hb_buffer_add_utf16` does: clusters are
/// code-unit indices into `units`, unpaired surrogates become U+FFFD, and the
/// text outside the range is the pre/post context.
fn add_utf16(buffer: &mut Buffer, units: &[u16], start: usize, end: usize) {
    // Chromium's HarfBuzz 886fc1e64538, hb-buffer.hh:109 and
    // hb-buffer.cc:1824-1863. HarfRust takes pre-context nearest first.
    // Walk backwards by scalar, including both halves of surrogate pairs.
    const CONTEXT_LENGTH: usize = 5;
    let mut context = [0; CONTEXT_LENGTH];
    let mut prev = start;
    let mut count = 0;
    while prev > 0 && count < CONTEXT_LENGTH {
        let limit = prev;
        prev -= 1;
        if (0xdc00..=0xdfff).contains(&units[prev])
            && prev > 0
            && (0xd800..=0xdbff).contains(&units[prev - 1])
        {
            prev -= 1;
        }
        context[count] = char::decode_utf16(units[prev..limit].iter().copied())
            .next()
            .unwrap()
            .unwrap_or(char::REPLACEMENT_CHARACTER) as u32;
        count += 1;
    }
    buffer.set_pre_context_codepoints(&context[..count]);
    let mut index = start;
    while index < end {
        let first = units[index];
        let (codepoint, length) = if (0xD800..=0xDBFF).contains(&first)
            && index + 1 < end
            && (0xDC00..=0xDFFF).contains(&units[index + 1])
        {
            (
                0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(units[index + 1]) - 0xDC00),
                2,
            )
        } else if (0xD800..=0xDFFF).contains(&first) {
            (0xFFFD, 1)
        } else {
            (u32::from(first), 1)
        };
        buffer.push(codepoint, index as u32);
        index += length;
    }
    count = 0;
    for ch in char::decode_utf16(units[end..].iter().copied()).take(CONTEXT_LENGTH) {
        context[count] = ch.unwrap_or(char::REPLACEMENT_CHARACTER) as u32;
        count += 1;
    }
    buffer.set_post_context_codepoints(&context[..count]);
}

/// `hb_shape_full` over a UTF-16 range, with HB_BUFFER_CLUSTER_LEVEL_MONOTONE_CHARACTERS
/// as Blink's HarfBuzzShaper sets it.
///
/// `scale` is the 16.16 pixel scale and `funcs` the optional platform
/// font-functions override (Blink's HarfBuzzFace sub-font).
#[allow(clippy::too_many_arguments)]
pub fn shape_utf16(
    font: &OpenTypeFont,
    scale: i32,
    funcs: Option<&dyn FontFuncs>,
    units: &[u16],
    start: u32,
    end: u32,
    text_direction: TextDirection,
    language_tag: Option<&str>,
    script_tag: Option<&str>,
    features: &[FontFeatureRange],
) -> Utf16Run {
    assert!(start <= end && end as usize <= units.len());
    let mut buffer = Buffer::new();
    buffer.set_direction(direction(text_direction));
    buffer.set_cluster_level(ClusterLevel::MonotoneCharacters);
    if let Some(value) = language_tag.filter(|value| !value.is_empty()) {
        buffer.set_language(Some(language(value)));
    }
    if let Some(value) = script_tag.filter(|value| !value.is_empty()) {
        buffer.set_script(Some(script(value)));
    }
    add_utf16(&mut buffer, units, start as usize, end as usize);
    buffer.guess_segment_properties();
    let resolved_direction = hb_direction(buffer.direction());
    let resolved_script = match buffer.script() {
        Some(value) if value != Script::UNKNOWN => u32::from_be_bytes(value.tag().to_be_bytes()),
        _ => 0,
    };
    let features: Vec<Feature> = features.iter().map(to_feature).collect();
    let mut shaper = font.ShaperFont();
    shaper.set_scale(scale);
    shaper.set_font_funcs(funcs);
    harfrust::shape(
        &shaper,
        &mut buffer,
        ShapeOptions::new()
            .features(&features)
            .point_size(Some(font.SpecifiedSize() as f32)),
    )
    .expect("HarfBuzz shaping failed");
    let glyphs = buffer
        .glyph_infos()
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, position)| Utf16Glyph {
            id: info.glyph_id,
            cluster: info.cluster,
            unsafe_to_break: info.unsafe_to_break(),
            x_advance: position.x_advance,
            y_advance: position.y_advance,
            x_offset: position.x_offset,
            y_offset: position.y_offset,
        })
        .collect();
    Utf16Run {
        glyphs,
        direction: resolved_direction,
        script: resolved_script,
    }
}

/// `OpenTypeFont::ShapeRun`: shapes UTF-8 text with the font's own metrics.
pub fn shape_run(
    font: &OpenTypeFont,
    utf8: &str,
    text_direction: TextDirection,
    language_tag: &str,
    script_tag: &str,
) -> ShapedRun {
    let mut buffer = Buffer::new();
    buffer.set_direction(direction(text_direction));
    if !language_tag.is_empty() {
        buffer.set_language(Some(language(language_tag)));
    }
    if !script_tag.is_empty() {
        buffer.set_script(Some(script(script_tag)));
    }
    buffer.push_str(utf8);
    buffer.guess_segment_properties();
    let shaper = font.ShaperFont();
    harfrust::shape(
        &shaper,
        &mut buffer,
        ShapeOptions::new().point_size(Some(font.SpecifiedSize() as f32)),
    )
    .expect("HarfBuzz shaping failed");
    let horizontal = matches!(text_direction, TextDirection::kLtr | TextDirection::kRtl);
    let mut result = ShapedRun {
        glyphs: Vec::with_capacity(buffer.len()),
        advance: 0.0,
    };
    for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
        let glyph = ShapedGlyph {
            id: info.glyph_id,
            cluster: info.cluster,
            x_advance: f64::from(position.x_advance) / 65536.0,
            y_advance: f64::from(position.y_advance) / 65536.0,
            x_offset: f64::from(position.x_offset) / 65536.0,
            y_offset: f64::from(position.y_offset) / 65536.0,
        };
        result.advance += if horizontal {
            glyph.x_advance
        } else {
            glyph.y_advance
        };
        result.glyphs.push(glyph);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // hb-buffer.cc:1824-1863. The adjacent text, including supplementary
    // characters, drives joining when shaping a slice inside a paragraph.
    #[test]
    fn utf16_context_starts_with_the_nearest_scalars() {
        let units: Vec<_> = "123ab🌍cdXef🌏gh456".encode_utf16().collect();
        let mut buffer = Buffer::new();
        add_utf16(&mut buffer, &units, 9, 10);
        assert_eq!(buffer.pre_context_codepoints(), &[100, 99, 0x1f30d, 98, 97]);
        assert_eq!(buffer.post_context_codepoints(), &[101, 102, 0x1f30f, 103, 104]);
        let mut buffer = Buffer::new();
        add_utf16(&mut buffer, &[0xd800, 65, 0xdc00], 1, 2);
        assert_eq!(buffer.pre_context_codepoints(), &[0xfffd]);
        assert_eq!(buffer.post_context_codepoints(), &[0xfffd]);
    }
}
