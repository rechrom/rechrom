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
//! CSS counter representations. Blink core/css/counter_style.cc
//! 149-219, 983-1081 and ua_counter_style_map.cc:32-470 at Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]

use foundation::{AtomicString, Member, Persistent, Traceable, Visitor};
use std::borrow::Cow;
use std::{cell::OnceCell, collections::HashSet, rc::Rc};

const COUNTER_LENGTH_LIMIT: usize = 120;

// A predefined alphabet is packed as Unicode scalars. Each author symbol
// is a whole string, including empty strings and multi-grapheme symbols.
#[derive(Clone)]
enum Symbols {
    Characters(&'static str),
    Strings(Rc<[String]>),
}

impl Symbols {
    fn len(&self) -> usize {
        match self {
            Self::Characters(text) => text.chars().count(),
            Self::Strings(values) => values.len(),
        }
    }

    fn get(&self, index: usize) -> Option<&str> {
        match self {
            Self::Characters(text) => {
                let (offset, ch) = text.char_indices().nth(index)?;
                Some(&text[offset..offset + ch.len_utf8()])
            }
            Self::Strings(values) => values.get(index).map(String::as_str),
        }
    }
}

#[derive(Clone)]
pub enum CounterStyleSystem {
    Numeric,
    DecimalLeadingZero,
    CjkDecimal,
    Alphabetic,
    Roman { lower: bool },
    Cyclic,
    Fixed(i32),
    Symbolic,
    Additive(Vec<u32>),
}

use CounterStyleSystem as System;

pub struct CounterStyle {
    system: System,
    symbols: Symbols,
    pub prefix: String,
    pub suffix: Cow<'static, str>,
    pub negative: Option<(String, String)>,
    pub pad: Option<(usize, String)>,
    pub ranges: Vec<(i32, i32)>,
    fallback_name: Option<AtomicString>,
    fallback: OnceCell<Member<CounterStyle>>,
}

impl Traceable for CounterStyle {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        if let Some(style) = self.fallback.get() {
            visitor.Trace(style);
        }
    }
}

impl CounterStyle {
    fn new(system: System, symbols: Symbols, suffix: &'static str) -> Self {
        Self {
            system,
            symbols,
            prefix: String::new(),
            suffix: Cow::Borrowed(suffix),
            negative: None,
            pad: None,
            ranges: Vec::new(),
            fallback_name: None,
            fallback: OnceCell::new(),
        }
    }

    // core/css/style_rule_counter_style.cc:93-120 HasValidSymbols. Invalid
    // definitions never hide an earlier valid rule with the same name.
    pub fn Create(system: System, symbols: Vec<String>) -> Option<Self> {
        use System::*;
        let valid = match &system {
            Alphabetic | Numeric => symbols.len() >= 2,
            Cyclic | Fixed(_) | Symbolic => !symbols.is_empty(),
            Additive(weights) => !weights.is_empty() && weights.len() == symbols.len(),
            _ => false,
        };
        valid.then(|| Self::new(system, Symbols::Strings(symbols.into()), ". "))
    }

    // core/css/counter_style.cc:855-899. Share the immutable alphabet.
    // Fallback names are looked up again in the extending rule's scope.
    pub fn Extended(&self) -> Self {
        Self {
            system: self.system.clone(),
            symbols: self.symbols.clone(),
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            negative: self.negative.clone(),
            pad: self.pad.clone(),
            ranges: self.ranges.clone(),
            fallback_name: self.fallback_name.clone(),
            fallback: OnceCell::new(),
        }
    }

    pub fn SetFallbackName(&mut self, name: AtomicString) {
        self.fallback_name = Some(name);
        self.fallback.take();
    }

    pub fn FallbackName(&self) -> Option<&AtomicString> {
        self.fallback_name.as_ref()
    }

    pub fn ResolveFallback(&self, target: &Persistent<Self>) {
        assert!(self.fallback.set(Member::from_ptr(target.Get())).is_ok());
    }

    // longhands_custom.cc:6677-6695 and ConsumeCounterStyleNameInPrelude.
    pub fn IsOverridableName(name: &AtomicString) -> bool {
        use foundation::keywords::*;
        ![&*kDecimal, &*kDisc, &*kSquare, &*kCircle, &*kDisclosureOpen, &*kDisclosureClosed]
            .contains(&name)
    }

    // CSS2.1 also accepts none. An unresolved name falls back to decimal.
    pub fn Resolve(name: &str) -> Option<Self> {
        if name == "none" {
            return None;
        }
        Self::Predefined(name).or_else(|| Self::Predefined("decimal"))
    }

    pub fn Predefined(name: &str) -> Option<Self> {
        use System::*;
        let (system, symbols) = match name {
            "decimal" => (Numeric, "0123456789"),
            "decimal-leading-zero" => (DecimalLeadingZero, "0123456789"),
            "cjk-decimal" => (CjkDecimal, ""),
            "arabic-indic" => (Numeric, "٠١٢٣٤٥٦٧٨٩"),
            "bengali" => (Numeric, "০১২৩৪৫৬৭৮৯"),
            "cambodian" | "khmer" => (Numeric, "០១២៣៤៥៦៧៨៩"),
            "devanagari" => (Numeric, "०१२३४५६७८९"),
            "gujarati" => (Numeric, "૦૧૨૩૪૫૬૭૮૯"),
            "gurmukhi" => (Numeric, "੦੧੨੩੪੫੬੭੮੯"),
            "kannada" => (Numeric, "೦೧೨೩೪೫೬೭೮೯"),
            "lao" => (Numeric, "໐໑໒໓໔໕໖໗໘໙"),
            "malayalam" => (Numeric, "൦൧൨൩൪൫൬൭൮൯"),
            "mongolian" => (Numeric, "᠐᠑᠒᠓᠔᠕᠖᠗᠘᠙"),
            "myanmar" => (Numeric, "၀၁၂၃၄၅၆၇၈၉"),
            "oriya" => (Numeric, "୦୧୨୩୪୫୬୭୮୯"),
            "persian" | "urdu" => (Numeric, "۰۱۲۳۴۵۶۷۸۹"),
            "tamil" => (Numeric, "௦௧௨௩௪௫௬௭௮௯"),
            "telugu" => (Numeric, "౦౧౨౩౪౫౬౭౮౯"),
            "thai" => (Numeric, "๐๑๒๓๔๕๖๗๘๙"),
            "tibetan" => (Numeric, "༠༡༢༣༤༥༦༧༨༩"),
            "lower-greek" => (Alphabetic, "αβγδεζηθικλμνξοπρστυφχψω"),
            "hiragana" => (Alphabetic, "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん"),
            "hiragana-iroha" => (Alphabetic, "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす"),
            "katakana" => (Alphabetic, "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン"),
            "katakana-iroha" => (Alphabetic, "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス"),
            "cjk-earthly-branch" => (Fixed(1), "子丑寅卯辰巳午未申酉戌亥"),
            "cjk-heavenly-stem" => (Fixed(1), "甲乙丙丁戊己庚辛壬癸"),
            "ethiopic-halehame" => (Alphabetic, "ሀለሐመሠረሰቀበተኀነአከወዐዘየደገጠጰጸፀፈፐ"),
            "ethiopic-halehame-am" => (Alphabetic, "ሀለሐመሠረሰሸቀበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ"),
            "ethiopic-halehame-ti-er" => (Alphabetic, "ሀለሐመረሰሸቀቐበተቸነኘአከኸወዐዘዠየደጀገጠጨጰጸፈፐ"),
            "ethiopic-halehame-ti-et" => (Alphabetic, "ሀለሐመሠረሰሸቀቐበተቸኀነኘአከኸወዐዘዠየደጀገጠጨጰጸፀፈፐ"),
            "hangul" => (Alphabetic, "가나다라마바사아자차카타파하"),
            "hangul-consonant" => (Alphabetic, "ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ"),
            "lower-alpha" | "lower-latin" => (Alphabetic, "abcdefghijklmnopqrstuvwxyz"),
            "upper-alpha" | "upper-latin" => (Alphabetic, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            "lower-roman" => (Roman { lower: true }, ""),
            "upper-roman" => (Roman { lower: false }, ""),
            "disc" => (Cyclic, "•"),
            "circle" => (Cyclic, "◦"),
            "square" => (Cyclic, "■"),
            "disclosure-open" => (Cyclic, "▾"),
            "disclosure-closed" => (Cyclic, "▸"),
            _ => return None,
        };
        let suffix = match system {
            Cyclic => " ",
            Fixed(_) | CjkDecimal => "、",
            Alphabetic => match name {
                "hiragana" | "hiragana-iroha" | "katakana" | "katakana-iroha" => "、",
                _ if name.starts_with("ethiopic-halehame") => "፦ ",
                _ => ". ",
            },
            _ => ". ",
        };
        let mut style = Self::new(system, Symbols::Characters(symbols), suffix);
        // core/css/ua_counter_style_map.cc:38-41,302-316. These are
        // descriptors. An extending author definition may replace either.
        match name {
            "decimal-leading-zero" => style.pad = Some((2, "0".into())),
            "cjk-earthly-branch" | "cjk-heavenly-stem" => {
                style.SetFallbackName(AtomicString::from_str("cjk-decimal"));
            }
            _ => {}
        }
        Some(style)
    }

    pub fn IsCyclic(&self) -> bool {
        matches!(self.system, System::Cyclic)
    }

    pub fn GenerateRepresentationWithPrefixAndSuffix(&self, value: i32, count_graphemes: fn(&str) -> usize) -> String {
        let mut result = self.prefix.clone();
        result.push_str(&self.GenerateRepresentation(value, count_graphemes));
        result.push_str(&self.suffix);
        result
    }

    // core/css/counter_style.cc:905-1017. Fallback replaces the representation
    // alone. The marker always keeps the original style's prefix and suffix.
    pub fn GenerateRepresentation(&self, value: i32, count_graphemes: fn(&str) -> usize) -> String {
        let mut style = self;
        let mut visited = None;
        loop {
            if let Some(result) = style.TryGenerateRepresentation(value, count_graphemes) {
                return result;
            }
            // Blink guards recursion with is_in_fallback_. Use identities
            // on this walk so long authored chains do not grow the stack.
            let Some(target) = style.fallback.get() else {
                // A standalone predefined style has no scoped map.
                if style
                    .FallbackName()
                    .is_some_and(|name| name.Utf8() == "cjk-decimal")
                {
                    return Self::CjkDecimal(value);
                }
                return value.to_string();
            };
            if !visited
                .get_or_insert_with(HashSet::new)
                .insert(std::ptr::from_ref(style))
            {
                return value.to_string();
            }
            // The originating list type roots the chain via Trace.
            style = unsafe { &*target.Get() };
        }
    }

    fn TryGenerateRepresentation(&self, value: i32, count_graphemes: fn(&str) -> usize) -> Option<String> {
        if self
            .pad
            .as_ref()
            .is_some_and(|(count, _)| *count > COUNTER_LENGTH_LIMIT)
        {
            return None;
        }
        let initial = self.GenerateInitialRepresentation(value)?;
        let negative = value < 0 && !matches!(self.system, System::Cyclic | System::Fixed(_));
        let (prefix, suffix) = if negative {
            self.negative
                .as_ref()
                .map_or(("-", ""), |(a, b)| (a.as_str(), b.as_str()))
        } else {
            ("", "")
        };
        if self.pad.is_none() && !negative {
            return Some(initial);
        }
        let mut result = prefix.to_owned();
        if let Some((count, symbol)) = &self.pad {
            let used = count_graphemes(prefix) + count_graphemes(&initial) + count_graphemes(suffix);
            for _ in used..*count {
                result.push_str(symbol);
            }
        }
        result.push_str(&initial);
        result.push_str(suffix);
        Some(result)
    }

    // core/css/counter_style.cc:124-225, 1019-1086. Work in unsigned
    // magnitudes so that the minimum i32 and signed cyclic indices are safe.
    fn GenerateInitialRepresentation(&self, value: i32) -> Option<String> {
        use System::*;
        if !self.ranges.is_empty() {
            if !self
                .ranges
                .iter()
                .any(|&(low, high)| (low..=high).contains(&value))
            {
                return None;
            }
        } else if matches!(self.system, Alphabetic | Symbolic) && value <= 0
            || matches!(self.system, Additive(_) | CjkDecimal) && value < 0
        {
            return None;
        }
        let mut n = value.unsigned_abs() as usize;
        let count = self.symbols.len();
        match &self.system {
            DecimalLeadingZero | Numeric
                if matches!(self.symbols, Symbols::Characters("0123456789")) =>
            {
                Some(n.to_string())
            }
            CjkDecimal => Some(Self::CjkDecimal(value)),
            Fixed(first) => self
                .symbols
                .get(usize::try_from(i64::from(value) - i64::from(*first)).ok()?)
                .map(str::to_owned),
            Cyclic => self
                .symbols
                .get((i64::from(value) - 1).rem_euclid(count as i64) as usize)
                .map(str::to_owned),
            Symbolic => {
                let index = n.checked_sub(1)?;
                let copies = index / count + 1;
                if copies > COUNTER_LENGTH_LIMIT {
                    return None;
                }
                Some(self.symbols.get(index % count)?.repeat(copies))
            }
            Numeric | Alphabetic => {
                let alphabetic = matches!(self.system, Alphabetic);
                let mut digits = Vec::new();
                loop {
                    if alphabetic {
                        n = n.checked_sub(1)?;
                    }
                    digits.push(self.symbols.get(n % count)?);
                    n /= count;
                    if n == 0 {
                        break;
                    }
                }
                Some(digits.into_iter().rev().collect())
            }
            Additive(weights) => {
                if n == 0 {
                    return (weights.last() == Some(&0))
                        .then(|| self.symbols.get(count - 1).unwrap().to_owned());
                }
                let mut text = String::new();
                let mut length = 0;
                for (index, &weight) in weights.iter().enumerate() {
                    if n == 0 || weight == 0 {
                        break;
                    }
                    let copies = n / weight as usize;
                    length += copies;
                    if length > COUNTER_LENGTH_LIMIT {
                        return None;
                    }
                    text.push_str(&self.symbols.get(index)?.repeat(copies));
                    n %= weight as usize;
                }
                (n == 0).then_some(text)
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
                if *lower {
                    result.make_ascii_lowercase();
                }
                Some(result)
            }
            _ => None,
        }
    }

    fn CjkDecimal(value: i32) -> String {
        if value < 0 {
            return value.to_string();
        }
        value
            .to_string()
            .bytes()
            .map(|digit| {
                "〇一二三四五六七八九"
                    .chars()
                    .nth((digit - b'0') as usize)
                    .unwrap()
            })
            .collect()
    }
}
