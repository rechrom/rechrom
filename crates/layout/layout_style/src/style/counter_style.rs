// Copyright 2020 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 * Copyright (C) 2003, 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights
 * reserved.
 * Copyright (C) 2006 Andrew Wellington (proton@wiretapped.net)
 * Copyright (C) 2010 Daniel Bates (dbates@intudata.com)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
//! Predefined CSS counter representations. Blink core/css/counter_style.cc
//! 149-219, 983-1081 and ua_counter_style_map.cc:32-470 at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]

pub struct CounterStyle {
    system: System,
    suffix: &'static str,
}

#[derive(Clone, Copy)]
enum System {
    Numeric(&'static str),
    DecimalLeadingZero,
    CjkDecimal,
    Alphabetic(&'static str),
    Roman { lower: bool },
    Cyclic(char),
    Fixed(&'static str),
}

impl CounterStyle {
    // CSS2.1 also accepts none. An unresolved name falls back to decimal.
    pub fn Resolve(name: &str) -> Option<Self> {
        if name == "none" {
            return None;
        }
        Self::Predefined(name).or_else(|| Self::Predefined("decimal"))
    }

    pub fn Predefined(name: &str) -> Option<Self> {
        use System::*;
        let system = match name {
            "decimal" => Numeric("0123456789"),
            "decimal-leading-zero" => DecimalLeadingZero,
            "cjk-decimal" => CjkDecimal,
            "arabic-indic" => Numeric("٠١٢٣٤٥٦٧٨٩"),
            "bengali" => Numeric("০১২৩৪৫৬৭৮৯"),
            "cambodian" | "khmer" => Numeric("០១២៣៤៥៦៧៨៩"),
            "devanagari" => Numeric("०१२३४५६७८९"),
            "gujarati" => Numeric("૦૧૨૩૪૫૬૭૮૯"),
            "gurmukhi" => Numeric("੦੧੨੩੪੫੬੭੮੯"),
            "kannada" => Numeric("೦೧೨೩೪೫೬೭೮೯"),
            "lao" => Numeric("໐໑໒໓໔໕໖໗໘໙"),
            "malayalam" => Numeric("൦൧൨൩൪൫൬൭൮൯"),
            "mongolian" => Numeric("᠐᠑᠒᠓᠔᠕᠖᠗᠘᠙"),
            "myanmar" => Numeric("၀၁၂၃၄၅၆၇၈၉"),
            "oriya" => Numeric("୦୧୨୩୪୫୬୭୮୯"),
            "persian" | "urdu" => Numeric("۰۱۲۳۴۵۶۷۸۹"),
            "tamil" => Numeric("௦௧௨௩௪௫௬௭௮௯"),
            "telugu" => Numeric("౦౧౨౩౪౫౬౭౮౯"),
            "thai" => Numeric("๐๑๒๓๔๕๖๗๘๙"),
            "tibetan" => Numeric("༠༡༢༣༤༥༦༧༨༩"),
            "lower-greek" => Alphabetic("αβγδεζηθικλμνξοπρστυφχψω"),
            "hiragana" => Alphabetic("あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん"),
            "hiragana-iroha" => Alphabetic("いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす"),
            "katakana" => Alphabetic("アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン"),
            "katakana-iroha" => Alphabetic("イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス"),
            "cjk-earthly-branch" => Fixed("子丑寅卯辰巳午未申酉戌亥"),
            "cjk-heavenly-stem" => Fixed("甲乙丙丁戊己庚辛壬癸"),
            "ethiopic-halehame" => Alphabetic("ሀለሐመሠረሰቀበተኀነአከወዐዘየደገጠጰጸፀፈፐ"),
            "ethiopic-halehame-am" => Alphabetic("ሀለሐመሠረሰሸቀበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ"),
            "ethiopic-halehame-ti-er" => Alphabetic("ሀለሐመረሰሸቀቐበተቸነኘአከኸወዐዘዠየደጀገጠጨጰጸፈፐ"),
            "ethiopic-halehame-ti-et" => Alphabetic("ሀለሐመሠረሰሸቀቐበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ"),
            "hangul" => Alphabetic("가나다라마바사아자차카타파하"),
            "hangul-consonant" => Alphabetic("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ"),
            "lower-alpha" | "lower-latin" => Alphabetic("abcdefghijklmnopqrstuvwxyz"),
            "upper-alpha" | "upper-latin" => Alphabetic("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            "lower-roman" => Roman { lower: true },
            "upper-roman" => Roman { lower: false },
            "disc" => Cyclic('•'),
            "circle" => Cyclic('◦'),
            "square" => Cyclic('■'),
            "disclosure-open" => Cyclic('▾'),
            "disclosure-closed" => Cyclic('▸'),
            _ => return None,
        };
        let suffix = match system {
            Cyclic(_) => " ",
            Fixed(_) | CjkDecimal => "、",
            Alphabetic(_) => match name {
                "hiragana" | "hiragana-iroha" | "katakana" | "katakana-iroha" => "、",
                _ if name.starts_with("ethiopic-halehame") => "፦ ",
                _ => ". ",
            },
            _ => ". ",
        };
        Some(Self { system, suffix })
    }

    pub fn IsCyclic(&self) -> bool {
        matches!(self.system, System::Cyclic(_))
    }

    // Predefined styles have an empty prefix.
    pub fn GenerateRepresentationWithPrefixAndSuffix(&self, value: i32) -> String {
        let mut result = self.GenerateRepresentation(value);
        result.push_str(self.suffix);
        result
    }

    // A representation excludes the prefix and suffix used by list markers.
    pub fn GenerateRepresentation(&self, value: i32) -> String {
        use System::*;
        match self.system {
            Numeric("0123456789") => value.to_string(),
            Numeric(digits) => Self::Numeric(value, digits),
            DecimalLeadingZero => format!("{value:02}"),
            CjkDecimal => Self::CjkDecimal(value),
            Fixed(symbols) => value
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| symbols.chars().nth(i))
                .map(|symbol| symbol.to_string())
                .unwrap_or_else(|| Self::CjkDecimal(value)),
            Cyclic(symbol) => symbol.to_string(),
            Alphabetic(symbols) if value > 0 => {
                let radix = symbols.chars().count();
                let mut n = value as usize;
                let mut result = Vec::new();
                while n > 0 {
                    n -= 1;
                    result.push(symbols.chars().nth(n % radix).unwrap());
                    n /= radix;
                }
                result.into_iter().rev().collect()
            }
            Roman { lower } if (1..=3999).contains(&value) => {
                let mut remaining = value;
                let mut result = String::new();
                for (weight, symbol) in [
                    (1000, "M"),
                    (900, "CM"),
                    (500, "D"),
                    (400, "CD"),
                    (100, "C"),
                    (90, "XC"),
                    (50, "L"),
                    (40, "XL"),
                    (10, "X"),
                    (9, "IX"),
                    (5, "V"),
                    (4, "IV"),
                    (1, "I"),
                ] {
                    for _ in 0..remaining / weight {
                        result.push_str(symbol);
                    }
                    remaining %= weight;
                }
                if lower {
                    result.make_ascii_lowercase();
                }
                result
            }
            _ => value.to_string(),
        }
    }

    fn CjkDecimal(value: i32) -> String {
        if value < 0 {
            return value.to_string();
        }
        Self::Numeric(value, "〇一二三四五六七八九")
    }

    fn Numeric(value: i32, digits: &str) -> String {
        let mut result = String::new();
        if value < 0 {
            result.push('-');
        }
        for digit in value.unsigned_abs().to_string().bytes() {
            result.push(digits.chars().nth((digit - b'0') as usize).unwrap());
        }
        result
    }
}
