//! Borrowed SVG outline requests and the glyph records retained by Canvas.
//! Implementations of the outline service are supplied by the embedding.
use crate::resources::FontFace;
use foundation::FontVariation;

/// Direction of a plain `shape_run` (hb_direction_t). The translated Blink
/// shaper stores the same four values.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextDirection {
    #[default]
    kLtr,
    kRtl,
    kTtb,
    kBtt,
}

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

pub struct ClipTextRequest<'a> {
    pub text: &'a str,
    pub families: &'a [String],
    pub size: f64,
    pub weight: f64,
    pub italic: bool,
    pub direction: TextDirection,
    pub language: &'a str,
}

/// Shaped glyphs in a plain text draw. The painter supplies the face and
/// resolved variations, so a retained draw needs no access to a font cache.
#[derive(Clone)]
pub struct PlainTextGlyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
}
#[derive(Clone)]
pub struct PlainTextGlyphRun {
    pub face: FontFace,
    pub size: f32,
    pub synthetic_bold: bool,
    pub synthetic_italic: bool,
    pub variations: Vec<FontVariation>,
    pub glyphs: Vec<PlainTextGlyph>,
}
pub struct PlainTextPaint {
    pub width: f32,
    pub runs: Vec<PlainTextGlyphRun>,
    pub skip_drawing: bool,
}
