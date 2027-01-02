#![allow(non_snake_case)]

use std::collections::BTreeMap;

use foundation::blink_geometry::geometry::TextRunLayoutUnit;
use gfx::PointF;
use foundation::{IsLtr, MakeGarbageCollected, String, TextDirection};

use super::case_mapping_harfbuzz_buffer_filler::{CaseMappingHarfBuzzBufferFiller, Mapping, FillSlowCase};
use super::font_features::{FontFeatureRange, FontFeatureTag};
use super::glyph_data::{GlyphOffset, HarfBuzzRunGlyphData, SafeToBreak};
use super::han_kerning::{HanKerning, Options as HanOptions};
use super::run_segmenter::RunSegmenter;
use super::run_segmenter_types::RunSegmenterRange;
use super::shape_options::ShapeOptions;
use super::shape_result::ShapeResult;
use super::shape_result_run::ShapeResultRun;
use super::shape_result_spacing_apply::IsCursiveScript;
use crate::fonts::canvas_rotation_in_vertical::{
    CanvasRotationInVertical, IsCanvasRotationInVerticalUpright,
};
use crate::fonts::font::Font;
use crate::fonts::font_description::{FontDescription, FontVariantCaps};
use crate::fonts::opentype::open_type_caps_support::OpenTypeCapsSupport;
use crate::fonts::small_caps_iterator::{SmallCapsBehavior, SmallCapsIterator};
use crate::fonts::font_fallback_iterator::FontFallbackIterator;
use crate::fonts::font_fallback_priority::{
    FontFallbackPriority, HasVSFallbackPriority, IsEmojiPresentationEmoji,
};
use crate::fonts::font_orientation::{FontOrientation, IsVerticalAnyUpright};
use crate::fonts::font_variant_emoji::FontVariantEmoji;
use crate::fonts::glyph::Glyph;
use crate::fonts::orientation_iterator_types::RenderOrientation;
use crate::fonts::script_run_iterator::ScriptShortName;
use crate::fonts::simple_font_data::SimpleFontData;
use text_break::character::Character;
use text_break::character_break_iterator::CharacterBreakIterator;
use crate::engine::components::{FontRun, Utf16Run};
use text_break::layout_locale::LayoutLocale;
use crate::text::implementation::harfrust_shaper::TextDirection as ShapingDirection;

const HB_DIRECTION_LTR: i32 = 4;
const HB_DIRECTION_TTB: i32 = 6;
const USCRIPT_HAN: i32 = 17;
const USCRIPT_SIMPLIFIED_HAN: i32 = 73;
const USCRIPT_TRADITIONAL_HAN: i32 = 74;

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:185-201
fn ApplyFontVariantEmojiOnFallbackPriority(
    priority: FontFallbackPriority,
    variant: FontVariantEmoji,
) -> FontFallbackPriority {
    if !HasVSFallbackPriority(priority) {
        if variant == FontVariantEmoji::kEmojiVariantEmoji {
            return FontFallbackPriority::kEmojiEmoji;
        }
        if variant == FontVariantEmoji::kTextVariantEmoji {
            return FontFallbackPriority::kText;
        }
    }
    priority
}

fn DecodeCodepoint(units: &[u16], index: u32, end: u32) -> (u32, u32) {
    let lead = u32::from(units[index as usize]);
    if (0xd800..=0xdbff).contains(&lead) && index + 1 < end {
        let trail = u32::from(units[index as usize + 1]);
        if (0xdc00..=0xdfff).contains(&trail) {
            return (
                0x10000 + ((lead - 0xd800) << 10) + (trail - 0xdc00),
                index + 2,
            );
        }
    }
    (lead, index + 1)
}

// Chromium revision 78ef49f74feba3d0dde852881feef92bbf86aad7,
// harfbuzz_shaper.cc CollectFallbackHintChars and ShapeSegment. Hints are
// collected from the outstanding reshape ranges, never from covered text.
fn CollectFallbackHints(units: &[u16], ranges: &[(u32, u32)], all: bool) -> Vec<u32> {
    let mut hints = Vec::new();
    for &(start, end) in ranges {
        let mut index = start;
        while index < end {
            let (character, next) = DecodeCodepoint(units, index, end);
            hints.push(character);
            if !all && FontFallbackIterator::HasLikelyScript(character) {
                return hints;
            }
            index = next;
        }
    }
    hints
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VariationSelectorMode {
    Normal,
    Text,
    Emoji,
    Unicode,
    Ignore,
}

impl VariationSelectorMode {
    fn FromVariant(variant: FontVariantEmoji) -> Self {
        match variant {
            FontVariantEmoji::kNormalVariantEmoji => Self::Normal,
            FontVariantEmoji::kTextVariantEmoji => Self::Text,
            FontVariantEmoji::kEmojiVariantEmoji => Self::Emoji,
            FontVariantEmoji::kUnicodeVariantEmoji => Self::Unicode,
        }
    }

    fn Selector(self, base: u32, explicit: Option<u32>) -> Option<u32> {
        if self == Self::Ignore {
            return None;
        }
        if let Some(selector) = explicit
            .filter(|&selector| Character::IsVariationSequence(base as i32, selector as i32))
        {
            return Some(selector);
        }
        if !Character::IsEmoji(base as i32) {
            return None;
        }
        match self {
            Self::Text => Some(0xfe0e),
            Self::Emoji => Some(0xfe0f),
            Self::Unicode => Some(if Character::IsEmojiEmojiDefault(base as i32) {
                0xfe0f
            } else {
                0xfe0e
            }),
            _ => None,
        }
    }
}

fn UnmatchedVariationSequence(
    data: &SimpleFontData,
    units: &[u16],
    start: u32,
    end: u32,
    mode: VariationSelectorMode,
) -> bool {
    if mode == VariationSelectorMode::Ignore {
        return false;
    }
    let font = data.PlatformData().RawFont();
    // A font without a stream has no cmap format 14 or color tables to
    // inspect. The platform supplies the default presentation.
    if font.Source().platform_font().is_some() {
        return false;
    }
    let mut index = start;
    while index < end {
        let (base, next) = DecodeCodepoint(units, index, end);
        let explicit = (next < end).then(|| DecodeCodepoint(units, next, end).0);
        if let Some(selector) = mode.Selector(base, explicit) {
            // Blink's font callback emits kUnmatchedVSGlyphId only if the
            // base is present but its requested variation is unsupported.
            if font.GlyphForCharacter(base).is_some() && !font.HasVariationSequence(base, selector) {
                let has_color = [b"COLR", b"CBDT", b"sbix"]
                    .iter()
                    .any(|tag| font.Table(tag).is_some());
                let wrong_presentation = match selector {
                    0xfe0e => has_color,
                    0xfe0f => !has_color,
                    _ => true,
                };
                if wrong_presentation {
                    return true;
                }
            }
        }
        index = next;
    }
    false
}

#[derive(Clone, Copy)]
struct ClusterResult {
    start: u32,
    end: u32,
    missing: bool,
    unmatched_variation: bool,
}

// harfbuzz_shaper.cc:309-357 shapes a range with the selected font. An
// opaque face cannot supply GSUB/GPOS to HarfBuzz. Let that face shape each
// resolved grapheme as a unit. Missing clusters must still reach fallback.
fn ResolvePlatformGraphemes(
    buffer: &mut Utf16Run,
    clusters: &[ClusterResult],
    priority: FontFallbackPriority,
    mut resolve: impl FnMut(ClusterResult, bool) -> Option<(u16, i32)>,
) {
    // HarfBuzz's Arabic fallback substitutes joining forms even without
    // GSUB (hb-ot-shaper-arabic-fallback.hh). Shaping isolated graphemes
    // would lose their neighbours. Preserve the whole cursive run.
    if buffer.direction as i32 & !1 != HB_DIRECTION_LTR || IsCursiveScript(buffer.script) {
        return;
    }
    let emoji = IsEmojiPresentationEmoji(priority);
    let rtl = buffer.direction as i32 != HB_DIRECTION_LTR;
    // HarfBuzz outputs monotone clusters in visual order. Retain the
    // unsafe-to-break flag at the logical start even for reversed runs.
    let mut ranges = clusters
        .iter()
        .copied()
        .filter(|c| !c.missing && (emoji || c.end - c.start > 1));
    let mut next = || {
        while let Some(c) = if rtl { ranges.next_back() } else { ranges.next() } {
            if let Some((id, advance)) = resolve(c, emoji) {
                return Some((c, id, advance));
            }
        }
        None
    };
    let Some(first) = next() else {
        return;
    };
    let mut pending = Some(first);
    let mut emitted = false;
    buffer.glyphs.retain_mut(|g| {
        while let Some((c, id, advance)) = pending {
            if (c.start..c.end).contains(&g.cluster) {
                if emitted || g.cluster != c.start {
                    return false;
                }
                emitted = true;
                g.id = u32::from(id);
                g.x_advance = advance;
                g.y_advance = 0;
                g.x_offset = 0;
                g.y_offset = 0;
                break;
            }
            if (g.cluster < c.start) != rtl {
                break;
            }
            pending = next();
            emitted = false;
        }
        true
    });
}

fn AnalyzeClusters(
    data: &SimpleFontData,
    buffer: &Utf16Run,
    units: &[u16],
    start: u32,
    end: u32,
    mode: VariationSelectorMode,
) -> Vec<ClusterResult> {
    let mut missing_by_cluster = BTreeMap::<u32, bool>::new();
    for glyph in &buffer.glyphs {
        assert!((start..end).contains(&glyph.cluster));
        // Nominal cmap membership is not a shaping result: normalization,
        // composition, and default-ignorable handling may legitimately shape
        // a character for which nominal lookup fails.
        let missing = glyph.id == 0
            || (glyph.id == u32::from(data.SpaceGlyph())
                && units[glyph.cluster as usize] == 0x3000);
        *missing_by_cluster.entry(glyph.cluster).or_default() |= missing;
    }
    let entries: Vec<_> = missing_by_cluster.into_iter().collect();
    let clusters = entries
        .iter()
        .enumerate()
        .map(|(index, &(cluster, mut missing))| {
            let cluster_start = if index == 0 { start } else { cluster };
            let cluster_end = entries.get(index + 1).map_or(end, |entry| entry.0);
            let ranges = &data.PlatformData().unicode_ranges_;
            if !ranges.is_empty() {
                let mut character_index = cluster_start;
                while character_index < cluster_end {
                    let (character, next) = DecodeCodepoint(units, character_index, cluster_end);
                    if !Character::IsDefaultIgnorable(character as i32)
                        && !ranges
                            .iter()
                            .any(|&(start, end)| (start..=end).contains(&character))
                    {
                        missing = true;
                    }
                    character_index = next;
                }
            }
            let unmatched_variation =
                UnmatchedVariationSequence(data, units, cluster_start, cluster_end, mode);
            ClusterResult {
                start: cluster_start,
                end: cluster_end,
                missing: missing || unmatched_variation,
                unmatched_variation,
            }
        })
        .collect::<Vec<_>>();
    // HarfBuzz can give the primary font's invisible ZWJ/selector glyphs
    // separate clusters between missing bases. Keep the entire Unicode
    // grapheme for fallback; committing those invisibles now would destroy
    // emoji ligatures and base/mark shaping in the next face.
    let graphemes = CharacterBreakIterator::from_utf16(&units[start as usize..end as usize]);
    let mut merged: Vec<ClusterResult> = Vec::with_capacity(clusters.len());
    for cluster in clusters {
        if !graphemes.IsBreak((cluster.start - start) as i32) {
            if let Some(previous) = merged.last_mut() {
                previous.end = cluster.end;
                previous.missing |= cluster.missing;
                previous.unmatched_variation |= cluster.unmatched_variation;
                continue;
            }
        }
        merged.push(cluster);
    }
    merged
}

fn ShapingDirectionFromHarfBuzz(value: i32) -> ShapingDirection {
    match value {
        4 => ShapingDirection::kLtr,
        5 => ShapingDirection::kRtl,
        6 => ShapingDirection::kTtb,
        7 => ShapingDirection::kBtt,
        _ => panic!("invalid HarfBuzz direction"),
    }
}

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:32-47
fn CanvasRotationForRun(
    font_orientation: FontOrientation,
    render_orientation: RenderOrientation,
    description: &FontDescription,
) -> CanvasRotationInVertical {
    if font_orientation == FontOrientation::kVerticalUpright
        || (font_orientation == FontOrientation::kVerticalMixed
            && render_orientation == RenderOrientation::kOrientationKeep)
    {
        return if description.IsSyntheticOblique() {
            CanvasRotationInVertical::kRotateCanvasUprightOblique
        } else {
            CanvasRotationInVertical::kRotateCanvasUpright
        };
    }
    if font_orientation == FontOrientation::kVerticalMixed && description.IsSyntheticOblique() {
        return CanvasRotationInVertical::kOblique;
    }
    CanvasRotationInVertical::kRegular
}

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:49-61
fn HarfBuzzDirection(
    description: &FontDescription,
    text_direction: TextDirection,
    canvas_rotation: CanvasRotationInVertical,
) -> i32 {
    let direction = if IsVerticalAnyUpright(description.Orientation())
        && IsCanvasRotationInVerticalUpright(canvas_rotation)
    {
        HB_DIRECTION_TTB
    } else {
        HB_DIRECTION_LTR
    };
    if text_direction == TextDirection::kRtl {
        direction ^ 1
    } else {
        direction
    }
}

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.h:87-104
#[derive(Clone, Copy)]
pub struct GlyphData {
    pub cluster: u32,
    pub glyph: Glyph,
    pub advance: PointF,
    pub offset: PointF,
}

pub type GlyphDataList = Vec<GlyphData>;

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.h:112-125
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FallbackFontStage {
    kIntermediate,
    kLast,
    kIntermediateWithVS,
    kLastWithVS,
    kIntermediateIgnoreVS,
    kLastIgnoreVS,
}

// cpp: font_engine/fonts/shaping/harfbuzz_shaper.h:46-176
pub struct HarfBuzzShaper {
    text_: String,
}

// harfbuzz_shaper.cc:286-307,349-356. GPOS can add fractional positions
// even to integer advances. Round each 16.16 component after hb_shape_full.
pub(crate) fn RoundHarfBuzzBufferPositions(buffer: &mut Utf16Run) {
    fn RoundHarfBuzzPosition(position: &mut i32) {
        if *position & 0xffff != 0 {
            *position = ((*position as f32 / 65536.).round() as i32) << 16;
        }
    }
    for glyph in &mut buffer.glyphs {
        RoundHarfBuzzPosition(&mut glyph.x_offset);
        RoundHarfBuzzPosition(&mut glyph.y_offset);
        RoundHarfBuzzPosition(&mut glyph.x_advance);
        RoundHarfBuzzPosition(&mut glyph.y_advance);
    }
}

impl HarfBuzzShaper {
    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.h:50-50
    pub fn new(text: String) -> Self {
        Self { text_: text }
    }

    pub fn GetText(&self) -> &String {
        &self.text_
    }

    pub fn TextLength(&self) -> u32 {
        self.text_.length()
    }

    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:330-338
    pub fn CheckTextLen(&self, start: u32, length: u32) {
        assert!(start <= self.text_.length());
        assert!(length <= self.text_.length() - start);
    }

    pub fn CheckTextEnd(&self, start: u32, end: u32) {
        assert!(start <= end);
        assert!(end <= self.text_.length());
    }

    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:89-109
    // cpp: third_party/blink/renderer/platform/fonts/shaping/harfbuzz_shaper.cc:795-856.
    // Overlay the run's caps features before explicit font-feature-settings.
    // The vector belongs to this invocation only, so no features escape a run.
    fn OverlayCapsFeatures(features: &mut Vec<FontFeatureRange>, caps: FontVariantCaps) {
        use FontVariantCaps::*;
        let mut add = |tag: &[u8; 4]| {
            features.push(FontFeatureRange::new(
                FontFeatureTag::new(u32::from_be_bytes(*tag)),
                1,
            ));
        };
        match caps {
            kCapsNormal => {}
            kSmallCaps => add(b"smcp"),
            kAllSmallCaps => {
                add(b"c2sc");
                add(b"smcp");
            }
            kPetiteCaps => add(b"pcap"),
            kAllPetiteCaps => {
                add(b"c2pc");
                add(b"pcap");
            }
            kUnicase => add(b"unic"),
            kTitlingCaps => add(b"titl"),
        }
    }

    fn ShapeBuffer(
        &self,
        data: &SimpleFontData,
        units: &[u16],
        hb_direction: i32,
        range_start: u32,
        range_end: u32,
        language: &str,
        script: Option<&str>,
        font_features: &[FontFeatureRange],
        variation_mode: VariationSelectorMode,
        caps: FontVariantCaps,
        mapping: Option<&Mapping>,
        priority: FontFallbackPriority,
    ) -> (Utf16Run, Vec<ClusterResult>) {
        // Chromium prepends face-resolved variant features, then appends the
        // FontDescription features so explicit CSS settings retain priority.
        let mut features =
            Vec::with_capacity(data.PlatformData().ResolvedFeatures().len() + font_features.len());
        features.extend(
            data.PlatformData()
                .ResolvedFeatures()
                .iter()
                .map(|feature| {
                    FontFeatureRange::new(FontFeatureTag::new(feature.tag), feature.value)
                }),
        );
        Self::OverlayCapsFeatures(&mut features, caps);
        features.extend_from_slice(font_features);

        // The backend accepts scalar buffers rather than custom cmap callbacks.
        // Materialize forced/ignored selectors only when requested, preserving
        // original UTF-16 cluster indices and CSS feature ranges at the edge.
        let source = units;
        let units = match mapping {
            Some(Mapping::SameLength(mapped)) => mapped.as_slice(),
            _ => units,
        };
        let transformed = variation_mode != VariationSelectorMode::Normal
            || matches!(mapping, Some(Mapping::Slow(..)));
        let mut shaping_units = Vec::new();
        let mut source_indices = Vec::new();
        let mut boundaries = Vec::new();
        if transformed {
            boundaries.resize(units.len() + 1, 0);
            let mut index = 0;
            while index < units.len() as u32 {
                let (character, next) = DecodeCodepoint(units, index, units.len() as u32);
                for offset in index..next {
                    boundaries[offset as usize] = shaping_units.len() as u32;
                }
                if variation_mode != VariationSelectorMode::Ignore
                    || !Character::IsUnicodeVariationSelector(character as i32)
                {
                    let scalar = &units[index as usize..next as usize];
                    if let Some(Mapping::Slow(mapper, intent)) =
                        mapping.filter(|_| (range_start..range_end).contains(&index))
                    {
                        FillSlowCase(
                            mapper,
                            *intent,
                            scalar,
                            index,
                            &mut shaping_units,
                            &mut source_indices,
                        );
                    } else {
                        shaping_units.extend_from_slice(scalar);
                        source_indices.resize(shaping_units.len(), index);
                    }
                    let explicit = (next < units.len() as u32)
                        .then(|| DecodeCodepoint(units, next, units.len() as u32).0);
                    if !explicit.is_some_and(|selector| {
                        Character::IsVariationSequence(character as i32, selector as i32)
                    }) {
                        if let Some(selector) = variation_mode.Selector(character, None) {
                            shaping_units.push(selector as u16);
                            source_indices.push(index);
                        }
                    }
                }
                index = next;
            }
            boundaries[units.len()] = shaping_units.len() as u32;
            for feature in &mut features {
                if (feature.start as usize) < boundaries.len() {
                    feature.start = boundaries[feature.start as usize];
                }
                if (feature.end as usize) < boundaries.len() {
                    feature.end = boundaries[feature.end as usize];
                }
            }
        }
        let shaping_text = if transformed { &shaping_units } else { units };
        let shaping_start = if transformed {
            boundaries[range_start as usize]
        } else {
            range_start
        };
        let shaping_end = if transformed {
            boundaries[range_end as usize]
        } else {
            range_end
        };
        // Chromium's HarfBuzzFace installs a variation-selector cmap callback.
        // Until that callback is a FontFuncs override, ranges with selectors
        // shape with the OpenType font functions and the translated
        // unmatched-selector handling below.
        let has_variation_selector = shaping_text[shaping_start as usize..shaping_end as usize]
            .iter()
            .any(|unit| matches!(*unit, 0x180b..=0x180d | 0xfe00..=0xfe0f | 0xdb40));
        let platform = data.PlatformData();
        let run = FontRun {
            platform,
            text: shaping_text,
            range: shaping_start..shaping_end,
            direction: ShapingDirectionFromHarfBuzz(hb_direction),
            language: Some(language),
            script,
            features: &features,
            // A platform-only face has no parent cmap, including for VS runs.
            use_parent: has_variation_selector
                && platform.RawFont().Source().platform_font().is_none(),
        };
        let mut result = run.Shape();
        if transformed {
            for glyph in &mut result.glyphs {
                glyph.cluster = source_indices[glyph.cluster as usize];
            }
        }
        // rustybuzz can leave an unsupported selector as a separate invisible
        // glyph at MonotoneCharacters. Blink's variation callback instead
        // marks the base glyph unmatched. Keep the base and selector together
        // before extracting failure slices so neither pass splits the pair.
        if units[range_start as usize..range_end as usize]
            .iter()
            .any(|unit| matches!(*unit, 0x180b..=0x180d | 0xfe00..=0xfe0f | 0xdb40))
        {
            let cluster_starts: std::collections::BTreeSet<_> =
                result.glyphs.iter().map(|glyph| glyph.cluster).collect();
            let mut selector_bases = BTreeMap::new();
            let mut index = range_start;
            let mut previous_base = None;
            while index < range_end {
                let (character, next) = DecodeCodepoint(units, index, range_end);
                if Character::IsUnicodeVariationSelector(character as i32) {
                    if let Some(base) = previous_base {
                        if let Some(&cluster) = cluster_starts.range(..=base).next_back() {
                            selector_bases.insert(index, cluster);
                        }
                    }
                } else {
                    previous_base = Some(index);
                }
                index = next;
            }
            for glyph in &mut result.glyphs {
                if let Some(&base) = selector_bases.get(&glyph.cluster) {
                    glyph.cluster = base;
                }
            }
        }
        let clusters = AnalyzeClusters(data, &result, source, range_start, range_end, variation_mode);
        if clusters.len() == (range_end - range_start) as usize
            && !IsEmojiPresentationEmoji(priority)
            && !transformed
        {
            return (result, clusters);
        }
        if let (Some(face), Some(backend)) = (run.Source().platform_font(), run.Strike()) {
            // The strike must receive the exact case and selector mapping sent
            // to ShapeRange, while coverage and line breaks use source offsets.
            let offset = |i: u32| {
                if transformed { boundaries[i as usize] as usize } else { i as usize }
            };
            ResolvePlatformGraphemes(&mut result, &clusters, priority, |cluster, emoji| {
                let text = &shaping_text[offset(cluster.start)..offset(cluster.end)];
                if text.is_empty() {
                    return None;
                }
                let (base, next) = DecodeCodepoint(text, 0, text.len() as u32);
                let emoji = emoji && Character::IsEmoji(base as i32);
                if !emoji && next == text.len() as u32 {
                    return None;
                }
                let id = face.glyph_for_grapheme(text, emoji).filter(|id| *id != 0)?;
                let advance = backend.GlyphAdvanceForShaping(
                    id,
                    platform.size(),
                    platform.SyntheticBold(),
                    platform.SyntheticItalic(),
                );
                Some((id, super::harfbuzz_face::SkiaScalarToHarfBuzzPosition(advance)))
            });
        }
        (result, clusters)
    }

    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:111-160
    fn Commit(
        &self,
        data: &SimpleFontData,
        range_start: u32,
        range_end: u32,
        buffer: Utf16Run,
        hb_direction: i32,
        canvas_rotation: CanvasRotationInVertical,
        result: *mut ShapeResult,
    ) {
        let count = buffer.glyphs.len() as u32;
        let run = MakeGarbageCollected(ShapeResultRun::new(
            data,
            buffer.direction,
            canvas_rotation,
            buffer.script,
            range_start,
            count,
            range_end - range_start,
        ));
        let run_ref = unsafe { &mut *run };
        let result_ref = unsafe { &mut *result };
        let mut total = TextRunLayoutUnit::new();
        for i in 0..count as usize {
            let glyph = &buffer.glyphs[i];
            assert!(glyph.cluster >= range_start);
            let character_index = glyph.cluster - range_start;
            assert!(character_index <= HarfBuzzRunGlyphData::kMaxCharacterIndex);
            let unsafe_to_break = glyph.unsafe_to_break;
            let vertical = (hb_direction & !1) == 6;
            let shaped_advance = if vertical {
                -glyph.y_advance
            } else {
                glyph.x_advance
            };
            // Chromium shape_result.cc:1357-1359,1552-1554 carries the
            // HarfBuzz 16.16 value straight into TextRunLayoutUnit. Avoid a
            // float round-trip so adjacent words/spaces cannot accumulate an
            // extra subpixel at a representability boundary.
            let advance = TextRunLayoutUnit::FromFixed::<16>(i128::from(shaped_advance));
            run_ref.glyph_data_[i as u32] = HarfBuzzRunGlyphData::new(
                glyph.id,
                character_index,
                if unsafe_to_break {
                    SafeToBreak::kUnsafe
                } else {
                    SafeToBreak::kSafe
                },
                advance,
            );
            if glyph.x_offset != 0 || glyph.y_offset != 0 {
                run_ref.glyph_data_.SetOffsetAt(
                    i as u32,
                    GlyphOffset::new(
                        glyph.x_offset as f32 / 65536.0,
                        -glyph.y_offset as f32 / 65536.0,
                    ),
                );
                result_ref.has_vertical_offsets_ |= vertical || glyph.y_offset != 0;
            }
            total += advance;
        }
        run_ref.width_ = total.ToFloat().max(0.0);
        result_ref
            .width_
            .set(result_ref.width_.get() + run_ref.width_);
        result_ref.InsertRun(run);
    }

    // Chromium ShapeSegment/ExtractShapeResults use one iterator and queue per
    // script/presentation segment. Only missing clusters enter the next cycle.
    fn ShapeWithFallback(
        &self,
        font: &Font,
        priority: FontFallbackPriority,
        range_start: u32,
        range_end: u32,
        units: &[u16],
        hb_direction: i32,
        canvas_rotation: CanvasRotationInVertical,
        language: &str,
        script: Option<&str>,
        options: ShapeOptions,
        result: *mut ShapeResult,
    ) {
        // FontEngine.FallbackChain: the requested family list walked for this
        // segment. Each face handed out is a FontEngine.FallbackChain.Candidate
        // instant and each cluster left as .notdef a .MissingGlyphs instant.
        use crate::engine::trace;
        let mut trace_span = trace::Span("FontEngine.FallbackChain");
        let mut traced_candidates = 0usize;
        let mut traced_missing = 0usize;
        let mut traced_commits = 0usize;
        // harfbuzz_shaper.cc:895,1017-1058. Keep the segment's context
        // across fallback, but scope alternate spacing to one shape call.
        let description = font.GetFontDescription();
        let mut han = HanKerning::new(
            units,
            range_start,
            range_end,
            description.GetTextSpacingTrim(),
        );
        // RangeContext (harfbuzz_shaper.cc:237-247,1014-1036) borrows the
        // font's feature span until Han kerning needs run-specific additions.
        let mut font_features = std::borrow::Cow::Borrowed(font.GetFontFeatures());
        let base_features = font_features.len();
        let case_mapping = CaseMappingHarfBuzzBufferFiller::default();
        let iterator = font.CreateFontFallbackIterator(priority);
        let mode = VariationSelectorMode::FromVariant(font.GetFontDescription().VariantEmoji());
        let mut work = vec![(iterator, vec![(range_start, range_end)], mode, false)];
        while let Some((mut iterator, mut pending, mut mode, mut saw_unmatched_variation)) =
            work.pop()
        {
            while !pending.is_empty() {
                // Explicit families share the ordinary reshape queue. Once the
                // queue reaches contextual system fallback, each disjoint missing
                // slice needs its own provider answer and candidate history.
                if iterator.NeedsSystemFallback() && pending.len() > 1 {
                    for range in pending.into_iter().rev() {
                        work.push((iterator.clone(), vec![range], mode, saw_unmatched_variation));
                    }
                    break;
                }
                let hints = CollectFallbackHints(units, &pending, iterator.NeedsHintList());
                let (query_start, query_end) = pending[0];
                let query_text = &units[query_start as usize..query_end as usize];
                let previous_iterator = (pending.len() > 1).then(|| iterator.clone());
                let Some(candidate) = iterator.NextForText(&hints, query_text) else {
                    break;
                };
                traced_candidates += 1;
                // Next may skip loading/range-inapplicable family entries and
                // enter the system stage in this call. Isolate remaining
                // slices before the selected contextual face can shape them.
                if iterator.NeedsSystemFallback() && pending.len() > 1 {
                    for range in pending.drain(1..).rev() {
                        work.push((
                            previous_iterator.as_ref().unwrap().clone(),
                            vec![range],
                            mode,
                            saw_unmatched_variation,
                        ));
                    }
                }
                let data = unsafe { &*candidate };
                let last = !iterator.HasNext();
                let mut next_pending = Vec::new();
                // harfbuzz_shaper.cc:762-793,960-1016. Split only after
                // selecting a face. Missing slices will decide again on
                // the next face, using their original source text.
                let caps = OpenTypeCapsSupport::new(data, description, script);
                let ranges = pending.into_iter().flat_map(|(start, end)| {
                    let mut cases = caps
                        .NeedsRunCaseSplitting()
                        .then(|| SmallCapsIterator::new(&units[start as usize..end as usize]));
                    let mut pos = start;
                    std::iter::from_fn(move || {
                        if pos >= end {
                            return None;
                        }
                        let (limit, case) = match &mut cases {
                            Some(iter) => iter.next()?,
                            None => (end - start, SmallCapsBehavior::kSmallCapsSameCase),
                        };
                        let first = pos;
                        pos = start + limit;
                        Some((first, pos, case))
                    })
                });
                for (start, end, case) in ranges {
                    let data = if caps.NeedsSyntheticFont(case) {
                        data.SmallCapsFontData(description)
                    } else {
                        data
                    };
                    let computed = if han.MayApply() {
                        han.AppendFontFeatures(
                            units,
                            start,
                            end,
                            data,
                            description.LocaleOrDefault(),
                            HanOptions {
                                is_horizontal: (hb_direction & !1) != HB_DIRECTION_TTB,
                                is_line_start: options.is_line_start && start == range_start,
                                apply_start: options.han_kerning_start && start == range_start,
                                apply_end: options.han_kerning_end && end == range_end,
                            },
                            font_features.to_mut(),
                        )
                    } else {
                        false
                    };
                    let (mut buffer, clusters) = self.ShapeBuffer(
                        data,
                        units,
                        hb_direction,
                        start,
                        end,
                        language,
                        script,
                        &font_features,
                        mode,
                        caps.FontFeatureToUse(case),
                        case_mapping.ForRun(caps.NeedsCaseChange(case), language, units),
                        priority,
                    );
                    if computed {
                        han.ApplyToBuffer(
                            data,
                            units,
                            &font_features[base_features..],
                            &mut buffer,
                        );
                        han.ClearUnsafeToBreakBefore();
                        font_features.to_mut().truncate(base_features);
                    }
                    if buffer.glyphs.is_empty() {
                        traced_commits += 1;
                        self.Commit(
                            data,
                            start,
                            end,
                            buffer,
                            hb_direction,
                            canvas_rotation,
                            result,
                        );
                        continue;
                    }
                    saw_unmatched_variation |=
                        clusters.iter().any(|cluster| cluster.unmatched_variation);
                    let terminal =
                        last && (!saw_unmatched_variation || mode == VariationSelectorMode::Ignore);
                    if computed && !terminal && clusters.iter().any(|cluster| cluster.missing) {
                        han.PrepareFallback(units);
                    }
                    if last && clusters.iter().any(|cluster| cluster.missing) {
                        let text = &units[start as usize..end as usize];
                        let scalars = CollectFallbackHints(text, &[(0, text.len() as u32)], true);
                        if scalars
                            .iter()
                            .any(|&ch| !Character::IsDefaultIgnorable(ch as i32))
                            && !scalars.iter().any(|&ch| {
                                Character::IsPrivateUse(ch as i32)
                                    || Character::IsNonCharacter(ch as i32)
                            })
                        {
                            traced_missing += 1;
                            trace::Add(trace::Counter::MissingGlyphReports, 1);
                            if browser_tracing::enabled() {
                                trace::MissingGlyphs(font, candidate, text, priority as u8 as f64);
                            }
                            font.ReportMissing(text, priority);
                        }
                    }
                    if terminal {
                        traced_commits += 1;
                        self.Commit(
                            data,
                            start,
                            end,
                            buffer,
                            hb_direction,
                            canvas_rotation,
                            result,
                        );
                        continue;
                    }
                    let mut index = 0;
                    while index < clusters.len() {
                        let first = clusters[index];
                        let mut limit = index + 1;
                        while limit < clusters.len() && clusters[limit].missing == first.missing {
                            limit += 1;
                        }
                        let segment_end = clusters[limit - 1].end;
                        if first.missing {
                            next_pending.push((first.start, segment_end));
                        } else {
                            // Preserve the original shaped glyphs, positions and
                            // unsafe-to-break flags. Re-shaping this substring
                            // would discard its kerning/ligature/joining context.
                            let slice = Utf16Run {
                                glyphs: buffer
                                    .glyphs
                                    .iter()
                                    .filter(|glyph| {
                                        glyph.cluster >= first.start && glyph.cluster < segment_end
                                    })
                                    .copied()
                                    .collect(),
                                direction: buffer.direction,
                                script: buffer.script,
                            };
                            traced_commits += 1;
                            self.Commit(
                                data,
                                first.start,
                                segment_end,
                                slice,
                                hb_direction,
                                canvas_rotation,
                                result,
                            );
                        }
                        index = limit;
                    }
                }
                pending = next_pending;
                if last
                    && !pending.is_empty()
                    && saw_unmatched_variation
                    && mode != VariationSelectorMode::Ignore
                {
                    iterator.Reset();
                    mode = VariationSelectorMode::Ignore;
                    saw_unmatched_variation = false;
                }
            }
        }
        if let Some(span) = &mut trace_span {
            span.set("text_length", (range_end - range_start) as f64);
            span.set("priority", priority as u8 as f64);
            span.set("candidates", traced_candidates as f64);
            span.set("committed_runs", traced_commits as f64);
            span.set("missing_reports", traced_missing as f64);
            span.set("font_group_length", font.FontGroupLength() as f64);
        }
    }

    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:64-228
    fn ShapeRange(
        &self,
        font: *const Font,
        direction: TextDirection,
        start: u32,
        end: u32,
        segment: &RunSegmenterRange,
        options: ShapeOptions,
    ) -> *mut ShapeResult {
        assert!(!font.is_null());
        assert!(start <= end);
        assert!(end <= self.text_.length());
        let result = MakeGarbageCollected(ShapeResult::new(start, end - start, direction));
        if start == end {
            return result;
        }
        // FontEngine.Shape: one shaped segment, whatever entry point (inline
        // items, line breaker reshape, NGShapeCache miss, FontEngine::Shape)
        // asked for it. Cache fields are the running per-frame totals.
        use crate::engine::trace;
        let mut trace_span = trace::Span("FontEngine.Shape");
        trace::Add(trace::Counter::ShapeCalls, 1);
        trace::Add(trace::Counter::ShapedCodeUnits, (end - start) as u64);
        let font_ref = unsafe { &*font };
        let description = font_ref.GetFontDescription();
        let text = self.text_.clone();
        let units = text.Span16().expect("non-null shape text");
        font_ref.WillUseFontData(&units[start as usize..end as usize]);
        let fallback_priority = ApplyFontVariantEmojiOnFallbackPriority(
            segment.font_fallback_priority,
            description.VariantEmoji(),
        );
        let canvas_rotation = CanvasRotationForRun(
            description.Orientation(),
            segment.render_orientation,
            description,
        );
        let hb_direction = HarfBuzzDirection(description, direction, canvas_rotation);
        let language = description.LocaleOrDefault().Ascii();
        let script = ScriptShortName(segment.script);
        self.ShapeWithFallback(
            font_ref,
            fallback_priority,
            start,
            end,
            units,
            hb_direction,
            canvas_rotation,
            &language,
            script,
            options,
            result,
        );
        let runs = unsafe { &*result }.RunsOrParts().len();
        trace::Add(trace::Counter::ShapedRuns, runs as u64);
        if let Some(span) = &mut trace_span {
            span.set("text_length", (end - start) as f64);
            span.set("runs", runs as f64);
            span.set("glyphs", unsafe { &*result }.NumGlyphs() as f64);
            span.set("script", segment.script as f64);
            span.set(
                "shape_cache_hits",
                trace::Get(trace::Counter::ShapeCacheHits) as f64,
            );
            span.set(
                "shape_cache_misses",
                trace::Get(trace::Counter::ShapeCacheMisses) as f64,
            );
        }
        result
    }

    // C++ overload Shape(font, direction, start, end).
    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:230-249
    pub fn ShapeRangeWithSegmentation(
        &self,
        font: *const Font,
        direction: TextDirection,
        start: u32,
        end: u32,
    ) -> *mut ShapeResult {
        assert!(!font.is_null());
        let text = self.text_.clone();
        let mut segmenter = RunSegmenter::new(
            text.Span16().expect("non-null shape text"),
            unsafe { &*font }.GetFontDescription().Orientation(),
        );
        let mut ranges = Vec::new();
        let mut range = RunSegmenterRange::default();
        while segmenter.Consume(&mut range) {
            if range.end <= start || range.start >= end {
                continue;
            }
            range.start = range.start.max(start);
            range.end = range.end.min(end);
            ranges.push(range);
        }
        self.ShapeWithRanges(
            font,
            direction,
            start,
            end,
            &ranges,
            ShapeOptions::default(),
        )
    }

    // C++ overload Shape(font, direction).
    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:251-254
    pub fn Shape(&self, font: *const Font, direction: TextDirection) -> *mut ShapeResult {
        self.ShapeRangeWithSegmentation(font, direction, 0, self.text_.length())
    }

    // C++ overload Shape(font, direction, start, end, ranges, options).
    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:256-275
    pub fn ShapeWithRanges(
        &self,
        font: *const Font,
        direction: TextDirection,
        start: u32,
        end: u32,
        ranges: &[RunSegmenterRange],
        options: ShapeOptions,
    ) -> *mut ShapeResult {
        assert!(!font.is_null());
        self.CheckTextEnd(start, end);
        let result = MakeGarbageCollected(ShapeResult::new(start, 0, direction));
        for &source_range in ranges {
            let range_start = start.max(source_range.start);
            let range_end = end.min(source_range.end);
            if range_start >= range_end {
                continue;
            }
            let mut range = source_range;
            range.start = range_start;
            range.end = range_end;
            let part = self.ShapeRange(
                font,
                direction,
                range_start,
                range_end,
                &range,
                ShapeOptions {
                    is_line_start: options.is_line_start && range_start == start,
                    han_kerning_start: options.han_kerning_start && range_start == start,
                    han_kerning_end: options.han_kerning_end && range_end == end,
                },
            );
            unsafe { &*part }.CopyRange(range_start, range_end, unsafe { &mut *result });
        }
        result
    }

    // C++ overload Shape(font, direction, start, end, range, options).
    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:277-285
    pub fn ShapeSingleRange(
        &self,
        font: *const Font,
        direction: TextDirection,
        start: u32,
        end: u32,
        range: RunSegmenterRange,
        options: ShapeOptions,
    ) -> *mut ShapeResult {
        self.ShapeRange(font, direction, start, end, &range, options)
    }

    // cpp: font_engine/fonts/shaping/harfbuzz_shaper.cc:287-328
    pub fn GetGlyphData(
        &self,
        data: &SimpleFontData,
        locale: &LayoutLocale,
        script: i32,
        is_horizontal: bool,
        direction: TextDirection,
        glyphs: &mut Vec<GlyphData>,
    ) {
        glyphs.clear();
        let text = self.text_.clone();
        let units = text.Span16().expect("non-null shape text");
        let language = locale.Ascii();
        let buffer = FontRun {
            platform: data.PlatformData(),
            text: units,
            range: 0..units.len() as u32,
            // Opaque platform faces have no parent cmap. Their strike
            // supplies both glyph identities and advances for HanKerningData.
            use_parent: data.PlatformData().RawFont().Source().platform_font().is_none(),
            direction: if is_horizontal {
                if IsLtr(direction) {
                    ShapingDirection::kLtr
                } else {
                    ShapingDirection::kRtl
                }
            } else {
                ShapingDirection::kTtb
            },
            language: Some(&language),
            script: if script == USCRIPT_HAN
                || script == USCRIPT_SIMPLIFIED_HAN
                || script == USCRIPT_TRADITIONAL_HAN
            {
                Some("Hani")
            } else {
                ScriptShortName(script)
            },
            features: &[],
        }.Shape();
        for info in &buffer.glyphs {
            glyphs.push(GlyphData {
                cluster: info.cluster,
                glyph: info.id as Glyph,
                advance: PointF::new(
                    info.x_advance as f32 / 65536.0,
                    -info.y_advance as f32 / 65536.0,
                ),
                offset: PointF::new(
                    info.x_offset as f32 / 65536.0,
                    -info.y_offset as f32 / 65536.0,
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolver::ResolvedFontSource;
    use crate::fonts::font_backend::{
        FontBackend, FontBackendGlyphMetrics, FontBackendMetrics, FontVariation,
    };
    use crate::fonts::font_fallback_iterator::tests::face;
    use crate::fonts::font_fallback_metadata::{FontFallbackMetadata, FontFallbackRole};
    use crate::fonts::font_platform_data::FontPlatformData;
    use crate::fonts::text_rendering_mode::TextRenderingMode;
    use crate::minimal_font::Build;
    use crate::text::implementation::opentype_font::OpenTypeFont;
    use crate::text::implementation::harfrust_shaper::Utf16Glyph;
    use foundation::LayoutHeapScope;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const PLATFORM_SHAPING_ADVANCE: f32 = 7.12345;
    const PLATFORM_SPACE_ADVANCE: f32 = 2.34567;
    static PLATFORM_BATCH_CALLS: AtomicUsize = AtomicUsize::new(0);

    struct FixedAdvanceBackend;

    impl FontBackend for FixedAdvanceBackend {
        fn Metrics(
            &self,
            size: f32,
            _synthetic_bold: bool,
            _synthetic_italic: bool,
        ) -> FontBackendMetrics {
            FontBackendMetrics {
                ascent: size * 0.8,
                descent: size * 0.2,
                ..Default::default()
            }
        }

        fn GlyphMetrics(
            &self,
            _glyph: u16,
            _size: f32,
            _synthetic_bold: bool,
            _synthetic_italic: bool,
        ) -> FontBackendGlyphMetrics {
            FontBackendGlyphMetrics {
                advance: 3.25,
                ..Default::default()
            }
        }

        fn GlyphAdvanceForShaping(
            &self,
            _glyph: u16,
            _size: f32,
            _synthetic_bold: bool,
            _synthetic_italic: bool,
        ) -> f32 {
            PLATFORM_SHAPING_ADVANCE
        }

        fn GlyphAdvancesForShaping(
            &self,
            glyphs: &[u16],
            _size: f32,
            _synthetic_bold: bool,
            _synthetic_italic: bool,
            advances: &mut [f32],
        ) {
            PLATFORM_BATCH_CALLS.fetch_add(1, Ordering::Relaxed);
            assert_eq!(glyphs.len(), advances.len());
            for (glyph, advance) in glyphs.iter().zip(advances) {
                // minimal_font maps U+0020 to glyph 1 and the requested
                // rectangle character to glyph 3.
                *advance = if *glyph == 1 {
                    PLATFORM_SPACE_ADVANCE
                } else {
                    PLATFORM_SHAPING_ADVANCE
                };
            }
        }

        fn WithVariations(&self, _variations: &[FontVariation]) -> Arc<dyn FontBackend> {
            Arc::new(Self)
        }
    }

    fn glyph(id: u32, cluster: u32) -> Utf16Glyph {
        Utf16Glyph {
            id,
            cluster,
            unsafe_to_break: true,
            x_advance: 65536,
            y_advance: 0,
            x_offset: 0,
            y_offset: 0,
        }
    }

    fn shape(font: &Font, text: &str, direction: TextDirection) -> *mut ShapeResult {
        let units: Vec<_> = text.encode_utf16().collect();
        HarfBuzzShaper::new(String::from_utf16(&units)).Shape(font, direction)
    }

    #[test]
    fn opaque_strike_shapes_complete_graphemes_and_leaves_missing_marks_for_fallback() {
        struct Face;
        impl crate::embedder::PlatformFont for Face {
            fn family(&self) -> &str {
                "sans-serif"
            }
            fn glyph(&self, c: u32) -> u16 {
                match c {
                    0x20 => 1,
                    0x0940 | 0xfe0f => 0,
                    _ => 2,
                }
            }
            fn glyph_for_grapheme(&self, text: &[u16], emoji: bool) -> Option<u16> {
                match (std::string::String::from_utf16(text).unwrap().as_str(), emoji) {
                    ("हि", false) => Some(42),
                    ("👩‍💻", true) => Some(43),
                    ("❤️", true) => Some(44),
                    _ => panic!("unexpected platform grapheme {text:?}"),
                }
            }
        }
        let _heap = LayoutHeapScope::new();
        let source = crate::SharedFontBytes::from_platform(Arc::new(Face));
        let platform = MakeGarbageCollected(FontPlatformData::new(
            Some(Arc::new(crate::embedder::FontShapingEngine)),
            Arc::new(OpenTypeFont::new_shared(source, 0, 16., &[])),
            Some(Arc::new(FixedAdvanceBackend)),
            16.,
            false,
            false,
            TextRenderingMode::kAutoTextRendering,
            vec![],
            FontOrientation::kHorizontal,
            vec![],
        ));
        let data = unsafe { &*SimpleFontData::Create(platform) };
        for (text, priority, id) in [
            ("हि", FontFallbackPriority::kText, 42),
            ("👩‍💻", FontFallbackPriority::kEmojiEmoji, 43),
            ("❤️", FontFallbackPriority::kEmojiEmojiWithVS, 44),
            ("ही", FontFallbackPriority::kText, 0),
        ] {
            let units: Vec<_> = format!("a{text}b").encode_utf16().collect();
            let (run, clusters) = HarfBuzzShaper::new(String::from_utf16(&units)).ShapeBuffer(
                data,
                &units,
                HB_DIRECTION_LTR,
                1,
                units.len() as u32 - 1,
                "und",
                None,
                &[],
                VariationSelectorMode::Normal,
                FontVariantCaps::kCapsNormal,
                None,
                priority,
            );
            assert_eq!(clusters.len(), 1);
            assert_eq!(clusters[0].missing, id == 0);
            if id != 0 {
                assert_eq!(run.glyphs.len(), 1, "{text}");
                let g = run.glyphs[0];
                assert_eq!((g.id, g.cluster), (id, 1));
                assert_eq!(g.x_advance, (PLATFORM_SHAPING_ADVANCE * 65536.) as i32);
            }
        }
    }

    #[test]
    fn pixel_aligned_positions_round_signed_components_per_glyph() {
        let mut first = glyph(9, 1);
        first.x_offset = -32768;
        first.y_offset = 32767;
        first.x_advance = 98304;
        first.y_advance = -98303;
        let mut second = glyph(8, 0);
        second.x_advance = 65536;
        let mut buffer = Utf16Run {
            glyphs: vec![first, second],
            direction: 5,
            script: u32::from_be_bytes(*b"Arab"),
        };
        RoundHarfBuzzBufferPositions(&mut buffer);
        first.x_offset = -65536;
        first.y_offset = 0;
        first.x_advance = 131072;
        first.y_advance = -65536;
        assert_eq!(buffer.glyphs, [first, second]);
    }

    #[test]
    fn joining_forms_keep_their_shaped_context_across_graphemes() {
        let mut buffer = Utf16Run {
            glyphs: vec![glyph(9, 1), glyph(8, 0)],
            direction: 5,
            script: u32::from_be_bytes(*b"Arab"),
        };
        let cluster = ClusterResult {
            start: 0,
            end: 2,
            missing: false,
            unmatched_variation: false,
        };
        ResolvePlatformGraphemes(&mut buffer, &[cluster], FontFallbackPriority::kText, |_, _| {
            panic!("an isolated mark must not replace the joined base")
        });
        assert_eq!(buffer.glyphs, [glyph(9, 1), glyph(8, 0)]);
    }

    #[test]
    fn backend_advance_callback_batches_space_with_platform_strike() {
        let _heap = LayoutHeapScope::new();
        PLATFORM_BATCH_CALLS.store(0, Ordering::Relaxed);
        let bytes = Build(false, 0, 'A' as u32, false, false);
        let platform = MakeGarbageCollected(FontPlatformData::new(
            Some(std::sync::Arc::new(crate::embedder::FontShapingEngine)),
            Arc::new(OpenTypeFont::new(&bytes, 0, 16.0, &[])),
            Some(Arc::new(FixedAdvanceBackend)),
            16.0,
            false,
            false,
            TextRenderingMode::kAutoTextRendering,
            vec![],
            FontOrientation::kHorizontal,
            vec![],
        ));
        let data = unsafe { &*SimpleFontData::Create(platform) };
        let text = String::from("A A");
        let units = [u16::from(b'A'), u16::from(b' '), u16::from(b'A')];
        let (run, _) = HarfBuzzShaper::new(text).ShapeBuffer(
            data,
            &units,
            HB_DIRECTION_LTR,
            0,
            units.len() as u32,
            "en",
            None,
            &[],
            VariationSelectorMode::Normal,
            FontVariantCaps::kCapsNormal,
            None,
            FontFallbackPriority::kText,
        );
        assert_eq!(run.glyphs.len(), 3);
        assert!(PLATFORM_BATCH_CALLS.load(Ordering::Relaxed) > 0);
        let letter = (PLATFORM_SHAPING_ADVANCE * 65536.0) as i32;
        let space = (PLATFORM_SPACE_ADVANCE * 65536.0) as i32;
        assert_eq!(
            run.glyphs
                .iter()
                .map(|glyph| glyph.x_advance)
                .collect::<Vec<_>>(),
            [letter, space, letter]
        );
        assert_eq!(
            run.glyphs
                .iter()
                .scan(0i64, |position, glyph| {
                    let before = *position;
                    *position += i64::from(glyph.x_advance);
                    Some(before)
                })
                .collect::<Vec<_>>(),
            [0, i64::from(letter), i64::from(letter + space)]
        );

        let font = Font::new_with_ordered_fonts(
            FontDescription::default(),
            &[data as *const SimpleFontData],
        );
        let result = unsafe { &*shape(&font, "A A", TextDirection::kLtr) };
        assert_eq!(result.runs_.len(), 1);
        let committed = unsafe { &*result.runs_[0].Get() };
        assert_eq!(
            committed
                .glyph_data_
                .data_
                .iter()
                .map(|glyph| glyph.advance.RawValue())
                .collect::<Vec<_>>(),
            [letter, space, letter]
        );
    }

    #[test]
    fn invisible_joiners_remain_in_the_missing_emoji_grapheme() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let data = unsafe { &*primary };
        let text: Vec<_> = "👩‍👩‍👧‍👦".encode_utf16().collect();
        let buffer = Utf16Run {
            glyphs: vec![
                glyph(0, 0),
                glyph(u32::from(data.SpaceGlyph()), 2),
                glyph(0, 3),
                glyph(u32::from(data.SpaceGlyph()), 5),
                glyph(0, 6),
                glyph(u32::from(data.SpaceGlyph()), 8),
                glyph(0, 9),
            ],
            direction: HB_DIRECTION_LTR as u32,
            script: 0,
        };
        let clusters = AnalyzeClusters(data, &buffer, &text, 0, 11, VariationSelectorMode::Normal);
        assert_eq!(clusters.len(), 1);
        assert_eq!(
            (clusters[0].start, clusters[0].end, clusters[0].missing),
            (0, 11, true)
        );
        let source = ResolvedFontSource::ForTesting(primary, 1);
        let font = Font::new_with_lazy_fallbacks(
            FontDescription::default(),
            source.clone(),
            primary,
            &[FontFallbackMetadata::default()],
            1,
        );
        shape(&font, "👩‍👩‍👧‍👦", TextDirection::kLtr);
        assert_eq!(source.ReportedMissingForTesting().as_slice(), &[text]);
    }

    #[test]
    #[ignore = "requires RECHROM_TEST_COLOR_EMOJI_FONT pointing to NotoColorEmoji.ttf"]
    fn installed_color_emoji_keeps_family_zwj_as_one_ligature() {
        use crate::fonts::font_platform_data::FontPlatformData;
        use crate::fonts::text_rendering_mode::TextRenderingMode;
        use crate::text::implementation::opentype_font::OpenTypeFont;
        use std::sync::Arc;
        let _heap = LayoutHeapScope::new();
        let bytes = std::fs::read(
            std::env::var("RECHROM_TEST_COLOR_EMOJI_FONT").expect("set emoji fixture path"),
        )
        .unwrap();
        let fallback = SimpleFontData::Create(MakeGarbageCollected(FontPlatformData::new(
            Some(std::sync::Arc::new(crate::embedder::FontShapingEngine)),
            Arc::new(OpenTypeFont::new(&bytes, 0, 16.0, &[])),
            None,
            16.0,
            false,
            false,
            TextRenderingMode::kAutoTextRendering,
            vec![],
            FontOrientation::kHorizontal,
            vec![],
        )));
        let primary = face('A' as u32, vec![]);
        let font = Font::new_with_fallback_metadata(
            FontDescription::default(),
            &[primary, fallback],
            primary,
            &[
                FontFallbackMetadata::default(),
                FontFallbackMetadata {
                    role: FontFallbackRole::kEmoji,
                    ..Default::default()
                },
            ],
            1,
        );
        let result = unsafe { &*shape(&font, "👩‍👩‍👧‍👦", TextDirection::kLtr) };
        assert_eq!(result.NumCharacters(), 11);
        assert_eq!(
            result.NumGlyphs(),
            1,
            "complete family must reach emoji GSUB together"
        );
        assert_eq!(
            unsafe { &*result.runs_[0].Get() }.font_data_.Get(),
            fallback
        );
    }

    #[test]
    fn only_missing_clusters_fall_back_in_both_directions() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let fallback = face('B' as u32, vec![]);
        let font = Font::new_with_ordered_fonts(FontDescription::default(), &[primary, fallback]);
        for direction in [TextDirection::kLtr, TextDirection::kRtl] {
            let result = unsafe { &*shape(&font, "ABA", direction) };
            assert_eq!(result.NumCharacters(), 3);
            assert_eq!(result.runs_.len(), 3);
            for run in result.runs_.iter() {
                let run = unsafe { &*run.Get() };
                assert_eq!(
                    run.font_data_.Get().cast_const(),
                    if run.start_index_ == 1 {
                        fallback
                    } else {
                        primary
                    }
                );
                assert!(run.glyph_data_.data_.iter().all(|glyph| glyph.glyph() != 0));
            }
        }
    }

    #[test]
    fn cluster_failure_includes_every_glyph_and_keeps_normalized_success() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let data = unsafe { &*primary };
        let buffer = Utf16Run {
            glyphs: vec![glyph(3, 0), glyph(0, 0), glyph(3, 2)],
            direction: 4,
            script: 0,
        };
        let clusters = AnalyzeClusters(
            data,
            &buffer,
            &[0x41, 0x301, 0x42],
            0,
            3,
            VariationSelectorMode::Normal,
        );
        assert_eq!(
            (clusters[0].start, clusters[0].end, clusters[0].missing),
            (0, 2, true)
        );
        // B has no nominal mapping, but a nonzero shaped output is authoritative.
        assert!(!clusters[1].missing);
    }

    #[test]
    fn subset_coverage_checks_nonleading_characters_in_a_cluster() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![(0x41, 0x41)]);
        let buffer = Utf16Run {
            glyphs: vec![glyph(3, 0)],
            direction: 4,
            script: 0,
        };
        let clusters = AnalyzeClusters(
            unsafe { &*primary },
            &buffer,
            &[0x41, 0x301],
            0,
            2,
            VariationSelectorMode::Normal,
        );
        assert!(clusters[0].missing);
    }

    #[test]
    fn unmatched_variation_restarts_with_base_and_preserves_utf16_indices() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let source = ResolvedFontSource::ForTesting(primary, 1);
        let font = Font::new_with_lazy_fallbacks(
            FontDescription::default(),
            source.clone(),
            primary,
            &[FontFallbackMetadata::default()],
            1,
        );
        let result = unsafe { &*shape(&font, "0\u{fe00}A", TextDirection::kLtr) };
        assert_eq!(result.NumCharacters(), 3);
        assert!(result.runs_.iter().all(|run| unsafe { &*run.Get() }
            .glyph_data_
            .data_
            .iter()
            .all(|glyph| glyph.glyph() != 0)));
        assert_eq!(source.ReportedMissingForTesting().as_slice(), &[vec![0x30, 0xfe00]]);
    }

    #[test]
    fn supported_variation_glyph_is_kept_on_the_first_pass() {
        let _heap = LayoutHeapScope::new();
        use crate::fonts::font_platform_data::FontPlatformData;
        use crate::fonts::text_rendering_mode::TextRenderingMode;
        use crate::minimal_font::{Build, Put16, Put32};
        use crate::text::implementation::opentype_font::OpenTypeFont;
        use std::sync::Arc;
        let mut bytes = Build(false, 0, 0x41, false, false);
        let base_cmap = crate::tests::Cmap(&bytes)[12..].to_vec();
        let variation_offset = 20 + base_cmap.len();
        let mut cmap = vec![0; variation_offset + 30];
        Put16(&mut cmap, 2, 2);
        Put16(&mut cmap, 4, 3);
        Put16(&mut cmap, 6, 10);
        Put32(&mut cmap, 8, 20);
        Put16(&mut cmap, 12, 0);
        Put16(&mut cmap, 14, 5);
        Put32(&mut cmap, 16, variation_offset as u32);
        cmap[20..variation_offset].copy_from_slice(&base_cmap);
        Put16(&mut cmap, variation_offset, 14);
        Put32(&mut cmap, variation_offset + 2, 30);
        Put32(&mut cmap, variation_offset + 6, 1);
        cmap[variation_offset + 10..variation_offset + 13].copy_from_slice(&[0, 0xfe, 0]);
        Put32(&mut cmap, variation_offset + 17, 21);
        Put32(&mut cmap, variation_offset + 21, 1);
        cmap[variation_offset + 25..variation_offset + 28].copy_from_slice(&[0, 0, 0x30]);
        Put16(&mut cmap, variation_offset + 28, 3);
        let directory = bytes[12..]
            .chunks_exact(16)
            .position(|entry| &entry[..4] == b"cmap")
            .unwrap()
            * 16
            + 12;
        let new_offset = bytes.len() as u32;
        Put32(&mut bytes, directory + 8, new_offset);
        Put32(&mut bytes, directory + 12, cmap.len() as u32);
        bytes.extend_from_slice(&cmap);
        let raw = Arc::new(OpenTypeFont::new(&bytes, 0, 16.0, &[]));
        let platform = MakeGarbageCollected(FontPlatformData::new(
            Some(std::sync::Arc::new(crate::embedder::FontShapingEngine)),
            raw,
            None,
            16.0,
            false,
            false,
            TextRenderingMode::kAutoTextRendering,
            vec![],
            FontOrientation::kHorizontal,
            vec![],
        ));
        let primary = SimpleFontData::Create(platform);
        let source = ResolvedFontSource::ForTesting(primary, 1);
        let font = Font::new_with_lazy_fallbacks(
            FontDescription::default(),
            source.clone(),
            primary,
            &[FontFallbackMetadata::default()],
            1,
        );
        let result = unsafe { &*shape(&font, "0\u{fe00}", TextDirection::kLtr) };
        assert_eq!(result.NumCharacters(), 2);
        assert_eq!(result.runs_.len(), 1);
        let run = unsafe { &*result.runs_[0].Get() };
        assert_eq!(run.glyph_data_[0].glyph(), 3);
        assert!(source.ReportedMissingForTesting().is_empty());
    }

    #[test]
    fn explicit_emoji_selector_overrides_font_variant_emoji() {
        assert_eq!(
            VariationSelectorMode::Text.Selector(0x2764, Some(0xfe0f)),
            Some(0xfe0f)
        );
        assert_eq!(
            VariationSelectorMode::Emoji.Selector(0x2764, Some(0xfe0e)),
            Some(0xfe0e)
        );
        assert_eq!(
            VariationSelectorMode::Ignore.Selector(0x2764, Some(0xfe0f)),
            None
        );
        assert_eq!(
            VariationSelectorMode::Normal.Selector(0x41, Some(0xfe0f)),
            None
        );
    }

    #[test]
    fn private_use_and_ignorables_do_not_request_platform_fallback() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let source = ResolvedFontSource::ForTesting(primary, 1);
        let font = Font::new_with_lazy_fallbacks(
            FontDescription::default(),
            source.clone(),
            primary,
            &[FontFallbackMetadata::default()],
            1,
        );
        let _ = shape(&font, "\u{e000}\u{200d}\u{10ffff}", TextDirection::kLtr);
        assert!(source.ReportedMissingForTesting().is_empty());
    }

    #[test]
    fn supplementary_missing_cluster_is_reported_as_a_surrogate_pair() {
        let _heap = LayoutHeapScope::new();
        let primary = face('A' as u32, vec![]);
        let source = ResolvedFontSource::ForTesting(primary, 1);
        let font = Font::new_with_lazy_fallbacks(
            FontDescription::default(),
            source.clone(),
            primary,
            &[FontFallbackMetadata {
                role: FontFallbackRole::kFamilyOnly,
                ..Default::default()
            }],
            1,
        );
        let result = unsafe { &*shape(&font, "\u{1f600}", TextDirection::kLtr) };
        assert_eq!(result.NumCharacters(), 2);
        assert_eq!(source.ReportedMissingForTesting().as_slice(), &[vec![0xd83d, 0xde00]]);
    }
}
