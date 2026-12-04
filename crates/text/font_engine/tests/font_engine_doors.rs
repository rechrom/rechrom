//! FontEngine door tests: shaping, fallback and invalidation through
//! `FontEngine::Apply` / `Shape` / `Query` / `TakeMetrics` only, as the
//! Page, Style and Layout reach the engine.
//!
//! Chromium counterparts (6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
//! - platform/fonts/shaping/harfbuzz_shaper_test.cc: fallback per run,
//!   ligatures (ported in detail in src/tests/harfbuzz_shaper_test.rs);
//! - platform/fonts/font_fallback_list_test.cc: a FontFallbackList is
//!   rebuilt when the font set or a web font's load state changes
//!   (FontFallbackList::IsValid / FontSelector version);
//! - platform/fonts/font_cache.cc: FontCache::Invalidate.
//!
//! Fixtures: the bundled Roboto (assets/fonts, Apache-2.0) and
//! `font_engine::testing::BuildMinimalFont` (1000 units/em; U+0020 → 250,
//! U+0030 → 600, the rectangle character and U+05D0 → 700).

#![allow(non_snake_case, non_upper_case_globals)]

use font_engine::description::{
    FontDescription, FontFace, FontFallbackRole, FontFamily, FontFamilyType,
    FontSelectionValue, LigaturesState, SimpleFontData, VariantLigatures,
};
use font_engine::mutation::{FontContextVersion, FontFaceState, FontMutation, FontRule};
use font_engine::shaping::{
    CanvasRotationInVertical, FontShapeRequest, RetainedShapeResult, RunDirection,
    RunSegmenterRange,
};
use font_engine::{FontCompute, FontEngine, FontEngineMetrics, FontError};
use foundation::{gfx, AtomicString, LayoutHeapScope, LifecycleInvalidation};
use std::ffi::c_void;

const kRoboto: &[u8] = include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf");
const kFontSize: f32 = 16.0;
const kMinimalRectangleAdvance: f32 = 700.0 * kFontSize / 1000.0;
const kAlef: u16 = 0x05D0;

fn RobotoFace(family: &str) -> FontFace {
    FontFace {
        family: family.into(),
        bytes: kRoboto.into(),
        ..Default::default()
    }
}

/// minimal_font with 'Z' as its rectangle (sorted cmap: 0x20, 0x30, 0x5A,
/// 0x5D0) and U+05D0.
fn MinimalFace(family: &str, role: FontFallbackRole) -> FontFace {
    FontFace {
        family: family.into(),
        bytes: font_engine::testing::BuildMinimalFont(false, 0, 'Z' as u32, false, false).into(),
        fallback_role: role,
        ..Default::default()
    }
}

fn Description(family: &str) -> FontDescription {
    let mut description = FontDescription::default();
    description.SetComputedSize(kFontSize);
    description.SetSpecifiedSize(kFontSize);
    description.SetAdjustedSize(kFontSize);
    description.SetWeight(FontSelectionValue::from_int(400));
    description.SetFamily(&FontFamily::new(
        AtomicString::FromUtf8(family.as_bytes()),
        FontFamilyType::kFamilyName,
        None,
    ));
    description
}

fn Utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn Request<'a>(
    engine: &FontEngine,
    description: &'a FontDescription,
    text: &'a [u16],
    direction: RunDirection,
) -> FontShapeRequest<'a> {
    FontShapeRequest {
        text,
        range: 0..text.len() as u32,
        description,
        direction,
        segments: &[],
        context_version: engine.Query().ContextVersion(),
    }
}

#[track_caller]
fn Ready<T>(compute: FontCompute<T>) -> T {
    match compute {
        FontCompute::Ready(value) => value,
        FontCompute::Pending(pending) => panic!("expected Ready, got Pending({pending:?})"),
        FontCompute::Error(error) => panic!("expected Ready, got Error({error:?})"),
    }
}

#[track_caller]
fn Error<T>(compute: FontCompute<T>) -> FontError {
    match compute {
        FontCompute::Error(error) => error,
        FontCompute::Ready(_) => panic!("expected Error, got Ready"),
        FontCompute::Pending(pending) => panic!("expected Error, got Pending({pending:?})"),
    }
}

#[derive(Clone, Copy, Debug)]
struct Glyph {
    character_index: u32,
    glyph: u16,
    font: *const SimpleFontData,
}

fn RecordGlyph(
    context: *mut c_void,
    character_index: u32,
    glyph: u16,
    _offset: gfx::Vector2dF,
    _advance: f32,
    _is_horizontal: bool,
    _rotation: CanvasRotationInVertical,
    font: *const SimpleFontData,
) {
    let glyphs = unsafe { &mut *(context as *mut Vec<Glyph>) };
    glyphs.push(Glyph {
        character_index,
        glyph,
        font,
    });
}

fn Glyphs(result: &RetainedShapeResult) -> Vec<Glyph> {
    let mut glyphs = Vec::new();
    result.ForEachGlyph(
        0.0,
        RecordGlyph,
        &mut glyphs as *mut Vec<Glyph> as *mut c_void,
    );
    glyphs
}

#[track_caller]
fn assert_near(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

// cpp test: HarfBuzzShaperTest.ResolveCandidateRunsArabicThaiHanLatin,
// through the door: the platform text face (FontFallbackRole::kText) serves
// only the run the requested family cannot.
#[test]
fn ShapeFallsBackPerScriptRun() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(
        &[
            RobotoFace("Roboto"),
            MinimalFace("Hebrew Fallback", FontFallbackRole::kText),
        ],
        None,
    );
    let description = Description("Roboto");
    let mut text = Utf16("ab");
    text.extend([kAlef, kAlef]);
    text.extend(Utf16("cd"));
    let result = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));

    assert_eq!(result.NumCharacters(), 6);
    assert_eq!(result.RunsOrParts().len(), 3);
    let glyphs = Glyphs(&result);
    assert!(glyphs.iter().all(|glyph| glyph.glyph != 0));
    let query = engine.Query();
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| (glyph.character_index, query.FaceIndex(glyph.font)))
            .collect::<Vec<_>>(),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 0), (5, 0)]
    );
}

// cpp: FontFallbackRole::kFamilyOnly (font_fallback_iterator.cc:99-198): a
// face that only serves its own family never leaks into fallback; the
// uncovered character stays .notdef of the requested face.
#[test]
fn FamilyOnlyFaceDoesNotServeFallback() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(
        &[
            RobotoFace("Roboto"),
            MinimalFace("Hebrew Web Font", FontFallbackRole::kFamilyOnly),
        ],
        None,
    );
    let description = Description("Roboto");
    let text = [kAlef];
    let result = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kRtl)));

    let glyphs = Glyphs(&result);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].glyph, 0);
    assert_eq!(engine.Query().FaceIndex(glyphs[0].font), 0);
}

// cpp test: HarfBuzzShaperTest.SafeToBreakLatinCommonLigatures, through
// the door, and FontFeatures (font_features.cc:32-198) for
// `font-variant-ligatures: no-common-ligatures`.
#[test]
fn ShapeAppliesCommonLigaturesFromDescription() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], None);
    let text = Utf16("ffi fl");

    let description = Description("Roboto");
    let ligated = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));
    assert_eq!(ligated.NumGlyphs(), 3);
    assert!(ligated.HasLigatures());

    let mut no_common = Description("Roboto");
    let mut ligatures = VariantLigatures::new(LigaturesState::kNormalLigaturesState);
    ligatures.common = LigaturesState::kDisabledLigaturesState;
    no_common.SetVariantLigatures(&ligatures);
    let separate = Ready(engine.Shape(&Request(&engine, &no_common, &text, RunDirection::kLtr)));
    assert_eq!(separate.NumGlyphs(), 6);
    assert!(!separate.HasLigatures());
}

// cpp: font_fallback_list_test.cc (a FontFallbackList is not reused after
// the font set changed) and StyleEngine::FontsNeedUpdate: SetFaces drops
// every resolved Font and reports a style invalidation.
#[test]
fn SetFacesRebuildsResolvedFonts() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Test")], None);
    let description = Description("Test");
    let text = Utf16("ZZ");
    let roboto_width = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)))
        .Width();
    assert!((roboto_width - 2.0 * kMinimalRectangleAdvance).abs() > 0.01);

    let invalidation = engine
        .Apply(FontMutation::SetFaces(vec![MinimalFace(
            "Test",
            FontFallbackRole::kFamilyOnly,
        )]))
        .unwrap();
    assert_eq!(invalidation, LifecycleInvalidation::STYLE);

    let minimal = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));
    assert_near(minimal.Width(), 2.0 * kMinimalRectangleAdvance, 1e-3);
}

// cpp: font_fallback_list_test.cc (a loading custom font keeps the list
// pending; FontFace::SetLoadStatus → CSSFontSelector::FontFaceInvalidated
// makes the next lookup use the loaded face).
#[test]
fn WebFontLoadMovesShapeFromPendingToReady() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], None);
    engine
        .Apply(FontMutation::SetRules(vec![FontRule {
            id: 1,
            family: "Web".into(),
            state: FontFaceState::Loading { resource_id: 7 },
        }]))
        .unwrap();
    let description = Description("Web");
    let text = Utf16("Z");

    match engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)) {
        FontCompute::Pending(pending) => {
            assert_eq!(pending.resource_ids, vec![7]);
            assert!(pending.system_queries.is_empty());
        }
        _ => panic!("a loading web font must leave the shape pending"),
    }

    assert_eq!(
        engine.Apply(FontMutation::SetFaceState {
            rule_id: 2,
            state: FontFaceState::Failed,
        }),
        Err(FontError::UnknownRule)
    );
    let invalidation = engine
        .Apply(FontMutation::SetFaceState {
            rule_id: 1,
            state: FontFaceState::Ready(MinimalFace("Web", FontFallbackRole::kFamilyOnly)),
        })
        .unwrap();
    assert_eq!(invalidation, LifecycleInvalidation::STYLE);

    let result = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));
    assert_near(result.Width(), kMinimalRectangleAdvance, 1e-3);
}

// cpp: FontCache::Invalidate (font_cache.cc): requests made against the
// previous platform font environment are refused.
#[test]
fn EnvironmentChangeRejectsStaleRequests() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], None);
    let description = Description("Roboto");
    let text = Utf16("abc");
    let stale = Request(&engine, &description, &text, RunDirection::kLtr);
    assert_eq!(stale.context_version, FontContextVersion(0));

    assert_eq!(
        engine
            .Apply(FontMutation::EnvironmentChanged(FontContextVersion(1)))
            .unwrap(),
        LifecycleInvalidation::STYLE
    );
    assert_eq!(engine.Query().ContextVersion(), FontContextVersion(1));
    assert_eq!(Error(engine.Shape(&stale)), FontError::StaleContext);
    assert_eq!(
        Error(engine.GetMetrics(&description, FontContextVersion(0))),
        FontError::StaleContext
    );

    let fresh = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));
    assert_eq!(fresh.NumCharacters(), 3);
    assert_eq!(fresh.context_version, FontContextVersion(1));
}

// cpp: HarfBuzzShaper::Shape(font, direction, start, end) requires code
// point boundaries (harfbuzz_shaper.cc:230-285); the door refuses ranges and
// segments that split a surrogate pair or leave text uncovered.
#[test]
fn ShapeRejectsInvalidRanges() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], None);
    let description = Description("Roboto");
    // "a😀b": the emoji is the surrogate pair at 1..3.
    let text = [0x61, 0xD83D, 0xDE00, 0x62];
    let with_range = |range: std::ops::Range<u32>| FontShapeRequest {
        range,
        ..Request(&engine, &description, &text, RunDirection::kLtr)
    };
    let (split_end, split_start, past_end, reversed, whole) = (
        with_range(0..2),
        with_range(2..4),
        with_range(0..5),
        with_range(3..1),
        with_range(0..4),
    );

    for request in [&split_end, &split_start, &past_end, &reversed] {
        assert_eq!(Error(engine.Shape(request)), FontError::InvalidRange);
    }
    assert_eq!(Ready(engine.Shape(&whole)).NumCharacters(), 4);

    let partial_segments = [RunSegmenterRange {
        start: 0,
        end: 1,
        ..Default::default()
    }];
    let uncovered = FontShapeRequest {
        segments: &partial_segments,
        ..Request(&engine, &description, &text, RunDirection::kLtr)
    };
    assert_eq!(Error(engine.Shape(&uncovered)), FontError::InvalidRange);
}

// cpp: FontEngine has no faces for the requested family and no system
// discovery: the error names the requested families (FontEngine.NoUsableFont).
#[test]
fn NoUsableFontNamesRequestedFamilies() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[], None);
    let description = Description("Missing Family");
    let text = Utf16("abc");

    match Error(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr))) {
        FontError::NoUsableFont {
            families, script, ..
        } => {
            assert_eq!(families, vec!["Missing Family".to_owned()]);
            assert_eq!(script, None);
        }
        error => panic!("expected NoUsableFont, got {error:?}"),
    }
}

// FontEngineMetrics (font_engine trace category): TakeMetrics drains the
// counters of the work since the previous call, once per frame.
#[test]
fn TakeMetricsDrainsShapingCounters() {
    let _heap = LayoutHeapScope::new();
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], None);
    let _ = engine.TakeMetrics();
    let description = Description("Roboto");
    let text = Utf16("abc");
    Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));

    let metrics = engine.TakeMetrics();
    assert!(metrics.shape_calls >= 1);
    assert!(metrics.shaped_code_units >= 3);
    assert!(metrics.shaped_runs >= 1);
    assert!(metrics.resolve_font_calls >= 1);
    assert_eq!(engine.TakeMetrics(), FontEngineMetrics::default());
}
