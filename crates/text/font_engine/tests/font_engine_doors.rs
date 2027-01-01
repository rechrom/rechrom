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
use foundation::{ AtomicString, LayoutHeapScope, LifecycleInvalidation};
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
        Default::default(),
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
        Default::default(),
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Test")], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[], Default::default());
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
    let mut engine = FontEngine::FromFaces(&[RobotoFace("Roboto")], Default::default());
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

#[test]
fn InjectedSelectionAndShapingSurviveCatalogChanges() {
    use font_engine::description::FontRequest;
    use font_engine::embedder::{
        FontComponents, FontRun, FontShapingEngine, IFontMatchingEngine, IFontShapingEngine, Utf16Run,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    struct PreferHeavy;
    impl IFontMatchingEngine for PreferHeavy {
        fn Compare(&self, _: &FontRequest<'_>, a: &FontFace, b: &FontFace) -> std::cmp::Ordering {
            b.weight.total_cmp(&a.weight)
        }
    }
    struct Trace(AtomicUsize);
    impl IFontShapingEngine for Trace {
        fn TextWidth(&self, text: &foundation::StringView, font: &font_engine::description::Font) -> f32 {
            // A whole-string measurement still uses this cache's per-run advances.
            FontShapingEngine.TextWidth(text, font) + 1.0
        }

        fn Shape(&self, run: &FontRun<'_>) -> Utf16Run {
            self.0.fetch_add(1, Ordering::Relaxed);
            assert_eq!(run.Source().len(), kRoboto.len());
            assert_eq!(run.FaceIndex(), 0);
            assert_eq!(run.Size(), kFontSize);
            let mut result = FontShapingEngine.Shape(run);
            // Make the override observable at the public ShapeResult boundary.
            for glyph in &mut result.glyphs {
                glyph.x_advance = 13 << 16;
            }
            result
        }
    }

    let _heap = LayoutHeapScope::new();
    let shaper = Arc::new(Trace(AtomicUsize::new(0)));
    let mut heavy = RobotoFace("Test");
    heavy.weight = 700.;
    let mut faces = vec![RobotoFace("Test"), heavy];
    let components = FontComponents {
        typefaces: Some(Arc::new(font_engine::embedder::TypefaceEngine)),
        matching: Some(Arc::new(PreferHeavy)),
        shaping: Some(shaper.clone()),
        raster: None,
        outlines: None,
    };
    let mut engine = FontEngine::FromFaces(&faces, components);
    let description = Description("Test");
    for (text, expected) in [("abc", 1), ("xyz", 0)] {
        let before = shaper.0.load(Ordering::Relaxed);
        let text = Utf16(text);
        let shape = Ready(engine.Shape(&Request(&engine, &description, &text, RunDirection::kLtr)));
        assert!(shaper.0.load(Ordering::Relaxed) > before);
        assert_near(shape.Width(), 39.0, 1e-3);
        assert_eq!(engine.Query().FaceIndex(Glyphs(&shape)[0].font), expected);
        let font = engine.ResolveFont(&FontRequest::new_auto(
            kFontSize as f64, 0., 0., "en", &["Test".into()], 400., false,
            font_engine::description::FontOrientation::kHorizontal,
        ));
        let width = font_engine::shaping::ComputeTextWidth(&foundation::StringView::from("abc"), font);
        assert_near(width, 40.0, 1e-3);
        faces.reverse();
        engine.Apply(FontMutation::SetFaces(faces.clone())).unwrap();
    }
}

#[test]
fn MetricsOnlyCacheDoesNotInstallAShaperOnFirstUse() {
    use font_engine::embedder::{ITypefaceEngine, SharedFontBytes, TypefaceEngine, TypefaceMetricsEngine};
    let _heap = LayoutHeapScope::new();
    let face = RobotoFace("Test");
    let full = TypefaceEngine.Open(&face).Instance(16., 14., &[]);
    let prototype = TypefaceMetricsEngine.Open(&face);
    let metrics = prototype.Instance(16., 14., &[]);
    assert_eq!(metrics.FaceIdentity(), prototype.FaceIdentity());
    assert_eq!(metrics.SpecifiedSize(), 14.);
    assert!(SharedFontBytes::ptr_eq(metrics.Source(), &face.bytes));
    for tag in [b"OS/2", b"GPOS", b"GSUB", b"head"] {
        let table = metrics.Table(tag).unwrap();
        assert_eq!(table, full.Table(tag).unwrap());
        assert!(face.bytes.as_ptr_range().contains(&table.as_ptr()));
    }
    assert_eq!(metrics.Table(b"MATH"), None);
    let zero = metrics.GlyphForCharacter('0' as u32).unwrap();
    assert_eq!(metrics.HorizontalAdvance(zero), full.HorizontalAdvance(zero));
    assert!(full.Extents(zero).is_some());
    assert!(metrics.Extents(zero).is_none());

    let mut engine = FontEngine::FromFaces(
        &[face],
        font_engine::embedder::FontComponents {
            typefaces: Some(std::sync::Arc::new(TypefaceMetricsEngine)),
            matching: None,
            shaping: None,
            raster: None,
            outlines: None,
        },
    );
    let description = Description("Test");
    let version = engine.Query().ContextVersion();
    Ready(engine.GetMetrics(&description, version));
    let text = Utf16("abc");
    let request = Request(&engine, &description, &text, RunDirection::kLtr);
    assert_eq!(Error(engine.Shape(&request)), FontError::ShapingUnavailable);
}

mod external_typeface {
    use super::{kFontSize, Description, Ready, Request, RobotoFace, Utf16};
    use font_engine::description::{FontFace, FontVariation};
    use font_engine::embedder::{
        FontComponents, FontMetric, FontRun, FontShapingEngine, GlyphExtents, IFontShapingEngine,
        ITypeface, ITypefaceEngine, SharedFontBytes, TypefaceEngine, Utf16Glyph, Utf16Run,
    };
    use font_engine::{shaping::RunDirection, FontEngine};
    use foundation::LayoutHeapScope;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    // A single fixed-width face. It never parses the source as OpenType.
    #[derive(Default)]
    struct HostFaces(AtomicUsize);

    struct HostFace {
        source: SharedFontBytes,
        size: f64,
        specified: f64,
        variations: Vec<FontVariation>,
    }

    impl ITypefaceEngine for HostFaces {
        fn Open(&self, face: &FontFace) -> Arc<dyn ITypeface> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Arc::new(HostFace {
                source: face.bytes.clone(),
                size: 1.,
                specified: 1.,
                variations: face.variations.clone(),
            })
        }
    }

    impl ITypeface for HostFace {
        fn Instance(
            &self,
            size: f64,
            specified: f64,
            variations: &[FontVariation],
        ) -> Arc<dyn ITypeface> {
            Arc::new(Self {
                source: self.source.clone(),
                size,
                specified,
                variations: variations.to_vec(),
            })
        }
        fn Source(&self) -> &SharedFontBytes {
            &self.source
        }
        fn FaceIndex(&self) -> u32 {
            0
        }
        fn FaceIdentity(&self) -> u32 {
            1
        }
        fn Size(&self) -> f64 {
            self.size
        }
        fn SpecifiedSize(&self) -> f64 {
            self.specified
        }
        fn Variations(&self) -> &[FontVariation] {
            &self.variations
        }
        fn FamilyName(&self) -> String {
            "Host".to_string()
        }
        fn UnitsPerEm(&self) -> u32 {
            1000
        }
        fn GlyphCount(&self) -> u32 {
            256
        }
        fn GlyphForCharacter(&self, scalar: u32) -> Option<u32> {
            (scalar < 256 && scalar != 0).then_some(scalar)
        }
        fn Metric(&self, metric: FontMetric) -> Option<f64> {
            Some(
                self.size
                    * match metric {
                        FontMetric::kHorizontalAscender => 0.8,
                        FontMetric::kHorizontalDescender => -0.2,
                        _ => return None,
                    },
            )
        }
        fn HorizontalAdvance(&self, _: u32) -> f64 {
            self.size * 0.5
        }
        fn VerticalAdvance(&self, _: u32) -> f64 {
            -self.size
        }
        fn Extents(&self, _: u32) -> Option<GlyphExtents> {
            Some(GlyphExtents {
                x_bearing: 0.,
                y_bearing: self.size * 0.8,
                width: self.size * 0.5,
                height: -self.size,
            })
        }
    }

    struct HostShape;

    impl IFontShapingEngine for HostShape {
        fn Shape(&self, run: &FontRun) -> Utf16Run {
            assert_eq!(run.Source().as_ref(), b"opaque-face");
            assert_eq!(run.Size(), kFontSize);
            Utf16Run {
                direction: 4, // HB_DIRECTION_LTR
                script: 0,
                glyphs: run
                    .range
                    .clone()
                    .map(|cluster| Utf16Glyph {
                        id: run.text[cluster as usize] as u32,
                        cluster,
                        unsafe_to_break: false,
                        x_advance: 8 << 16,
                        y_advance: 0,
                        x_offset: 0,
                        y_offset: 0,
                    })
                    .collect(),
            }
        }
    }

    fn cache(
        face: &FontFace,
        typefaces: Arc<dyn ITypefaceEngine>,
        shaping: Arc<dyn IFontShapingEngine>,
    ) -> FontEngine {
        FontEngine::FromFaces(
            std::slice::from_ref(face),
            FontComponents {
                typefaces: Some(typefaces),
                shaping: Some(shaping),
                matching: None,
                raster: None,
                outlines: None,
            },
        )
    }

    fn width(engine: &mut FontEngine) -> f32 {
        let description = Description("Host");
        let text = Utf16("ABC");
        let request = Request(engine, &description, &text, RunDirection::kLtr);
        Ready(engine.Shape(&request)).Width()
    }

    #[test]
    fn OpaqueFaceSupportsMetricsAndExternalShaping() {
        let _heap = LayoutHeapScope::new();
        let face = FontFace {
            family: "Host".into(),
            bytes: SharedFontBytes::from_static(b"opaque-face"),
            ..Default::default()
        };
        let faces = Arc::new(HostFaces::default());
        let mut engine = cache(&face, faces.clone(), Arc::new(HostShape));
        assert_eq!(faces.0.load(Ordering::Relaxed), 0);
        let version = engine.Query().ContextVersion();
        let metrics = Ready(engine.GetMetrics(&Description("Host"), version));
        assert_eq!(metrics.ZeroWidth(), 8.);
        assert_eq!(width(&mut engine), 24.);
        let mut smaller = Description("Host");
        smaller.SetComputedSize(12.);
        smaller.SetSpecifiedSize(12.);
        smaller.SetAdjustedSize(12.);
        assert_eq!(Ready(engine.GetMetrics(&smaller, version)).ZeroWidth(), 6.);
        assert_eq!(faces.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn BuiltInShaperCanBorrowAnExternalFacesOpenTypeSource() {
        let _heap = LayoutHeapScope::new();
        let face = RobotoFace("Host");
        let shaper = Arc::new(FontShapingEngine);
        let mut native = cache(&face, Arc::new(TypefaceEngine), shaper.clone());
        let mut external = cache(&face, Arc::new(HostFaces::default()), shaper);
        let expected = width(&mut native);
        assert!(expected > 0.);
        assert_eq!(width(&mut external), expected);
    }
}

#[test]
fn VectorTextBorrowsTheCatalogAndKeepsUtf8ClustersAcrossFallback() {
    use font_engine::description::FontUnicodeRange;
    use font_engine::embedder::{
        ClipTextRequest, FontOutlineEngine, IFontOutlineEngine, TextDirection,
    };

    let mut accent = RobotoFace("Accent");
    accent.unicode_ranges = vec![FontUnicodeRange {
        start: 0xe9,
        end: 0xe9,
    }];
    let fonts = [RobotoFace("Body"), accent];
    let families = ["Accent".to_owned(), "Body".to_owned()];
    let request = ClipTextRequest {
        text: "é A",
        families: &families,
        size: 16.,
        weight: 400.,
        italic: false,
        direction: TextDirection::kLtr,
        language: "fr",
    };
    let glyphs = FontOutlineEngine.Shape(&request, &fonts).unwrap();
    assert_eq!(
        glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
        [0, 2, 3]
    );
    assert!(glyphs[0].advance > 0. && !glyphs[0].commands.is_empty());
    assert!(glyphs[1].advance > 0. && glyphs[1].commands.is_empty());
    assert!(glyphs[2].advance > 0. && !glyphs[2].commands.is_empty());
    assert!(FontOutlineEngine.Shape(&request, &fonts[1..]).is_err());
}
