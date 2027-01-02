//! The Web strike supplies a glyph ID to Canvas via a private-use scalar.
//! Skia loads that same glyph on the original face (SkFontHost_FreeType.cpp,
//! generateMetrics). Host hinting still needs the Unicode-to-glyph mappings
//! of the face. Replacing those mappings with just the aliases changes widths.
use font_engine::embedder::OpenTypeFont;
use read_fonts::{
    tables::cmap::{CmapIterLimits, SequentialMapGroup},
    FontRef, TableProvider,
};
use std::sync::Arc;

pub(super) const GLYPH_BASE: u32 = 0xeffff;
pub(super) type Groups = Arc<[SequentialMapGroup]>;

// The original font stays with HarfRust. Only the worker's private format 12
// subtable gives the glyph aliases precedence over a conflicting code point.
pub(super) fn groups(font: &OpenTypeFont) -> Groups {
    let mut groups: Vec<SequentialMapGroup> = Vec::new();
    let count = font.GlyphCount();
    let first = GLYPH_BASE + 1;
    let last = GLYPH_BASE + count.saturating_sub(1);
    if let Ok(face) = FontRef::from_index(font.SourceBytes(), font.FaceIndex()) {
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
    groups.into()
}
