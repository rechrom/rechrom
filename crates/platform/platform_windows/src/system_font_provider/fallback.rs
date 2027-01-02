//! Blink's hard-coded Windows fallback choices, translated from
//! third_party/blink/renderer/platform/fonts/win/font_fallback_win.cc
//! (GetFallbackFamily, GetFontFamilyForScript, GetFontBasedOnUnicodeBlock,
//! InitializeScriptFontMap), character.cc GetScriptBasedOnUnicodeBlock and
//! the pan-Unicode lists of font_cache_skia_win.cc
//! GetFallbackFamilyNameFromHardcodedChoices (Chromium 6c1d401f).
//!
//! Font presence (IsFontPresent: SkFontMgr::matchFamilyStyle) is the
//! caller's DirectWrite family lookup. Not translated: the monospace
//! generic's Courier New choice for Arabic and Hebrew
//! (FindMonospaceFontForScript), as the fallback query carries no generic
//! family, and the per-script first-available cache.

use font_engine::system::FontPresentation;
use text_break::character::Character;
use text_break::layout_locale::LayoutLocale;

// icu/unicode/uscript.h UScriptCode values.
const USCRIPT_INVALID_CODE: i32 = -1;
const USCRIPT_COMMON: i32 = 0;
const USCRIPT_INHERITED: i32 = 1;
const USCRIPT_ARABIC: i32 = 2;
const USCRIPT_ARMENIAN: i32 = 3;
const USCRIPT_BENGALI: i32 = 4;
const USCRIPT_BOPOMOFO: i32 = 5;
const USCRIPT_CHEROKEE: i32 = 6;
const USCRIPT_COPTIC: i32 = 7;
const USCRIPT_CYRILLIC: i32 = 8;
const USCRIPT_DESERET: i32 = 9;
const USCRIPT_DEVANAGARI: i32 = 10;
const USCRIPT_ETHIOPIC: i32 = 11;
const USCRIPT_GEORGIAN: i32 = 12;
const USCRIPT_GOTHIC: i32 = 13;
const USCRIPT_GREEK: i32 = 14;
const USCRIPT_GUJARATI: i32 = 15;
const USCRIPT_GURMUKHI: i32 = 16;
const USCRIPT_HAN: i32 = 17;
const USCRIPT_HANGUL: i32 = 18;
const USCRIPT_HEBREW: i32 = 19;
const USCRIPT_HIRAGANA: i32 = 20;
const USCRIPT_KANNADA: i32 = 21;
const USCRIPT_KATAKANA: i32 = 22;
const USCRIPT_KHMER: i32 = 23;
const USCRIPT_LAO: i32 = 24;
const USCRIPT_LATIN: i32 = 25;
const USCRIPT_MALAYALAM: i32 = 26;
const USCRIPT_MONGOLIAN: i32 = 27;
const USCRIPT_MYANMAR: i32 = 28;
const USCRIPT_OGHAM: i32 = 29;
const USCRIPT_OLD_ITALIC: i32 = 30;
const USCRIPT_ORIYA: i32 = 31;
const USCRIPT_RUNIC: i32 = 32;
const USCRIPT_SINHALA: i32 = 33;
const USCRIPT_SYRIAC: i32 = 34;
const USCRIPT_TAMIL: i32 = 35;
const USCRIPT_TELUGU: i32 = 36;
const USCRIPT_THAANA: i32 = 37;
const USCRIPT_THAI: i32 = 38;
const USCRIPT_TIBETAN: i32 = 39;
const USCRIPT_CANADIAN_ABORIGINAL: i32 = 40;
const USCRIPT_YI: i32 = 41;
const USCRIPT_BRAILLE: i32 = 46;
const USCRIPT_CYPRIOT: i32 = 47;
const USCRIPT_OSMANYA: i32 = 50;
const USCRIPT_SHAVIAN: i32 = 51;
const USCRIPT_TAI_LE: i32 = 52;
const USCRIPT_KATAKANA_OR_HIRAGANA: i32 = 54;
const USCRIPT_BUGINESE: i32 = 55;
const USCRIPT_GLAGOLITIC: i32 = 56;
const USCRIPT_KHAROSHTHI: i32 = 57;
const USCRIPT_NEW_TAI_LUE: i32 = 59;
const USCRIPT_TIFINAGH: i32 = 60;
const USCRIPT_OLD_PERSIAN: i32 = 61;
const USCRIPT_BRAHMI: i32 = 65;
const USCRIPT_EGYPTIAN_HIEROGLYPHS: i32 = 71;
const USCRIPT_SIMPLIFIED_HAN: i32 = 73;
const USCRIPT_TRADITIONAL_HAN: i32 = 74;
const USCRIPT_JAVANESE: i32 = 78;
const USCRIPT_NKO: i32 = 87;
const USCRIPT_ORKHON: i32 = 88;
const USCRIPT_PHAGS_PA: i32 = 90;
const USCRIPT_VAI: i32 = 99;
const USCRIPT_CUNEIFORM: i32 = 101;
const USCRIPT_CARIAN: i32 = 104;
const USCRIPT_LYCIAN: i32 = 107;
const USCRIPT_LYDIAN: i32 = 108;
const USCRIPT_OL_CHIKI: i32 = 109;
const USCRIPT_MEITEI_MAYEK: i32 = 115;
const USCRIPT_IMPERIAL_ARAMAIC: i32 = 116;
const USCRIPT_INSCRIPTIONAL_PAHLAVI: i32 = 122;
const USCRIPT_INSCRIPTIONAL_PARTHIAN: i32 = 125;
const USCRIPT_SYMBOLS: i32 = 129;
const USCRIPT_LISU: i32 = 131;
const USCRIPT_OLD_SOUTH_ARABIAN: i32 = 133;
const USCRIPT_MEROITIC_CURSIVE: i32 = 141;
const USCRIPT_SORA_SOMPENG: i32 = 152;

// font_fallback_win.cc:95-289 InitializeScriptFontMap. Tried in order; the
// first available family is the script's font.
const kKatakanaOrHiraganaFonts: &[&str] =
    &["Noto Sans JP", "Noto Sans CJK JP", "Meiryo", "Yu Gothic", "MS PGothic", "Microsoft YaHei"];
const kSimplifiedHanFonts: &[&str] =
    &["Noto Sans SC", "Noto Sans CJK SC", "Microsoft YaHei", "simsun"];
const kTraditionalHanFonts: &[&str] =
    &["Noto Sans TC", "Noto Sans CJK TC", "Microsoft JhengHei", "pmingli"];

fn ScriptFonts(script: i32) -> &'static [&'static str] {
    match script {
        USCRIPT_ARABIC => &["Tahoma", "Segoe UI"],
        USCRIPT_ARMENIAN => &["Segoe UI", "Sylfaen"],
        USCRIPT_BENGALI => &["Nirmala UI", "Vrinda"],
        USCRIPT_BRAHMI => &["Segoe UI Historic"],
        USCRIPT_BRAILLE => &["Segoe UI Symbol"],
        USCRIPT_BUGINESE => &["Leelawadee UI"],
        USCRIPT_CANADIAN_ABORIGINAL => &["Gadugi", "Euphemia"],
        USCRIPT_CARIAN => &["Segoe UI Historic"],
        USCRIPT_CHEROKEE => &["Gadugi", "Plantagenet"],
        USCRIPT_COPTIC => &["Segoe UI Symbol"],
        USCRIPT_CUNEIFORM => &["Segoe UI Historic"],
        USCRIPT_CYPRIOT => &["Segoe UI Historic"],
        USCRIPT_CYRILLIC => &["Times New Roman"],
        USCRIPT_DESERET => &["Segoe UI Symbol"],
        USCRIPT_DEVANAGARI => &["Nirmala UI", "Mangal"],
        USCRIPT_EGYPTIAN_HIEROGLYPHS => &["Segoe UI Historic"],
        USCRIPT_ETHIOPIC => &[
            "Nyala",
            "Abyssinica SIL",
            "Ethiopia Jiret",
            "Visual Geez Unicode",
            "GF Zemen Unicode",
            "Ebrima",
        ],
        USCRIPT_GEORGIAN => &["Sylfaen", "Segoe UI"],
        USCRIPT_GLAGOLITIC => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_GOTHIC => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_GREEK => &["Times New Roman"],
        USCRIPT_GUJARATI => &["Nirmala UI", "Shruti"],
        USCRIPT_GURMUKHI => &["Nirmala UI", "Raavi"],
        USCRIPT_HANGUL => &["Noto Sans KR", "Noto Sans CJK KR", "Malgun Gothic", "Gulim"],
        USCRIPT_HEBREW => &["David", "Segoe UI"],
        USCRIPT_HIRAGANA | USCRIPT_KATAKANA | USCRIPT_KATAKANA_OR_HIRAGANA => {
            kKatakanaOrHiraganaFonts
        }
        USCRIPT_IMPERIAL_ARAMAIC => &["Segoe UI Historic"],
        USCRIPT_INSCRIPTIONAL_PAHLAVI => &["Segoe UI Historic"],
        USCRIPT_INSCRIPTIONAL_PARTHIAN => &["Segoe UI Historic"],
        USCRIPT_JAVANESE => &["Javanese Text"],
        USCRIPT_KANNADA => &["Tunga", "Nirmala UI"],
        USCRIPT_KHAROSHTHI => &["Segoe UI Historic"],
        USCRIPT_KHMER => &["Leelawadee UI", "Khmer UI", "Khmer OS", "MoolBoran", "DaunPenh"],
        USCRIPT_LAO => &[
            "Leelawadee UI",
            "Lao UI",
            "DokChampa",
            "Saysettha OT",
            "Phetsarath OT",
            "Code2000",
        ],
        USCRIPT_LATIN => &["Times New Roman"],
        USCRIPT_LISU => &["Segoe UI"],
        USCRIPT_LYCIAN => &["Segoe UI Historic"],
        USCRIPT_LYDIAN => &["Segoe UI Historic"],
        USCRIPT_MALAYALAM => &["Nirmala UI", "Kartika"],
        // font_fallback_win.cc maps Meitei Mayek to kSoraSompengFonts.
        USCRIPT_MEITEI_MAYEK => &["Nirmala UI"],
        USCRIPT_MEROITIC_CURSIVE => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_MONGOLIAN => &["Mongolian Baiti"],
        USCRIPT_MYANMAR => &["Myanmar Text", "Padauk", "Parabaik", "Myanmar3", "Code2000"],
        USCRIPT_NEW_TAI_LUE => &["Microsoft New Tai Lue"],
        USCRIPT_NKO => &["Ebrima"],
        USCRIPT_OGHAM => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_OL_CHIKI => &["Nirmala UI"],
        USCRIPT_OLD_ITALIC => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_OLD_PERSIAN => &["Segoe UI Historic"],
        USCRIPT_OLD_SOUTH_ARABIAN => &["Segoe UI Historic"],
        USCRIPT_ORIYA => &["Kalinga", "ori1Uni", "Lohit Oriya", "Nirmala UI"],
        USCRIPT_ORKHON => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_OSMANYA => &["Ebrima"],
        USCRIPT_PHAGS_PA => &["Microsoft PhagsPa"],
        USCRIPT_RUNIC => &["Segoe UI Historic", "Segoe UI Symbol"],
        USCRIPT_SHAVIAN => &["Segoe UI Historic"],
        USCRIPT_SIMPLIFIED_HAN => kSimplifiedHanFonts,
        USCRIPT_SINHALA => &["Iskoola Pota", "AksharUnicode", "Nirmala UI"],
        USCRIPT_SORA_SOMPENG => &["Nirmala UI"],
        USCRIPT_SYMBOLS => &["Segoe UI Symbol"],
        USCRIPT_SYRIAC => &["Estrangelo Edessa", "Estrangelo Nisibin", "Code2000"],
        USCRIPT_TAI_LE => &["Microsoft Tai Le"],
        USCRIPT_TAMIL => &["Nirmala UI", "Latha"],
        USCRIPT_TELUGU => &["Nirmala UI", "Gautami"],
        USCRIPT_THAANA => &["MV Boli"],
        USCRIPT_THAI => &["Tahoma", "Leelawadee UI", "Leelawadee"],
        USCRIPT_TIBETAN => &["Microsoft Himalaya", "Jomolhari", "Tibetan Machine Uni"],
        USCRIPT_TIFINAGH => &["Ebrima"],
        USCRIPT_TRADITIONAL_HAN | USCRIPT_BOPOMOFO => kTraditionalHanFonts,
        USCRIPT_VAI => &["Ebrima"],
        USCRIPT_YI => &["Microsoft Yi Baiti", "Nuosu SIL", "Code2000"],
        // font_fallback_win.cc:312-319: USCRIPT_HAN takes the system
        // locale's Han script mapping. LayoutLocale::GetSystem is "en",
        // whose script for Han is Simplified Han.
        USCRIPT_HAN => kSimplifiedHanFonts,
        _ => &[],
    }
}

fn FirstAvailableFont(
    candidates: &[&'static str],
    present: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    candidates.iter().copied().find(|family| present(*family))
}

// font_fallback_win.cc:347-354.
const kColorEmojiFonts: &[&str] = &["Segoe UI Emoji", "Segoe UI Symbol"];
const kMonoEmojiFonts: &[&str] = &["Segoe UI Symbol", "Segoe UI Emoji"];
const kMathFonts: &[&str] = &["Cambria Math", "Segoe UI Symbol", "Code2000"];

// font_fallback_win.cc:425-462 GetFontBasedOnUnicodeBlock, by the ranges of
// the named Unicode blocks.
fn GetFontBasedOnUnicodeBlock(
    character: u32,
    present: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    match character {
        // UBLOCK_EMOTICONS, UBLOCK_ENCLOSED_ALPHANUMERIC_SUPPLEMENT: a text
        // presentation of emoji.
        0x1F600..=0x1F64F | 0x1F100..=0x1F1FF => FirstAvailableFont(kMonoEmojiFonts, present),
        // UBLOCK_PLAYING_CARDS, MISCELLANEOUS_SYMBOLS,
        // MISCELLANEOUS_SYMBOLS_AND_ARROWS,
        // MISCELLANEOUS_SYMBOLS_AND_PICTOGRAPHS, TRANSPORT_AND_MAP_SYMBOLS,
        // ALCHEMICAL_SYMBOLS, DINGBATS, GOTHIC.
        0x1F0A0..=0x1F0FF
        | 0x2600..=0x26FF
        | 0x2B00..=0x2BFF
        | 0x1F300..=0x1F5FF
        | 0x1F680..=0x1F6FF
        | 0x1F700..=0x1F77F
        | 0x2700..=0x27BF
        | 0x10330..=0x1034F => Some("Segoe UI Symbol"),
        // UBLOCK_ARROWS, MATHEMATICAL_OPERATORS, MISCELLANEOUS_TECHNICAL,
        // GEOMETRIC_SHAPES, MISCELLANEOUS_MATHEMATICAL_SYMBOLS_A,
        // SUPPLEMENTAL_ARROWS_A, SUPPLEMENTAL_ARROWS_B,
        // MISCELLANEOUS_MATHEMATICAL_SYMBOLS_B,
        // SUPPLEMENTAL_MATHEMATICAL_OPERATORS,
        // MATHEMATICAL_ALPHANUMERIC_SYMBOLS,
        // ARABIC_MATHEMATICAL_ALPHABETIC_SYMBOLS, GEOMETRIC_SHAPES_EXTENDED.
        0x2190..=0x21FF
        | 0x2200..=0x22FF
        | 0x2300..=0x23FF
        | 0x25A0..=0x25FF
        | 0x27C0..=0x27EF
        | 0x27F0..=0x27FF
        | 0x2900..=0x297F
        | 0x2980..=0x29FF
        | 0x2A00..=0x2AFF
        | 0x1D400..=0x1D7FF
        | 0x1EE00..=0x1EEFF
        | 0x1F780..=0x1F7FF => FirstAvailableFont(kMathFonts, present),
        _ => None,
    }
}

// character.cc Character::GetScriptBasedOnUnicodeBlock, by block ranges.
fn GetScriptBasedOnUnicodeBlock(character: u32) -> i32 {
    match character {
        0x3000..=0x303F => USCRIPT_HAN,
        0x3040..=0x309F | 0x30A0..=0x30FF => USCRIPT_KATAKANA_OR_HIRAGANA,
        0x0600..=0x06FF => USCRIPT_ARABIC,
        0x0E00..=0x0E7F => USCRIPT_THAI,
        0x0370..=0x03FF => USCRIPT_GREEK,
        0x0900..=0x097F => USCRIPT_DEVANAGARI,
        0x0530..=0x058F => USCRIPT_ARMENIAN,
        0x10A0..=0x10FF => USCRIPT_GEORGIAN,
        0x0C80..=0x0CFF => USCRIPT_KANNADA,
        0x10330..=0x1034F => USCRIPT_GOTHIC,
        _ => USCRIPT_COMMON,
    }
}

// font_fallback_win.cc:487-495 GetScript.
fn GetScript(character: u32) -> i32 {
    let mut status = 0;
    let script = unsafe { icu_text::ubidi_ffi::uscript_getScript(character as i32, &mut status) };
    if script <= USCRIPT_INHERITED || status > 0 {
        GetScriptBasedOnUnicodeBlock(character)
    } else {
        script
    }
}

/// font_fallback_win.cc:497-610 GetFallbackFamily: the hard-coded family for
/// `character` and the script it was chosen for (USCRIPT_INVALID_CODE for an
/// emoji or Unicode-block choice). `presentation` is the fallback priority:
/// FontCache::PlatformFallbackFontForCharacter turns kText into kEmojiText
/// for an emoji character.
pub(super) fn GetFallbackFamily(
    character: u32,
    content_locale: &str,
    presentation: FontPresentation,
    present: &dyn Fn(&str) -> bool,
) -> (Option<&'static str>, i32) {
    if presentation == FontPresentation::Emoji {
        if let Some(family) = FirstAvailableFont(kColorEmojiFonts, present) {
            return (Some(family), USCRIPT_INVALID_CODE);
        }
    } else if Character::IsEmoji(character as i32) {
        if let Some(family) = FirstAvailableFont(kMonoEmojiFonts, present) {
            return (Some(family), USCRIPT_INVALID_CODE);
        }
    } else if let Some(family) = GetFontBasedOnUnicodeBlock(character, present) {
        return (Some(family), USCRIPT_INVALID_CODE);
    }

    let mut script = GetScript(character);

    // For the full-width ASCII characters (U+FF00 - U+FF5E), use the font
    // for Han (determined in a locale-dependent way above).
    if 0xFF00 < character && character < 0xFF5F {
        script = USCRIPT_HAN;
    }
    if script == USCRIPT_COMMON {
        script = GetScriptBasedOnUnicodeBlock(character);
    }

    // For unified-Han scripts, try the lang attribute, system, or
    // accept-languages.
    if script == USCRIPT_HAN {
        let locale = if content_locale.is_empty() {
            std::ptr::null()
        } else {
            LayoutLocale::Get(&foundation::AtomicString::from_str(content_locale))
        };
        let locale_for_han = LayoutLocale::LocaleForHan(locale);
        if !locale_for_han.is_null() {
            script = unsafe { &*locale_for_han }.GetScriptForHanRaw();
        }
    }

    if character <= 0xFFFF {
        if let Some(family) = FirstAvailableFont(ScriptFonts(script), present) {
            return (Some(family), script);
        }
    }

    // Non-BMP characters, or a script without an available font.
    let family = match character >> 16 {
        1 => "code2001",
        2 if (0x2EBF0..=0x2EE5F).contains(&character) => "simsun-extg",
        // The process locale is not Traditional Chinese.
        2 => "simsun-extb",
        3 => "simsun-extg",
        _ => "lucida sans unicode",
    };
    (Some(family), script)
}

/// font_cache_skia_win.cc GetFallbackFamilyNameFromHardcodedChoices: the
/// wide-coverage families probed when the script's family lacks the
/// character.
pub(super) fn PanUnicodeFonts(script: i32) -> &'static [&'static str] {
    const kCjkFonts: &[&str] = &[
        "arial unicode ms",
        "ms pgothic",
        "simsun",
        "gulim",
        "pmingliu",
        "wenquanyi zen hei",
        "ar pl shanheisun uni",
        "ar pl zenkai uni",
        "han nom a",
        "code2000",
    ];
    const kCommonFonts: &[&str] = &[
        "tahoma",
        "arial unicode ms",
        "lucida sans unicode",
        "microsoft sans serif",
        "palatino linotype",
        "dejavu serif",
        "dejavu sasns",
        "freeserif",
        "freesans",
        "gentium",
        "gentiumalt",
        "ms pgothic",
        "simsun",
        "gulim",
        "pmingliu",
        "code2000",
    ];
    if script == USCRIPT_HAN {
        kCjkFonts
    } else {
        kCommonFonts
    }
}
