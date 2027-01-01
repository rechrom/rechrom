//! Ports of Chromium
//! third_party/blink/renderer/platform/text/text_break_iterator_test.cc
//! (6c1d401fcca5e1b0030563a90c2f2bba168e0c15) for the `text_break`
//! platform root, which font_engine depends on (platform/fonts depends on
//! platform/text).
//!
//! As Chromium's MatchLineBreaks does, every case checks both
//! NextBreakOpportunity (walking from 0) and IsBreakable at every offset.
//! Latin-1 texts run through both the 8-bit (Span8) and the 16-bit storage,
//! because LazyLineBreakIterator::NextBreakablePosition has a separate
//! translated path for each (text_break_iterator.cc:227-381).

#![allow(non_snake_case)]

use foundation::String as BlinkString;
use text_break::text_break_iterator::{BreakSpaceType, LazyLineBreakIterator, LineBreakType};

fn Latin1(text: &str) -> Option<BlinkString> {
    text.chars()
        .map(|character| u8::try_from(character as u32).ok())
        .collect::<Option<Vec<u8>>>()
        .map(|bytes| BlinkString::from_latin1(&bytes))
}

fn Utf16(text: &str) -> BlinkString {
    BlinkString::from_utf16(&text.encode_utf16().collect::<Vec<_>>())
}

/// Each storage the text can take: 16-bit always, 8-bit when Latin-1.
fn Storages(text: &str) -> Vec<BlinkString> {
    let mut storages = vec![Utf16(text)];
    if let Some(latin1) = Latin1(text) {
        assert!(latin1.Is8Bit());
        storages.push(latin1);
    }
    storages
}

struct Options {
    break_type: LineBreakType,
    break_space: BreakSpaceType,
    soft_hyphen: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            break_type: LineBreakType::kNormal,
            break_space: BreakSpaceType::kAfterSpaceRun,
            soft_hyphen: true,
        }
    }
}

fn Iterator(string: &BlinkString, options: &Options) -> LazyLineBreakIterator {
    let mut iterator = LazyLineBreakIterator::new(string, std::ptr::null(), options.break_type);
    iterator.SetBreakSpace(options.break_space);
    iterator.EnableSoftHyphen(options.soft_hyphen);
    iterator
}

/// Chromium's MatchLineBreaks / TestNextBreakOpportunity / TestIsBreakable.
#[track_caller]
fn MatchLineBreaksWith(text: &str, expected: &[u32], options: Options) {
    for string in Storages(text) {
        let storage = if string.Is8Bit() { "8-bit" } else { "16-bit" };
        let iterator = Iterator(&string, &options);
        let length = string.length();

        let mut next = Vec::new();
        let mut offset = 0;
        while offset <= length {
            let position = iterator.NextBreakOpportunity(offset);
            next.push(position);
            offset = position + 1;
        }
        assert_eq!(
            next, expected,
            "NextBreakOpportunity of {text:?} ({storage}, {} {})",
            options.break_type, options.break_space
        );

        let breakable: Vec<u32> = (0..=length)
            .filter(|&offset| iterator.IsBreakable(offset))
            .collect();
        assert_eq!(
            breakable, expected,
            "IsBreakable of {text:?} ({storage}, {} {})",
            options.break_type, options.break_space
        );
    }
}

#[track_caller]
fn MatchLineBreaks(text: &str, expected: &[u32]) {
    MatchLineBreaksWith(text, expected, Options::default());
}

#[track_caller]
fn MatchLineBreaksOfType(text: &str, expected: &[u32], break_type: LineBreakType) {
    MatchLineBreaksWith(
        text,
        expected,
        Options {
            break_type,
            ..Options::default()
        },
    );
}

// cpp test: TextBreakIteratorTest.Basic (BreakSpaceType::kAfterSpaceRun
// breaks once after a run of spaces).
#[test]
fn Basic() {
    MatchLineBreaks("a b  c", &[2, 5, 6]);
    MatchLineBreaks("abc", &[3]);
}

// cpp: LazyLineBreakIterator::NextBreakablePosition, kAfterEverySpace
// (text_break_iterator.cc:227-306): every space is its own opportunity.
#[test]
fn BreakSpaceAfterEverySpace() {
    MatchLineBreaksWith(
        "a b  c",
        &[2, 4, 5, 6],
        Options {
            break_space: BreakSpaceType::kAfterEverySpace,
            ..Options::default()
        },
    );
}

// cpp test: TextBreakIteratorTest.Newline
#[test]
fn Newline() {
    MatchLineBreaks("a\nb", &[2, 3]);
}

// cpp: ShouldBreakFast (text_break_iterator.cc:186-260): a hyphen-minus
// allows a break before a letter, and before a digit only after an
// alphanumeric character (so "-12" stays a negative number).
#[test]
fn HyphenMinus() {
    MatchLineBreaks("ab-cd", &[3, 5]);
    MatchLineBreaks("a-12", &[2, 4]);
    MatchLineBreaks("(-12)", &[5]);
}

// cpp: UAX #14 classes through the fast table: no break before or inside a
// separator-number sequence.
#[test]
fn PunctuationAndNumbers() {
    MatchLineBreaks("a,b", &[3]);
    MatchLineBreaks("1.5", &[3]);
    MatchLineBreaks("a, b", &[3, 4]);
}

// cpp: LazyLineBreakIterator::EnableSoftHyphen (text_break_iterator.h):
// U+00AD is a break opportunity unless hyphens: none disables it.
#[test]
fn SoftHyphen() {
    MatchLineBreaks("ab\u{AD}cd", &[3, 5]);
    MatchLineBreaksWith(
        "ab\u{AD}cd",
        &[5],
        Options {
            soft_hyphen: false,
            ..Options::default()
        },
    );
}

// cpp: LineBreakType::kBreakAll (ShouldBreakAfterBreakAll,
// text_break_iterator.cc:157-175): letters break anywhere.
#[test]
fn BreakAllLatin() {
    MatchLineBreaksOfType("abc", &[1, 2, 3], LineBreakType::kBreakAll);
    MatchLineBreaksOfType("abc", &[3], LineBreakType::kNormal);
}

// LazyLineBreakIterator::NextBreakablePosition (text_break_iterator.cc:277-281,311-337).
// A width probe may restart just after the vowel sign in देवनागरी.
#[test]
fn BreakAllRestartAfterCombiningMark() {
    for text in ["देवन", "a\u{0301}bc"] {
        let iterator =
            LazyLineBreakIterator::new(&Utf16(text), std::ptr::null(), LineBreakType::kBreakAll);
        assert_eq!(iterator.NextBreakOpportunity(1), 2);
        assert_eq!(iterator.NextBreakOpportunity(2), 3);
        assert!(!iterator.IsBreakable(2));
        assert_eq!(iterator.PreviousBreakOpportunity(2, 0), 0);
    }
}

// cpp: LineBreakType::kKeepAll (ShouldKeepAfterKeepAll,
// text_break_iterator.cc:177-188): `word-break: keep-all` keeps letter
// sequences such as Korean words together; normal breaks between syllables.
#[test]
fn KeepAllKorean() {
    let text = "\u{D55C}\u{AD6D}\u{C5B4} \u{BB38}\u{C7A5}";
    MatchLineBreaksOfType(text, &[1, 2, 4, 5, 6], LineBreakType::kNormal);
    MatchLineBreaksOfType(text, &[4, 6], LineBreakType::kKeepAll);
}

// cpp: UAX #14 ID class: ideographs and kana break between each character.
#[test]
fn Ideographic() {
    let text = "\u{6F22}\u{5B57}\u{304B}\u{306A}";
    MatchLineBreaksOfType(text, &[1, 2, 3, 4], LineBreakType::kNormal);
    MatchLineBreaksOfType(text, &[1, 2, 3, 4], LineBreakType::kBreakAll);
    MatchLineBreaksOfType(text, &[4], LineBreakType::kKeepAll);
}

// cpp test: TextBreakIteratorTest.KeepEmojiZWJFamilyIsolate
#[test]
fn KeepEmojiZWJFamilyIsolate() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    assert_eq!(family.encode_utf16().count(), 11);
    MatchLineBreaksOfType(family, &[11], LineBreakType::kNormal);
    MatchLineBreaksOfType(family, &[11], LineBreakType::kBreakAll);
    MatchLineBreaksOfType(family, &[11], LineBreakType::kKeepAll);
}

// cpp test: TextBreakIteratorTest.KeepEmojiModifierSequenceIsolate
#[test]
fn KeepEmojiModifierSequenceIsolate() {
    let sequence = "\u{261D}\u{1F3FB}";
    assert_eq!(sequence.encode_utf16().count(), 3);
    MatchLineBreaksOfType(sequence, &[3], LineBreakType::kNormal);
    MatchLineBreaksOfType(sequence, &[3], LineBreakType::kKeepAll);
}

// cpp: LineBreakType::kBreakCharacter (text_break_iterator.cc:214-225):
// opportunities are grapheme boundaries, never inside a surrogate pair.
#[test]
fn BreakCharacterUsesGraphemeBoundaries() {
    MatchLineBreaksOfType("a\u{1F44D}b", &[1, 3, 4], LineBreakType::kBreakCharacter);
    MatchLineBreaksOfType("e\u{301}x", &[2, 3], LineBreakType::kBreakCharacter);
}

// cpp: LazyLineBreakIterator::PreviousBreakOpportunity
// (text_break_iterator.cc:320-332): the last opportunity at or before the
// offset, never below `min`.
#[test]
fn PreviousBreakOpportunity() {
    for string in Storages("a b c") {
        let iterator = Iterator(&string, &Options::default());
        let previous: Vec<u32> = (1..=5)
            .map(|offset| iterator.PreviousBreakOpportunity(offset, 0))
            .collect();
        assert_eq!(previous, [0, 2, 2, 4, 5]);
        assert_eq!(iterator.PreviousBreakOpportunity(3, 3), 3);
    }
}

// cpp: LazyLineBreakIterator::SetStartOffset (text_break_iterator.h): no
// opportunity is reported at or before the start offset.
#[test]
fn StartOffsetSuppressesEarlierOpportunities() {
    for string in Storages("a b c") {
        let mut iterator = Iterator(&string, &Options::default());
        iterator.SetStartOffset(2);
        assert_eq!(iterator.NextBreakOpportunity(2), 4);
        assert!(!iterator.IsBreakable(2));
        assert!(iterator.IsBreakable(4));
    }
}
