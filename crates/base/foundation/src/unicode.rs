#![allow(non_snake_case, non_upper_case_globals)]

// cpp: foundation/blink_base/wtf/text/unicode.h:79-115
// Values are ICU's U_MASK(UCharCategory), using the category numbers in
// icu/unicode/uchar.h:836-896.
pub type CharCategory = u32;
pub const kNoCategory: CharCategory = 0;
pub const kOther_NotAssigned: CharCategory = 1 << 0;
pub const kLetter_Uppercase: CharCategory = 1 << 1;
pub const kLetter_Lowercase: CharCategory = 1 << 2;
pub const kLetter_Titlecase: CharCategory = 1 << 3;
pub const kLetter_Modifier: CharCategory = 1 << 4;
pub const kLetter_Other: CharCategory = 1 << 5;
pub const kMark_NonSpacing: CharCategory = 1 << 6;
pub const kMark_Enclosing: CharCategory = 1 << 7;
pub const kMark_SpacingCombining: CharCategory = 1 << 8;
pub const kNumber_DecimalDigit: CharCategory = 1 << 9;
pub const kNumber_Letter: CharCategory = 1 << 10;
pub const kNumber_Other: CharCategory = 1 << 11;
pub const kSeparator_Space: CharCategory = 1 << 12;
pub const kSeparator_Line: CharCategory = 1 << 13;
pub const kSeparator_Paragraph: CharCategory = 1 << 14;
pub const kOther_Control: CharCategory = 1 << 15;
pub const kOther_Format: CharCategory = 1 << 16;
pub const kOther_PrivateUse: CharCategory = 1 << 17;
pub const kOther_Surrogate: CharCategory = 1 << 18;
pub const kPunctuation_Dash: CharCategory = 1 << 19;
pub const kPunctuation_Open: CharCategory = 1 << 20;
pub const kPunctuation_Close: CharCategory = 1 << 21;
pub const kPunctuation_Connector: CharCategory = 1 << 22;
pub const kPunctuation_Other: CharCategory = 1 << 23;
pub const kSymbol_Math: CharCategory = 1 << 24;
pub const kSymbol_Currency: CharCategory = 1 << 25;
pub const kSymbol_Modifier: CharCategory = 1 << 26;
pub const kSymbol_Other: CharCategory = 1 << 27;
pub const kPunctuation_InitialQuote: CharCategory = 1 << 28;
pub const kPunctuation_FinalQuote: CharCategory = 1 << 29;

// cpp: foundation/blink_base/wtf/text/unicode.h:173-177
// The source calls Direction(c), whose ICU value for kWhiteSpaceNeutral is 9.
pub fn IsSpaceOrNewline(c: u16) -> bool {
    if c <= 0x7f {
        // cpp: foundation/blink_base/wtf/text/ascii_ctype.h:102-104
        c <= b' ' as u16 && (c == b' ' as u16 || (0x09..=0x0d).contains(&c))
    } else {
        // Non-ASCII BMP Bidi_Class=WS (DerivedBidiClass.txt). The ICU
        // adapter checks the entire range against its data on upgrade.
        matches!(c, 0x1680 | 0x2000..=0x200a | 0x2028 | 0x205f | 0x3000)
    }
}

/// Locale-independent operations on explicit UTF-16 spans. Preserve
/// unpaired surrogates and embedded NULs.
pub trait IUnicodeProvider {
    fn FoldCase(&self, source: &[u16]) -> Vec<u16>;
    fn Lower(&self, source: &[u16]) -> Vec<u16>;
    fn EqualIgnoringCase(&self, left: &[u16], right: &[u16]) -> bool;
}
