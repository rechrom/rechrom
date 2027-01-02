//! The Web strike supplies a glyph ID to Canvas via a private-use scalar.
//! Skia loads that same glyph on the original face (SkFontHost_FreeType.cpp,
//! generateMetrics). Host hinting still needs the Unicode-to-glyph mappings
//! of the face. Replacing those mappings with just the aliases changes widths.
use font_engine::embedder::OpenTypeFont;
use read_fonts::{
    tables::cmap::{CmapIterLimits, SequentialMapGroup},
    FontRef, TableProvider,
};

pub(super) const GLYPH_BASE: u32 = 0xeffff;
pub(super) struct CanvasFont {
    pub(super) groups: Box<[SequentialMapGroup]>,
    pub(super) features: Box<[[u8; 4]]>,
}

// FreeType's auto-hinter uses GSUB coverage to classify alternate glyphs
// (afshaper.c, af_shaper_get_coverage). Keep those lookups available for
// hinting only if the host shaper can disable every substitution. A required
// LangSys feature runs even when font-feature-settings sets it to zero.
fn optional_features(face: &FontRef<'_>) -> Option<Box<[[u8; 4]]>> {
    let gsub = face.gsub().ok()?;
    let scripts = gsub.script_list().ok()?;
    for record in scripts.script_records() {
        let script = record.script(scripts.offset_data()).ok()?;
        let languages = script
            .lang_sys_records()
            .iter()
            .map(|record| record.lang_sys(script.offset_data()));
        for lang in script.default_lang_sys().into_iter().chain(languages) {
            if lang.ok()?.required_feature_index() != 0xffff {
                return None;
            }
        }
    }
    let mut tags = Vec::new();
    for feature in gsub.feature_list().ok()?.feature_records() {
        let tag = feature.feature_tag().to_be_bytes();
        if !tag.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
            return None;
        }
        tags.push(tag);
    }
    tags.dedup(); // The OpenType feature list is sorted by tag.
    Some(tags.into_boxed_slice())
}

// The original font stays with HarfRust. Only the worker's private format 12
// subtable gives the glyph aliases precedence over a conflicting code point.
pub(super) fn tables(font: &OpenTypeFont) -> CanvasFont {
    let mut features = None;
    let mut groups: Vec<SequentialMapGroup> = Vec::new();
    let count = font.GlyphCount();
    let first = GLYPH_BASE + 1;
    let last = GLYPH_BASE + count.saturating_sub(1);
    if let Ok(face) = FontRef::from_index(font.SourceBytes(), font.FaceIndex()) {
        features = optional_features(&face);
        if let Some((_, _, table)) = face.cmap().ok().and_then(|cmap| cmap.best_subtable()) {
            let limits = CmapIterLimits::default_for_font(&face);
            for (code, glyph) in table.iter_with_limits(limits) {
                let glyph = glyph.to_u32();
                if glyph == 0
                    || glyph >= count
                    || char::from_u32(code).is_none()
                    || (first..=last).contains(&code)
                {
                    continue;
                }
                if let Some(group) = groups.last_mut() {
                    if code <= group.end_char_code() {
                        continue;
                    }
                    if code == group.end_char_code() + 1
                        && glyph == group.start_glyph_id() + (code - group.start_char_code())
                    {
                        group.end_char_code = code.into();
                        continue;
                    }
                }
                groups.push(SequentialMapGroup {
                    start_char_code: code.into(),
                    end_char_code: code.into(),
                    start_glyph_id: glyph.into(),
                });
            }
        }
    }
    if first <= last {
        let index = groups.partition_point(|group| group.start_char_code() < first);
        groups.insert(
            index,
            SequentialMapGroup {
                start_char_code: first.into(),
                end_char_code: last.into(),
                start_glyph_id: 1.into(),
            },
        );
    }
    CanvasFont {
        groups: groups.into(),
        features: features.unwrap_or_default(),
    }
}
