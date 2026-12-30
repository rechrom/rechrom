//! FontEngine-owned shaping and glyph-outline extraction for SVG clip text.
//! The DOM/Paint boundary supplies immutable catalog faces; this module owns
//! fallback selection, HarfBuzz shaping and variable-font outline expansion.

use crate::{FontFace, OpenTypeFont, TextDirection};
use foundation::StableSort;
use harfrust::GlyphId;
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineVerb {
    MoveTo,
    LineTo,
    QuadraticTo,
    CubicTo,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineCommand {
    pub verb: OutlineVerb,
    pub values: [f64; 6],
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlinedGlyph {
    pub commands: Vec<OutlineCommand>,
    /// UTF-8 byte offset in the original request. This preserves HarfBuzz's
    /// cluster contract across fallback spans for SVG per-character layout.
    pub cluster: u32,
    pub x_offset: f64,
    pub y_offset: f64,
    pub advance: f64,
}

/// Produce positioned vector paths for SVG clips and patterns. The catalog
/// and request are borrowed for one call. Clusters must be UTF-8 byte offsets
/// into request.text. Empty paths still contribute their glyph advance.
pub trait IFontOutlineEngine: Send + Sync {
    fn Shape(
        &self,
        request: &ClipTextRequest<'_>,
        faces: &[FontFace],
    ) -> Result<Vec<OutlinedGlyph>, String>;
}

/// Retained paint resources compare the identity of the installed service.
impl PartialEq for dyn IFontOutlineEngine {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::addr_eq(self, other)
    }
}

pub struct FontOutlineEngine;

pub struct ClipTextRequest<'a> {
    pub text: &'a str,
    pub families: &'a [String],
    pub size: f64,
    pub weight: f64,
    pub italic: bool,
    pub direction: TextDirection,
    pub language: &'a str,
}

struct Builder {
    commands: Vec<OutlineCommand>,
    scale: f64,
}
impl Builder {
    fn point(&self, x: f32, y: f32) -> (f64, f64) {
        (f64::from(x) * self.scale, -f64::from(y) * self.scale)
    }
}
impl PathSink for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.commands.push(OutlineCommand {
            verb: OutlineVerb::MoveTo,
            values: [x, y, 0.0, 0.0, 0.0, 0.0],
        });
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.commands.push(OutlineCommand {
            verb: OutlineVerb::LineTo,
            values: [x, y, 0.0, 0.0, 0.0, 0.0],
        });
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.point(x1, y1);
        let (x, y) = self.point(x, y);
        self.commands.push(OutlineCommand {
            verb: OutlineVerb::QuadraticTo,
            values: [x1, y1, x, y, 0.0, 0.0],
        });
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.point(x1, y1);
        let (x2, y2) = self.point(x2, y2);
        let (x, y) = self.point(x, y);
        self.commands.push(OutlineCommand {
            verb: OutlineVerb::CubicTo,
            values: [x1, y1, x2, y2, x, y],
        });
    }
    fn close(&mut self) {
        self.commands.push(OutlineCommand {
            verb: OutlineVerb::Close,
            values: [0.0; 6],
        });
    }
}

impl OpenTypeFont {
    /// Extract the outline at the same named instance and variation location
    /// used for shaping. The sink scales font units and flips the Y axis.
    pub fn GlyphOutline(&self, glyph: u16, size: f32) -> Option<Vec<OutlineCommand>> {
        self.outline(glyph, f64::from(size))
    }

    fn outline(&self, glyph: u16, size: f64) -> Option<Vec<OutlineCommand>> {
        let outlines = self.HarfRustFont().outline_glyphs();
        let glyph = outlines.get(GlyphId::new(u32::from(glyph)))?;
        let mut builder = Builder {
            commands: Vec::new(),
            scale: size / f64::from(self.UnitsPerEm()),
        };
        glyph
            .draw(&DrawOptions::default(), DrawMemory::Scratch, &mut builder)
            .ok()?;
        (!builder.commands.is_empty()).then_some(builder.commands)
    }

    pub fn HasColorGlyph(&self, glyph: u16) -> bool {
        let font = self.HarfRustFont();
        let id = GlyphId::new(u32::from(glyph));
        font.color_glyphs().get(id).is_some()
            || font.bitmap_strikes().select_bitmap(id, None).is_some()
    }
}

impl IFontOutlineEngine for FontOutlineEngine {
    fn Shape(
        &self,
        request: &ClipTextRequest<'_>,
        faces: &[FontFace],
    ) -> Result<Vec<OutlinedGlyph>, String> {
        if request.text.is_empty() {
            return Ok(Vec::new());
        }
        if !request.size.is_finite() || request.size <= 0.0 {
            return Err("invalid SVG clip text font size".into());
        }
        // Resolve the fallback order once. Keep ties in catalog order and only
        // open faces reached by a character in their unicode-range.
        let family_rank = |face: &FontFace| {
            request
                .families
                .iter()
                .position(|family| family.eq_ignore_ascii_case(&face.family))
                .unwrap_or(usize::MAX)
        };
        let mut candidates: Vec<_> = faces
            .iter()
            .filter(|face| !face.bytes.is_empty())
            .map(|face| (face, OnceCell::new()))
            .collect();
        candidates.stable_sort_by(|(a, _), (b, _)| {
            family_rank(a)
                .cmp(&family_rank(b))
                .then_with(|| (a.italic != request.italic).cmp(&(b.italic != request.italic)))
                .then_with(|| {
                    (a.weight - request.weight)
                        .abs()
                        .total_cmp(&(b.weight - request.weight).abs())
                })
        });
        let mut spans: Vec<(usize, usize, &OpenTypeFont)> = Vec::new();
        for (byte, character) in request.text.char_indices() {
            let code = character as u32;
            let font = candidates
                .iter()
                .find_map(|(face, cached)| {
                    if !face.unicode_ranges.is_empty()
                        && !face
                            .unicode_ranges
                            .iter()
                            .any(|range| (range.start..=range.end).contains(&code))
                    {
                        return None;
                    }
                    let font = cached
                        .get_or_init(|| {
                            OpenTypeFont::try_new_shared(
                                face.bytes.clone(),
                                face.face_index,
                                request.size,
                                &face.variations,
                            )
                        })
                        .as_ref()?;
                    font.GlyphForCharacter(code).map(|_| font)
                })
                .ok_or_else(|| format!("missing SVG clip glyph U+{code:04X}"))?;
            let end = byte + character.len_utf8();
            if let Some((_, previous_end, previous)) = spans.last_mut() {
                if std::ptr::eq(*previous, font) {
                    *previous_end = end;
                    continue;
                }
            }
            spans.push((byte, end, font));
        }
        let mut output = Vec::new();
        for (start, end, font) in spans {
            let shaped = font.ShapeRun(
                &request.text[start..end],
                request.direction,
                request.language,
                "",
            );
            for glyph in shaped.glyphs {
                let id =
                    u16::try_from(glyph.id).map_err(|_| "SVG clip glyph id overflow".to_owned())?;
                let commands = match font.outline(id, request.size) {
                    Some(commands) => commands,
                    // Blank glyphs such as spaces still contribute their advance.
                    None if font
                        .Extents(glyph.id)
                        .is_some_and(|e| e.width != 0.0 && e.height != 0.0) =>
                    {
                        return Err("missing SVG clip glyph outline".into());
                    }
                    None => Vec::new(),
                };
                output.push(OutlinedGlyph {
                    commands,
                    cluster: u32::try_from(start)
                        .unwrap_or(u32::MAX)
                        .saturating_add(glyph.cluster),
                    x_offset: glyph.x_offset,
                    y_offset: -glyph.y_offset,
                    advance: glyph.x_advance,
                });
            }
        }
        Ok(output)
    }
}
