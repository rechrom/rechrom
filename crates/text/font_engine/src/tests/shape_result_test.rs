//! ShapeResult range copies, sub-ranges and widths. Chromium keeps these
//! cases in shaping/harfbuzz_shaper_test.cc (ShapeResultCopyRange*) and
//! shaping/shape_result_test.cc (6c1d401fcca5e1b0030563a90c2f2bba168e0c15);
//! the translated code is shape_result_data.cc:112-201 in
//! fonts/shaping/shape_result.rs.

use super::*;
use crate::fonts::shaping::shape_result_types::AdjustMidCluster::kToStart;
use foundation::LayoutHeapScope;

fn Empty<'a>(direction: TextDirection) -> &'a mut ShapeResult {
    unsafe { &mut *MakeGarbageCollected(ShapeResult::new(0, 0, direction)) }
}

// cpp test: HarfBuzzShaperTest.ShapeResultCopyRangeIntoLatin
#[test]
fn ShapeResultCopyRangeIntoLatin() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let text = "Testing ShapeResult::createSubRun";
    assert_eq!(text.len(), 33);
    let result = Shape(&font, text, TextDirection::kLtr);

    let composite = Empty(TextDirection::kLtr);
    result.CopyRange(0, 10, composite);
    result.CopyRange(10, 20, composite);
    result.CopyRange(20, 30, composite);
    result.CopyRange(30, 33, composite);

    assert_eq!(composite.StartIndex(), 0);
    assert_eq!(composite.NumCharacters(), result.NumCharacters());
    assert_eq!(composite.NumGlyphs(), result.NumGlyphs());
    assert_eq!(composite.SnappedWidth(), result.SnappedWidth());
    assert_near(composite.Width(), result.Width(), 0.1);
    for offset in 0..=33 {
        assert_near(
            composite.PositionForOffset(offset, kToStart),
            result.PositionForOffset(offset, kToStart),
            kAdvanceTolerance,
        );
    }
    let reference = Glyphs(result);
    AssertResultGlyphs(&Glyphs(composite), &reference, 0, reference.len());
}

// cpp test: HarfBuzzShaperTest.ShapeResultCopyRangeAcrossRuns, adapted to
// a Latin/Hebrew/Latin result: the copy keeps each run's font and clips the
// outer runs.
#[test]
fn ShapeResultCopyRangeAcrossRuns() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let text = format!("ab{kAlef}{kAlef}cd");
    let result = Shape(&font, &text, TextDirection::kLtr);
    assert_eq!(Runs(result).len(), 3);

    let target = Empty(TextDirection::kLtr);
    result.CopyRange(1, 5, target);

    assert_eq!((target.StartIndex(), target.NumCharacters()), (1, 4));
    assert_eq!(
        Runs(target)
            .iter()
            .map(|run| (
                run.StartIndex(),
                run.NumCharacters(),
                run.font_data_.Get().cast_const()
            ))
            .collect::<Vec<_>>(),
        [(1, 1, roboto), (2, 2, hebrew), (4, 1, roboto)]
    );
    assert_near(
        target.Width(),
        result.PositionForOffset(5, kToStart) - result.PositionForOffset(1, kToStart),
        kAdvanceTolerance,
    );
    let reference = Glyphs(result);
    AssertResultGlyphs(&Glyphs(target), &reference, 1, 4);
}

// cpp: ShapeResult::CopyRangeInternal (shape_result_data.cc:112-159): a
// range appended after a gap is renumbered to follow the target's end.
#[test]
fn CopyRangeAppendsDisjointRangesContiguously() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('A')]);
    // "A0 0A A" — copy "A0" (0..2) and "0A" (3..5).
    let result = Shape(&font, "A0 0A A", TextDirection::kLtr);
    let target = Empty(TextDirection::kLtr);
    result.CopyRange(0, 2, target);
    result.CopyRange(3, 5, target);

    assert_eq!((target.StartIndex(), target.NumCharacters()), (0, 4));
    assert_eq!(target.EndIndex(), 4);
    let glyphs = Glyphs(target);
    assert_eq!(
        glyphs
            .iter()
            .map(|glyph| (glyph.character_index, glyph.glyph))
            .collect::<Vec<_>>(),
        [(0, 3), (1, 2), (2, 2), (3, 3)]
    );
    assert_near(
        target.Width(),
        2.0 * (kMinimalRectangleAdvance + kMinimalDigitZeroAdvance),
        kAdvanceTolerance,
    );
}

// cpp: ShapeResult::SubRange (shape_result_data.cc:186-201): the sub-range
// keeps the source indices and its width is the advances it covers.
#[test]
fn SubRangeLatin() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto()]);
    let result = Shape(&font, "Hello World!", TextDirection::kLtr);
    let world = unsafe { &*result.SubRange(6, 11) };

    assert_eq!((world.StartIndex(), world.NumCharacters()), (6, 5));
    assert_eq!(world.NumGlyphs(), 5);
    assert_near(
        world.Width(),
        result.PositionForOffset(11, kToStart) - result.PositionForOffset(6, kToStart),
        kAdvanceTolerance,
    );
    let reference = Glyphs(result);
    AssertResultGlyphs(&Glyphs(world), &reference, 6, 5);
}

// cpp: ShapeResult::SubRange for an RTL result, adapted from Chromium's
// Arabic sub-range cases to Hebrew.
#[test]
fn SubRangeHebrewRtl() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Minimal('Z')]);
    let text: String = [kAlef; 5].iter().collect();
    let result = Shape(&font, &text, TextDirection::kRtl);
    let middle = unsafe { &*result.SubRange(1, 4) };

    assert!(middle.IsRtl());
    assert_eq!((middle.StartIndex(), middle.NumCharacters()), (1, 3));
    assert_eq!(middle.NumGlyphs(), 3);
    assert_near(middle.Width(), 3.0 * kMinimalRectangleAdvance, kAdvanceTolerance);
    assert_eq!(
        Glyphs(middle)
            .iter()
            .map(|glyph| glyph.character_index)
            .collect::<Vec<_>>(),
        [3, 2, 1]
    );
}

// cpp: ShapeResult::Width / SnappedWidth (shape_result.h:159-162): the
// result width is the sum of its runs, and snapping ceils it.
#[test]
fn WidthIsSumOfRunWidths() {
    let _heap = LayoutHeapScope::new();
    let font = FontWith(&[Roboto(), Minimal('Z')]);
    let text = format!("ab{kAlef}{kAlef}cd");
    let result = Shape(&font, &text, TextDirection::kLtr);

    let sum: f32 = Runs(result).iter().map(|run| run.Width()).sum();
    assert_near(result.Width(), sum, kAdvanceTolerance);
    assert_eq!(
        result.SnappedWidth(),
        foundation::LayoutUnit::FromFloatCeil(result.Width())
    );
}
