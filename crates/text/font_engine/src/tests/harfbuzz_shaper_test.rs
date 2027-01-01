//! Ports of Chromium
//! third_party/blink/renderer/platform/fonts/shaping/harfbuzz_shaper_test.cc
//! (6c1d401fcca5e1b0030563a90c2f2bba168e0c15): script and direction runs,
//! fallback per run, ligatures and safe-to-break offsets, caret positions.

use super::*;
use crate::fonts::font_description::{LigaturesState, VariantLigatures};
use foundation::LayoutHeapScope;

// cpp test: HarfBuzzShaperTest.ResolveCandidateRunsLatin
#[test]
fn ResolveCandidateRunsLatin() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let result = Shape(&font, "Hello", TextDirection::kLtr);

    let runs = Runs(result);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].StartIndex(), 0);
    assert_eq!(runs[0].NumCharacters(), 5);
    assert_eq!(runs[0].NumGlyphs(), 5);
    assert!(runs[0].IsLtr());
    assert_eq!(runs[0].font_data_.Get().cast_const(), roboto);
    let glyphs = Glyphs(result);
    assert_eq!(
        glyphs.iter().map(|glyph| glyph.character_index).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert!(glyphs.iter().all(|glyph| glyph.glyph != 0));
    assert_near(result.Width(), runs[0].Width(), 0.0);
}

// cpp test: HarfBuzzShaperTest.ShapeLatinSegment
#[test]
fn ShapeLatinSegment() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let shaper = HarfBuzzShaper::new(Text("Hello World!"));
    let combined = unsafe { &*shaper.Shape(&font, TextDirection::kLtr) };
    let first = unsafe { &*shaper.ShapeRangeWithSegmentation(&font, TextDirection::kLtr, 0, 6) };
    let second =
        unsafe { &*shaper.ShapeRangeWithSegmentation(&font, TextDirection::kLtr, 6, 12) };

    assert_eq!((first.StartIndex(), first.NumCharacters()), (0, 6));
    assert_eq!((second.StartIndex(), second.NumCharacters()), (6, 6));
    assert_eq!(second.EndIndex(), 12);
    // Ranges are shaped with the whole text as context, so the pieces add up.
    assert_near(combined.Width(), first.Width() + second.Width(), 0.1);
    assert_eq!(
        Glyphs(second)
            .iter()
            .map(|glyph| glyph.character_index)
            .collect::<Vec<_>>(),
        [6, 7, 8, 9, 10, 11]
    );
}

// cpp test: HarfBuzzShaperTest.ResolveCandidateRunsArabicThaiHanLatin,
// adapted to the bundled faces: the RunSegmenter splits Latin/Hebrew/Latin,
// and FontFallbackIterator picks the face per run (Roboto has no Hebrew).
#[test]
fn ResolveCandidateRunsLatinHebrewLatin() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let text = format!("ab{kAlef}{kAlef}cd");
    let result = Shape(&font, &text, TextDirection::kLtr);

    assert_eq!(result.NumCharacters(), 6);
    let runs = Runs(result);
    assert_eq!(
        runs.iter()
            .map(|run| (
                run.StartIndex(),
                run.NumCharacters(),
                run.font_data_.Get().cast_const()
            ))
            .collect::<Vec<_>>(),
        [(0, 2, roboto), (2, 2, hebrew), (4, 2, roboto)]
    );
    assert_near(runs[1].Width(), 2.0 * kMinimalRectangleAdvance, kAdvanceTolerance);
    let glyphs = Glyphs(result);
    assert!(glyphs.iter().all(|glyph| glyph.glyph != 0));
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| (glyph.character_index, glyph.font))
            .collect::<Vec<_>>(),
        [
            (0, roboto),
            (1, roboto),
            (2, hebrew),
            (3, hebrew),
            (4, roboto),
            (5, roboto)
        ]
    );
}

// cpp test: HarfBuzzShaperTest.ResolveCandidateRunsArabic, adapted to
// Hebrew: an RTL run keeps logical character indices in visual glyph order.
#[test]
fn ResolveCandidateRunsHebrewRtl() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let text: String = [kAlef; 3].iter().collect();
    let result = Shape(&font, &text, TextDirection::kRtl);

    assert!(result.IsRtl());
    let runs = Runs(result);
    assert_eq!(runs.len(), 1);
    assert!(runs[0].IsRtl());
    assert_eq!(runs[0].font_data_.Get().cast_const(), hebrew);
    assert_eq!(
        Glyphs(result)
            .iter()
            .map(|glyph| glyph.character_index)
            .collect::<Vec<_>>(),
        [2, 1, 0]
    );
    assert_near(result.Width(), 3.0 * kMinimalRectangleAdvance, kAdvanceTolerance);
}

// cpp: FontFallbackIterator::Next kFirstCandidateForNotdefGlyph
// (font_fallback_iterator.cc): a character no face covers is committed as
// .notdef from the first candidate, never dropped.
#[test]
fn MissingGlyphUsesFirstCandidateNotdef() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let result = Shape(&font, "\u{4E00}", TextDirection::kLtr);

    assert_eq!(result.NumCharacters(), 1);
    let glyphs = Glyphs(result);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].glyph, 0);
    assert_eq!(glyphs[0].font, roboto);
}

// cpp test: HarfBuzzShaperTest.SafeToBreakLatinCommonLigatures. Chromium
// shapes "ffi ff" with MEgalopolis Extra; Roboto ligates fi, fl, ffi and
// ffl, so the text here is "ffi fl".
#[test]
fn SafeToBreakLatinCommonLigatures() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let result = Shape(&font, "ffi fl", TextDirection::kLtr);

    assert_eq!(result.NumCharacters(), 6);
    assert_eq!(result.NumGlyphs(), 3);
    assert!(result.HasLigatures());
    let glyphs = Glyphs(result);
    assert_eq!(glyphs.len(), 3);
    assert_eq!((glyphs[0].character_index, glyphs[0].glyph), (0, kRobotoFfiGlyph));
    assert_eq!(glyphs[1].character_index, 3);
    assert_eq!((glyphs[2].character_index, glyphs[2].glyph), (4, kRobotoFlGlyph));

    let next: Vec<_> = (0..=6).map(|offset| result.NextSafeToBreakOffset(offset)).collect();
    assert_eq!(next, [0, 3, 3, 3, 4, 6, 6]);
    let previous: Vec<_> = (0..=6)
        .map(|offset| result.PreviousSafeToBreakOffset(offset))
        .collect();
    assert_eq!(previous, [0, 0, 0, 3, 4, 4, 6]);
}

// cpp: FontFeatures::Initialize (shaping/font_features.cc:32-198):
// `font-variant-ligatures: no-common-ligatures` adds liga=0 and clig=0, so
// every character keeps its own glyph.
#[test]
fn CommonLigaturesDisabledKeepsComponentGlyphs() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let mut description = FontDescription::default();
    let mut ligatures = VariantLigatures::new(LigaturesState::kNormalLigaturesState);
    ligatures.common = LigaturesState::kDisabledLigaturesState;
    description.SetVariantLigatures(&ligatures);
    let font = FontWithDescription(description, &[roboto]);
    let result = Shape(&font, "ffi fl", TextDirection::kLtr);

    assert_eq!(result.NumGlyphs(), 6);
    assert!(!result.HasLigatures());
    assert!(Glyphs(result)
        .iter()
        .all(|glyph| glyph.glyph != kRobotoFfiGlyph && glyph.glyph != kRobotoFlGlyph));
    // The default description ligates the same text.
    let ligated = Shape(&FontWith(&[roboto]), "fi", TextDirection::kLtr);
    assert_eq!(Glyphs(ligated)[0].glyph, kRobotoFiGlyph);
}

// cpp test: HarfBuzzShaperTest.PositionForOffsetLatin
#[test]
fn PositionForOffsetLatin() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let shaper = HarfBuzzShaper::new(Text("Hello World!"));
    let result = unsafe { &*shaper.Shape(&font, TextDirection::kLtr) };
    let first = unsafe { &*shaper.ShapeRangeWithSegmentation(&font, TextDirection::kLtr, 0, 5) };
    let second =
        unsafe { &*shaper.ShapeRangeWithSegmentation(&font, TextDirection::kLtr, 6, 11) };
    use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;

    assert_near(result.PositionForOffset(0, kToStart), 0.0, kAdvanceTolerance);
    assert_near(result.PositionForOffset(5, kToStart), first.Width(), 1.0);
    assert_near(
        result.PositionForOffset(11, kToStart) - result.PositionForOffset(6, kToStart),
        second.Width(),
        1.0,
    );
    assert_near(result.PositionForOffset(12, kToStart), result.Width(), 0.1);
}

// cpp test: HarfBuzzShaperTest.PositionForOffsetLatin with exact advances:
// every offset of "A A0" sits at the sum of the preceding advances.
#[test]
fn PositionForOffsetLatinExactAdvances() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('A')]);
    let result = Shape(&font, "A A0", TextDirection::kLtr);
    use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;

    let a = kMinimalRectangleAdvance;
    let space = kMinimalSpaceAdvance;
    let zero = kMinimalDigitZeroAdvance;
    let expected = [0.0, a, a + space, a + space + a, a + space + a + zero];
    for (offset, expected) in expected.iter().enumerate() {
        assert_near(
            result.PositionForOffset(offset as u32, kToStart),
            *expected,
            kAdvanceTolerance,
        );
    }
    assert_near(result.Width(), expected[4], kAdvanceTolerance);
}

// cpp test: HarfBuzzShaperTest.PositionForOffsetArabic, adapted to Hebrew:
// in RTL, logical offset 0 is at the right edge and the end at x = 0.
#[test]
fn PositionForOffsetHebrewRtl() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('Z')]);
    let text: String = [kAlef; 3].iter().collect();
    let result = Shape(&font, &text, TextDirection::kRtl);
    use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;

    let a = kMinimalRectangleAdvance;
    for (offset, expected) in [3.0 * a, 2.0 * a, a, 0.0].iter().enumerate() {
        assert_near(
            result.PositionForOffset(offset as u32, kToStart),
            *expected,
            kAdvanceTolerance,
        );
    }
}

// cpp test: HarfBuzzShaperTest.OffsetForPositionMatchesPositionForOffsetLatin
#[test]
fn OffsetForPositionMatchesPositionForOffsetLatin() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let text = "Hello World!";
    let result = Shape(&font, text, TextDirection::kLtr);
    use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;

    for offset in 0..=text.len() as u32 {
        let x = result.PositionForOffset(offset, kToStart);
        assert_eq!(result.OffsetForPosition(x), offset, "x = {x}");
    }
}

// cpp: ShapeResult::OffsetForPosition (shape_result_position.cc:119-171):
// a point inside a glyph maps to the character it covers, before the start
// to 0, and past the end to the length.
#[test]
fn OffsetForPositionInsideGlyphs() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('A')]);
    let result = Shape(&font, "AAA", TextDirection::kLtr);
    let a = kMinimalRectangleAdvance;

    assert_eq!(result.OffsetForPosition(-1.0), 0);
    assert_eq!(result.OffsetForPosition(0.25 * a), 0);
    assert_eq!(result.OffsetForPosition(1.75 * a), 1);
    assert_eq!(result.OffsetForPosition(2.5 * a), 2);
    assert_eq!(result.OffsetForPosition(3.5 * a), 3);
}

// Blink han_kerning.cc:326-337 emits one-character feature ranges.
// Use the bundled face's liga to exercise that boundary without system fonts.
#[test]
fn SingleClusterFeatureKeepsItsExclusiveEnd() {
    use crate::engine::components::{FontFeatureRange, FontRun, TextDirection};
    let _heap = LayoutHeapScope::new();
    let face = unsafe { &*Roboto() };
    let units: Vec<u16> = "fifi".encode_utf16().collect();
    let features = [FontFeatureRange {
        tag: u32::from_be_bytes(*b"liga"),
        value: 0,
        start: 0,
        end: 1,
    }];
    let run = FontRun {
        platform: face.PlatformData(),
        text: &units,
        range: 0..4,
        direction: TextDirection::kLtr,
        language: Some("en"),
        script: Some("Latn"),
        features: &features,
        use_parent: false,
    }
    .Shape();
    assert_eq!(run.glyphs.len(), 3);
    assert_eq!(run.glyphs[2].cluster, 2);
    assert_eq!(run.glyphs[2].id, u32::from(kRobotoFiGlyph));
}

// platform/fonts/shaping/harfbuzz_shaper_test.cc:585-619 (RangeShapeSmallCaps).
#[test]
fn RangeShapeSmallCaps() {
    use crate::fonts::font_description::FontVariantCaps;
    let _heap = LayoutHeapScope::new();
    let mut description = FontDescription::default();
    description.SetVariantCaps(FontVariantCaps::kSmallCaps);
    description.SetComputedSize(kFontSize);
    let face = Roboto();
    let font = FontWithDescription(description, &[face]);
    for (text, start, end) in [
        ("a aa", 2, 3),
        ("aa a", 3, 4),
        ("a aa", 1, 2),
        ("a aa", 0, 4),
    ] {
        let shaper = HarfBuzzShaper::new(Text(text));
        let result =
            unsafe { &*shaper.ShapeRangeWithSegmentation(&font, TextDirection::kLtr, start, end) };
        assert_eq!(result.NumCharacters(), end - start);
        let glyphs = Glyphs(result);
        assert_eq!(glyphs.len(), (end - start) as usize);
        for (offset, glyph) in glyphs.iter().enumerate() {
            let index = start + offset as u32;
            assert_eq!(glyph.character_index, index);
            let ch = text.as_bytes()[index as usize];
            let data = unsafe { &*glyph.font };
            let expected = if ch == b' ' { kFontSize } else { 11.0 };
            assert_eq!(data.PlatformData().size(), expected);
            assert_eq!(
                data.PlatformData()
                    .RawFont()
                    .GlyphForCharacter(ch.to_ascii_uppercase() as u32),
                Some(glyph.glyph as u32)
            );
        }
    }
}

#[test]
fn SmallCapsKeepSourceClustersAndRespectSynthesis() {
    use crate::fonts::font_description::{FontSynthesisSmallCaps, FontVariantCaps};
    let _heap = LayoutHeapScope::new();
    let mut description = FontDescription::default();
    description.SetComputedSize(kFontSize);
    description.SetVariantCaps(FontVariantCaps::kSmallCaps);
    let face = Roboto();
    let font = FontWithDescription(description.clone(), &[face]);
    let result = Shape(&font, "aBßd", TextDirection::kLtr);
    let glyphs = Glyphs(result);
    assert_eq!(result.NumCharacters(), 4);
    assert_eq!(
        glyphs.iter().map(|g| g.character_index).collect::<Vec<_>>(),
        [0, 1, 2, 2, 3]
    );
    assert_eq!(glyphs[1].font, face);
    assert_ne!(glyphs[0].font, face);
    assert_eq!(glyphs[0].font, glyphs[2].font);
    let normal = FontWith(&[face]);
    let expected = Glyphs(Shape(&normal, "ABSSD", TextDirection::kLtr));
    for (actual, expected) in glyphs.iter().zip(expected) {
        assert_eq!(actual.glyph, expected.glyph);
    }

    description.SetFontSynthesisSmallCaps(FontSynthesisSmallCaps::kNoneFontSynthesisSmallCaps);
    let disabled = FontWithDescription(description, &[face]);
    assert_eq!(
        Glyphs(Shape(&disabled, "aB", TextDirection::kLtr)),
        Glyphs(Shape(&normal, "aB", TextDirection::kLtr))
    );
}

#[test]
fn NativeSmallCapsFeaturesAreScopedAndCanBeOverridden() {
    use crate::description::{FontFeature, FontSettings, FontVariantCaps};
    use std::sync::Arc;
    let _heap = LayoutHeapScope::new();
    // Reuse Roboto's Latin fi substitution as a detectable smcp lookup.
    // Keep the coverage and script associations of the existing feature.
    let mut bytes = kRoboto.to_vec();
    let gsub = read_fonts::FontRef::new(&bytes)
        .unwrap()
        .table_data(harfrust::Tag::new(b"GSUB"))
        .unwrap();
    let start = gsub.as_bytes().as_ptr() as usize - bytes.as_ptr() as usize;
    let limit = start + gsub.as_bytes().len();
    for index in start..limit - 3 {
        if &bytes[index..index + 4] == b"liga" {
            bytes[index..index + 4].copy_from_slice(b"smcp");
        }
    }
    let face = CreateFace(&bytes);
    let mut description = FontDescription::default();
    description.SetComputedSize(kFontSize);
    for variant in [FontVariantCaps::kSmallCaps, FontVariantCaps::kPetiteCaps] {
        description.SetVariantCaps(variant);
        let font = FontWithDescription(description.clone(), &[face]);
        let result = Glyphs(Shape(&font, "fi", TextDirection::kLtr));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].glyph, kRobotoFiGlyph);
        assert_eq!(result[0].font, face);
    }
    let mut settings = FontSettings::default();
    settings.Append(FontFeature::new(u32::from_be_bytes(*b"smcp"), 0));
    description.SetFeatureSettings(Some(Arc::new(settings)));
    let font = FontWithDescription(description, &[face]);
    assert_eq!(Shape(&font, "fi", TextDirection::kLtr).NumGlyphs(), 2);
    assert_eq!(Shape(&FontWith(&[face]), "fi", TextDirection::kLtr).NumGlyphs(), 2);
}
