//! Ports of Chromium
//! third_party/blink/renderer/platform/fonts/shaping/shape_result_view_test.cc
//! (6c1d401fcca5e1b0030563a90c2f2bba168e0c15): views over one or several
//! ShapeResults keep the glyphs, advances and character indices of the
//! ranges they cover.

use super::*;
use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;
use crate::fonts::shaping::shape_result_view::Segment;
use foundation::LayoutHeapScope;

fn View<'a>(segments: &[Segment]) -> &'a ShapeResultView {
    unsafe { &*ShapeResultView::Create(segments) }
}

// cpp test: ShapeResultViewTest.LatinSingleView
#[test]
fn LatinSingleView() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let text = "Test run with multiple words and breaks.";
    assert_eq!(text.len(), 40);
    let result = Shape(&font, text, TextDirection::kLtr);
    let glyphs = Glyphs(result);
    assert_eq!(glyphs.len(), 40);

    // A view at the start of the result: "Test run with multiple".
    let first = View(&[Segment::from_result(result, 0, 22)]);
    assert_eq!(first.StartIndex(), 0);
    assert_eq!(first.NumCharacters(), 22);
    assert_eq!(first.NumGlyphs(), 22);
    AssertResultGlyphs(&ViewGlyphs(first), &glyphs, 0, 22);
    assert_near(
        first.Width(),
        result.PositionForOffset(22, kToStart),
        kAdvanceTolerance,
    );

    // A view in the middle of the result: "multiple words and breaks".
    let middle = View(&[Segment::from_result(result, 14, 39)]);
    assert_eq!(middle.StartIndex(), 14);
    assert_eq!(middle.NumCharacters(), 25);
    assert_eq!(middle.NumGlyphs(), 25);
    AssertResultGlyphs(&ViewGlyphs(middle), &glyphs, 14, 25);
    assert_near(
        middle.Width(),
        result.PositionForOffset(39, kToStart) - result.PositionForOffset(14, kToStart),
        kAdvanceTolerance,
    );

    // A view of a view keeps the source indices: "words".
    let words = unsafe { &*ShapeResultView::CreateFromViewRange(middle, 23, 28) };
    assert_eq!(words.StartIndex(), 23);
    assert_eq!(words.NumCharacters(), 5);
    AssertResultGlyphs(&ViewGlyphs(words), &glyphs, 23, 5);

    // The whole result.
    let whole = unsafe { &*ShapeResultView::CreateFromResult(result) };
    assert_eq!(whole.NumCharacters(), 40);
    assert_near(whole.Width(), result.Width(), kAdvanceTolerance);
    AssertResultGlyphs(&ViewGlyphs(whole), &glyphs, 0, 40);
}

// cpp test: ShapeResultViewTest.LatinMultiRun: segments from several
// results form one view whose character indices continue across them.
#[test]
fn LatinMultiRun() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let hello = Shape(&font, "hello", TextDirection::kLtr);
    let world = Shape(&font, " world", TextDirection::kLtr);
    let view = View(&[
        Segment::from_result(hello, 0, 5),
        Segment::from_result(world, 0, 6),
    ]);

    assert_eq!(view.StartIndex(), 0);
    assert_eq!(view.NumCharacters(), 11);
    assert_eq!(view.NumGlyphs(), 11);
    assert_near(view.Width(), hello.Width() + world.Width(), kAdvanceTolerance);
    let glyphs = ViewGlyphs(view);
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| glyph.character_index)
            .collect::<Vec<_>>(),
        (0..11).collect::<Vec<u32>>()
    );
    let expected: Vec<u16> = Glyphs(hello)
        .iter()
        .chain(Glyphs(world).iter())
        .map(|glyph| glyph.glyph)
        .collect();
    assert_eq!(
        glyphs.iter().map(|glyph| glyph.glyph).collect::<Vec<_>>(),
        expected
    );
    // The second segment's advances continue after the first one's width.
    assert_near(glyphs[5].advance, hello.Width(), kAdvanceTolerance);
}

// cpp: ShapeResultView::Create (shape_result_view.cc:172-204): two
// segments of one result are renumbered into one contiguous view.
#[test]
fn LatinSegmentsOfOneResult() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let text = "Test run with multiple words and breaks.";
    let result = Shape(&font, text, TextDirection::kLtr);
    let glyphs = Glyphs(result);
    // "Test" + "with".
    let view = View(&[
        Segment::from_result(result, 0, 4),
        Segment::from_result(result, 9, 13),
    ]);

    assert_eq!(view.NumCharacters(), 8);
    let view_glyphs = ViewGlyphs(view);
    assert_eq!(
        view_glyphs
            .iter()
            .map(|glyph| (glyph.character_index, glyph.glyph))
            .collect::<Vec<_>>(),
        (0..4)
            .chain(9..13)
            .zip(0u32..)
            .map(|(source, index)| (index, glyphs[source].glyph))
            .collect::<Vec<_>>()
    );
    let width = |start: u32, end: u32| {
        result.PositionForOffset(end, kToStart) - result.PositionForOffset(start, kToStart)
    };
    assert_near(view.Width(), width(0, 4) + width(9, 13), kAdvanceTolerance);
}

// cpp test: ShapeResultViewTest.ArabicSingleView, adapted to Hebrew: an RTL
// view keeps the source start index and covers the selected characters in
// visual order.
#[test]
fn HebrewSingleViewRtl() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('Z')]);
    let text: String = [kAlef; 5].iter().collect();
    let result = Shape(&font, &text, TextDirection::kRtl);
    let view = View(&[Segment::from_result(result, 1, 4)]);

    assert!(view.IsRtl());
    assert_eq!(view.StartIndex(), 1);
    assert_eq!(view.NumCharacters(), 3);
    assert_eq!(view.NumGlyphs(), 3);
    assert_near(view.Width(), 3.0 * kMinimalRectangleAdvance, kAdvanceTolerance);
    assert_eq!(
        ViewGlyphs(view)
            .iter()
            .map(|glyph| glyph.character_index)
            .collect::<Vec<_>>(),
        [3, 2, 1]
    );
}

// cpp: ShapeResultView::CreateShapeResult (shape_result_view.cc): turning a
// view back into a ShapeResult keeps its characters, glyphs and width.
#[test]
fn CreateShapeResultRoundTrip() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let text = format!("ab{kAlef}{kAlef}cd");
    let result = Shape(&font, &text, TextDirection::kLtr);
    let view = View(&[Segment::from_result(result, 1, 5)]);
    let copy = unsafe { &*view.CreateShapeResult() };

    assert_eq!(copy.NumCharacters(), view.NumCharacters());
    assert_eq!(copy.NumGlyphs(), view.NumGlyphs());
    assert_near(copy.Width(), view.Width(), kAdvanceTolerance);
    assert_eq!(
        Glyphs(copy)
            .iter()
            .map(|glyph| (glyph.glyph, glyph.font))
            .collect::<Vec<_>>(),
        ViewGlyphs(view)
            .iter()
            .map(|glyph| (glyph.glyph, glyph.font))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        ViewGlyphs(view)
            .iter()
            .map(|glyph| glyph.font)
            .collect::<Vec<_>>(),
        [roboto, hebrew, hebrew, roboto]
    );
}
