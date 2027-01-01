// Blink platform/fonts/shaping/han_kerning.h and han_kerning.cc.
#![allow(non_snake_case, dead_code)]

use super::font_features::FontFeatureRange;
use super::harfbuzz_face::SkiaScalarToHarfBuzzPosition;
use super::harfbuzz_shaper::{GlyphData, HarfBuzzShaper};
use super::text_spacing_trim::TextSpacingTrim;
use crate::engine::components::Utf16Run;
use crate::fonts::glyph::Glyph;
use crate::fonts::simple_font_data::SimpleFontData;
use crate::text::implementation::opentype_layout;
use foundation::{HanKerningCharType as CharType, String, TextDirection};
use gfx::{PointF, RectF, SizeF};
use text_break::character::Character;
use text_break::layout_locale::LayoutLocale;

// cpp: font_engine/fonts/shaping/han_kerning.h:50-55
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub is_horizontal: bool,
    pub is_line_start: bool,
    pub apply_start: bool,
    pub apply_end: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            is_horizontal: true,
            is_line_start: false,
            apply_start: false,
            apply_end: false,
        }
    }
}

// cpp: font_engine/fonts/shaping/han_kerning.h:126,139-149
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Priority {
    kText,
    kCache,
}

pub struct HanKerning {
    may_apply_: bool,
    segment_start_: u32,
    segment_end_: u32,
    last_start_: u32,
    last_end_: u32,
    last_font_data_: Option<FontData>,
    char_types_: Vec<CharType>,
    unsafe_to_break_before_: Vec<u32>,
}

impl HanKerning {
    // cpp: font_engine/fonts/shaping/han_kerning.h:67,70-73
    pub fn MayApply(&self) -> bool {
        self.may_apply_
    }
    pub fn UnsafeToBreakBefore(&self) -> &[u32] {
        &self.unsafe_to_break_before_
    }
    pub fn ClearUnsafeToBreakBefore(&mut self) {
        self.unsafe_to_break_before_.clear();
    }

    // cpp: font_engine/fonts/shaping/han_kerning.h:164-174
    pub fn ShouldKern(kind: CharType, last_type: CharType) -> bool {
        kind == CharType::kOpen
            && matches!(
                last_type,
                CharType::kOpen | CharType::kMiddle | CharType::kClose | CharType::kOpenNarrow
            )
    }
    pub fn ShouldKernLast(kind: CharType, last_type: CharType) -> bool {
        last_type == CharType::kClose
            && matches!(
                kind,
                CharType::kClose | CharType::kMiddle | CharType::kCloseNarrow
            )
    }

    // han_kerning.h:57-65,152-157. One instance per shaping segment, shared
    // by the retries for missing clusters.
    pub(super) fn new(text: &[u16], start: u32, end: u32, trim: TextSpacingTrim) -> Self {
        Self {
            may_apply_: trim != TextSpacingTrim::kSpaceAll
                && Self::MayApplyTo(&text[start as usize..end as usize]),
            segment_start_: start,
            segment_end_: end,
            char_types_: Vec::new(),
            unsafe_to_break_before_: Vec::new(),
            last_font_data_: None,
            last_start_: 0,
            last_end_: 0,
        }
    }

    fn MayApplyTo(text: &[u16]) -> bool {
        text.iter()
            .any(|&ch| Character::MaybeHanKerningOpenOrCloseFast(i32::from(ch)))
    }

    // han_kerning.cc:145-219. Only neighbours outside this retry prefer the
    // preceding face's classification. TextSpacingTrimFallback2 is test-only.
    fn CharTypeAt(
        &mut self,
        text: &[u16],
        i: u32,
        data: &FontData,
        priority: Priority,
    ) -> CharType {
        let index = i as usize;
        let Some(cached) = self.char_types_.get_mut(index) else {
            return Self::GetCharType(text[index], data);
        };
        if priority == Priority::kText || *cached == CharType::kInvalid {
            *cached = Self::GetCharType(text[index], data);
        }
        *cached
    }

    // han_kerning.cc:22-41,221-337. Use contextual spacing inside a run
    // when supported. Otherwise request alternate spacing at each affected
    // cluster. Never enable both features over the same internal pair.
    pub(super) fn AppendFontFeatures(
        &mut self,
        text: &[u16],
        start: u32,
        end: u32,
        font: &SimpleFontData,
        locale: &LayoutLocale,
        options: Options,
        features: &mut Vec<FontFeatureRange>,
    ) -> bool {
        if (start != self.segment_start_ || end != self.segment_end_)
            && !Self::MayApplyTo(&text[start as usize..end as usize])
        {
            return false;
        }
        let data = font.HanKerningData(locale, options.is_horizontal);
        if !data.has_alternate_spacing
            || features.iter().any(|f| {
                f.value != 0
                    && matches!(
                        &f.tag.to_be_bytes(),
                        b"halt"
                            | b"hwid"
                            | b"palt"
                            | b"pwid"
                            | b"qwid"
                            | b"twid"
                            | b"valt"
                            | b"vhal"
                            | b"vpal"
                    )
            })
        {
            return false;
        }
        self.last_start_ = start;
        self.last_end_ = end;
        let tag = u32::from_be_bytes(if options.is_horizontal {
            *b"halt"
        } else {
            *b"vhal"
        });
        let mut alternate = |index| {
            features.push(FontFeatureRange {
                tag,
                value: 1,
                start: index,
                end: index + 1,
            });
        };
        let mut last = self.CharTypeAt(text, start, &data, Priority::kText);
        if options.apply_start {
            alternate(start);
            self.unsafe_to_break_before_.push(start);
        } else if start != 0 && !options.is_line_start {
            self.last_start_ -= 1;
            let prev = self.CharTypeAt(text, start - 1, &data, Priority::kCache);
            if Self::ShouldKern(last, prev) {
                alternate(start);
                self.unsafe_to_break_before_.push(start);
            }
        }
        if data.has_contextual_spacing {
            if end - 1 > start && !options.apply_end && (end as usize) < text.len() {
                last = Self::GetCharType(text[end as usize - 1], &data);
            }
        } else {
            for i in start + 1..end {
                let kind = self.CharTypeAt(text, i, &data, Priority::kText);
                if Self::ShouldKernLast(kind, last) {
                    alternate(i - 1);
                    self.unsafe_to_break_before_.push(i);
                } else if Self::ShouldKern(kind, last) {
                    alternate(i);
                    self.unsafe_to_break_before_.push(i);
                }
                last = kind;
            }
        }
        if options.apply_end {
            alternate(end - 1);
        } else if (end as usize) < text.len() {
            self.last_end_ += 1;
            let next = self.CharTypeAt(text, end, &data, Priority::kCache);
            if Self::ShouldKernLast(next, last) {
                alternate(end - 1);
            }
        }
        self.last_font_data_ = Some(data);
        true
    }

    // han_kerning.cc:339-360. Seed the neighbour cache only on fallback.
    pub(super) fn PrepareFallback(&mut self, text: &[u16]) {
        let Some(data) = self.last_font_data_.as_ref() else {
            return;
        };
        if self.char_types_.is_empty() {
            self.char_types_.resize(text.len(), CharType::kInvalid);
        }
        for i in self.last_start_ as usize..self.last_end_ as usize {
            if self.char_types_[i] == CharType::kInvalid {
                self.char_types_[i] = Self::GetCharType(text[i], data);
            }
        }
    }

    // The normal OpenType shaper has already applied halt/vhal. For an
    // opaque horizontal face there is no GPOS table. Ask the platform for
    // the actual halt advance changes at the selected indices. Opening
    // punctuation removes space on the left, closing punctuation on the
    // right (han_kerning.cc:364-395).
    pub(super) fn ApplyToBuffer(
        &self,
        font: &SimpleFontData,
        text: &[u16],
        features: &[FontFeatureRange],
        buffer: &mut Utf16Run,
    ) {
        if !self.unsafe_to_break_before_.is_empty() {
            for glyph in &mut buffer.glyphs {
                if self
                    .unsafe_to_break_before_
                    .binary_search(&glyph.cluster)
                    .is_ok()
                {
                    glyph.unsafe_to_break = true;
                }
            }
        }
        if features.is_empty() || features[0].tag != u32::from_be_bytes(*b"halt") {
            return;
        }
        let platform = font.PlatformData();
        let Some(face) = platform.RawFont().Source().platform_font() else {
            return;
        };
        let scalars: Vec<u32> = features
            .iter()
            .map(|f| u32::from(text[f.start as usize]))
            .collect();
        let mut changes = vec![0.; scalars.len()];
        let scale = platform.DeviceScaleFactor();
        face.horizontal_alternate_spacing(
            platform.size() * scale,
            platform.SyntheticBold(),
            &scalars,
            &mut changes,
        );
        let data = self.last_font_data_.as_ref().unwrap();
        for glyph in &mut buffer.glyphs {
            if glyph.id == 0 {
                continue;
            }
            let Ok(i) = features.binary_search_by_key(&glyph.cluster, |f| f.start) else {
                continue;
            };
            let change = SkiaScalarToHarfBuzzPosition(changes[i] / scale);
            glyph.x_advance = glyph.x_advance.saturating_add(change);
            if Self::GetCharType(scalars[i] as u16, data) == CharType::kOpen {
                glyph.x_offset = glyph.x_offset.saturating_add(change);
            }
        }
    }
}

// Rust cannot nest a struct in an impl. This module's FontData corresponds to
// HanKerning::FontData and retains the source field defaults and constructor.
// cpp: font_engine/fonts/shaping/han_kerning.h:89-116
#[derive(Clone, Debug)]
pub struct FontData {
    pub has_alternate_spacing: bool,
    pub has_contextual_spacing: bool,
    pub is_quote_fullwidth: bool,
    pub type_for_dot: CharType,
    pub type_for_colon: CharType,
    pub type_for_semicolon: CharType,
}

impl Default for FontData {
    fn default() -> Self {
        Self {
            has_alternate_spacing: false,
            has_contextual_spacing: false,
            is_quote_fullwidth: false,
            type_for_dot: CharType::kOther,
            type_for_colon: CharType::kOther,
            type_for_semicolon: CharType::kOther,
        }
    }
}

// cpp: font_engine/fonts/shaping/han_kerning_font_data.cc:20-40
fn HasOpenTypeFeature(font: &SimpleFontData, tag: u32) -> bool {
    font.PlatformData()
        .RawFont()
        .Table(b"GPOS")
        .is_some_and(|gpos| opentype_layout::FeatureTags(gpos).contains(&tag))
}
// cpp: font_engine/fonts/shaping/han_kerning_font_data.cc:42-44
fn Advance(glyph: &GlyphData, is_horizontal: bool) -> f32 {
    if is_horizontal {
        glyph.advance.x()
    } else {
        glyph.advance.y()
    }
}

// cpp: font_engine/fonts/shaping/han_kerning_font_data.cc:46-65
fn CharTypeFromSingleBounds(half_em: f32, bounds: &RectF, is_horizontal: bool) -> CharType {
    if is_horizontal {
        if bounds.right() <= half_em {
            return CharType::kClose;
        }
        if bounds.x() >= half_em {
            return CharType::kOpen;
        }
        if bounds.width() <= half_em && bounds.x() >= half_em / 2.0 {
            return CharType::kMiddle;
        }
    } else {
        if bounds.bottom() <= half_em {
            return CharType::kClose;
        }
        if bounds.y() >= half_em {
            return CharType::kOpen;
        }
        if bounds.height() <= half_em && bounds.y() >= half_em / 2.0 {
            return CharType::kMiddle;
        }
    }
    CharType::kOther
}

// han_kerning.cc:79-139. Missing glyphs do not vote. All available
// glyphs in a class must have the same advance and ink placement.
fn CharTypeFromBounds(metrics: &[Option<(f32, RectF)>], horizontal: bool) -> CharType {
    let mut found = metrics.iter().flatten();
    let Some((advance, bounds)) = found.next() else {
        return CharType::kOther;
    };
    let first = CharTypeFromSingleBounds(advance / 2., bounds, horizontal);
    if found.all(|(width, ink)| {
        width == advance && CharTypeFromSingleBounds(advance / 2., ink, horizontal) == first
    }) {
        first
    } else {
        CharType::kOther
    }
}

// cpp: font_engine/fonts/shaping/han_kerning_font_data.cc:115-141
impl HanKerning {
    pub fn GetCharType(ch: u16, font_data: &FontData) -> CharType {
        match Character::GetHanKerningCharType(i32::from(ch)) {
            kind @ (CharType::kOther
            | CharType::kOpen
            | CharType::kClose
            | CharType::kMiddle
            | CharType::kOpenNarrow
            | CharType::kCloseNarrow
            | CharType::kInvalid) => kind,
            CharType::kDot => font_data.type_for_dot,
            CharType::kColon => font_data.type_for_colon,
            CharType::kSemicolon => font_data.type_for_semicolon,
            CharType::kOpenQuote => {
                if font_data.is_quote_fullwidth {
                    CharType::kOpen
                } else {
                    CharType::kOpenNarrow
                }
            }
            CharType::kCloseQuote => {
                if font_data.is_quote_fullwidth {
                    CharType::kClose
                } else {
                    CharType::kCloseNarrow
                }
            }
        }
    }
}

impl FontData {
    // cpp: font_engine/fonts/shaping/han_kerning_font_data.cc:143-202
    pub fn new(font: &SimpleFontData, locale: &LayoutLocale, is_horizontal: bool) -> Self {
        let mut data = Self::default();
        let alternate_tag = if is_horizontal {
            u32::from_be_bytes(*b"halt")
        } else {
            u32::from_be_bytes(*b"vhal")
        };
        // A platform face with no file can resolve horizontal alternates
        // directly. Actual coverage is determined per requested glyph.
        data.has_alternate_spacing = HasOpenTypeFeature(font, alternate_tag)
            || (is_horizontal
                && font
                    .PlatformData()
                    .RawFont()
                    .Source()
                    .platform_font()
                    .is_some());
        if !data.has_alternate_spacing {
            return data;
        }

        let contextual_tag = if is_horizontal {
            u32::from_be_bytes(*b"chws")
        } else {
            u32::from_be_bytes(*b"vchw")
        };
        data.has_contextual_spacing = HasOpenTypeFeature(font, contextual_tag);

        // UChar constants from foundation/blink_base/wtf/text/character_names.h.
        let characters: [u16; 10] = [
            0x3001, 0x3002, 0xFF0C, 0xFF0E, 0xFF1A, 0xFF1B, 0x201C, 0x2018, 0x201D, 0x2019,
        ];
        const DOT_COUNT: usize = 4;
        const COLON_INDEX: usize = 4;
        const SEMICOLON_INDEX: usize = 5;
        const QUOTE_INDEX: usize = 6;
        let shaper = HarfBuzzShaper::new(String::from_utf16(&characters));
        let mut glyph_data = Vec::new();
        shaper.GetGlyphData(
            font,
            locale,
            locale.GetScriptForHanRaw(),
            is_horizontal,
            TextDirection::kLtr,
            &mut glyph_data,
        );
        if glyph_data.len() != characters.len() {
            data.has_alternate_spacing = false;
            return data;
        }

        let mut glyphs: Vec<Glyph> = Vec::new();
        let mut cluster = 0u32;
        for item in &glyph_data {
            if item.cluster != cluster {
                data.has_alternate_spacing = false;
                return data;
            }
            cluster += 1;
            glyphs.push(item.glyph);
        }
        let mut bounds = Vec::new();
        font.BoundsForGlyphs(&glyphs, &mut bounds);
        let platform = font.PlatformData();
        let metrics: [Option<(f32, RectF)>; 10] = std::array::from_fn(|i| {
            let item = &glyph_data[i];
            if item.glyph != 0 {
                let mut bound = bounds[i];
                bound.Offset(item.offset.x(), item.offset.y());
                return Some((Advance(item, is_horizontal), bound));
            }
            // A platform strike can resolve this neighbour internally even
            // when the particular family has no nominal glyph. Keep this
            // classification separate from the glyph fallback queue.
            let face = platform.RawFont().Source().platform_font()?;
            let scale = platform.DeviceScaleFactor();
            let m = face.fallback_glyph_metrics(
                platform.size() * scale,
                platform.SyntheticBold(),
                u32::from(characters[i]),
            )?;
            let ink = RectF::new(
                PointF::new(m.x / scale, m.y / scale),
                SizeF::new(m.width / scale, m.height / scale),
            );
            Some((m.advance / scale, ink))
        });
        data.type_for_dot = CharTypeFromBounds(&metrics[..DOT_COUNT], is_horizontal);
        data.type_for_colon =
            CharTypeFromBounds(&metrics[COLON_INDEX..=COLON_INDEX], is_horizontal);
        data.type_for_semicolon =
            CharTypeFromBounds(&metrics[SEMICOLON_INDEX..=SEMICOLON_INDEX], is_horizontal);
        data.is_quote_fullwidth =
            CharTypeFromBounds(&metrics[QUOTE_INDEX..QUOTE_INDEX + 2], is_horizontal)
                == CharType::kOpen
                && CharTypeFromBounds(&metrics[QUOTE_INDEX + 2..], is_horizontal)
                    == CharType::kClose;
        data
    }
}
