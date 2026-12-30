//! Ports of the Chromium platform/fonts unit tests that pin bug-prone shaping
//! behaviour (third_party/blink/renderer/platform/fonts/shaping/*_test.cc at
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). They build `Font`s
//! and call the translated shaper, ShapeResult, ShapeResultView and
//! NGShapeCache directly, as the Chromium tests do, so they live inside the
//! crate. Door-level behaviour is covered by `crates/text/font_engine/tests/`.
//!
//! Every test function is named after the Chromium test it ports, or cites
//! the Chromium source it pins when no single Chromium test covers it.
//!
//! Chromium shapes with platform test fonts (Ahem, MEgalopolis, Noto). These
//! tests use two bundled fixtures instead, so expectations are exact on every
//! platform and need no system font:
//! - Roboto-Regular.ttf (assets/fonts, Apache-2.0, see assets/fonts/README.md):
//!   Latin, Latin-1, GPOS `kern`, GSUB `liga` with fi, fl, ffi and ffl.
//! - `minimal_font::Build`: 1000 units/em; U+0020 → glyph 1 (advance 250),
//!   U+0030 → glyph 2 (600), the requested rectangle character and U+05D0
//!   → glyph 3 (700); no GSUB/GPOS.

mod harfbuzz_shaper_test;
mod ng_shape_cache_test;
mod shape_result_test;
mod shape_result_view_test;

use crate::fonts::canvas_rotation_in_vertical::CanvasRotationInVertical;
use crate::fonts::font::Font;
use crate::fonts::font_description::FontDescription;
use crate::fonts::font_orientation::FontOrientation;
use crate::fonts::font_platform_data::FontPlatformData;
use crate::fonts::shaping::harfbuzz_shaper::HarfBuzzShaper;
use crate::fonts::shaping::shape_result::ShapeResult;
use crate::fonts::shaping::shape_result_run::ShapeResultRun;
use crate::fonts::shaping::shape_result_view::ShapeResultView;
use crate::fonts::simple_font_data::SimpleFontData;
use crate::fonts::text_rendering_mode::TextRenderingMode;
use crate::text::implementation::opentype_font::OpenTypeFont;
use foundation::{ MakeGarbageCollected, String as BlinkString, TextDirection};
use std::ffi::c_void;
use std::sync::Arc;

pub(super) const kFontSize: f32 = 16.0;

pub(super) const kRoboto: &[u8] = include_bytes!("../../../../../assets/fonts/Roboto-Regular.ttf");
/// Glyph ids of Roboto's GSUB `liga` outputs (lookup 0: fi, ffi; lookup 1:
/// fl, ffl) in the bundled Skia resource.
pub(super) const kRobotoFiGlyph: u16 = 161;
pub(super) const kRobotoFlGlyph: u16 = 162;
pub(super) const kRobotoFfiGlyph: u16 = 163;

/// minimal_font advances at `kFontSize` (1000 units/em).
pub(super) const kMinimalRectangleAdvance: f32 = 700.0 * kFontSize / 1000.0;
pub(super) const kMinimalSpaceAdvance: f32 = 250.0 * kFontSize / 1000.0;
pub(super) const kMinimalDigitZeroAdvance: f32 = 600.0 * kFontSize / 1000.0;
/// HarfBuzz 16.16 advances and TextRunLayoutUnit keep 1/65536 px.
pub(super) const kAdvanceTolerance: f32 = 1e-3;

pub(super) const kAlef: char = '\u{05D0}';

/// A SimpleFontData over `bytes` at `kFontSize`, with HarfBuzz's own
/// advances (no platform backend).
pub(super) fn CreateFace(bytes: &[u8]) -> *const SimpleFontData {
    let typeface = Arc::new(OpenTypeFont::new(bytes, 0, kFontSize as f64, &[]));
    let platform = MakeGarbageCollected(FontPlatformData::new(
        Some(std::sync::Arc::new(crate::embedder::FontShapingEngine)),
        typeface,
        None,
        kFontSize,
        false,
        false,
        TextRenderingMode::kAutoTextRendering,
        vec![],
        FontOrientation::kHorizontal,
        vec![],
    ));
    SimpleFontData::Create(platform)
}

pub(super) fn Roboto() -> *const SimpleFontData {
    CreateFace(kRoboto)
}

pub(super) fn Cmap(bytes: &[u8]) -> &[u8] {
    read_fonts::FontRef::new(bytes)
        .unwrap()
        .table_data(harfrust::Tag::new(b"cmap"))
        .unwrap()
        .as_bytes()
}

/// minimal_font with `rectangle` mapped to glyph 3. Format 12 cmap groups
/// must be sorted; the builder emits the rectangle before U+05D0.
pub(super) fn MinimalFontBytes(rectangle: char) -> Vec<u8> {
    let mut bytes = crate::minimal_font::Build(false, 0, rectangle as u32, false, false);
    let cmap = Cmap(&bytes);
    let offset = cmap.as_ptr() as usize - bytes.as_ptr() as usize;
    let length = cmap.len();
    let mut groups: Vec<_> = bytes[offset + 28..offset + length]
        .chunks_exact(12)
        .map(|group| group.to_vec())
        .collect();
    groups.sort();
    for (index, group) in groups.iter().enumerate() {
        bytes[offset + 28 + index * 12..offset + 40 + index * 12].copy_from_slice(group);
    }
    bytes
}

pub(super) fn Minimal(rectangle: char) -> *const SimpleFontData {
    CreateFace(&MinimalFontBytes(rectangle))
}

/// Font::new_with_ordered_fonts: every face is a family face, the first is
/// primary (Chromium's FontFallbackList order).
pub(super) fn FontWith(faces: &[*const SimpleFontData]) -> Font {
    Font::new_with_ordered_fonts(FontDescription::default(), faces)
}

pub(super) fn FontWithDescription(
    description: FontDescription,
    faces: &[*const SimpleFontData],
) -> Font {
    Font::new_with_ordered_fonts(description, faces)
}

pub(super) fn Text(text: &str) -> BlinkString {
    let units: Vec<u16> = text.encode_utf16().collect();
    BlinkString::from_utf16(&units)
}

/// The returned reference lives until the test's LayoutHeapScope ends.
pub(super) fn Shape<'a>(font: &Font, text: &str, direction: TextDirection) -> &'a ShapeResult {
    unsafe { &*HarfBuzzShaper::new(Text(text)).Shape(font, direction) }
}

pub(super) fn Runs(result: &ShapeResult) -> Vec<&ShapeResultRun> {
    result
        .RunsOrParts()
        .iter()
        .map(|run| unsafe { &*run.Get() })
        .collect()
}

/// One glyph reported by ForEachGlyph (Chromium's ShapeResultTestGlyphInfo
/// plus the run's font).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlyphInfo {
    pub(super) character_index: u32,
    pub(super) glyph: u16,
    /// Total advance before this glyph.
    pub(super) advance: f32,
    pub(super) font: *const SimpleFontData,
}

// cpp: shaping/shape_result_test_info.cc AddGlyphInfo.
fn AddGlyphInfo(
    context: *mut c_void,
    character_index: u32,
    glyph: u16,
    _glyph_offset: gfx::Vector2dF,
    advance: f32,
    _is_horizontal: bool,
    _rotation: CanvasRotationInVertical,
    font: *const SimpleFontData,
) {
    let glyphs = unsafe { &mut *(context as *mut Vec<GlyphInfo>) };
    glyphs.push(GlyphInfo {
        character_index,
        glyph,
        advance,
        font,
    });
}

pub(super) fn Glyphs(result: &ShapeResult) -> Vec<GlyphInfo> {
    let mut glyphs = Vec::new();
    result.ForEachGlyph(
        0.0,
        AddGlyphInfo,
        &mut glyphs as *mut Vec<GlyphInfo> as *mut c_void,
    );
    glyphs
}

pub(super) fn ViewGlyphs(view: &ShapeResultView) -> Vec<GlyphInfo> {
    let mut glyphs = Vec::new();
    view.ForEachGlyph(
        0.0,
        AddGlyphInfo,
        &mut glyphs as *mut Vec<GlyphInfo> as *mut c_void,
    );
    glyphs
}

/// Chromium's CompareResultGlyphs (shape_result_view_test.cc): `test`
/// matches `reference[reference_start..]` in character index and glyph, and
/// its advances are the reference's relative to `reference_start`.
pub(super) fn AssertResultGlyphs(
    test: &[GlyphInfo],
    reference: &[GlyphInfo],
    reference_start: usize,
    num_glyphs: usize,
) {
    assert_eq!(test.len(), num_glyphs);
    let advance_offset = reference[reference_start].advance;
    for (index, glyph) in test.iter().enumerate() {
        let expected = &reference[reference_start + index];
        assert_eq!(
            (glyph.character_index, glyph.glyph),
            (expected.character_index, expected.glyph),
            "glyph {index}"
        );
        assert_near(glyph.advance, expected.advance - advance_offset, kAdvanceTolerance);
    }
}

#[track_caller]
pub(super) fn assert_near(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}
