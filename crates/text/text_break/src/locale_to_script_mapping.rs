/*
 * Copyright (C) 2011 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// third_party/blink/renderer/platform/text/locale_to_script_mapping.cc
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. LayoutLocale and native
// family preferences must use the same script for a given content language.
pub use icu_properties::props::Script;

/// Font preferences group Hiragana and Katakana together. An explicit
/// Japanese or Korean script tag uses the same group as the language.
fn ScriptNameToCode(tag: &str) -> Script {
    match tag {
        "zyyy" => Script::Common,
        "qaai" => Script::Inherited,
        "arab" => Script::Arabic,
        "armn" => Script::Armenian,
        "beng" => Script::Bengali,
        "bopo" => Script::Bopomofo,
        "cher" => Script::Cherokee,
        "copt" => Script::Coptic,
        "cyrl" => Script::Cyrillic,
        "dsrt" => Script::Deseret,
        "deva" => Script::Devanagari,
        "ethi" => Script::Ethiopic,
        "geor" => Script::Georgian,
        "goth" => Script::Gothic,
        "grek" => Script::Greek,
        "gujr" => Script::Gujarati,
        "guru" => Script::Gurmukhi,
        "hani" => Script::Han,
        "hang" | "kore" => Script::Hangul,
        "hebr" => Script::Hebrew,
        "hira" | "kana" | "hrkt" | "jpan" => Script::KatakanaOrHiragana,
        "knda" => Script::Kannada,
        "khmr" => Script::Khmer,
        "laoo" => Script::Lao,
        "latn" => Script::Latin,
        "mlym" => Script::Malayalam,
        "mong" => Script::Mongolian,
        "mymr" => Script::Myanmar,
        "ogam" => Script::Ogham,
        "ital" => Script::OldItalic,
        "orya" => Script::Oriya,
        "runr" => Script::Runic,
        "sinh" => Script::Sinhala,
        "syrc" => Script::Syriac,
        "taml" => Script::Tamil,
        "telu" => Script::Telugu,
        "thaa" => Script::Thaana,
        "thai" => Script::Thai,
        "tibt" => Script::Tibetan,
        "cans" => Script::CanadianAboriginal,
        "yiii" => Script::Yi,
        "tglg" => Script::Tagalog,
        "hano" => Script::Hanunoo,
        "buhd" => Script::Buhid,
        "tagb" => Script::Tagbanwa,
        "brai" => Script::Braille,
        "cprt" => Script::Cypriot,
        "limb" => Script::Limbu,
        "linb" => Script::LinearB,
        "osma" => Script::Osmanya,
        "shaw" => Script::Shavian,
        "tale" => Script::TaiLe,
        "ugar" => Script::Ugaritic,
        "bugi" => Script::Buginese,
        "glag" => Script::Glagolitic,
        "khar" => Script::Kharoshthi,
        "sylo" => Script::SylotiNagri,
        "talu" => Script::NewTaiLue,
        "tfng" => Script::Tifinagh,
        "xpeo" => Script::OldPersian,
        "bali" => Script::Balinese,
        "batk" => Script::Batak,
        "blis" => Script::BlisSymbols,
        "brah" => Script::Brahmi,
        "cham" => Script::Cham,
        "cirt" => Script::Cirth,
        "cyrs" => Script::OldChurchSlavonicCyrillic,
        "egyd" => Script::DemoticEgyptian,
        "egyh" => Script::HieraticEgyptian,
        "egyp" => Script::EgyptianHieroglyphs,
        "geok" => Script::Khutsuri,
        "hans" => Script::SimplifiedHan,
        "hant" => Script::TraditionalHan,
        "hmng" => Script::PahawhHmong,
        "hung" => Script::OldHungarian,
        "inds" => Script::HarappanIndus,
        "java" => Script::Javanese,
        "kali" => Script::KayahLi,
        "latf" => Script::LatinFraktur,
        "latg" => Script::LatinGaelic,
        "lepc" => Script::Lepcha,
        "lina" => Script::LinearA,
        "mand" => Script::Mandaic,
        "maya" => Script::MayanHieroglyphs,
        "mero" => Script::MeroiticHieroglyphs,
        "nkoo" => Script::Nko,
        "orkh" => Script::OldTurkic,
        "perm" => Script::OldPermic,
        "phag" => Script::PhagsPa,
        "phnx" => Script::Phoenician,
        "plrd" => Script::Miao,
        "roro" => Script::Rongorongo,
        "sara" => Script::Sarati,
        "syre" => Script::EstrangeloSyriac,
        "syrj" => Script::WesternSyriac,
        "syrn" => Script::EasternSyriac,
        "teng" => Script::Tengwar,
        "vaii" => Script::Vai,
        "visp" => Script::VisibleSpeech,
        "xsux" => Script::Cuneiform,
        "zxxx" => Script::UnwrittenLanguages,
        "zzzz" => Script::Unknown,
        _ => Script::Unknown,
    }
}

// cpp: locale_to_script_mapping.cc:164-467
pub fn LocaleToScriptCodeForFontSelection(locale: &str) -> Script {
    // BCP 47 uses '-' and ICU also accepts '_'. Try the most specific
    // form first, recognizing a script subtag as we remove suffixes.
    let mut canonical = std::borrow::Cow::Borrowed(locale);
    if locale.contains('_') {
        canonical = std::borrow::Cow::Owned(locale.replace('_', "-"));
    }
    if locale.bytes().any(|b| b.is_ascii_uppercase()) {
        canonical.to_mut().make_ascii_lowercase();
    }
    let mut tag = canonical.as_ref();
    while !tag.is_empty() {
        let script = match tag {
            "aa" | "af" | "ak" | "ast" | "ay" | "az" | "bi" | "bs" | "ca" | "ceb" | "ch"
            | "chk" | "cs" | "cy" | "da" | "de" | "ee" | "efi" | "en" | "es" | "et" | "eu"
            | "fi" | "fil" | "fj" | "fo" | "fr" | "fur" | "fy" | "ga" | "gaa" | "gd" | "gil"
            | "gl" | "gn" | "gsw" | "ha" | "haw" | "hil" | "ho" | "hr" | "ht" | "hu" | "id"
            | "ig" | "ilo" | "is" | "it" | "jv" | "kaj" | "kam" | "kha" | "kl" | "kos" | "kpe"
            | "la" | "lb" | "ln" | "lt" | "lv" | "mg" | "mh" | "mi" | "ms" | "mt" | "na" | "nb"
            | "niu" | "nl" | "nn" | "nr" | "nso" | "ny" | "oc" | "om" | "pag" | "pap" | "pau"
            | "pl" | "pon" | "pt" | "qu" | "rm" | "rn" | "ro" | "rw" | "sat" | "se" | "sg"
            | "sid" | "sk" | "sl" | "sm" | "so" | "sq" | "ss" | "st" | "su" | "sv" | "sw"
            | "tet" | "tk" | "tkl" | "tl" | "tn" | "to" | "tpi" | "tr" | "trv" | "ts" | "tvl"
            | "tw" | "ty" | "und" | "ve" | "vi" | "war" | "wo" | "xh" | "yap" | "yo" | "za"
            | "zu" => Script::Latin,
            "ab" | "ady" | "av" | "ba" | "be" | "bg" | "ce" | "inh" | "kbd" | "kk" | "krc"
            | "kum" | "ky" | "lez" | "mdf" | "mk" | "mn" | "myv" | "os" | "ru" | "sah" | "sr"
            | "tg" | "tt" | "tyv" | "udm" | "uk" | "uz" => Script::Cyrillic,
            "aeb" | "ar" | "arq" | "ary" | "arz" | "azb" | "bal" | "bej" | "bqi" | "brh"
            | "cja" | "cjm" | "ckb" | "dcc" | "doi" | "dyo" | "fa" | "gba" | "gbz" | "gjk"
            | "gju" | "glk" | "haz" | "hnd" | "hno" | "khw" | "ks" | "ku" | "kvx" | "kxp"
            | "lah" | "lki" | "lrc" | "luz" | "mfa" | "mvy" | "mzn" | "prd" | "prs" | "ps"
            | "rmt" | "sd" | "sdh" | "shi" | "skr" | "sus" | "swb" | "syr" | "ttt" | "ug"
            | "ur" | "zdj" => Script::Arabic,
            "am" | "ti" | "tig" | "wal" => Script::Ethiopic,
            "as" | "bn" => Script::Bengali,
            "bo" | "dz" => Script::Tibetan,
            "dv" => Script::Thaana,
            "el" => Script::Greek,
            "gu" => Script::Gujarati,
            "he" => Script::Hebrew,
            "hi" | "kok" | "mai" | "mr" | "ne" | "sa" => Script::Devanagari,
            "hy" => Script::Armenian,
            "ii" => Script::Yi,
            "iu" => Script::CanadianAboriginal,
            "ja" => Script::KatakanaOrHiragana,
            "ka" => Script::Georgian,
            "km" => Script::Khmer,
            "kn" => Script::Kannada,
            "ko" => Script::Hangul,
            "lo" => Script::Lao,
            "ml" => Script::Malayalam,
            "my" => Script::Myanmar,
            "or" => Script::Oriya,
            "pa" => Script::Gurmukhi,
            "si" => Script::Sinhala,
            "ta" => Script::Tamil,
            "te" => Script::Telugu,
            "th" => Script::Thai,
            "zh" | "cdo" | "cjy" | "cmn" | "cpx" | "czh" | "czo" | "gan" | "hsn" | "mnp"
            | "wuu" | "zh-cdo" | "zh-cjy" | "zh-cmn" | "zh-cpx" | "zh-czh" | "zh-czo"
            | "zh-gan" | "zh-hsn" | "zh-mnp" | "zh-wuu" => Script::SimplifiedHan,
            "hak" | "lzh" | "nan" | "yue" | "zh-hak" | "zh-lzh" | "zh-nan" | "zh-yue" | "zh-hk"
            | "zh-mo" | "zh-tw" => Script::TraditionalHan,
            _ => Script::Unknown,
        };
        if script != Script::Unknown {
            return script;
        }
        let Some((prefix, suffix)) = tag.rsplit_once('-') else {
            break;
        };
        if suffix.len() == 4 {
            let script = ScriptNameToCode(suffix);
            if script != Script::Unknown {
                return script;
            }
        }
        tag = prefix;
    }
    Script::Common
}
